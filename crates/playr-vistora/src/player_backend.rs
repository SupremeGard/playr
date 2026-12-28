#[cfg(feature = "native-player")]
mod native;
mod progressive_state;
#[cfg(test)]
mod tests;
mod webview;

use std::path::PathBuf;

use gpui_kit::{AnyElement, App, Window};

use super::player_snapshot::{PlayerSnapshot, parse_player_snapshot};
use super::services::diagnostics_service::WebViewBuildOutcome;
use super::services::playback::capture::{CaptureCapabilities, ScreenshotFormat};
use super::services::remux_service::progressive::{
    ProgressiveSeekPlan, ProgressiveSession, ProgressiveTimeline, VideoCropInsets,
};
use super::services::stream_format_service;
use super::state::player_ui_state::{
    AudioCapabilities, AudioChannelLayout, AudioEffects, AudioOutputDeviceSelection,
    AudioPassthrough, BackendRecordingOutcome, FrameStepDirection, PlayerCommand,
    PlayerPreferences, PlayerSessionOverrides, PlayerUiState, ReplayGainMode, SeekMode, SpeedRange,
    SubtitleStyle, TrackId, TransportCapabilities, VideoAdjustments, sanitize_audio_delay,
};
#[cfg(feature = "native-player")]
pub(crate) use native::{
    NativeBackend, PreviewDecodeRequest, PreviewWorker, PreviewWorkerOutput, init_decode_override,
};
pub(crate) use progressive_state::ProgressiveState;

#[cfg(test)]
use super::services::remux_service::RemuxInput;

pub(crate) use webview::{IpcCommands, WebViewBackend};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SurfaceKind {
    HtmlPage,
    DirectMedia,
}

/// How the active player backend presents its floating menu.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum MenuPresentation {
    #[default]
    WebViewHtml,
    #[cfg_attr(not(feature = "native-player"), allow(dead_code))]
    GpuiPanel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[cfg_attr(
    not(any(test, feature = "native-player")),
    expect(
        dead_code,
        reason = "capability variants are constructed by the native capability set and tests"
    )
)]
pub(crate) enum PlayerCapability {
    ExternalSubtitleFile,
    RichTrackMetadata,
    BackendChapters,
    MediaInfo,
    SubtitleTrackSelection,
    SecondarySubtitleTrack,
    SubtitleStyle,
    DirectSubtitleSources,
    SubtitleSearch,
    VideoAdjustments,
    AudioOutputDevice,
    AudioDelay,
    VolumeCeiling,
    ReplayGain,
    AudioChannelLayout,
    AudioPassthrough,
    ExternalAudioFile,
    AudioEffects,
    TimelinePreview,
    Screenshots,
    ScreenshotClipboard,
    StreamRecording,
    RepeatFile,
    FrameStep,
    Shuttle,
    ExactSeek,
    FullSpeedRange,
    SleepTimer,
    Bookmarks,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CapabilitySet(u32);

impl CapabilitySet {
    const EMPTY: Self = Self(0);

    #[cfg_attr(
        not(any(test, feature = "native-player")),
        expect(
            dead_code,
            reason = "the native capability set is used only when the native backend is compiled"
        )
    )]
    const fn native() -> Self {
        Self(
            PlayerCapability::ExternalSubtitleFile.bit()
                | PlayerCapability::RichTrackMetadata.bit()
                | PlayerCapability::BackendChapters.bit()
                | PlayerCapability::MediaInfo.bit()
                | PlayerCapability::SubtitleTrackSelection.bit()
                | PlayerCapability::SecondarySubtitleTrack.bit()
                | PlayerCapability::SubtitleStyle.bit()
                | PlayerCapability::DirectSubtitleSources.bit()
                | PlayerCapability::SubtitleSearch.bit()
                | PlayerCapability::VideoAdjustments.bit()
                | PlayerCapability::AudioOutputDevice.bit()
                | PlayerCapability::AudioDelay.bit()
                | PlayerCapability::VolumeCeiling.bit()
                | PlayerCapability::ReplayGain.bit()
                | PlayerCapability::AudioChannelLayout.bit()
                | PlayerCapability::AudioPassthrough.bit()
                | PlayerCapability::ExternalAudioFile.bit()
                | PlayerCapability::AudioEffects.bit()
                | PlayerCapability::TimelinePreview.bit()
                | PlayerCapability::Screenshots.bit()
                | PlayerCapability::ScreenshotClipboard.bit()
                | PlayerCapability::StreamRecording.bit()
                | PlayerCapability::RepeatFile.bit()
                | PlayerCapability::FrameStep.bit()
                | PlayerCapability::Shuttle.bit()
                | PlayerCapability::ExactSeek.bit()
                | PlayerCapability::FullSpeedRange.bit()
                | PlayerCapability::SleepTimer.bit()
                | PlayerCapability::Bookmarks.bit(),
        )
    }

    const fn contains(self, capability: PlayerCapability) -> bool {
        self.0 & capability.bit() != 0
    }
}

