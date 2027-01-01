mod audio_effects;
#[cfg(target_os = "linux")]
mod egl_video;
mod ffi;
mod gpu_texture;
mod library;
mod observed;
mod preview;
mod recording;
mod render;
mod rotation;
mod session;
mod sizing;
mod surface;
#[cfg(test)]
mod tests;
mod video_adjust;
#[cfg(target_os = "linux")]
mod wayland_video;

pub(crate) use preview::{PreviewDecodeRequest, PreviewWorker, PreviewWorkerOutput};

#[cfg(target_os = "linux")]
use std::rc::Rc;
use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::sync::atomic::AtomicU64;
use std::sync::mpsc;
#[cfg(target_os = "linux")]
use std::time::Duration;

use gpui_kit::{AnyElement, App, AppContext as _, Entity, IntoElement as _, Window};

use crate::state::player_ui_state::{
    AudioChannelLayout, AudioEffects, AudioOutputDeviceSelection, AudioPassthrough,
    FrameStepDirection, ReplayGainMode, SeekMode, SubtitleStyle, VideoAdjustments,
};

use super::super::services::diagnostics_service::WebViewBuildOutcome;
use super::{
    BackendCapabilities, CaptureAction, CapturePending, GpuPresentationPlan, IpcCommands,
    PlayerBackend, PlayerLoopAction, PlayerPrefsApply, PlayerStatePayload, PlayerStatePoll,
    PresentationMode, ProgressiveSourceLoad, ProgressiveState, SurfaceKind, SurfaceOpenOutcome,
    SurfaceOpenRequest, TrackSelection, plan_gpu_presentation,
};
#[cfg(target_os = "linux")]
use render::gpu_decode_mode;
pub(crate) use render::init_decode_override;
use render::{FrameMailbox, RenderBackend, frame_signal_channel, platform_decode_mode};
#[cfg(target_os = "linux")]
use render::{GpuFrameGate, RenderTarget, SourceFence};
use session::{
    FatalSlot, NativeCommand, NativeFailure, NativeSource, SessionConfig, SessionHandle,
};
use sizing::{FrameLayout, RenderTargetSize};
#[cfg(target_os = "linux")]
use surface::WaylandGpuSurfaceInit;
use surface::{NativeSurface, NativeTexture};
#[cfg(target_os = "linux")]
use wayland_video::WaylandVideoSurface;

#[cfg(target_os = "linux")]
const RENDER_STARTUP_TIMEOUT: Duration = Duration::from_secs(10);

fn initial_render_target(window: &Window) -> RenderTargetSize {
    let viewport = window.viewport_size();
    RenderTargetSize::from_logical_area_or_fallback(
        viewport.width.as_f32(),
        viewport.height.as_f32(),
        window.scale_factor(),
    )
}

fn initial_frame_layout(window: &Window) -> FrameLayout {
    FrameLayout::new(initial_render_target(window)).unwrap_or_default()
}

pub(crate) struct NativeBackend {
    surface: Option<Entity<NativeSurface>>,
    session: Option<SessionHandle>,
    #[cfg(target_os = "linux")]
    gpu_surface: Option<Rc<WaylandVideoSurface>>,
    presentation: PresentationMode,
    progressive: ProgressiveState,
    build_outcome: WebViewBuildOutcome,
    subtitle_url: Option<String>,
    source_token: u64,
    controls_inset_px: f32,
}

impl std::fmt::Debug for NativeBackend {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut debug = formatter.debug_struct("NativeBackend");
        debug
            .field("mounted", &self.surface.is_some())
            .field("presentation", &self.presentation);
        #[cfg(target_os = "linux")]
        debug.field("wayland_gpu", &self.gpu_surface.is_some());
        debug.finish_non_exhaustive()
    }
}

impl NativeBackend {
    pub(crate) const fn new(presentation: PresentationMode) -> Self {
        Self {
            surface: None,
            session: None,
            #[cfg(target_os = "linux")]
            gpu_surface: None,
            presentation,
            progressive: ProgressiveState::new(),
            build_outcome: WebViewBuildOutcome::NotAttempted,
            subtitle_url: None,
            source_token: 0,
            controls_inset_px: 0.0,
        }
    }

