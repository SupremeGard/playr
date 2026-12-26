use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use super::super::{
    CaptureAction, CaptureOutcome, ClipboardImage, ClipboardRequest, PlayerLoopAction,
    PlayerPrefsApply, PlayerStatePayload, RecordingRequest, ScreenshotRequest, ScreenshotSaved,
    TrackSelection,
};
use super::audio_effects::{
    AF_PROPERTY, AudioEffectsPlan, PITCH_CORRECTION_PROPERTY, pitch_correction_mpv_value,
    plan_audio_effects_attempt,
};
use super::ffi::{
    Event, MPV_ERROR_AO_INIT_FAILED, MPV_ERROR_VO_INIT_FAILED, Mpv, NodeValue, error_string,
};
use super::observed::{
    ObservedProperties, node_string, observe_properties, observed_video_rotation,
    parse_audio_device_list, parse_chapters, parse_tracks,
};
use super::recording::{CaptureReply, RecordingCause, RecordingCoordinator, RecordingJob};
use super::render::{DecodeMode, RenderBackend, RenderThread, SourceControl};
use super::rotation::RotationMechanism;
use super::video_adjust::{
    VideoAdjustPlan, VideoPlanAttempt, VideoPlanOutcome, decode_mode_for_video_plan,
    plan_video_attempt, reconcile_video_plan_attempt,
};
use crate::services::playback::capture::{self, CaptureError, ScreenshotFormat};
use crate::services::player_audio::validate_external_audio_path;
use crate::services::stream_format_service::mpv_source_path;
use crate::state::player_ui_state::{
    AssOverride, AudioChannelLayout, AudioEffects, AudioOutputDevice, AudioOutputDeviceSelection,
    AudioPassthrough, AudioPreferences, BackendRecordingState, ChapterUi, FrameStepDirection,
    MediaInfo, PlaybackExtras, PlayerTrack, RepeatMode, ReplayGainMode, RgbaColor, SeekMode,
    SubtitlePosition, SubtitleStyle, TrackKind, VideoAdjustments, audio_channel_layout_mpv_value,
    audio_device_mpv_value, audio_passthrough_mpv_value, clamp_speed, clamp_volume,
    next_subtitle_offset, replay_gain_mpv_value, sanitize_audio_delay, sanitize_volume_ceiling,
};

pub(crate) use super::observed::summarize_track_list;

const POLL_INTERVAL: Duration = Duration::from_millis(7);
const RENDER_READY_TIMEOUT: Duration = Duration::from_secs(10);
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
        ("secondary-sub-scale", scale.to_string()),
        ("secondary-sub-ass-override", ass_override.to_string()),
    ]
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
    let args = capture::screenshot_command_args(path, include_subtitles)?;
    let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
    if let Err(error) = mpv.command(&arg_refs) {
        capture::cleanup_capture_file(path);
        return Err(CaptureError::Command(error));
    }
    Ok(())
}

pub(crate) fn finalize_screenshot_file(
    path: &Path,
    format: ScreenshotFormat,
    cancelled: &AtomicBool,
) -> Result<(u32, u32), CaptureError> {
    let result = capture::wait_for_stable_file_cancellable(
        path,
        capture::SCREENSHOT_WAIT_TIMEOUT,
        capture::SCREENSHOT_WAIT_POLL,
        || cancelled.load(Ordering::Acquire),
    )
    .and_then(|_| capture::image_file_dimensions(path, format));
    if result.is_err() {
        capture::cleanup_capture_file(path);
    }
    result
}

pub(crate) fn finalize_clipboard_file(
    path: &Path,
    cancelled: &AtomicBool,
) -> Result<ClipboardImage, CaptureError> {
    let result = capture::wait_for_stable_file_cancellable(
        path,
        capture::SCREENSHOT_WAIT_TIMEOUT,
        capture::SCREENSHOT_WAIT_POLL,
        || cancelled.load(Ordering::Acquire),
    )
    .and_then(|_| capture::read_clipboard_png(path));
    capture::cleanup_clipboard_temp(path);
    result.map(|(png, width, height)| ClipboardImage { png, width, height })
}

pub(crate) fn start_stream_recording(mpv: &Mpv, path: &Path) -> Result<(), CaptureError> {
    let value = capture::path_to_mpv_arg(path)?;
    mpv.set_property_string(capture::STREAM_RECORD_PROPERTY, &value)
        .map_err(CaptureError::Command)
}