impl PlayerCapability {
    const fn bit(self) -> u32 {
        1_u32 << (self as u8)
    }
}

/// Shell-level playback features derived from backend capabilities.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ShellCapabilities {
    pub(crate) sleep_timer: bool,
    pub(crate) bookmarks: bool,
}

/// Capabilities the player views and controllers can ask a backend for
/// without probing its concrete implementation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct BackendCapabilities {
    pub(crate) surface: SurfaceKind,
    pub(crate) menu: MenuPresentation,
    features: CapabilitySet,
}

impl BackendCapabilities {
    pub(crate) const fn webview() -> Self {
        Self {
            surface: SurfaceKind::HtmlPage,
            menu: MenuPresentation::WebViewHtml,
            features: CapabilitySet::EMPTY,
        }
    }

    #[cfg(test)]
    pub(crate) const fn webview_with_direct_subtitles() -> Self {
        Self {
            surface: SurfaceKind::HtmlPage,
            menu: MenuPresentation::WebViewHtml,
            features: CapabilitySet(PlayerCapability::DirectSubtitleSources.bit()),
        }
    }

    #[cfg(any(test, feature = "native-player"))]
    pub(crate) const fn native() -> Self {
        Self {
            surface: SurfaceKind::DirectMedia,
            menu: MenuPresentation::GpuiPanel,
            features: CapabilitySet::native(),
        }
    }

    pub(crate) const fn supports(self, capability: PlayerCapability) -> bool {
        self.features.contains(capability)
    }

    pub(crate) const fn is_native_surface(self) -> bool {
        matches!(self.surface, SurfaceKind::DirectMedia)
    }

    #[must_use]
    pub(crate) const fn audio(self) -> AudioCapabilities {
        AudioCapabilities {
            rich_tracks: self.supports(PlayerCapability::RichTrackMetadata),
            output_device: self.supports(PlayerCapability::AudioOutputDevice),
            delay: self.supports(PlayerCapability::AudioDelay),
            volume_ceiling: self.supports(PlayerCapability::VolumeCeiling),
            replay_gain: self.supports(PlayerCapability::ReplayGain),
            channel_layout: self.supports(PlayerCapability::AudioChannelLayout),
            passthrough: self.supports(PlayerCapability::AudioPassthrough),
            external_file: self.supports(PlayerCapability::ExternalAudioFile),
            effects: self.supports(PlayerCapability::AudioEffects),
        }
    }

    #[must_use]
    pub(crate) const fn capture(self) -> CaptureCapabilities {
        CaptureCapabilities {
            screenshots: self.supports(PlayerCapability::Screenshots),
            clipboard: self.supports(PlayerCapability::ScreenshotClipboard),
            recording: self.supports(PlayerCapability::StreamRecording),
        }
    }

    #[must_use]
    pub(crate) const fn speed_range(self) -> SpeedRange {
        if self.supports(PlayerCapability::FullSpeedRange) {
            SpeedRange::NATIVE
        } else {
            SpeedRange::WEBVIEW
        }
    }

    #[must_use]
    pub(crate) const fn transport(self) -> TransportCapabilities {
        TransportCapabilities {
            speed_range: self.speed_range(),
            repeat_file: self.supports(PlayerCapability::RepeatFile),
            frame_step: self.supports(PlayerCapability::FrameStep),
            shuttle: self.supports(PlayerCapability::Shuttle),
            exact_seek: self.supports(PlayerCapability::ExactSeek),
        }
    }

