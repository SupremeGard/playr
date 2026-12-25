use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::super::{PlayerLoopAction, PlayerPrefsApply, PlayerStatePayload};
use super::ffi::{
    Event, MPV_ERROR_AO_INIT_FAILED, MPV_ERROR_VO_INIT_FAILED, Mpv, NodeValue, error_string,
};
use super::render::{DecodeMode, RenderBackend, RenderThread};
use crate::services::stream_format_service::mpv_source_path;
use crate::state::player_ui_state::{clamp_speed, clamp_volume};

const POLL_INTERVAL: Duration = Duration::from_millis(7);
const RENDER_READY_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_TRACKS: usize = 64;
const MAX_TRACK_COUNT: i64 = 64;
const SUBTITLE_OFFSET_LIMIT_SECS: f64 = 10.0;
const MPV_END_FILE_REASON_EOF: i32 = 0;
const MPV_END_FILE_REASON_ERROR: i32 = 4;
const DEFAULT_SUBTITLE_MARGIN_Y: i64 = 34;
const MAX_CONTROLS_INSET_PX: f32 = 600.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NativeFailure {
    pub(crate) code: i64,
    pub(crate) message: String,
}

impl NativeFailure {
    pub(crate) fn decoder_init(message: impl Into<String>) -> Self {
        Self {
            code: 3,
            message: message.into(),
        }
    }

    pub(crate) fn media_load(message: impl Into<String>) -> Self {
        Self {
            code: 4,
            message: message.into(),
        }
    }

    pub(crate) fn from_mpv_error(code: i32) -> Self {
        let message = error_string(code);
        Self {
            code: error_code_for_mpv(code),
            message,
        }
    }

    pub(crate) fn payload_json(&self, source_token: u64) -> String {
        failure_payload_json(source_token, self.code, &self.message)
    }
}

pub(crate) const fn error_code_for_mpv(code: i32) -> i64 {
    if matches!(code, MPV_ERROR_AO_INIT_FAILED | MPV_ERROR_VO_INIT_FAILED) {
        3
    } else {
        4
    }
}

pub(crate) fn failure_payload_json(source_token: u64, code: i64, message: &str) -> String {
    serde_json::json!({
        "st": source_token,
        "rs": 0,
        "error": code,
        "errorMessage": message,
    })
    .to_string()
}

#[derive(Debug, Default)]
pub(crate) struct FatalSlot {
    failure: Mutex<Option<NativeFailure>>,
}

impl FatalSlot {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn record(&self, failure: NativeFailure) {
        let mut slot = self
            .failure
            .lock()
            .expect("native fatal slot mutex poisoned");
        if slot.is_none() {
            *slot = Some(failure);
        }
    }

    pub(crate) fn get(&self) -> Option<NativeFailure> {
        self.failure
            .lock()
            .expect("native fatal slot mutex poisoned")
            .clone()
    }