pub(crate) fn stop_stream_recording(mpv: &Mpv) -> Result<(), CaptureError> {
    mpv.set_property_string(
        capture::STREAM_RECORD_PROPERTY,
        capture::STREAM_RECORD_STOP_VALUE,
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

impl NativeSession {
    fn start(
        config: SessionConfig,
        capture_cancel: Arc<AtomicBool>,
    ) -> Result<Self, NativeFailure> {
        let SessionConfig {
            initial,
            render: backend,
            fatal,
            controls_inset_px,
        } = config;
        let decode_mode = backend.decode_mode();
        let rotation_mechanism = backend.rotation_mechanism();
        let source_control = backend.source_control();
        let mpv = create_mpv(decode_mode)?;
        if rotation_mechanism == RotationMechanism::VideoRotateProperty {
            mpv.set_property_string("video-rotate", "0")
                .map_err(NativeFailure::decoder_init)?;
        }
        let scaler_baseline = ScalerBaseline {
            scale: mpv.get_property_string("scale"),
            dscale: mpv.get_property_string("dscale"),
            cscale: mpv.get_property_string("cscale"),
        };
        observe_properties(&mpv);
        let render =
            RenderThread::spawn(mpv.handle_addr(), backend).map_err(NativeFailure::decoder_init)?;
        tracing::info!(
            hwdec = decode_mode.hwdec(),
            rotation_mechanism = ?rotation_mechanism,
            "native libmpv decode mode"
        );
        let mut session = Self {
            render: Some(render),
            mpv,
            fatal,
            source_control,
            properties: ObservedProperties::default(),
            source_token: 0,
            file_loaded: false,
            load_error: None,
            subtitle_path: None,
            subtitle_applied: false,
            subtitle_style: None,
            controls_inset_px,
            volume_ceiling_percent: 100,
            volume_fraction: 1.0,
            speed: 1.0,
            repeat_file: RepeatMode::Off,
            ended: false,
            hwdec_current: None,
            rotation_mechanism,
            base_decode_mode: decode_mode,
            active_decode_mode: decode_mode,
            video_adjustments: VideoAdjustments::default(),
            applied_video_plan: None,
            audio_effects: AudioEffects::default(),
            applied_audio_plan: None,
            high_quality_scaler_active: false,
            scaler_baseline,
            recording: RecordingCoordinator::new(),
            capture_cancel,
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
                Event::PropertyChange { name, value } => {
                    self.handle_property_change(&name, value);
                }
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
                    if self.recording.is_active()
                        && let Some(note) = recording_failure_log(&prefix, &text)
                    {
                        self.fail_active_recording(note);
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
        self.apply_playback_properties();
        self.apply_subtitle_style_properties();
        self.apply_subtitle_margin();
        self.apply_pending_subtitle();
        self.applied_video_plan = None;
        self.apply_video_plan();
        self.apply_audio_effects_plan();
    }

    fn apply_playback_properties(&self) {
        log_command_error(
            "set repeat file",
            self.mpv
                .set_property_string("loop-file", loop_file_value(self.repeat_file)),
        );
        log_command_error(
            "set speed",
            self.mpv.set_property_f64("speed", speed_to_mpv(self.speed)),
        );
    }

    fn handle_property_change(&mut self, name: &str, value: NodeValue) {
        if name == "hwdec-current" {
            let current = node_string(&value);
            if current.is_some()
                && current != self.hwdec_current
                && let Some(value) = &current
            {
                if value.eq_ignore_ascii_case("no") {
                    tracing::info!(
                        "native video hardware decode unavailable; using software decode"
                    );
                } else {
                    tracing::info!("native video hardware decode: {value}");
                }
            }
            self.hwdec_current = current;
        }
        if matches!(name, "track-list" | "chapter-list") {
            tracing::info!(property = name, "native observed property updated");
        }
        let video_plan_related = matches!(
            name,
            "track-list" | "video-params" | "vid" | "width" | "height"
        );
        self.properties.apply(name, value);
        if name == "eof-reached"
            && self.properties.eof_reached == Some(true)
            && self.recording.is_active()
        {
            self.stop_active_recording(RecordingCause::StreamEnd, None);
        }
        if video_plan_related && self.file_loaded {
            self.apply_video_plan();
        }
    }

    fn current_video_plan_attempt(&self) -> VideoPlanAttempt {
        plan_video_attempt(
            &self.video_adjustments,
            self.rotation_mechanism,
            observed_video_rotation(&self.properties),
            self.observed_video_size(),
        )
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "observed mpv video dimensions are checked finite, positive, and rounded to u32"
    )]
    fn observed_video_size(&self) -> Option<(u32, u32)> {
        let width = self
            .properties
            .width
            .filter(|value| value.is_finite() && *value >= 2.0)?;
        let height = self
            .properties
            .height
            .filter(|value| value.is_finite() && *value >= 2.0)?;
        Some((width.round() as u32, height.round() as u32))
    }

    fn apply_video_plan(&mut self) {
        let attempt = self.current_video_plan_attempt();
        self.apply_video_plan_attempt(attempt);
    }

    fn apply_video_plan_attempt(&mut self, attempt: VideoPlanAttempt) {
        let primary_target = decode_mode_for_video_plan(self.base_decode_mode, &attempt.primary);
        if self.applied_video_plan.as_ref() == Some(&attempt.primary)
            && self.active_decode_mode == primary_target
            && attempt.primary.high_quality_scaling == self.high_quality_scaler_active
        {
            return;
        }
        let previous_plan = self.applied_video_plan.clone();
        let outcome = {
            let mpv = &self.mpv;
            reconcile_video_plan_attempt(
                self.base_decode_mode,
                self.active_decode_mode,
                previous_plan.as_ref(),
                &attempt,
                |mode| match mpv.set_property_string("hwdec", mode.hwdec()) {
                    Ok(()) => {
                        tracing::info!(
                            hwdec = mode.hwdec(),
                            "native video decode mode changed for video adjustments"
                        );
                        true
                    }
                    Err(error) => {
                        tracing::warn!(
                            %error,
                            hwdec = mode.hwdec(),
                            "native video hwdec update failed"
                        );
                        false
                    }
                },
                |filters| match mpv.set_property_string("vf", filters) {
                    Ok(()) => true,
                    Err(error) => {
                        tracing::warn!(
                            %error,
                            filters = %filters,
                            "native video filter chain rejected"
                        );
                        false
                    }
                },
            )
        };
        let (plan, used_fallback) = match outcome {
            VideoPlanOutcome::Applied {
                plan,
                decode_mode,
                used_fallback,
            } => {
                self.active_decode_mode = decode_mode;
                (plan, used_fallback)
            }
            VideoPlanOutcome::RolledBack {
                decode_mode,
                restored,
            } => {
                self.active_decode_mode = decode_mode;
                if !restored {
                    self.applied_video_plan = None;
                }
                tracing::warn!(
                    restored,
                    "native video adjustments could not be applied; restored previous video state"
                );
                return;
            }
        };
        if used_fallback {
            tracing::warn!(
                filters = ?plan.filter_chain,
                "native custom video filters rejected by mpv; applied fallback without custom filters"
            );
        }
        if !plan.high_quality_scaling && self.high_quality_scaler_active {
            self.restore_scaler_baseline();
        }
        for (property, value) in &plan.properties {
            if let Err(error) = self.mpv.set_property_string(property, value) {
                tracing::warn!(
                    property = %property,
                    value = %value,
                    %error,
                    "native video adjustment property rejected"
                );
            }
        }
        if plan.high_quality_scaling {
            self.high_quality_scaler_active = true;
        }
        let target_hwdec = decode_mode_for_video_plan(self.base_decode_mode, &plan).hwdec();
        tracing::info!(
            filters = ?plan.filter_chain,
            hwdec = target_hwdec,
            high_quality_scaling = plan.high_quality_scaling,
            fallback = used_fallback,
            "native video adjustments applied"
        );
        self.applied_video_plan = Some(plan);
    }

    fn restore_scaler_baseline(&mut self) {
        let baseline = [
            ("scale", self.scaler_baseline.scale.clone()),
            ("dscale", self.scaler_baseline.dscale.clone()),
            ("cscale", self.scaler_baseline.cscale.clone()),
        ];
        for (property, value) in baseline {
            let Some(value) = value else { continue };
            if let Err(error) = self.mpv.set_property_string(property, &value) {
                tracing::warn!(
                    property,
                    value = %value,
                    %error,
                    "native video scaler reset rejected"
                );
            }
        }
        self.high_quality_scaler_active = false;
    }

    fn apply_audio_effects(&mut self, effects: &AudioEffects) {
        self.audio_effects = effects.sanitized();
        self.apply_audio_effects_plan();
    }

    fn apply_audio_effects_plan(&mut self) {
        let attempt = plan_audio_effects_attempt(&self.audio_effects);
        if self.applied_audio_plan.as_ref() == Some(&attempt.primary) {
            return;
        }
        let mut fallback_index = None;
        let mut accepted = None;
        if self.try_apply_audio_plan(&attempt.primary) {
            accepted = Some(attempt.primary.clone());
        } else {
            for (index, fallback) in attempt.fallbacks.iter().enumerate() {
                if self.try_apply_audio_plan(fallback) {
                    fallback_index = Some(index);
                    accepted = Some(fallback.clone());
                    break;
                }
            }
        }
        let Some(plan) = accepted else {
            tracing::warn!(
                filters = ?attempt.primary.af,
                "native audio effects could not be applied; clearing audio filter chain"
            );
            log_command_error(
                "clear audio effects",
                self.mpv.set_property_string(AF_PROPERTY, ""),
            );
            log_command_error(
                "restore pitch correction after audio effects rejection",
                self.mpv.set_property_string(
                    PITCH_CORRECTION_PROPERTY,
                    pitch_correction_mpv_value(attempt.primary.pitch_correction),
                ),
            );
            self.applied_audio_plan = None;
            return;
        };
        if attempt.primary.custom_filters_rejected {
            tracing::warn!(
                "native custom audio filters were rejected before applying and were omitted"
            );
        }
        if let Some(index) = fallback_index {
            tracing::warn!(
                fallback_index = index,
                filters = ?plan.af,
                "native audio effects fallback applied after mpv rejected the filter chain"
            );
        }
        tracing::info!(
            filters = ?plan.af,
            pitch_correction = plan.pitch_correction,
            custom_filters_rejected = plan.custom_filters_rejected,
            fallback = fallback_index.is_some(),
            "native audio effects applied"
        );
        self.applied_audio_plan = Some(plan);
    }

    fn try_apply_audio_plan(&self, plan: &AudioEffectsPlan) -> bool {
        for (property, value) in plan.properties() {
            if let Err(error) = self.mpv.set_property_string(property, &value) {
                if property == AF_PROPERTY {
                    tracing::warn!(
                        %error,
                        filters = %value,
                        "native audio filter chain rejected"
                    );
                    return false;
                }
                tracing::warn!(
                    %error,
                    property,
                    value = %value,
                    "native audio property rejected"
                );
            }
        }
        true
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

    fn apply_subtitle_style_properties(&self) {
        let Some(style) = &self.subtitle_style else {
            return;
        };
        for (property, value) in subtitle_style_properties(style) {
            if let Err(error) = self.mpv.set_property_string(property, &value) {
                tracing::warn!("native player subtitle style {property}={value} failed: {error}");
            }
        }
    }

    fn apply_subtitle_style(&mut self, style: &SubtitleStyle) {
        self.subtitle_style = Some(style.sanitized());
        self.apply_subtitle_style_properties();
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
        self.stop_active_recording(RecordingCause::StreamEnd, None);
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
        self.stop_active_recording(RecordingCause::SourceChange, None);
        self.source_token = source.source_token;
        self.file_loaded = false;
        self.load_error = None;
        self.ended = false;
        self.subtitle_applied = false;
        self.subtitle_path = source
            .subtitle_url
            .as_deref()
            .and_then(subtitle_source_path);
        self.properties.clear_media_metadata();
        self.properties.secondary_sid = None;
        self.applied_video_plan = None;
        self.apply_video_plan();
        self.applied_audio_plan = None;
        self.apply_audio_effects_plan();
        log_command_error(
            "clear secondary subtitle",
            self.mpv.set_property_string("secondary-sid", "no"),
        );
        log_command_error(
            "reset loop-file for new source",
            self.mpv.set_property_string("loop-file", "no"),
        );
        log_command_error(
            "reset speed for new source",
            self.mpv.set_property_f64("speed", 1.0),
        );
        let path = mpv_source_path(&source.url);
        if path.trim().is_empty() {
            self.load_error = Some(NativeFailure::media_load("empty media source"));
            self.source_control.invalidate();
            return;
        }
        let load_result = self.mpv.command(&["loadfile", &path, "replace"]);
        self.source_control.invalidate();
        if let Err(error) = load_result {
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
            NativeCommand::Seek { secs, mode } => self.handle_seek(secs, mode),
            NativeCommand::SetVolume(volume) => self.handle_set_volume(volume),
            NativeCommand::ToggleMute => self.handle_toggle_mute(),
            NativeCommand::SetAudioDevice(selection) => {
                self.handle_set_audio_device(selection);
            }
            NativeCommand::SetVolumeCeiling(percent) => self.handle_set_volume_ceiling(percent),
            NativeCommand::SetReplayGain(mode) => {
                log_command_error(
                    "set replaygain",
                    self.mpv
                        .set_property_string("replaygain", replay_gain_mpv_value(mode)),
                );
            }
            NativeCommand::SetAudioChannels(layout) => {
                log_command_error(
                    "set audio channels",
                    self.mpv.set_property_string(
                        "audio-channels",
                        audio_channel_layout_mpv_value(layout),
                    ),
                );
            }
            NativeCommand::SetAudioPassthrough(mode) => {
                log_command_error(
                    "set audio passthrough",
                    self.mpv
                        .set_property_string("audio-spdif", audio_passthrough_mpv_value(mode)),
                );
            }
            NativeCommand::SetAudioDelay(secs) => self.handle_set_audio_delay(secs),
            NativeCommand::LoadExternalAudio(path) => self.handle_load_external_audio(&path),
            NativeCommand::SetAudioEffects(effects) => self.apply_audio_effects(&effects),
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
                let percent = percent.clamp(50, 300);
                let scale = subtitle_scale_for_percent(percent);
                if let Some(style) = self.subtitle_style.as_mut() {
                    style.size_percent = percent;
                }
                log_command_error(
                    "set subtitle size",
                    self.mpv.set_property_f64("sub-scale", scale),
                );
                log_command_error(
                    "set secondary subtitle size",
                    self.mpv.set_property_f64("secondary-sub-scale", scale),
                );
            }
            NativeCommand::SetSubtitleStyle(style) => self.apply_subtitle_style(&style),
            NativeCommand::SetVideoAdjustments(adjustments) => {
                self.apply_video_adjustments(&adjustments);
            }
            NativeCommand::SetSpeed(speed) => self.handle_set_speed(speed),
            NativeCommand::SetRepeatFile(enabled) => {
                self.handle_set_repeat_file(if enabled {
                    RepeatMode::File
                } else {
                    RepeatMode::Off
                });
            }
            NativeCommand::FrameStep(direction) => self.handle_frame_step(direction),
            NativeCommand::SelectTrack(selection) => self.handle_select_track(selection),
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
            NativeCommand::Capture { action, reply } => self.handle_capture(action, reply),
        }
    }

    fn handle_seek(&mut self, secs: f64, mode: SeekMode) {
        let Some(args) = seek_command_args(secs, mode) else {
            return;
        };
        let arg_refs: Vec<&str> = args.iter().map(String::as_str).collect();
        log_command_error("seek", self.mpv.command(&arg_refs));
    }

    fn handle_set_speed(&mut self, speed: f32) {
        self.speed = clamp_speed(speed);
        log_command_error(
            "set speed",
            self.mpv.set_property_f64("speed", speed_to_mpv(self.speed)),
        );
    }

    fn handle_set_repeat_file(&mut self, repeat: RepeatMode) {
        self.repeat_file = repeat;
        log_command_error(
            "set repeat file",
            self.mpv
                .set_property_string("loop-file", loop_file_value(repeat)),
        );
    }

    fn handle_frame_step(&mut self, direction: FrameStepDirection) {
        log_command_error(
            "pause for frame step",
            self.mpv.set_property_flag("pause", true),
        );
        log_command_error(
            "frame step",
            self.mpv.command(&[frame_step_command(direction)]),
        );
    }

    fn handle_toggle_mute(&mut self) {
        let current = self
            .properties
            .mute
            .or_else(|| self.mpv.get_property_flag("mute"))
            .unwrap_or(false);
        log_command_error("toggle mute", self.mpv.set_property_flag("mute", !current));
    }

    fn handle_set_volume(&mut self, volume: f32) {
        self.volume_fraction = clamp_volume(volume);
        log_command_error(
            "set volume",
            self.mpv.set_property_f64(
                "volume",
                volume_to_mpv_with_ceiling(self.volume_fraction, self.volume_ceiling_percent),
            ),
        );
    }

    fn handle_set_volume_ceiling(&mut self, percent: u32) {
        let ceiling = sanitize_volume_ceiling(percent);
        self.volume_ceiling_percent = ceiling;
        log_command_error(
            "set volume ceiling",
            self.mpv.set_property_f64("volume-max", f64::from(ceiling)),
        );
        log_command_error(
            "reapply volume for ceiling",
            self.mpv.set_property_f64(
                "volume",
                volume_to_mpv_with_ceiling(self.volume_fraction, ceiling),
            ),
        );
    }

    fn handle_set_audio_device(&mut self, selection: AudioOutputDeviceSelection) {
        log_command_error(
            "set audio device",
            self.mpv
                .set_property_string("audio-device", audio_device_mpv_value(&selection)),
        );
    }

    fn handle_set_audio_delay(&mut self, secs: f64) {
        log_command_error(
            "set audio delay",
            self.mpv
                .set_property_f64("audio-delay", sanitize_audio_delay(secs)),
        );
    }

    fn handle_load_external_audio(&mut self, path: &str) {
        match validate_external_audio_path(path) {
            Ok(path) => match self.mpv.command(&external_audio_add_args(&path)) {
                Ok(()) => tracing::info!(audio = %path, "native external audio track loaded"),
                Err(error) => {
                    tracing::warn!(audio = %path, %error, "native external audio track rejected");
                }
            },
            Err(error) => {
                tracing::warn!(audio = %path, %error, "native external audio path rejected");
            }
        }
    }

    fn apply_audio_preferences(
        &mut self,
        audio: &AudioPreferences,
        volume: f32,
        audio_delay_secs: f64,
    ) {
        let audio = audio.sanitized();
        self.volume_ceiling_percent = sanitize_volume_ceiling(audio.volume_ceiling_percent);
        log_command_error(
            "prefs volume ceiling",
            self.mpv
                .set_property_f64("volume-max", f64::from(self.volume_ceiling_percent)),
        );
        self.handle_set_volume(volume);
        log_command_error(
            "prefs audio device",
            self.mpv
                .set_property_string("audio-device", audio_device_mpv_value(&audio.output_device)),
        );
        log_command_error(
            "prefs replaygain",
            self.mpv
                .set_property_string("replaygain", replay_gain_mpv_value(audio.replay_gain)),
        );
        log_command_error(
            "prefs audio channels",
            self.mpv.set_property_string(
                "audio-channels",
                audio_channel_layout_mpv_value(audio.channel_layout),
            ),
        );
        log_command_error(
            "prefs audio passthrough",
            self.mpv.set_property_string(
                "audio-spdif",
                audio_passthrough_mpv_value(audio.passthrough),
            ),
        );
        self.handle_set_audio_delay(audio_delay_secs);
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

    fn handle_select_track(&mut self, selection: TrackSelection) {
        let audio_ids = match selection {
            TrackSelection::Audio { .. } => self
                .cached_tracks()
                .into_iter()
                .filter(|track| track.kind == TrackKind::Audio)
                .map(|track| track.id.0)
                .collect(),
            TrackSelection::Subtitle { .. } | TrackSelection::SecondarySubtitle { .. } => {
                Vec::new()
            }
        };
        let Some(change) = track_selection_change(selection, &audio_ids) else {
            tracing::debug!("native track selection is unavailable: {selection:?}");
            return;
        };
        let result = match change {
            TrackPropertyChange::Set { property, track_id } => {
                let result = self.mpv.set_property_i64(property, track_id);
                if result.is_ok() {
                    self.update_observed_track(property, Some(track_id));
                }
                result
            }
            TrackPropertyChange::Clear { property } => {
                let result = self.mpv.set_property_string(property, "no");
                if result.is_ok() {
                    self.update_observed_track(property, None);
                }
                result
            }
        };
        log_command_error("select track", result);
    }

    fn update_observed_track(&mut self, property: &str, track_id: Option<i64>) {
        match property {
            "aid" => self.properties.aid = track_id,
            "sid" => self.properties.sid = track_id,
            "secondary-sid" => self.properties.secondary_sid = track_id,
            _ => {}
        }
    }

    fn cached_tracks(&mut self) -> Vec<PlayerTrack> {
        if self.properties.track_list.is_none()
            && let Some(node) = self.mpv.get_property_node("track-list")
        {
            self.properties.apply("track-list", node);
        }
        parse_tracks(
            self.properties.track_list.as_ref(),
            self.properties.vid,
            self.properties.aid,
            self.properties.sid,
        )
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

    fn handle_capture(&mut self, action: CaptureAction, reply: CaptureReply) {
        match action {
            CaptureAction::Screenshot(request) => self.start_screenshot_capture(request, reply),
            CaptureAction::ClipboardFrame(request) => self.start_clipboard_capture(request, reply),
            CaptureAction::StartRecording(request) => self.start_recording_request(request, reply),
            CaptureAction::StopRecording => self.stop_recording_request(reply),
        }
    }

    fn ensure_video_frame(&self) -> Result<(u32, u32), CaptureError> {
        if !self.file_loaded {
            return Err(CaptureError::NoVideoFrame);
        }
        self.observed_video_size().ok_or(CaptureError::NoVideoFrame)
    }

    fn start_screenshot_capture(&mut self, request: ScreenshotRequest, reply: CaptureReply) {
        let path = request.path.clone();
        if let Err(error) = self.ensure_video_frame() {
            send_capture_outcome(
                reply,
                CaptureOutcome::Screenshot {
                    path,
                    result: Err(error.to_string()),
                },
            );
            return;
        }
        let source_size = self.observed_video_size();
        if let Err(error) = capture_frame_command(&self.mpv, &path, request.include_subtitles) {
            tracing::warn!(
                %error,
                path = %path.display(),
                "native screenshot command failed"
            );
            send_capture_outcome(
                reply,
                CaptureOutcome::Screenshot {
                    path,
                    result: Err(error.to_string()),
                },
            );
            return;
        }
        let cancel = Arc::clone(&self.capture_cancel);
        let format = request.format;
        let thread_path = path.clone();
        let thread_reply = reply.clone();
        let spawn = thread::Builder::new()
            .name("vistora-capture-screenshot".to_string())
            .spawn(move || {
                let result = finalize_screenshot_file(&thread_path, format, &cancel);
                let result = match result {
                    Ok((width, height)) => {
                        if let Some(expected) = source_size {
                            if (width, height) == expected {
                                tracing::info!(
                                    width,
                                    height,
                                    "native screenshot saved at source resolution"
                                );
                            } else {
                                tracing::warn!(
                                    expected_width = expected.0,
                                    expected_height = expected.1,
                                    actual_width = width,
                                    actual_height = height,
                                    "screenshot dimensions differ from observed source resolution"
                                );
                            }
                        }
                        Ok(ScreenshotSaved { width, height })
                    }
                    Err(error) => {
                        tracing::warn!(
                            %error,
                            path = %thread_path.display(),
                            "native screenshot failed"
                        );
                        Err(error.to_string())
                    }
                };
                send_capture_outcome(
                    thread_reply,
                    CaptureOutcome::Screenshot {
                        path: thread_path,
                        result,
                    },
                );
            });
        if let Err(error) = spawn {
            tracing::warn!(%error, "screenshot finalizer thread could not start");
            capture::cleanup_capture_file(&path);
            send_capture_outcome(
                reply,
                CaptureOutcome::Screenshot {
                    path,
                    result: Err(format!("screenshot finalizer unavailable: {error}")),
                },
            );
        }
    }

    fn start_clipboard_capture(&mut self, request: ClipboardRequest, reply: CaptureReply) {
        let path = request.temp_path;
        if let Err(error) = self.ensure_video_frame() {
            capture::cleanup_clipboard_temp(&path);
            send_capture_outcome(
                reply,
                CaptureOutcome::Clipboard {
                    result: Err(error.to_string()),
                },
            );
            return;
        }
        if let Err(error) = capture_frame_command(&self.mpv, &path, request.include_subtitles) {
            capture::cleanup_clipboard_temp(&path);
            tracing::warn!(%error, "native clipboard screenshot command failed");
            send_capture_outcome(
                reply,
                CaptureOutcome::Clipboard {
                    result: Err(error.to_string()),
                },
            );
            return;
        }
        let cancel = Arc::clone(&self.capture_cancel);
        let thread_path = path.clone();
        let thread_reply = reply.clone();
        let spawn = thread::Builder::new()
            .name("vistora-capture-clipboard".to_string())
            .spawn(move || {
                let result = finalize_clipboard_file(&thread_path, &cancel);
                let result = match result {
                    Ok(image) => {
                        tracing::info!(
                            width = image.width,
                            height = image.height,
                            "native clipboard frame captured"
                        );
                        Ok(image)
                    }
                    Err(error) => {
                        tracing::warn!(%error, "native clipboard frame failed");
                        Err(error.to_string())
                    }
                };
                send_capture_outcome(thread_reply, CaptureOutcome::Clipboard { result });
            });
        if let Err(error) = spawn {
            tracing::warn!(%error, "clipboard finalizer thread could not start");
            capture::cleanup_clipboard_temp(&path);
            send_capture_outcome(
                reply,
                CaptureOutcome::Clipboard {
                    result: Err(format!("clipboard finalizer unavailable: {error}")),
                },
            );
        }
    }

    fn start_recording_request(&mut self, request: RecordingRequest, reply: CaptureReply) {
        let path = request.path;
        let result = if self.recording.is_active() {
            Err(CaptureError::AlreadyRecording)
        } else if !self.file_loaded {
            Err(CaptureError::NoMediaLoaded)
        } else {
            match start_stream_recording(&self.mpv, &path) {
                Ok(()) => {
                    self.recording.mark_active(path.clone());
                    tracing::info!(path = %path.display(), "native stream recording started");
                    Ok(())
                }
                Err(error) => {
                    capture::cleanup_recording_file(&path);
                    Err(error)
                }
            }
        };
        let result = match result {
            Ok(()) => Ok(()),
            Err(error) => {
                tracing::warn!(
                    %error,
                    path = %path.display(),
                    "native stream recording start failed"
                );
                Err(error.to_string())
            }
        };
        send_capture_outcome(reply, CaptureOutcome::RecordingStart { path, result });
    }

    fn stop_recording_request(&mut self, reply: CaptureReply) {
        let Some(job) = self.recording.detach_active() else {
            send_capture_outcome(
                reply,
                CaptureOutcome::RecordingStop {
                    result: Err(CaptureError::NotRecording.to_string()),
                },
            );
            return;
        };
        let stop_error = self.clear_stream_record(&job);
        self.finalize_eof_recorder();
        self.recording
            .spawn_open_finalize(job, stop_error, RecordingCause::UserStop, Some(reply));
    }

    fn stop_active_recording(&mut self, cause: RecordingCause, reply: Option<CaptureReply>) {
        let Some(job) = self.recording.detach_active() else {
            if let Some(reply) = reply {
                send_capture_outcome(
                    reply,
                    CaptureOutcome::RecordingStop {
                        result: Err(CaptureError::NotRecording.to_string()),
                    },
                );
            }
            return;
        };
        let stop_error = self.clear_stream_record(&job);
        self.finalize_eof_recorder();
        self.recording
            .spawn_open_finalize(job, stop_error, cause, reply);
    }

    fn fail_active_recording(&mut self, note: String) {
        let Some(job) = self.recording.detach_active() else {
            return;
        };
        let stop_error = self.clear_stream_record(&job);
        let note = match stop_error {
            Some(error) => format!("{note}; {error}"),
            None => note,
        };
        tracing::warn!(
            path = %job.path.display(),
            %note,
            "native recording failed"
        );
        self.recording.spawn_failed_cleanup(job, note);
    }

    fn finalize_eof_recorder(&self) {
        if self.properties.eof_reached != Some(true) {
            return;
        }
        let target = self
            .properties
            .time_pos
            .filter(|value| value.is_finite())
            .map_or_else(|| "0".to_string(), |value| format!("{value}"));
        log_command_error(
            "finalize recording at eof",
            self.mpv.command(&["seek", &target, "absolute+exact"]),
        );
    }

    fn prepare_recording_shutdown(&mut self) -> Option<(RecordingJob, Option<String>)> {
        let job = self.recording.detach_active()?;
        let stop_error = self.clear_stream_record(&job);
        Some((job, stop_error))
    }

    fn clear_stream_record(&self, job: &RecordingJob) -> Option<String> {
        match stop_stream_recording(&self.mpv) {
            Ok(()) => None,
            Err(error) => {
                tracing::warn!(
                    %error,
                    path = %job.path.display(),
                    "native stream recording stop failed"
                );
                Some(error.to_string())
            }
        }
    }

    fn apply_prefs(&mut self, prefs: &PlayerPrefsApply) {
        self.apply_audio_preferences(
            &prefs.preferences.audio,
            prefs.volume,
            prefs.audio_delay_secs,
        );
        self.apply_playback_preferences(&prefs.preferences.playback, prefs.speed);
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
        let mut style = prefs.preferences.subtitle_style.clone();
        style.size_percent = prefs.subtitle_size_percent;
        self.apply_subtitle_style(&style);
        self.apply_video_adjustments(&prefs.preferences.video);
        self.apply_audio_effects(&prefs.preferences.audio_effects);
    }

    fn apply_playback_preferences(&mut self, playback: &PlaybackExtras, speed: f32) {
        let playback = playback.sanitized();
        self.handle_set_speed(speed);
        self.handle_set_repeat_file(playback.repeat);
    }

    fn apply_video_adjustments(&mut self, adjustments: &VideoAdjustments) {
        self.video_adjustments = adjustments.sanitized();
        self.apply_video_plan();
    }

    #[expect(
        clippy::too_many_lines,
        reason = "observed state assembly gathers every cached mpv property into one snapshot"
    )]
    fn observe_state(&mut self) -> NativeObservations {
        if self.file_loaded
            && self.properties.eof_reached == Some(true)
            && self.recording.is_active()
        {
            self.stop_active_recording(RecordingCause::StreamEnd, None);
        }
        let position = self.properties.time_pos.filter(|value| value.is_finite());
        let duration = self.properties.duration.filter(|value| value.is_finite());
        let paused = self.properties.pause;
        let paused_for_cache = self.properties.paused_for_cache.unwrap_or(false);
        let video_width = self.properties.width.filter(|value| value.is_finite());
        let track_list = self.properties.track_list.as_ref();
        let aid = self.properties.aid;
        let sid = self.properties.sid;
        let tracks = summarize_track_list(track_list, aid, sid);
        let rich_tracks = if self.file_loaded {
            self.properties
                .track_list
                .as_ref()
                .map(|node| parse_tracks(Some(node), self.properties.vid, aid, sid))
        } else {
            None
        };
        let chapters = if self.file_loaded {
            self.properties
                .chapter_list
                .as_ref()
                .map(|node| parse_chapters(Some(node)))
        } else {
            None
        };
        let media_info = if self.file_loaded {
            let observed_tracks = rich_tracks.as_deref().unwrap_or(&[]);
            Some(self.properties.media_info(observed_tracks))
        } else {
            None
        };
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
            self.properties.sub_visibility
        } else {
            None
        };
        let secondary_subtitle_id = if self.file_loaded {
            self.properties.secondary_sid
        } else {
            None
        };
        let volume = self.properties.volume.filter(|value| value.is_finite());
        let muted = self.properties.mute;
        let audio_device = self.properties.audio_device.clone();
        let audio_devices = parse_audio_device_list(self.properties.audio_device_list.as_ref());
        let volume_max = self.properties.volume_max.filter(|value| value.is_finite());
        let replaygain = self.properties.replaygain.clone();
        let audio_channels = self.properties.audio_channels.clone();
        let audio_spdif = self
            .properties
            .audio_spdif
            .clone()
            .filter(|value| !value.trim().is_empty());
        let audio_delay_secs = self
            .properties
            .audio_delay
            .filter(|value| value.is_finite());
        let eof_reached = self.properties.eof_reached;
        if self.file_loaded {
            if let Some(ended) = eof_reached {
                self.ended = ended;
            }
        } else {
            self.ended = false;
        }
        let speed = self.properties.speed.filter(|value| value.is_finite());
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
            secondary_subtitle_id,
            subtitle_visible,
            volume,
            volume_ceiling_percent: self.volume_ceiling_percent,
            muted,
            audio_device,
            audio_devices,
            volume_max,
            replaygain,
            audio_channels,
            audio_spdif,
            audio_delay_secs,
            ended: self.ended,
            speed,
            error,
            tracks: rich_tracks,
            chapters,
            media_info,
            recording: self.recording.snapshot(),
        }
    }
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

fn send_capture_outcome(reply: CaptureReply, outcome: CaptureOutcome) {
    if reply.try_send(outcome).is_err() {
        tracing::debug!("capture reply receiver was dropped");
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
