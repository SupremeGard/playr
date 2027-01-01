use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::super::{
    CaptureAction, CaptureOutcome, ClipboardImage, PlayerLoopAction, PlayerPrefsApply,
    PlayerStatePayload, TrackSelection,
};
use super::audio_effects::AudioEffectsPlan;
use super::ffi::{MPV_ERROR_AO_INIT_FAILED, MPV_ERROR_VO_INIT_FAILED, Mpv, error_string};
use super::observed::ObservedProperties;
use super::recording::{RecordingCause, RecordingCoordinator};
use super::render::{DecodeMode, RenderBackend, RenderThread, SourceControl};
use super::rotation::RotationMechanism;
use super::video_adjust::VideoAdjustPlan;
use crate::services::playback::capture as capture_service;
use crate::services::playback::capture::{CaptureError, ScreenshotFormat};
use crate::services::stream_format_service::mpv_source_path;
use crate::state::player_ui_state::{
    AssOverride, AudioChannelLayout, AudioEffects, AudioOutputDevice, AudioOutputDeviceSelection,
    AudioPassthrough, BackendRecordingState, ChapterUi, FrameStepDirection, MediaInfo, PlayerTrack,
    RepeatMode, ReplayGainMode, RgbaColor, SeekMode, SubtitlePosition, SubtitleStyle,
    VideoAdjustments, clamp_speed, clamp_volume, next_subtitle_offset, sanitize_volume_ceiling,
};

#[cfg(test)]
pub(crate) use super::observed::summarize_track_list;

mod capture;
mod controls;
mod observe;
mod runtime;
mod video;

const POLL_INTERVAL: Duration = Duration::from_millis(7);
const RENDER_READY_TIMEOUT: Duration = Duration::from_secs(10);
const MPV_END_FILE_REASON_EOF: i32 = 0;
const MPV_END_FILE_REASON_ERROR: i32 = 4;
const DEFAULT_SUBTITLE_MARGIN_Y: i64 = 34;
const MAX_CONTROLS_INSET_PX: f32 = 600.0;
pub(crate) const SECONDARY_SUB_SCALE_PROPERTY: &str = "secondary-sub-scale";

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
    pub(crate) secondary_subtitle_id: Option<i64>,
    pub(crate) subtitle_visible: Option<bool>,
    pub(crate) volume: Option<f64>,
    pub(crate) volume_ceiling_percent: u32,
    pub(crate) muted: Option<bool>,
    pub(crate) audio_device: Option<AudioOutputDeviceSelection>,
    pub(crate) audio_devices: Option<Vec<AudioOutputDevice>>,
    pub(crate) volume_max: Option<f64>,
    pub(crate) replaygain: Option<String>,
    pub(crate) audio_channels: Option<String>,
    pub(crate) audio_spdif: Option<String>,
    pub(crate) audio_delay_secs: Option<f64>,
    pub(crate) ended: bool,
    pub(crate) speed: Option<f64>,
    pub(crate) error: Option<NativeFailure>,
    pub(crate) tracks: Option<Vec<PlayerTrack>>,
    pub(crate) chapters: Option<Vec<ChapterUi>>,
    pub(crate) media_info: Option<MediaInfo>,
    pub(crate) recording: BackendRecordingState,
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
        let volume = self
            .volume
            .map(|volume| mpv_volume_to_fraction_with_ceiling(volume, self.volume_ceiling_percent));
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
            "volumeMax": self.volume_max,
            "audioDevice": self.audio_device,
            "audioDevices": self.audio_devices,
            "replaygain": self.replaygain,
            "audioChannels": self.audio_channels,
            "audioSpdif": self.audio_spdif,
            "audioDelay": self.audio_delay_secs,
            "muted": self.muted,
            "ended": self.ended,
            "rate": self.speed,
            "ac": self.audio_count,
            "aa": audio_active,
            "sc": self.subtitle_count,
            "sa": subtitle_active,
            "ssid": self.secondary_subtitle_id,
            "subEnabled": self.subtitle_visible,
            "tracks": self.tracks.as_ref(),
            "chapters": self.chapters.as_ref(),
            "media": self.media_info.as_ref(),
            "recording": self.recording.to_json(),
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

pub(crate) fn volume_to_mpv_with_ceiling(volume: f32, ceiling_percent: u32) -> f64 {
    let ceiling = f64::from(sanitize_volume_ceiling(ceiling_percent));
    f64::from(clamp_volume(volume)).cbrt() * ceiling
}

pub(crate) fn mpv_volume_to_fraction_with_ceiling(volume: f64, ceiling_percent: u32) -> f64 {
    if !volume.is_finite() || volume <= 0.0 {
        return 0.0;
    }
    let ceiling = f64::from(sanitize_volume_ceiling(ceiling_percent));
    let fraction = (volume / ceiling).clamp(0.0, 1.0);
    fraction * fraction * fraction
}