    pub(crate) fn is_set(&self) -> bool {
        self.failure
            .lock()
            .expect("native fatal slot mutex poisoned")
            .is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TrackSummary {
    pub(crate) video_count: i64,
    pub(crate) audio_count: i32,
    pub(crate) audio_active: Option<usize>,
    pub(crate) audio_ids: Vec<i64>,
    pub(crate) subtitle_count: i32,
    pub(crate) subtitle_active: Option<usize>,
    pub(crate) subtitle_ids: Vec<i64>,
}

pub(crate) fn summarize_track_list(
    node: Option<&NodeValue>,
    aid: Option<i64>,
    sid: Option<i64>,
) -> TrackSummary {
    let Some(NodeValue::Array(tracks)) = node else {
        return TrackSummary {
            video_count: -1,
            audio_count: -1,
            audio_active: None,
            audio_ids: Vec::new(),
            subtitle_count: -1,
            subtitle_active: None,
            subtitle_ids: Vec::new(),
        };
    };
    let mut video_count: i64 = 0;
    let mut audio_ids = Vec::new();
    let mut subtitle_ids = Vec::new();
    for track in tracks {
        let NodeValue::Map(entries) = track else {
            continue;
        };
        match map_string(entries, "type") {
            Some("video") => {
                if video_count < MAX_TRACK_COUNT {
                    video_count += 1;
                }
            }
            Some("audio") => {
                if audio_ids.len() < MAX_TRACKS
                    && let Some(id) = map_i64(entries, "id")
                {
                    audio_ids.push(id);
                }
            }
            Some("sub") => {
                if subtitle_ids.len() < MAX_TRACKS
                    && let Some(id) = map_i64(entries, "id")
                {
                    subtitle_ids.push(id);
                }
            }
            _ => {}
        }
    }
    let audio_count = i32::try_from(audio_ids.len()).unwrap_or(i32::MAX);
    let audio_active = aid.and_then(|aid| audio_ids.iter().position(|id| *id == aid));
    let subtitle_count = i32::try_from(subtitle_ids.len()).unwrap_or(i32::MAX);
    let subtitle_active = sid.and_then(|sid| subtitle_ids.iter().position(|id| *id == sid));
    TrackSummary {
        video_count,
        audio_count,
        audio_active,
        audio_ids,
        subtitle_count,
        subtitle_active,
        subtitle_ids,
    }
}

fn map_value<'a>(entries: &'a [(String, NodeValue)], key: &str) -> Option<&'a NodeValue> {
    entries
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value)
}

fn map_string<'a>(entries: &'a [(String, NodeValue)], key: &str) -> Option<&'a str> {
    match map_value(entries, key) {
        Some(NodeValue::String(value)) => Some(value.as_str()),
        _ => None,
    }
}