    pub(crate) fn try_new(presentation: PresentationMode) -> Result<Self, String> {
        mpv_library_available()?;
        Ok(Self::new(presentation))
    }

    fn send_command(&mut self, command: NativeCommand) -> bool {
        let Some(session) = self.session.as_ref() else {
            return false;
        };
        let sent = session.send(command);
        if !sent {
            tracing::debug!("native player session is not accepting commands");
        }
        sent
    }

    fn open_media(
        &mut self,
        url: &str,
        subtitle_url: Option<&str>,
        window: &mut Window,
        cx: &mut App,
    ) -> SurfaceOpenOutcome {
        if self.surface.is_some() {
            self.subtitle_url = subtitle_url.map(str::to_string);
            self.source_token = 0;
            self.reset_surface_for_source(cx);
            let source = NativeSource {
                url: url.to_string(),
                subtitle_url: self.subtitle_url.clone(),
                autoplay: false,
                source_token: 0,
            };
            if !self.send_command(NativeCommand::LoadSource(source)) {
                tracing::warn!("native reload command could not be delivered");
            }
            return SurfaceOpenOutcome::Loaded;
        }
        let wayland_window = {
            #[cfg(target_os = "linux")]
            {
                wayland_video::window_is_wayland(window)
            }
            #[cfg(not(target_os = "linux"))]
            {
                false
            }
        };
        match plan_gpu_presentation(self.presentation, wayland_window) {
            GpuPresentationPlan::Attempt => {
                #[cfg(target_os = "linux")]
                match self.open_wayland_gpu(url, subtitle_url, window, cx) {
                    Ok(()) => return SurfaceOpenOutcome::Built,
                    Err(error) => tracing::warn!(
                        %error,
                        "native Wayland GPU presentation unavailable; falling back to software renderer"
                    ),
                }
            }
            GpuPresentationPlan::Software { warn: true } => tracing::warn!(
                "PLAYR_VISTORA_PRESENTATION=gpu requested Wayland GPU presentation, but this window is not on Wayland; using software renderer"
            ),
            GpuPresentationPlan::Software { warn: false } => {}
        }
        self.open_software_media(url, subtitle_url, window, cx)
    }