#[cfg(test)]
pub(crate) fn volume_to_mpv(volume: f32) -> f64 {
    volume_to_mpv_with_ceiling(volume, 100)
}

#[cfg(test)]
pub(crate) fn mpv_volume_to_fraction(volume: f64) -> f64 {
    mpv_volume_to_fraction_with_ceiling(volume, 100)
}

pub(crate) const fn external_audio_add_args(path: &str) -> [&str; 3] {
    ["audio-add", path, "select"]
}

pub(crate) fn speed_to_mpv(speed: f32) -> f64 {
    f64::from(clamp_speed(speed))
}

pub(crate) const fn loop_file_value(repeat: RepeatMode) -> &'static str {
    match repeat {
        RepeatMode::Off => "no",
        RepeatMode::File => "inf",
    }
}

pub(crate) const fn frame_step_command(direction: FrameStepDirection) -> &'static str {
    match direction {
        FrameStepDirection::Back => "frame-back-step",
        FrameStepDirection::Forward => "frame-step",
    }
}

pub(crate) fn seek_command_args(secs: f64, mode: SeekMode) -> Option<[String; 3]> {
    let target = seek_target_secs(secs)?;
    let flags = match mode {
        SeekMode::Keyframe => "absolute",
        SeekMode::Exact => "absolute+exact",
    };
    Some(["seek".to_string(), target.to_string(), flags.to_string()])
}

pub(crate) fn subtitle_scale_for_percent(percent: u32) -> f64 {
    f64::from(percent.clamp(50, 300)) / 100.0
}

pub(crate) fn rgba_to_mpv_color(color: RgbaColor) -> String {
    format!(
        "#{:02X}{:02X}{:02X}{:02X}",
        color.a, color.r, color.g, color.b
    )
}

pub(crate) const fn subtitle_position_value(position: SubtitlePosition) -> f64 {
    match position {
        SubtitlePosition::Bottom => 100.0,
        SubtitlePosition::LowerThird => 75.0,
        SubtitlePosition::Middle => 50.0,
        SubtitlePosition::Top => 10.0,
    }
}

pub(crate) const fn ass_override_value(ass_override: AssOverride) -> &'static str {
    match ass_override {
        AssOverride::No => "no",
        AssOverride::Scale => "scale",
        AssOverride::Yes => "yes",
        AssOverride::Force => "force",
        AssOverride::Strip => "strip",
    }
}

pub(crate) fn subtitle_style_properties(style: &SubtitleStyle) -> Vec<(&'static str, String)> {
    let style = style.sanitized();
    let font_family = if style.font_family.is_empty() {
        "sans-serif".to_string()
    } else {
        style.font_family
    };
    let codepage = style.codepage.unwrap_or_else(|| "auto".to_string());
    let scale = subtitle_scale_for_percent(style.size_percent);
    let position = subtitle_position_value(style.position);
    let ass_override = ass_override_value(style.ass_override);
    let embedded_fonts = if style.embedded_fonts { "yes" } else { "no" };
    vec![
        ("sub-font", font_family),
        ("sub-scale", scale.to_string()),
        ("sub-color", rgba_to_mpv_color(style.text_color)),
        ("sub-back-color", rgba_to_mpv_color(style.background_color)),
        ("sub-pos", position.to_string()),
        ("sub-border-size", style.outline_px.to_string()),
        ("sub-shadow-offset", style.shadow_px.to_string()),
        ("sub-ass-override", ass_override.to_string()),
        ("sub-codepage", codepage),
        ("embeddedfonts", embedded_fonts.to_string()),
        (SECONDARY_SUB_SCALE_PROPERTY, scale.to_string()),
        ("secondary-sub-ass-override", ass_override.to_string()),
    ]
}

pub(crate) fn supports_secondary_sub_scale(mpv: &Mpv) -> bool {
    mpv.get_property_string(SECONDARY_SUB_SCALE_PROPERTY)
        .is_some()
}