fn map_i64(entries: &[(String, NodeValue)], key: &str) -> Option<i64> {
    match map_value(entries, key) {
        Some(NodeValue::Int(value)) => Some(*value),
        _ => None,
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct NativeObservations {
    pub(crate) source_token: u64,
    pub(crate) file_loaded: bool,
    pub(crate) position: Option<f64>,
    pub(crate) duration: Option<f64>,
    pub(crate) paused: Option<bool>,
    pub(crate) paused_for_cache: bool,
    pub(crate) video_width: Option<f64>,
    pub(crate) video_tracks: i64,
    pub(crate) audio_count: i32,
    pub(crate) audio_active: Option<usize>,
    pub(crate) subtitle_count: i32,
    pub(crate) subtitle_active: Option<usize>,
    pub(crate) subtitle_visible: Option<bool>,
    pub(crate) volume: Option<f64>,
    pub(crate) muted: Option<bool>,
    pub(crate) ended: bool,
    pub(crate) speed: Option<f64>,
    pub(crate) error: Option<NativeFailure>,
}

impl NativeObservations {
    pub(crate) fn payload_json(&self) -> String {
        let (error_code, error_message) = self
            .error
            .as_ref()
            .map_or((0, ""), |failure| (failure.code, failure.message.as_str()));
        let audio_active = self
            .audio_active
            .and_then(|index| i64::try_from(index).ok())
            .unwrap_or(-1);
        let subtitle_active = self
            .subtitle_active
            .and_then(|index| i64::try_from(index).ok())
            .unwrap_or(-1);
        let volume = self.volume.map(mpv_volume_to_fraction);
        serde_json::json!({
            "st": self.source_token,
            "rs": if self.file_loaded { 4 } else { 0 },
            "t": self.position,
            "d": self.duration,
            "paused": self.paused,
            "buffered": buffered_value(self.position, self.paused_for_cache),
            "error": error_code,
            "errorMessage": error_message,
            "vw": self.video_width.unwrap_or(0.0),
            "vt": self.video_tracks,
            "idle": serde_json::Value::Null,
            "esc": 0,
            "fs": 0,
            "spd": 0,
            "nxt": 0,
            "prv": 0,
            "lastKey": "",
            "vol": volume,
            "muted": self.muted,
            "ended": self.ended,
            "rate": self.speed,
            "ac": self.audio_count,
            "aa": audio_active,
            "sc": self.subtitle_count,
            "sa": subtitle_active,
            "subEnabled": self.subtitle_visible,
        })
        .to_string()
    }
}

pub(crate) fn buffered_value(position: Option<f64>, paused_for_cache: bool) -> Option<f64> {
    let position = position.filter(|value| value.is_finite())?.max(0.0);
    Some(if paused_for_cache {
        position
    } else {
        position + 2.0
    })
}

pub(crate) fn volume_to_mpv(volume: f32) -> f64 {
    f64::from(clamp_volume(volume)).cbrt() * 100.0
}

pub(crate) fn mpv_volume_to_fraction(volume: f64) -> f64 {
    if !volume.is_finite() || volume <= 0.0 {
        return 0.0;
    }
    let fraction = (volume / 100.0).clamp(0.0, 1.0);
    fraction * fraction * fraction
}

pub(crate) fn speed_to_mpv(speed: f32) -> f64 {
    f64::from(clamp_speed(speed))
}

pub(crate) fn subtitle_scale_for_percent(percent: u32) -> f64 {
    f64::from(percent.clamp(50, 300)) / 100.0
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "controls inset is clamped to 0..=600 px before rounding to whole pixels"
)]
pub(crate) fn subtitle_margin_for_inset(inset_px: f32) -> i64 {
    if inset_px.is_finite() {
        DEFAULT_SUBTITLE_MARGIN_Y
            + i64::from(inset_px.clamp(0.0, MAX_CONTROLS_INSET_PX).round() as u32)
    } else {
        DEFAULT_SUBTITLE_MARGIN_Y
    }
}

pub(crate) fn subtitle_delay_value(secs: f64) -> Option<f64> {
    secs.is_finite()
        .then(|| secs.clamp(-SUBTITLE_OFFSET_LIMIT_SECS, SUBTITLE_OFFSET_LIMIT_SECS))
}

pub(crate) fn seek_target_secs(secs: f64) -> Option<f64> {
    secs.is_finite().then(|| secs.max(0.0))
}

pub(crate) fn subtitle_source_path(url: &str) -> Option<String> {
    let path = mpv_source_path(url);
    (!path.trim().is_empty()).then_some(path)
}

pub(crate) const fn subtitle_add_args(path: &str) -> [&str; 3] {
    ["sub-add", path, "select"]
}

pub(crate) const SUBTITLE_REMOVE_ARGS: [&str; 1] = ["sub-remove"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct LoopProperties {
    pub(crate) a: Option<f64>,
    pub(crate) b: Option<f64>,
}

pub(crate) fn loop_properties(action: PlayerLoopAction) -> LoopProperties {
    let usable = |marker: Option<f64>| {
        marker
            .filter(|value| value.is_finite())
            .map(|value| value.max(0.0))
    };
    let (a, b) = match action {
        PlayerLoopAction::Clear => (None, None),
        PlayerLoopAction::Set { a, b } => (usable(a), usable(b)),
    };
    let b = match (a, b) {
        (Some(start), Some(end)) if end <= start => None,
        _ => b,
    };
    LoopProperties { a, b }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NativeSource {
    pub(crate) url: String,
    pub(crate) subtitle_url: Option<String>,
    pub(crate) autoplay: bool,
    pub(crate) source_token: u64,
}

#[derive(Debug)]
pub(crate) enum NativeCommand {
    SetPause(bool),
    Seek(f64),
    SetVolume(f32),
    ToggleMute,
    SetSubtitles(bool),
    SetSubtitleSource { url: Option<String>, enabled: bool },
    SetSubtitleOffset(f64),
    SetSubtitleSize(u32),
    SetSpeed(f32),
    SelectAudioTrack(usize),
    ApplyLoop(PlayerLoopAction),
    ApplyPrefs(PlayerPrefsApply),
    SetControlsInset(f32),
    LoadSource(NativeSource),
    RequestState { reply: Sender<PlayerStatePayload> },
}

pub(crate) struct SessionConfig {
    pub(crate) initial: NativeSource,
    pub(crate) render: RenderBackend,
    pub(crate) fatal: Arc<FatalSlot>,
    pub(crate) controls_inset_px: f32,
}

pub(crate) struct SessionHandle {
    commands: Option<Sender<NativeCommand>>,
    stop: Arc<AtomicBool>,
    fatal: Arc<FatalSlot>,
    worker: Option<JoinHandle<()>>,
    startup: Option<Receiver<Result<(), String>>>,
}

impl SessionHandle {
    pub(crate) fn spawn(config: SessionConfig) -> Result<Self, String> {
        let (commands_tx, commands_rx) = mpsc::channel();
        let (startup_tx, startup_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let fatal = Arc::clone(&config.fatal);
        let thread_stop = Arc::clone(&stop);
        let worker = thread::Builder::new()
            .name("vistora-native-session".to_string())
            .spawn(move || run_worker(config, commands_rx, thread_stop, startup_tx))
            .map_err(|error| format!("could not start native player thread: {error}"))?;
        Ok(Self {
            commands: Some(commands_tx),
            stop,
            fatal,
            worker: Some(worker),
            startup: Some(startup_rx),
        })
    }

    pub(crate) fn wait_started(&mut self, timeout: Duration) -> Result<(), String> {
        let startup = self
            .startup
            .take()
            .ok_or_else(|| "native player startup status was already consumed".to_string())?;
        match startup.recv_timeout(timeout) {
            Ok(result) => result,
            Err(RecvTimeoutError::Timeout) => {
                Err("timed out waiting for native player to start".to_string())
            }
            Err(RecvTimeoutError::Disconnected) => {
                Err("native player exited before reporting startup".to_string())
            }
        }
    }

    pub(crate) fn send(&self, command: NativeCommand) -> bool {
        self.commands
            .as_ref()
            .is_some_and(|commands| commands.send(command).is_ok())
    }

    pub(crate) fn failure(&self) -> Option<NativeFailure> {
        self.fatal.get()
    }

    pub(crate) fn shutdown(mut self) {
        self.stop_and_join();
    }

    fn stop_and_join(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.commands = None;
        if let Some(worker) = self.worker.take()
            && worker.join().is_err()
        {
            tracing::warn!("native player worker thread panicked");
        }
    }
}

impl Drop for SessionHandle {
    fn drop(&mut self) {
        self.stop_and_join();
    }
}

fn configure_mpv(mpv: &Mpv, decode_mode: DecodeMode) -> Result<(), String> {
    for (name, value) in [
        ("config", "no"),
        ("terminal", "no"),
        ("vo", "libmpv"),
        ("hwdec", decode_mode.hwdec()),
        ("pause", "yes"),
        ("audio-display", "no"),
        ("audio-client-name", "VISTORA"),
        ("sub-visibility", "yes"),
        ("keep-open", "yes"),
    ] {
        mpv.set_option(name, value)?;
    }
    if decode_mode == DecodeMode::HardwareSafe {
        mpv.set_option("opengl-pbo", "yes")?;
    }
    Ok(())
}

pub(super) fn create_mpv(decode_mode: DecodeMode) -> Result<Mpv, NativeFailure> {
    let mpv = Mpv::new().map_err(NativeFailure::decoder_init)?;
    configure_mpv(&mpv, decode_mode).map_err(NativeFailure::decoder_init)?;
    mpv.initialize().map_err(NativeFailure::decoder_init)?;
    mpv.request_log_messages("info")
        .map_err(NativeFailure::decoder_init)?;
    Ok(mpv)
}

fn run_worker(
    config: SessionConfig,
    cmd_rx: Receiver<NativeCommand>,
    stop: Arc<AtomicBool>,
    startup: Sender<Result<(), String>>,
) {
    let fatal = Arc::clone(&config.fatal);
    let mut session = match NativeSession::start(config) {
        Ok(session) => {
            if startup.send(Ok(())).is_err() {
                tracing::debug!("native player startup receiver closed");
            }
            session
        }
        Err(failure) => {
            if startup.send(Err(failure.message.clone())).is_err() {
                tracing::debug!("native player startup receiver closed");
            }
            fatal.record(failure.clone());
            drain_error_replies(&cmd_rx, 0, &failure);
            return;
        }
    };
    if let Err(failure) = session.run_loop(&cmd_rx, &stop) {
        session.fatal.record(failure);
    }
    if let Err(error) = session.shutdown_render() {
        session.fatal.record(NativeFailure::decoder_init(format!(
            "native renderer failed: {error}"
        )));
    }
    let source_token = session.source_token;
    if let Some(failure) = session.fatal.get() {
        drain_error_replies(&cmd_rx, source_token, &failure);
    }
}

fn drain_error_replies(
    cmd_rx: &Receiver<NativeCommand>,
    source_token: u64,
    failure: &NativeFailure,
) {
    while let Ok(command) = cmd_rx.try_recv() {
        if let NativeCommand::RequestState { reply } = command {
            send_reply(reply, failure.payload_json(source_token));
        }
    }
}

fn send_reply(reply: Sender<PlayerStatePayload>, json: String) {
    if reply.send(PlayerStatePayload::new(json)).is_err() {
        tracing::debug!("native state poll receiver was dropped");
    }
}

struct NativeSession {
    render: Option<RenderThread>,
    mpv: Mpv,
    fatal: Arc<FatalSlot>,
    source_token: u64,
    file_loaded: bool,
    load_error: Option<NativeFailure>,
    subtitle_path: Option<String>,
    subtitle_applied: bool,
    controls_inset_px: f32,
    ended: bool,
    hwdec_current: Option<String>,
}

impl NativeSession {
    fn start(config: SessionConfig) -> Result<Self, NativeFailure> {
        let SessionConfig {
            initial,
            render: backend,
            fatal,
            controls_inset_px,
        } = config;
        let decode_mode = backend.decode_mode();
        let mpv = create_mpv(decode_mode)?;
        let render =
            RenderThread::spawn(mpv.handle_addr(), backend).map_err(NativeFailure::decoder_init)?;
        let mut session = Self {
            render: Some(render),
            mpv,
            fatal,
            source_token: 0,
            file_loaded: false,
            load_error: None,
            subtitle_path: None,
            subtitle_applied: false,
            controls_inset_px,
            ended: false,
            hwdec_current: None,
        };
        if let Err(error) = session.wait_render_ready() {
            if let Err(cleanup) = session.shutdown_render() {
                tracing::warn!("native renderer shutdown failed: {cleanup}");
            }
            return Err(NativeFailure::decoder_init(error));
        }
        session.load_source(initial);
        Ok(session)
    }

    fn wait_render_ready(&mut self) -> Result<(), String> {
        let Some(render) = self.render.as_mut() else {
            return Err("native renderer was not started".to_string());
        };
        render.wait_ready(RENDER_READY_TIMEOUT)
    }

    fn shutdown_render(&mut self) -> Result<(), String> {
        self.render
            .take()
            .map_or(Ok(()), |mut render| render.stop_and_join())
    }

    fn run_loop(
        &mut self,
        cmd_rx: &Receiver<NativeCommand>,
        stop: &AtomicBool,
    ) -> Result<(), NativeFailure> {
        loop {
            if stop.load(Ordering::Acquire) || self.fatal.is_set() {
                return Ok(());
            }
            if let Some(finished) = self.render.as_mut().and_then(RenderThread::poll_finished) {
                return Err(render_failure(finished));
            }
            self.poll_events();
            if self.fatal.is_set() {
                return Ok(());
            }
            let mut received = false;
            loop {
                match cmd_rx.try_recv() {
                    Ok(command) => {
                        received = true;
                        self.handle_command(command);
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return Ok(()),
                }
                if stop.load(Ordering::Acquire) || self.fatal.is_set() {
                    return Ok(());
                }
            }
            if received {
                continue;
            }
            match cmd_rx.recv_timeout(POLL_INTERVAL) {
                Ok(command) => self.handle_command(command),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        }
    }

    fn poll_events(&mut self) {
        while let Some(event) = self.mpv.next_event(0.0) {
            match event {
                Event::FileLoaded => self.on_file_loaded(),
                Event::EndFile { reason, error } => self.on_end_file(reason, error),
                Event::Log {
                    level,
                    prefix,
                    text,
                } => {
                    if mpv_log_level_is_warn(&level) {
                        tracing::warn!("mpv [{level}] {prefix}: {}", text.trim_end());
                    } else {
                        tracing::debug!("mpv [{level}] {prefix}: {}", text.trim_end());
                    }
                }
                Event::Other { id, error } => {
                    if error != 0 {
                        tracing::debug!("mpv event id={id} error={error}");
                    }
                }
                Event::PlaybackRestart | Event::Shutdown => {}
            }
        }
    }

    fn on_file_loaded(&mut self) {
        self.file_loaded = true;
        self.load_error = None;
        self.ended = false;
        self.observe_hwdec();
        self.apply_subtitle_margin();
        self.apply_pending_subtitle();
    }

    fn apply_subtitle_margin(&self) {
        log_command_error(
            "set subtitle margin",
            self.mpv.set_property_i64(
                "sub-margin-y",
                subtitle_margin_for_inset(self.controls_inset_px),
            ),
        );
    }

    fn apply_pending_subtitle(&mut self) {
        if self.subtitle_applied {
            return;
        }
        let Some(path) = self.subtitle_path.clone() else {
            self.subtitle_applied = true;
            return;
        };
        match self.mpv.command(&subtitle_add_args(&path)) {
            Ok(()) => self.subtitle_applied = true,
            Err(error) => tracing::warn!("native subtitle load failed: {error}"),
        }
    }

    fn handle_set_subtitle_source(&mut self, url: Option<String>, enabled: bool) {
        log_command_error(
            "set subtitles",
            self.mpv.set_property_flag("sub-visibility", enabled),
        );
        if let Some(url) = url {
            let Some(path) = subtitle_source_path(&url) else {
                tracing::warn!("native subtitle source is empty");
                return;
            };
            self.subtitle_path = Some(path);
            self.subtitle_applied = false;
            if self.file_loaded {
                self.apply_pending_subtitle();
            }
        } else {
            self.subtitle_path = None;
            self.subtitle_applied = true;
            if self.file_loaded {
                log_command_error("remove subtitle", self.mpv.command(&SUBTITLE_REMOVE_ARGS));
            }
        }
    }

    fn on_end_file(&mut self, reason: i32, error: i32) {
        if error != 0 {
            self.load_error = Some(NativeFailure::from_mpv_error(error));
            self.file_loaded = false;
            return;
        }
        if reason == MPV_END_FILE_REASON_ERROR {
            self.load_error = Some(NativeFailure::media_load("media playback failed"));
            self.file_loaded = false;
            return;
        }
        if reason == MPV_END_FILE_REASON_EOF {
            self.ended = true;
        }
    }

    fn load_source(&mut self, source: NativeSource) {
        self.source_token = source.source_token;
        self.file_loaded = false;
        self.load_error = None;
        self.ended = false;
        self.subtitle_applied = false;
        self.subtitle_path = source
            .subtitle_url
            .as_deref()
            .and_then(subtitle_source_path);
        let path = mpv_source_path(&source.url);
        if path.trim().is_empty() {
            self.load_error = Some(NativeFailure::media_load("empty media source"));
            return;
        }
        if let Err(error) = self.mpv.command(&["loadfile", &path, "replace"]) {
            self.load_error = Some(NativeFailure::media_load(error));
            return;
        }
        if let Err(error) = self.mpv.set_property_flag("pause", !source.autoplay) {
            tracing::warn!("native autoplay pause update failed: {error}");
        }
    }

    fn handle_command(&mut self, command: NativeCommand) {
        match command {
            NativeCommand::SetPause(paused) => {
                log_command_error("pause", self.mpv.set_property_flag("pause", paused));
            }
            NativeCommand::Seek(secs) => self.handle_seek(secs),
            NativeCommand::SetVolume(volume) => {
                log_command_error(
                    "set volume",
                    self.mpv.set_property_f64("volume", volume_to_mpv(volume)),
                );
            }
            NativeCommand::ToggleMute => self.handle_toggle_mute(),
            NativeCommand::SetSubtitles(enabled) => {
                log_command_error(
                    "set subtitles",
                    self.mpv.set_property_flag("sub-visibility", enabled),
                );
            }
            NativeCommand::SetSubtitleSource { url, enabled } => {
                self.handle_set_subtitle_source(url, enabled);
            }
            NativeCommand::SetSubtitleOffset(secs) => self.handle_subtitle_offset(secs),
            NativeCommand::SetSubtitleSize(percent) => {
                log_command_error(
                    "set subtitle size",
                    self.mpv
                        .set_property_f64("sub-scale", subtitle_scale_for_percent(percent)),
                );
            }
            NativeCommand::SetSpeed(speed) => {
                log_command_error(
                    "set speed",
                    self.mpv.set_property_f64("speed", speed_to_mpv(speed)),
                );
            }
            NativeCommand::SelectAudioTrack(index) => self.handle_select_audio(index),
            NativeCommand::ApplyLoop(action) => self.handle_loop(action),
            NativeCommand::ApplyPrefs(prefs) => self.apply_prefs(&prefs),
            NativeCommand::SetControlsInset(inset_px) => {
                self.controls_inset_px = inset_px;
                if self.file_loaded {
                    self.apply_subtitle_margin();
                }
            }
            NativeCommand::LoadSource(source) => self.load_source(source),
            NativeCommand::RequestState { reply } => {
                let payload = self.observe_state().payload_json();
                send_reply(reply, payload);
            }
        }
    }

    fn handle_seek(&mut self, secs: f64) {
        let Some(target) = seek_target_secs(secs) else {
            return;
        };
        let target = format!("{target}");
        log_command_error("seek", self.mpv.command(&["seek", &target, "absolute"]));
    }

    fn handle_toggle_mute(&mut self) {
        let current = self.mpv.get_property_flag("mute").unwrap_or(false);
        log_command_error("toggle mute", self.mpv.set_property_flag("mute", !current));
    }

    fn handle_subtitle_offset(&mut self, secs: f64) {
        let Some(value) = subtitle_delay_value(secs) else {
            return;
        };
        log_command_error(
            "set subtitle offset",
            self.mpv.set_property_f64("sub-delay", value),
        );
    }

    fn handle_select_audio(&mut self, index: usize) {
        let track_list = self.mpv.get_property_node("track-list");
        let tracks = summarize_track_list(track_list.as_ref(), None, None);
        let Some(id) = tracks.audio_ids.get(index).copied() else {
            tracing::debug!("native audio track index {index} is unavailable");
            return;
        };
        log_command_error("select audio track", self.mpv.set_property_i64("aid", id));
    }

    fn track_id_property(&self, name: &str) -> Option<i64> {
        self.mpv.get_property_i64(name).or_else(|| {
            self.mpv
                .get_property_string(name)
                .and_then(|value| value.trim().parse::<i64>().ok())
        })
    }

    fn handle_loop(&mut self, action: PlayerLoopAction) {
        let properties = loop_properties(action);
        log_command_error(
            "set loop start",
            self.set_loop_marker("ab-loop-a", properties.a),
        );
        log_command_error(
            "set loop end",
            self.set_loop_marker("ab-loop-b", properties.b),
        );
    }

    fn set_loop_marker(&self, name: &str, value: Option<f64>) -> Result<(), String> {
        value.map_or_else(
            || self.mpv.set_property_string(name, "no"),
            |secs| self.mpv.set_property_f64(name, secs),
        )
    }

    fn apply_prefs(&mut self, prefs: &PlayerPrefsApply) {
        log_command_error(
            "prefs volume",
            self.mpv
                .set_property_f64("volume", volume_to_mpv(prefs.volume)),
        );
        log_command_error(
            "prefs speed",
            self.mpv
                .set_property_f64("speed", speed_to_mpv(prefs.speed)),
        );
        log_command_error(
            "prefs subtitle size",
            self.mpv.set_property_f64(
                "sub-scale",
                subtitle_scale_for_percent(prefs.subtitle_size_percent),
            ),
        );
        if let Some(delay) = subtitle_delay_value(prefs.subtitle_offset_secs) {
            log_command_error(
                "prefs subtitle offset",
                self.mpv.set_property_f64("sub-delay", delay),
            );
        }
        log_command_error(
            "prefs mute",
            self.mpv.set_property_flag("mute", prefs.muted),
        );
    }

    fn observe_state(&mut self) -> NativeObservations {
        let position = self
            .mpv
            .get_property_f64("time-pos")
            .filter(|value| value.is_finite());
        let duration = self
            .mpv
            .get_property_f64("duration")
            .filter(|value| value.is_finite());
        let paused = self.mpv.get_property_flag("pause");
        let paused_for_cache = self
            .mpv
            .get_property_flag("paused-for-cache")
            .unwrap_or(false);
        let video_width = self
            .mpv
            .get_property_f64("width")
            .filter(|value| value.is_finite());
        let track_list = self.mpv.get_property_node("track-list");
        let aid = self.track_id_property("aid");
        let sid = self.track_id_property("sid");
        let tracks = summarize_track_list(track_list.as_ref(), aid, sid);
        let subtitle_count = if self.file_loaded {
            tracks.subtitle_count
        } else {
            -1
        };
        let subtitle_active = if self.file_loaded {
            tracks.subtitle_active
        } else {
            None
        };
        let subtitle_visible = if self.file_loaded {
            self.mpv.get_property_flag("sub-visibility")
        } else {
            None
        };
        let volume = self
            .mpv
            .get_property_f64("volume")
            .filter(|value| value.is_finite());
        let muted = self.mpv.get_property_flag("mute");
        let eof_reached = self.mpv.get_property_flag("eof-reached");
        if self.file_loaded {
            if let Some(ended) = eof_reached {
                self.ended = ended;
            }
        } else {
            self.ended = false;
        }
        let speed = self
            .mpv
            .get_property_f64("speed")
            .filter(|value| value.is_finite());
        self.observe_hwdec();
        let error = self.fatal.get().or_else(|| self.load_error.clone());
        NativeObservations {
            source_token: self.source_token,
            file_loaded: self.file_loaded,
            position,
            duration,
            paused,
            paused_for_cache,
            video_width,
            video_tracks: tracks.video_count,
            audio_count: tracks.audio_count,
            audio_active: tracks.audio_active,
            subtitle_count,
            subtitle_active,
            subtitle_visible,
            volume,
            muted,
            ended: self.ended,
            speed,
            error,
        }
    }

    fn observe_hwdec(&mut self) {
        let current = self
            .mpv
            .get_property_string("hwdec-current")
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        if current.is_some() && current != self.hwdec_current {
            if let Some(value) = &current {
                tracing::info!("native video hardware decode: {value}");
            }
            self.hwdec_current = current;
        }
    }
}

impl Drop for NativeSession {
    fn drop(&mut self) {
        if let Err(error) = self.shutdown_render() {
            tracing::warn!("native renderer shutdown failed: {error}");
        }
    }
}

fn render_failure(result: Result<(), String>) -> NativeFailure {
    match result {
        Ok(()) => NativeFailure::decoder_init("native renderer stopped unexpectedly"),
        Err(error) => NativeFailure::decoder_init(format!("native renderer failed: {error}")),
    }
}

pub(super) fn mpv_log_level_is_warn(level: &str) -> bool {
    matches!(level, "fatal" | "error" | "warn")
}

fn log_command_error(command: &str, result: Result<(), String>) {
    if let Err(error) = result {
        tracing::warn!("native player {command} failed: {error}");
    }
}