    #[cfg(target_os = "linux")]
    fn open_wayland_gpu(
        &mut self,
        url: &str,
        subtitle_url: Option<&str>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(), String> {
        let target = Arc::new(RenderTarget::new(initial_render_target(window)));
        let gpu_surface = Rc::new(WaylandVideoSurface::connect(window, Arc::clone(&target))?);
        let decode_mode = gpu_decode_mode();
        let fatal = Arc::new(FatalSlot::new());
        let (signal_tx, signal_rx) = frame_signal_channel();
        let fence = Arc::new(SourceFence::new());
        let presented = Arc::new(AtomicU64::new(0));
        let gate = GpuFrameGate::new(Arc::clone(&presented), signal_tx, Arc::clone(&fence));
        let initial_source = NativeSource {
            url: url.to_string(),
            subtitle_url: subtitle_url.map(str::to_string),
            autoplay: false,
            source_token: 0,
        };
        let mut session = SessionHandle::spawn(SessionConfig {
            initial: initial_source,
            render: RenderBackend::WaylandGpu {
                surface: gpu_surface.render_target(),
                gate,
                target,
                fence: Arc::clone(&fence),
                decode_mode,
            },
            fatal: Arc::clone(&fatal),
            controls_inset_px: self.controls_inset_px,
        })?;
        if let Err(error) = session.wait_started(RENDER_STARTUP_TIMEOUT) {
            session.shutdown();
            return Err(error);
        }
        let surface_gpu = Rc::clone(&gpu_surface);
        let surface_fatal = Arc::clone(&fatal);
        let surface = cx.new(|cx| {
            NativeSurface::new_wayland_gpu(
                cx,
                WaylandGpuSurfaceInit {
                    surface: surface_gpu,
                    presented_epoch: presented,
                    fence,
                    signal: signal_rx,
                    failure: surface_fatal,
                },
            )
        });
        self.gpu_surface = Some(gpu_surface);
        self.surface = Some(surface);
        self.session = Some(session);
        self.subtitle_url = subtitle_url.map(str::to_string);
        self.source_token = 0;
        self.build_outcome = WebViewBuildOutcome::BuiltOk;
        tracing::info!(
            "native video presentation: wayland-gpu (hwdec={})",
            decode_mode.hwdec()
        );
        tracing::info!("native libmpv player surface ready");
        Ok(())
    }

    fn open_software_media(
        &mut self,
        url: &str,
        subtitle_url: Option<&str>,
        window: &mut Window,
        cx: &mut App,
    ) -> SurfaceOpenOutcome {
        let layout = initial_frame_layout(window);
        let texture = match NativeTexture::new(window, layout) {
            Ok(texture) => texture,
            Err(error) => {
                let error = format!("could not create native video texture: {error}");
                tracing::error!("{error}");
                self.build_outcome = WebViewBuildOutcome::Failed(error.clone());
                return SurfaceOpenOutcome::Failed { error };
            }
        };
        let mailbox = Arc::new(FrameMailbox::with_layout(layout));
        let (signal_tx, signal_rx) = frame_signal_channel();
        let fatal = Arc::new(FatalSlot::new());
        let initial_source = NativeSource {
            url: url.to_string(),
            subtitle_url: subtitle_url.map(str::to_string),
            autoplay: false,
            source_token: 0,
        };
        let session = match SessionHandle::spawn(SessionConfig {
            initial: initial_source,
            render: RenderBackend::Software {
                mailbox: Arc::clone(&mailbox),
                signal: signal_tx,
                decode_mode: platform_decode_mode(),
            },
            fatal: Arc::clone(&fatal),
            controls_inset_px: self.controls_inset_px,
        }) {
            Ok(session) => session,
            Err(error) => {
                texture.release();
                tracing::error!("native player session failed: {error}");
                self.build_outcome = WebViewBuildOutcome::Failed(error.clone());
                return SurfaceOpenOutcome::Failed { error };
            }
        };
        let surface = cx.new(|cx| NativeSurface::new(cx, texture, mailbox, signal_rx, fatal));
        self.surface = Some(surface);
        self.session = Some(session);
        self.subtitle_url = subtitle_url.map(str::to_string);
        self.source_token = 0;
        self.build_outcome = WebViewBuildOutcome::BuiltOk;
        tracing::info!("native video presentation: software");
        tracing::info!("native libmpv player surface ready");
        SurfaceOpenOutcome::Built
    }

    fn reset_surface_for_source(&mut self, cx: &mut App) {
        if let Some(surface) = self.surface.as_ref() {
            surface.update(cx, NativeSurface::reset_for_source);
        }
    }

    fn request_state_poll(&mut self) -> Option<PlayerStatePoll> {
        let session = self.session.as_ref()?;
        let (reply_tx, reply_rx) = mpsc::channel::<PlayerStatePayload>();
        if session.send(NativeCommand::RequestState { reply: reply_tx }) {
            return Some(PlayerStatePoll::new(reply_rx));
        }
        let failure = session
            .failure()
            .unwrap_or_else(|| NativeFailure::decoder_init("native player session ended"));
        let payload = failure.payload_json(self.source_token);
        let (tx, rx) = mpsc::channel::<PlayerStatePayload>();
        if tx.send(PlayerStatePayload::new(payload)).is_err() {
            return None;
        }
        Some(PlayerStatePoll::new(rx))
    }
}

impl Default for NativeBackend {
    fn default() -> Self {
        Self::new(PresentationMode::Auto)
    }
}

impl Drop for NativeBackend {
    fn drop(&mut self) {
        if let Some(session) = self.session.take() {
            session.shutdown();
        }
    }
}

impl PlayerBackend for NativeBackend {
    fn is_mounted(&self) -> bool {
        self.surface.is_some()
    }

    fn surface_kind(&self) -> SurfaceKind {
        SurfaceKind::DirectMedia
    }

    fn capabilities(&self) -> BackendCapabilities {
        BackendCapabilities::native()
    }