pub(crate) fn subtitle_style_properties_for_mpv(
    mpv: &Mpv,
    style: &SubtitleStyle,
) -> Vec<(&'static str, String)> {
    let mut properties = subtitle_style_properties(style);
    if !supports_secondary_sub_scale(mpv) {
        properties.retain(|(name, _)| *name != SECONDARY_SUB_SCALE_PROPERTY);
    }
    properties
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
    secs.is_finite().then(|| next_subtitle_offset(secs, 0.0))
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

pub(crate) fn capture_frame_command(
    mpv: &Mpv,
    path: &Path,
    include_subtitles: bool,
) -> Result<(), CaptureError> {
    let args = capture_service::screenshot_command_args(path, include_subtitles)?;
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    if let Err(error) = mpv.command(&arg_refs) {
        capture_service::cleanup_capture_file(path);
        return Err(CaptureError::Command(error));
    }
    Ok(())
}

pub(crate) fn finalize_screenshot_file(
    path: &Path,
    format: ScreenshotFormat,
    cancelled: &AtomicBool,
) -> Result<(u32, u32), CaptureError> {
    let result = capture_service::wait_for_stable_file_cancellable(
        path,
        capture_service::SCREENSHOT_WAIT_TIMEOUT,
        capture_service::SCREENSHOT_WAIT_POLL,
        || cancelled.load(Ordering::Acquire),
    )
    .and_then(|_| capture_service::image_file_dimensions(path, format));
    if result.is_err() {
        capture_service::cleanup_capture_file(path);
    }
    result
}

pub(crate) fn finalize_clipboard_file(
    path: &Path,
    cancelled: &AtomicBool,
) -> Result<ClipboardImage, CaptureError> {
    let result = capture_service::wait_for_stable_file_cancellable(
        path,
        capture_service::SCREENSHOT_WAIT_TIMEOUT,
        capture_service::SCREENSHOT_WAIT_POLL,
        || cancelled.load(Ordering::Acquire),
    )
    .and_then(|_| capture_service::read_clipboard_png(path));
    capture_service::cleanup_clipboard_temp(path);
    result.map(|(png, width, height)| ClipboardImage { png, width, height })
}

pub(crate) fn start_stream_recording(mpv: &Mpv, path: &Path) -> Result<(), CaptureError> {
    let value = capture_service::path_to_mpv_arg(path)?;
    mpv.set_property_string(capture_service::STREAM_RECORD_PROPERTY, &value)
        .map_err(CaptureError::Command)
}

pub(crate) fn stop_stream_recording(mpv: &Mpv) -> Result<(), CaptureError> {
    mpv.set_property_string(
        capture_service::STREAM_RECORD_PROPERTY,
        capture_service::STREAM_RECORD_STOP_VALUE,
    )
    .map_err(CaptureError::Command)
}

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
    Seek {
        secs: f64,
        mode: SeekMode,
    },
    SetVolume(f32),
    ToggleMute,
    SetAudioDevice(AudioOutputDeviceSelection),
    SetVolumeCeiling(u32),
    SetReplayGain(ReplayGainMode),
    SetAudioChannels(AudioChannelLayout),
    SetAudioPassthrough(AudioPassthrough),
    SetAudioDelay(f64),
    LoadExternalAudio(String),
    SetAudioEffects(Box<AudioEffects>),
    SetSubtitles(bool),
    SetSubtitleSource {
        url: Option<String>,
        enabled: bool,
    },
    SetSubtitleOffset(f64),
    SetSubtitleSize(u32),
    SetSubtitleStyle(Box<SubtitleStyle>),
    SetVideoAdjustments(Box<VideoAdjustments>),
    SetSpeed(f32),
    SetRepeatFile(bool),
    FrameStep(FrameStepDirection),
    SelectTrack(TrackSelection),
    ApplyLoop(PlayerLoopAction),
    ApplyPrefs(Box<PlayerPrefsApply>),
    SetControlsInset(f32),
    LoadSource(NativeSource),
    RequestState {
        reply: Sender<PlayerStatePayload>,
    },
    Capture {
        action: CaptureAction,
        reply: gpui_kit::base::async_util::Sender<CaptureOutcome>,
    },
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
    capture_cancel: Arc<AtomicBool>,
    fatal: Arc<FatalSlot>,
    worker: Option<JoinHandle<()>>,
    #[cfg_attr(
        all(not(target_os = "linux"), not(test)),
        expect(
            dead_code,
            reason = "Wayland GPU startup waits for the native session to report ready"
        )
    )]
    startup: Option<Receiver<Result<(), String>>>,
}

impl SessionHandle {
    pub(crate) fn spawn(config: SessionConfig) -> Result<Self, String> {
        let (commands_tx, commands_rx) = mpsc::channel();
        let (startup_tx, startup_rx) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let capture_cancel = Arc::new(AtomicBool::new(false));
        let fatal = Arc::clone(&config.fatal);
        let thread_stop = Arc::clone(&stop);
        let thread_capture_cancel = Arc::clone(&capture_cancel);
        let worker = thread::Builder::new()
            .name("vistora-native-session".to_string())
            .spawn(move || {
                run_worker(
                    config,
                    commands_rx,
                    thread_stop,
                    thread_capture_cancel,
                    startup_tx,
                );
            })
            .map_err(|error| format!("could not start native player thread: {error}"))?;
        Ok(Self {
            commands: Some(commands_tx),
            stop,
            capture_cancel,
            fatal,
            worker: Some(worker),
            startup: Some(startup_rx),
        })
    }