    #[must_use]
    pub(crate) const fn shell(self) -> ShellCapabilities {
        ShellCapabilities {
            sleep_timer: self.supports(PlayerCapability::SleepTimer),
            bookmarks: self.supports(PlayerCapability::Bookmarks),
        }
    }
}

impl Default for BackendCapabilities {
    fn default() -> Self {
        Self::webview()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TrackSelection {
    Audio { index: usize },
    Subtitle { track_id: Option<TrackId> },
    SecondarySubtitle { track_id: Option<TrackId> },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SurfaceSource<'a> {
    HtmlPage {
        url: &'a str,
    },
    Media {
        url: &'a str,
        subtitle_url: Option<&'a str>,
    },
}

impl<'a> SurfaceSource<'a> {
    pub(crate) fn html_page_url(self) -> Result<&'a str, String> {
        match self {
            Self::HtmlPage { url } => Ok(url),
            Self::Media { .. } => Err("embedded WebView requires an HTML page source".to_string()),
        }
    }

    #[cfg(any(test, feature = "native-player"))]
    pub(crate) fn direct_media(self) -> Result<(&'a str, Option<&'a str>), String> {
        match self {
            Self::Media { url, subtitle_url } => Ok((url, subtitle_url)),
            Self::HtmlPage { .. } => {
                Err("native player requires a direct media source".to_string())
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceOpenRequest<'a> {
    pub(crate) source: SurfaceSource<'a>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SurfaceOpenOutcome {
    Loaded,
    Built,
    Failed { error: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScreenshotRequest {
    pub(crate) path: PathBuf,
    pub(crate) format: ScreenshotFormat,
    pub(crate) include_subtitles: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClipboardRequest {
    pub(crate) temp_path: PathBuf,
    pub(crate) include_subtitles: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RecordingRequest {
    pub(crate) path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CaptureAction {
    Screenshot(ScreenshotRequest),
    ClipboardFrame(ClipboardRequest),
    StartRecording(RecordingRequest),
    StopRecording,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ScreenshotSaved {
    pub(crate) width: u32,
    pub(crate) height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ClipboardImage {
    pub(crate) png: Vec<u8>,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CaptureOutcome {
    Screenshot {
        path: PathBuf,
        result: Result<ScreenshotSaved, String>,
    },
    Clipboard {
        result: Result<ClipboardImage, String>,
    },
    RecordingStart {
        path: PathBuf,
        result: Result<(), String>,
    },
    RecordingStop {
        result: Result<BackendRecordingOutcome, String>,
    },
}

impl CaptureAction {
    #[must_use]
    pub(crate) fn failure_outcome(&self, message: impl Into<String>) -> CaptureOutcome {
        let message = message.into();
        match self {
            Self::Screenshot(request) => CaptureOutcome::Screenshot {
                path: request.path.clone(),
                result: Err(message),
            },
            Self::ClipboardFrame(_) => CaptureOutcome::Clipboard {
                result: Err(message),
            },
            Self::StartRecording(request) => CaptureOutcome::RecordingStart {
                path: request.path.clone(),
                result: Err(message),
            },
            Self::StopRecording => CaptureOutcome::RecordingStop {
                result: Err(message),
            },
        }
    }
}

pub(crate) type CapturePending = gpui_kit::base::async_util::Receiver<CaptureOutcome>;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PlayerPrefsApply {
    pub(crate) volume: f32,
    pub(crate) muted: bool,
    pub(crate) speed: f32,
    pub(crate) subtitle_size_percent: u32,
    pub(crate) subtitle_offset_secs: f64,
    pub(crate) audio_delay_secs: f64,
    pub(crate) preferences: PlayerPreferences,
    pub(crate) session_overrides: PlayerSessionOverrides,
}

impl PlayerPrefsApply {
    pub(crate) fn from_ui(ui: &PlayerUiState) -> Self {
        Self {
            volume: ui.volume,
            muted: ui.muted,
            speed: ui.speed,
            subtitle_size_percent: ui.subtitle_size_percent,
            subtitle_offset_secs: ui.effective_subtitle_offset_secs(),
            audio_delay_secs: sanitize_audio_delay(ui.audio_delay_secs),
            preferences: ui.effective_preferences(),
            session_overrides: ui.session_overrides.clone(),
        }
    }
}

impl Default for PlayerPrefsApply {
    fn default() -> Self {
        Self {
            volume: 1.0,
            muted: false,
            speed: 1.0,
            subtitle_size_percent: 100,
            subtitle_offset_secs: 0.0,
            audio_delay_secs: 0.0,
            preferences: PlayerPreferences::default(),
            session_overrides: PlayerSessionOverrides::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum PlayerLoopAction {
    Clear,
    Set { a: Option<f64>, b: Option<f64> },
}

impl PlayerLoopAction {
    pub(crate) fn from_markers(a: Option<f64>, b: Option<f64>) -> Self {
        let usable = |marker: Option<f64>| marker.filter(|value| value.is_finite());
        match (usable(a), usable(b)) {
            (None, None) => Self::Clear,
            (a, b) => Self::Set { a, b },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SeekPreview {
    pub(crate) time_secs: f64,
    pub(crate) fraction: f32,
    pub(crate) bottom_px: f32,
    pub(crate) label: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ProgressiveSourceLoad<'a> {
    pub(crate) url: &'a str,
    pub(crate) autoplay: bool,
    pub(crate) source_token: u64,
}

#[derive(Debug)]
pub(crate) struct PlayerStatePayload(String);

impl PlayerStatePayload {
    pub(crate) const fn new(json: String) -> Self {
        Self(json)
    }
}

#[derive(Debug)]
pub(crate) enum PlayerStatePollResult {
    Empty,
    Response(PlayerStatePayload),
    Disconnected,
}

#[derive(Debug)]
pub(crate) struct PlayerStatePoll {
    receiver: std::sync::mpsc::Receiver<PlayerStatePayload>,
}

impl PlayerStatePoll {
    pub(crate) const fn new(receiver: std::sync::mpsc::Receiver<PlayerStatePayload>) -> Self {
        Self { receiver }
    }

    pub(crate) fn try_recv(&self) -> PlayerStatePollResult {
        match self.receiver.try_recv() {
            Ok(payload) => PlayerStatePollResult::Response(payload),
            Err(std::sync::mpsc::TryRecvError::Empty) => PlayerStatePollResult::Empty,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => PlayerStatePollResult::Disconnected,
        }
    }
}

pub(crate) enum PlayerStateResponse {
    Poll(Option<PlayerStatePayload>),
    #[cfg(any(test, feature = "vistora-tests"))]
    Snapshot(Box<PlayerSnapshot>),
}

pub(crate) struct PlayerStateDecodeRequest {
    pub(crate) session_current: bool,
    pub(crate) response: PlayerStateResponse,
}

pub(crate) enum PlayerStateDecode {
    StaleSession,
    StaleProgressive,
    Snapshot(Box<PlayerSnapshot>),
}

pub(crate) fn ipc_player_command(body: &str) -> Option<PlayerCommand> {
    match body.trim() {
        stream_format_service::IPC_FULLSCREEN => Some(PlayerCommand::Fullscreen),
        stream_format_service::IPC_BACK => Some(PlayerCommand::Escape),
        stream_format_service::IPC_SPEED_CYCLE => Some(PlayerCommand::CycleSpeed),
        stream_format_service::IPC_NEXT_EPISODE => Some(PlayerCommand::NextEpisode),
        stream_format_service::IPC_PREV_EPISODE => Some(PlayerCommand::PrevEpisode),
        _ => None,
    }
}

pub(crate) fn parse_state_payload(payload: Option<&PlayerStatePayload>) -> PlayerSnapshot {
    let Some(payload) = payload else {
        return parse_player_snapshot(&serde_json::json!({}));
    };
    let outer = serde_json::from_str::<serde_json::Value>(&payload.0)
        .unwrap_or_else(|_| serde_json::json!({}));
    let state = match outer {
        serde_json::Value::String(inner) => {
            serde_json::from_str::<serde_json::Value>(&inner).unwrap_or(serde_json::Value::Null)
        }
        other => other,
    };
    parse_player_snapshot(&state)
}

pub(crate) fn parse_native_player_flag(value: &str) -> bool {
    let value = value.trim();
    value == "1" || value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("yes")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NativePlayerOs {
    Linux,
    MacOs,
    Windows,
    Other,
}

impl NativePlayerOs {
    const fn current() -> Self {
        if cfg!(target_os = "linux") {
            Self::Linux
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else {
            Self::Other
        }
    }
}

const fn native_player_platform_supported(os: NativePlayerOs) -> bool {
    matches!(
        os,
        NativePlayerOs::Linux | NativePlayerOs::MacOs | NativePlayerOs::Windows
    )
}

const fn native_player_default_enabled(feature_enabled: bool, os: NativePlayerOs) -> bool {
    feature_enabled && native_player_platform_supported(os)
}

pub(crate) fn native_player_requested_from_env(
    env_value: Option<&str>,
    default_enabled: bool,
) -> bool {
    env_value
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map_or(default_enabled, parse_native_player_flag)
}

pub(crate) fn native_player_requested(env_value: Option<&str>) -> bool {
    let default_enabled =
        native_player_default_enabled(cfg!(feature = "native-player"), NativePlayerOs::current());
    native_player_requested_from_env(env_value, default_enabled)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PresentationMode {
    #[default]
    Auto,
    Software,
    Gpu,
}

impl PresentationMode {
    pub(crate) fn parse(value: Option<&str>) -> Self {
        let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
            return Self::Auto;
        };
        if value.eq_ignore_ascii_case("auto") {
            Self::Auto
        } else if value.eq_ignore_ascii_case("software") {
            Self::Software
        } else if value.eq_ignore_ascii_case("gpu") {
            Self::Gpu
        } else {
            tracing::warn!(
                value,
                "unknown PLAYR_VISTORA_PRESENTATION value; using auto"
            );
            Self::Auto
        }
    }
}

#[cfg(any(test, feature = "native-player"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GpuPresentationPlan {
    Attempt,
    Software { warn: bool },
}

#[cfg(any(test, feature = "native-player"))]
pub(crate) const fn plan_gpu_presentation(
    mode: PresentationMode,
    wayland_window: bool,
) -> GpuPresentationPlan {
    match (mode, wayland_window) {
        (PresentationMode::Software, _) | (PresentationMode::Auto, false) => {
            GpuPresentationPlan::Software { warn: false }
        }
        (PresentationMode::Gpu, false) => GpuPresentationPlan::Software { warn: true },
        (PresentationMode::Auto | PresentationMode::Gpu, true) => GpuPresentationPlan::Attempt,
    }
}

#[cfg(any(test, feature = "native-player"))]
pub(crate) fn select_player_backend_with(
    native_requested: bool,
    presentation: PresentationMode,
    native_builder: impl FnOnce(PresentationMode) -> Result<Box<dyn PlayerBackend>, String>,
) -> Box<dyn PlayerBackend> {
    if native_requested {
        match native_builder(presentation) {
            Ok(backend) => {
                tracing::info!("native libmpv player selected");
                return backend;
            }
            Err(error) => tracing::warn!(
                %error,
                "native libmpv player is unavailable; using the WebView backend"
            ),
        }
    }
    Box::new(WebViewBackend::new())
}

#[cfg(feature = "native-player")]
pub(crate) fn native_player_available() -> bool {
    native::mpv_library_available().is_ok()
}

pub(crate) fn select_player_backend(
    native_requested: bool,
    presentation: PresentationMode,
) -> Box<dyn PlayerBackend> {
    #[cfg(feature = "native-player")]
    {
        select_player_backend_with(native_requested, presentation, |presentation| {
            NativeBackend::try_new(presentation)
                .map(|backend| Box::new(backend) as Box<dyn PlayerBackend>)
        })
    }
    #[cfg(not(feature = "native-player"))]
    {
        let _ = presentation;
        if native_requested {
            tracing::warn!(
                "PLAYR_VISTORA_NATIVE_PLAYER requested the native libmpv player, but this build lacks the native-player feature; using the WebView backend"
            );
        }
        Box::new(WebViewBackend::new())
    }
}

#[cfg(test)]
pub(crate) fn default_player_backend() -> Box<dyn PlayerBackend> {
    select_player_backend(false, PresentationMode::Auto)
}

pub(crate) trait PlayerBackend: std::fmt::Debug {
    fn is_mounted(&self) -> bool;
    fn surface_kind(&self) -> SurfaceKind {
        SurfaceKind::HtmlPage
    }
    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities {
            surface: self.surface_kind(),
            ..BackendCapabilities::webview()
        }
    }
    fn surface_element(&self) -> Option<AnyElement>;
    fn uses_native_underlay(&self) -> bool {
        false
    }
    fn sync_native_underlay_visible(&mut self, _visible: bool) {}

    fn sync_presentation_visible(&mut self, _visible: bool, _cx: &mut App) {}
    fn open_surface(
        &mut self,
        request: SurfaceOpenRequest<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> SurfaceOpenOutcome;
    fn detach_surface(&mut self);
    fn build_outcome(&self) -> WebViewBuildOutcome;

    fn play(&mut self, cx: &mut App);
    fn pause(&mut self, cx: &mut App);
    fn retry(&mut self, cx: &mut App);
    fn seek(&mut self, secs: f64, mode: SeekMode, cx: &mut App);
    fn set_repeat_file(&mut self, _enabled: bool, _cx: &mut App) {}
    fn frame_step(&mut self, _direction: FrameStepDirection, _cx: &mut App) {}
    fn set_volume(&mut self, volume: f32, cx: &mut App);
    fn toggle_mute(&mut self, cx: &mut App);
    fn set_audio_device(&mut self, _selection: &AudioOutputDeviceSelection, _cx: &mut App) {}
    fn set_volume_ceiling(&mut self, _percent: u32, _cx: &mut App) {}
    fn set_replay_gain(&mut self, _mode: ReplayGainMode, _cx: &mut App) {}
    fn set_audio_channels(&mut self, _layout: AudioChannelLayout, _cx: &mut App) {}
    fn set_audio_passthrough(&mut self, _mode: AudioPassthrough, _cx: &mut App) {}
    fn set_audio_delay(&mut self, _secs: f64, _cx: &mut App) {}
    fn load_external_audio(&mut self, _path: &str, _cx: &mut App) {}
    fn set_audio_effects(&mut self, _effects: &AudioEffects, _cx: &mut App) {}
    fn set_subtitles(&mut self, enabled: bool, cx: &mut App);
    fn set_subtitle_offset(&mut self, secs: f64, cx: &mut App);
    fn set_subtitle_size(&mut self, percent: u32, cx: &mut App);
    fn set_subtitle_style(&mut self, _style: &SubtitleStyle, _cx: &mut App) {}
    fn set_video_adjustments(&mut self, _adjustments: &VideoAdjustments, _cx: &mut App) {}
    fn set_subtitle_source(&mut self, _url: Option<&str>, _enabled: bool, _cx: &mut App) {}
    fn set_speed(&mut self, speed: f32, cx: &mut App);
    fn select_track(&mut self, selection: TrackSelection, cx: &mut App);
    fn apply_loop(&mut self, action: PlayerLoopAction, cx: &mut App);
    fn apply_prefs(&mut self, prefs: &PlayerPrefsApply, cx: &mut App);
    fn resume_playback(&mut self, position_secs: f64, cx: &mut App);
    fn set_video_crop(&mut self, _crop: Option<VideoCropInsets>, _cx: &mut App) {}
    fn set_seek_preview(&mut self, _preview: Option<SeekPreview>, _cx: &mut App) {}
    fn set_controls_inset(&mut self, _inset_px: f32, _cx: &mut App) {}
    fn set_menu(&mut self, _json: Option<&str>, _cx: &mut App) {}
    fn capture(&mut self, _action: CaptureAction) -> Option<CapturePending> {
        None
    }

    fn request_state(&mut self, cx: &mut App) -> Option<PlayerStatePoll>;
    fn decode_state(&mut self, request: PlayerStateDecodeRequest) -> PlayerStateDecode {
        if !request.session_current {
            return PlayerStateDecode::StaleSession;
        }
        let snapshot = match request.response {
            PlayerStateResponse::Poll(payload) => parse_state_payload(payload.as_ref()),
            #[cfg(any(test, feature = "vistora-tests"))]
            PlayerStateResponse::Snapshot(snapshot) => *snapshot,
        };
        self.progressive_mut()
            .map_snapshot(&snapshot)
            .map_or(PlayerStateDecode::StaleProgressive, |snapshot| {
                PlayerStateDecode::Snapshot(Box::new(snapshot))
            })
    }

    fn take_ipc_commands(&mut self) -> Option<IpcCommands>;
    fn ipc_command(&self, body: &str) -> Option<PlayerCommand> {
        ipc_player_command(body)
    }

    fn progressive(&self) -> &ProgressiveState;
    fn progressive_mut(&mut self) -> &mut ProgressiveState;
    fn install_progressive_stream(&mut self, session: ProgressiveSession) {
        self.progressive_mut().install_stream(session);
    }
    fn install_progressive_timeline(&mut self, timeline: ProgressiveTimeline) {
        self.progressive_mut().install_timeline(timeline);
    }
    fn cleanup_progressive(&mut self) {
        self.progressive_mut().cleanup();
    }
    fn shutdown_progressive_stream(&mut self) {
        self.progressive_mut().shutdown_stream();
    }
    fn finish_progressive_at_end(&mut self) {
        self.progressive_mut().finish_at_end();
    }
    fn plan_progressive_seek(&mut self, target_secs: f64) -> Option<ProgressiveSeekPlan> {
        self.progressive_mut().plan_seek(target_secs)
    }
    fn progressive_at_end(&self) -> bool {
        self.progressive().at_end()
    }
    fn has_progressive_timeline(&self) -> bool {
        self.progressive().has_timeline()
    }
    fn progressive_awaiting_media(&self) -> bool {
        self.progressive().awaiting_media()
    }
    fn progressive_seek_is_current(&self, seek_generation: u64) -> bool {
        self.progressive().seek_is_current(seek_generation)
    }
    #[cfg(any(test, feature = "vistora-tests"))]
    fn progressive_seek_generation(&self) -> Option<u64> {
        self.progressive().seek_generation()
    }
    fn load_progressive_source(&mut self, source: ProgressiveSourceLoad<'_>, cx: &mut App);
    #[cfg(test)]
    fn test_progressive_input(&self) -> Option<RemuxInput> {
        self.progressive().test_input()
    }

    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_install_ipc_commands(&mut self, commands: IpcCommands);
    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_ipc_commands_present(&self) -> bool;
    #[cfg(test)]
    fn test_set_capabilities(&mut self, _capabilities: BackendCapabilities) {}
    #[cfg(all(test, feature = "vistora-tests"))]
    fn test_push_capture_outcome(&mut self, _outcome: CaptureOutcome) {}
    #[cfg(all(test, feature = "vistora-tests"))]
    fn test_capture_actions(&self) -> Vec<CaptureAction> {
        Vec::new()
    }
    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_install_progressive_stream(&mut self, session: ProgressiveSession) {
        self.progressive_mut().install_stream(session);
    }
    #[cfg(feature = "vistora-tests")]
    fn test_install_progressive_timeline(&mut self, timeline: ProgressiveTimeline) {
        self.progressive_mut().install_timeline(timeline);
    }
    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_progressive_stream_live(&self) -> bool {
        self.progressive().test_stream_live()
    }
    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_progressive_timeline_present(&self) -> bool {
        self.progressive().test_timeline_present()
    }
    #[cfg(all(test, feature = "vistora-tests"))]
    fn test_set_progressive_seek_generation(&mut self, generation: u64) {
        self.progressive_mut().test_set_seek_generation(generation);
    }
    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_set_build_outcome(&mut self, outcome: WebViewBuildOutcome);

    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_last_seek_preview(&self) -> Option<SeekPreview> {
        None
    }
    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_last_controls_inset(&self) -> Option<f32> {
        None
    }
    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_last_menu_script(&self) -> Option<String> {
        None
    }
    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_last_subtitle_source(&self) -> Option<(Option<String>, bool)> {
        None
    }
}