    fn surface_element(&self) -> Option<AnyElement> {
        self.surface
            .as_ref()
            .map(|surface| surface.clone().into_any_element())
    }

    #[cfg(target_os = "linux")]
    fn uses_native_underlay(&self) -> bool {
        self.gpu_surface.is_some()
    }

    #[cfg(target_os = "linux")]
    fn sync_native_underlay_visible(&mut self, visible: bool) {
        if let Some(surface) = &self.gpu_surface {
            surface.set_visible(visible);
        }
    }

    fn open_surface(
        &mut self,
        request: SurfaceOpenRequest<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> SurfaceOpenOutcome {
        let (url, subtitle_url) = match request.source.direct_media() {
            Ok(media) => media,
            Err(error) => {
                tracing::error!("native player source mismatch: {error}");
                self.build_outcome = WebViewBuildOutcome::Failed(error.clone());
                return SurfaceOpenOutcome::Failed { error };
            }
        };
        self.open_media(url, subtitle_url, window, cx)
    }

    fn detach_surface(&mut self) {
        if let Some(session) = self.session.take() {
            session.shutdown();
        }
        #[cfg(target_os = "linux")]
        if let Some(surface) = &self.gpu_surface {
            surface.set_visible(false);
        }
        #[cfg(target_os = "linux")]
        {
            self.gpu_surface = None;
        }
        self.surface = None;
        self.subtitle_url = None;
        self.source_token = 0;
    }

    fn build_outcome(&self) -> WebViewBuildOutcome {
        self.build_outcome.clone()
    }

    fn play(&mut self, _cx: &mut App) {
        self.send_command(NativeCommand::SetPause(false));
    }

    fn pause(&mut self, _cx: &mut App) {
        self.send_command(NativeCommand::SetPause(true));
    }

    fn retry(&mut self, _cx: &mut App) {
        self.send_command(NativeCommand::SetPause(false));
    }

    fn seek(&mut self, secs: f64, mode: SeekMode, _cx: &mut App) {
        self.send_command(NativeCommand::Seek { secs, mode });
    }

    fn set_repeat_file(&mut self, enabled: bool, _cx: &mut App) {
        self.send_command(NativeCommand::SetRepeatFile(enabled));
    }

    fn frame_step(&mut self, direction: FrameStepDirection, _cx: &mut App) {
        self.send_command(NativeCommand::FrameStep(direction));
    }

    fn set_volume(&mut self, volume: f32, _cx: &mut App) {
        self.send_command(NativeCommand::SetVolume(volume));
    }

    fn toggle_mute(&mut self, _cx: &mut App) {
        self.send_command(NativeCommand::ToggleMute);
    }

    fn set_audio_device(&mut self, selection: &AudioOutputDeviceSelection, _cx: &mut App) {
        self.send_command(NativeCommand::SetAudioDevice(selection.sanitized()));
    }

    fn set_volume_ceiling(&mut self, percent: u32, _cx: &mut App) {
        self.send_command(NativeCommand::SetVolumeCeiling(percent));
    }

    fn set_replay_gain(&mut self, mode: ReplayGainMode, _cx: &mut App) {
        self.send_command(NativeCommand::SetReplayGain(mode));
    }

    fn set_audio_channels(&mut self, layout: AudioChannelLayout, _cx: &mut App) {
        self.send_command(NativeCommand::SetAudioChannels(layout));
    }

    fn set_audio_passthrough(&mut self, mode: AudioPassthrough, _cx: &mut App) {
        self.send_command(NativeCommand::SetAudioPassthrough(mode));
    }

    fn set_audio_delay(&mut self, secs: f64, _cx: &mut App) {
        self.send_command(NativeCommand::SetAudioDelay(secs));
    }

    fn load_external_audio(&mut self, path: &str, _cx: &mut App) {
        self.send_command(NativeCommand::LoadExternalAudio(path.to_string()));
    }

    fn set_audio_effects(&mut self, effects: &AudioEffects, _cx: &mut App) {
        self.send_command(NativeCommand::SetAudioEffects(Box::new(
            effects.sanitized(),
        )));
    }

    fn set_subtitles(&mut self, enabled: bool, _cx: &mut App) {
        self.send_command(NativeCommand::SetSubtitles(enabled));
    }

    fn set_subtitle_offset(&mut self, secs: f64, _cx: &mut App) {
        self.send_command(NativeCommand::SetSubtitleOffset(secs));
    }

    fn set_subtitle_size(&mut self, percent: u32, _cx: &mut App) {
        self.send_command(NativeCommand::SetSubtitleSize(percent));
    }

    fn set_subtitle_style(&mut self, style: &SubtitleStyle, _cx: &mut App) {
        self.send_command(NativeCommand::SetSubtitleStyle(Box::new(style.sanitized())));
    }

    fn set_video_adjustments(&mut self, adjustments: &VideoAdjustments, _cx: &mut App) {
        self.send_command(NativeCommand::SetVideoAdjustments(Box::new(
            adjustments.sanitized(),
        )));
    }

    fn set_subtitle_source(&mut self, url: Option<&str>, enabled: bool, _cx: &mut App) {
        let url = url.map(str::to_string);
        self.subtitle_url.clone_from(&url);
        if !self.send_command(NativeCommand::SetSubtitleSource { url, enabled }) {
            tracing::warn!("native subtitle source command could not be delivered");
        }
    }

    fn set_speed(&mut self, speed: f32, _cx: &mut App) {
        self.send_command(NativeCommand::SetSpeed(speed));
    }

    fn select_track(&mut self, selection: TrackSelection, _cx: &mut App) {
        self.send_command(NativeCommand::SelectTrack(selection));
    }

    fn apply_loop(&mut self, action: PlayerLoopAction, _cx: &mut App) {
        self.send_command(NativeCommand::ApplyLoop(action));
    }

    fn apply_prefs(&mut self, prefs: &PlayerPrefsApply, _cx: &mut App) {
        self.send_command(NativeCommand::ApplyPrefs(Box::new(prefs.clone())));
    }

    fn set_controls_inset(&mut self, inset_px: f32, _cx: &mut App) {
        if (self.controls_inset_px - inset_px).abs() < 0.01 {
            return;
        }
        self.controls_inset_px = inset_px;
        self.send_command(NativeCommand::SetControlsInset(inset_px));
    }

    fn capture(&mut self, action: CaptureAction) -> Option<CapturePending> {
        let session = self.session.as_ref()?;
        let (reply, receiver) = gpui_kit::base::async_util::unbounded();
        session
            .send(NativeCommand::Capture { action, reply })
            .then_some(receiver)
    }

    fn resume_playback(&mut self, position_secs: f64, _cx: &mut App) {
        self.send_command(NativeCommand::Seek {
            secs: position_secs,
            mode: SeekMode::Exact,
        });
        self.send_command(NativeCommand::SetPause(false));
    }

    fn request_state(&mut self, _cx: &mut App) -> Option<PlayerStatePoll> {
        self.request_state_poll()
    }

    fn take_ipc_commands(&mut self) -> Option<IpcCommands> {
        None
    }

    fn progressive(&self) -> &ProgressiveState {
        &self.progressive
    }

    fn progressive_mut(&mut self) -> &mut ProgressiveState {
        &mut self.progressive
    }

    fn load_progressive_source(&mut self, source: ProgressiveSourceLoad<'_>, cx: &mut App) {
        self.source_token = source.source_token;
        self.reset_surface_for_source(cx);
        let load = NativeSource {
            url: source.url.to_string(),
            subtitle_url: self.subtitle_url.clone(),
            autoplay: source.autoplay,
            source_token: source.source_token,
        };
        if !self.send_command(NativeCommand::LoadSource(load)) {
            tracing::warn!("native progressive source load could not be delivered");
        }
    }

    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_install_ipc_commands(&mut self, _commands: IpcCommands) {}

    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_ipc_commands_present(&self) -> bool {
        false
    }

    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_set_build_outcome(&mut self, outcome: WebViewBuildOutcome) {
        self.build_outcome = outcome;
    }
}

pub(crate) fn mpv_library_available() -> Result<(), String> {
    library::MpvLibrary::availability()
}