    #[cfg_attr(
        all(not(target_os = "linux"), not(test)),
        expect(
            dead_code,
            reason = "Wayland GPU startup waits for the native session to report ready"
        )
    )]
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
        self.capture_cancel.store(true, Ordering::Release);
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
    #[cfg(test)]
    mpv.set_option("ao", "null")?;
    for (name, value) in [
        ("config", "no"),
        ("terminal", "no"),
        ("vo", "libmpv"),
        ("hwdec", decode_mode.hwdec()),
        ("video-rotate", "no"),
        ("pause", "yes"),
        ("audio-display", "no"),
        ("audio-client-name", "VISTORA"),
        ("sub-auto", "no"),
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
    capture_cancel: Arc<AtomicBool>,
    startup: Sender<Result<(), String>>,
) {
    let fatal = Arc::clone(&config.fatal);
    let mut session = match NativeSession::start(config, Arc::clone(&capture_cancel)) {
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
    let shutdown_job = session.prepare_recording_shutdown();
    capture_cancel.store(true, Ordering::Release);
    let recording = session.recording.clone();
    if let Err(error) = session.shutdown_render() {
        session.fatal.record(NativeFailure::decoder_init(format!(
            "native renderer failed: {error}"
        )));
    }
    let source_token = session.source_token;
    let session_fatal = Arc::clone(&session.fatal);
    drop(session);
    if let Some((job, stop_error)) = shutdown_job {
        recording.spawn_closed_finalize(job, stop_error, RecordingCause::SessionClose);
    }
    if let Some(failure) = session_fatal.get() {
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

struct ScalerBaseline {
    scale: Option<String>,
    dscale: Option<String>,
    cscale: Option<String>,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent native session flags track load, subtitles, end state, hwdec logs, and video scaling"
)]
struct NativeSession {
    render: Option<RenderThread>,
    mpv: Mpv,
    fatal: Arc<FatalSlot>,
    source_control: SourceControl,
    properties: ObservedProperties,
    source_token: u64,
    file_loaded: bool,
    load_error: Option<NativeFailure>,
    subtitle_path: Option<String>,
    subtitle_applied: bool,
    subtitle_style: Option<SubtitleStyle>,
    controls_inset_px: f32,
    volume_ceiling_percent: u32,
    volume_fraction: f32,
    speed: f32,
    repeat_file: RepeatMode,
    ended: bool,
    hwdec_current: Option<String>,
    rotation_mechanism: RotationMechanism,
    base_decode_mode: DecodeMode,
    active_decode_mode: DecodeMode,
    video_adjustments: VideoAdjustments,
    applied_video_plan: Option<VideoAdjustPlan>,
    audio_effects: AudioEffects,
    applied_audio_plan: Option<AudioEffectsPlan>,
    high_quality_scaler_active: bool,
    scaler_baseline: ScalerBaseline,
    recording: RecordingCoordinator,
    capture_cancel: Arc<AtomicBool>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrackPropertyChange {
    Set {
        property: &'static str,
        track_id: i64,
    },
    Clear {
        property: &'static str,
    },
}

pub(crate) fn track_selection_change(
    selection: TrackSelection,
    audio_ids: &[i64],
) -> Option<TrackPropertyChange> {
    match selection {
        TrackSelection::Audio { index } => {
            audio_ids
                .get(index)
                .copied()
                .map(|track_id| TrackPropertyChange::Set {
                    property: "aid",
                    track_id,
                })
        }
        TrackSelection::Subtitle { track_id } => Some(track_id.map_or(
            TrackPropertyChange::Clear { property: "sid" },
            |track_id| TrackPropertyChange::Set {
                property: "sid",
                track_id: track_id.0,
            },
        )),
        TrackSelection::SecondarySubtitle { track_id } => Some(track_id.map_or(
            TrackPropertyChange::Clear {
                property: "secondary-sid",
            },
            |track_id| TrackPropertyChange::Set {
                property: "secondary-sid",
                track_id: track_id.0,
            },
        )),
    }
}

impl Drop for NativeSession {
    fn drop(&mut self) {
        if let Some((job, stop_error)) = self.prepare_recording_shutdown() {
            self.recording
                .spawn_open_finalize(job, stop_error, RecordingCause::SessionClose, None);
        }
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

pub(super) fn recording_failure_log(prefix: &str, text: &str) -> Option<String> {
    let prefix = prefix.trim();
    if !prefix.eq_ignore_ascii_case("recorder") && !prefix.eq_ignore_ascii_case("lavf") {
        return None;
    }
    let text = text.trim();
    let failed = text.contains("Writing header failed") || text.contains("Disabling recording");
    failed.then(|| {
        if text.is_empty() {
            "recording failed".to_string()
        } else {
            text.to_string()
        }
    })
}

fn log_command_error(command: &str, result: Result<(), String>) {
    if let Err(error) = result {
        tracing::warn!("native player {command} failed: {error}");
    }
}
