mod egl_video;
mod ffi;
mod gpu_texture;
mod render;
mod session;
mod surface;
#[cfg(test)]
mod tests;
mod wayland_video;

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::Duration;

use gpui_kit::{AnyElement, App, AppContext as _, Entity, IntoElement as _, Window};

use super::super::services::diagnostics_service::WebViewBuildOutcome;
#[cfg(test)]
use super::super::services::remux_service::RemuxInput;
use super::super::services::remux_service::progressive::{
    ProgressiveSeekPlan, ProgressiveSession, ProgressiveTimeline,
};
use super::{
    GpuPresentationPlan, IpcCommands, PlayerBackend, PlayerLoopAction, PlayerPrefsApply,
    PlayerStateDecode, PlayerStateDecodeRequest, PlayerStatePayload, PlayerStatePoll,
    PlayerStateResponse, PresentationMode, ProgressiveSourceLoad, ProgressiveState, SurfaceKind,
    SurfaceOpenOutcome, SurfaceOpenRequest, parse_state_payload, plan_gpu_presentation,
};
use render::{FrameMailbox, GpuFrameGate, RenderBackend, frame_signal_channel};
use session::{
    FatalSlot, NativeCommand, NativeFailure, NativeSource, SessionConfig, SessionHandle,
};
use surface::{NativeSurface, NativeTexture};
use wayland_video::WaylandVideoSurface;

const RENDER_STARTUP_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) struct NativeBackend {
    surface: Option<Entity<NativeSurface>>,
    session: Option<SessionHandle>,
    gpu_surface: Option<Rc<WaylandVideoSurface>>,
    presentation: PresentationMode,
    progressive: ProgressiveState,
    build_outcome: WebViewBuildOutcome,
    subtitle_url: Option<String>,
    source_token: u64,
}

impl std::fmt::Debug for NativeBackend {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NativeBackend")
            .field("mounted", &self.surface.is_some())
            .field("presentation", &self.presentation)
            .field("wayland_gpu", &self.gpu_surface.is_some())
            .finish_non_exhaustive()
    }
}

impl NativeBackend {
    pub(crate) const fn new(presentation: PresentationMode) -> Self {
        Self {
            surface: None,
            session: None,
            gpu_surface: None,
            presentation,
            progressive: ProgressiveState::new(),
            build_outcome: WebViewBuildOutcome::NotAttempted,
            subtitle_url: None,
            source_token: 0,
        }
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
        let wayland_window = wayland_video::window_is_wayland(window);
        match plan_gpu_presentation(self.presentation, wayland_window) {
            GpuPresentationPlan::Attempt => {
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

    fn open_wayland_gpu(
        &mut self,
        url: &str,
        subtitle_url: Option<&str>,
        window: &mut Window,
        cx: &mut App,
    ) -> Result<(), String> {
        let gpu_surface = Rc::new(WaylandVideoSurface::connect(window)?);
        let fatal = Arc::new(FatalSlot::new());
        let (signal_tx, signal_rx) = frame_signal_channel();
        let presented = Arc::new(AtomicBool::new(false));
        let gate = GpuFrameGate::new(Arc::clone(&presented), signal_tx);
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
            },
            fatal: Arc::clone(&fatal),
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
                surface_gpu,
                Arc::clone(&presented),
                signal_rx,
                surface_fatal,
            )
        });
        self.gpu_surface = Some(gpu_surface);
        self.surface = Some(surface);
        self.session = Some(session);
        self.subtitle_url = subtitle_url.map(str::to_string);
        self.source_token = 0;
        self.build_outcome = WebViewBuildOutcome::BuiltOk;
        tracing::info!("native video presentation: wayland-gpu (hwdec=auto-safe)");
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
        let texture = match NativeTexture::new(window) {
            Ok(texture) => texture,
            Err(error) => {
                let error = format!("could not create native video texture: {error}");
                tracing::error!("{error}");
                self.build_outcome = WebViewBuildOutcome::Failed(error.clone());
                return SurfaceOpenOutcome::Failed { error };
            }
        };
        let mailbox = Arc::new(FrameMailbox::new());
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
            },
            fatal: Arc::clone(&fatal),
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

    fn request_state_poll(&mut self, _fill: u32) -> Option<PlayerStatePoll> {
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

    fn surface_element(&self) -> Option<AnyElement> {
        self.surface
            .as_ref()
            .map(|surface| surface.clone().into_any_element())
    }

    fn uses_native_underlay(&self) -> bool {
        self.gpu_surface.is_some()
    }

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
        if let Some(surface) = &self.gpu_surface {
            surface.set_visible(false);
        }
        self.surface = None;
        self.gpu_surface = None;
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

    fn seek(&mut self, secs: f64, _cx: &mut App) {
        self.send_command(NativeCommand::Seek(secs));
    }

    fn set_volume(&mut self, volume: f32, _cx: &mut App) {
        self.send_command(NativeCommand::SetVolume(volume));
    }

    fn toggle_mute(&mut self, _cx: &mut App) {
        self.send_command(NativeCommand::ToggleMute);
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

    fn set_speed(&mut self, speed: f32, _cx: &mut App) {
        self.send_command(NativeCommand::SetSpeed(speed));
    }

    fn select_audio_track(&mut self, index: usize, _cx: &mut App) {
        self.send_command(NativeCommand::SelectAudioTrack(index));
    }

    fn apply_loop(&mut self, action: PlayerLoopAction, _cx: &mut App) {
        self.send_command(NativeCommand::ApplyLoop(action));
    }

    fn apply_prefs(&mut self, prefs: &PlayerPrefsApply, _cx: &mut App) {
        self.send_command(NativeCommand::ApplyPrefs(*prefs));
    }

    fn set_viewport_fill(&mut self, _height: u32, _cx: &mut App) {}

    fn resume_playback(&mut self, position_secs: f64, _cx: &mut App) {
        self.send_command(NativeCommand::Seek(position_secs));
        self.send_command(NativeCommand::SetPause(false));
    }

    fn request_state(&mut self, fill: u32, _cx: &mut App) -> Option<PlayerStatePoll> {
        self.request_state_poll(fill)
    }

    fn decode_state(&mut self, request: PlayerStateDecodeRequest) -> PlayerStateDecode {
        if !request.session_current {
            return PlayerStateDecode::StaleSession;
        }
        let snapshot = match request.response {
            PlayerStateResponse::Poll(payload) => parse_state_payload(payload.as_ref()),
            #[cfg(any(test, feature = "vistora-tests"))]
            PlayerStateResponse::Snapshot(snapshot) => *snapshot,
        };
        self.progressive
            .map_snapshot(&snapshot)
            .map_or(PlayerStateDecode::StaleProgressive, |snapshot| {
                PlayerStateDecode::Snapshot(Box::new(snapshot))
            })
    }

    fn take_ipc_commands(&mut self) -> Option<IpcCommands> {
        None
    }

    fn install_progressive_stream(&mut self, session: ProgressiveSession) {
        self.progressive.install_stream(session);
    }

    fn install_progressive_timeline(&mut self, timeline: ProgressiveTimeline) {
        self.progressive.install_timeline(timeline);
    }

    fn cleanup_progressive(&mut self) {
        self.progressive.cleanup();
    }

    fn shutdown_progressive_stream(&mut self) {
        self.progressive.shutdown_stream();
    }

    fn finish_progressive_at_end(&mut self) {
        self.progressive.finish_at_end();
    }

    fn plan_progressive_seek(&mut self, target_secs: f64) -> Option<ProgressiveSeekPlan> {
        self.progressive.plan_seek(target_secs)
    }

    fn progressive_at_end(&self) -> bool {
        self.progressive.at_end()
    }

    fn has_progressive_timeline(&self) -> bool {
        self.progressive.has_timeline()
    }

    fn progressive_awaiting_media(&self) -> bool {
        self.progressive.awaiting_media()
    }

    fn progressive_seek_is_current(&self, seek_generation: u64) -> bool {
        self.progressive.seek_is_current(seek_generation)
    }

    #[cfg(any(test, feature = "vistora-tests"))]
    fn progressive_seek_generation(&self) -> Option<u64> {
        self.progressive.seek_generation()
    }

    fn load_progressive_source(&mut self, source: ProgressiveSourceLoad<'_>, _cx: &mut App) {
        self.source_token = source.source_token;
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
    fn test_install_progressive_stream(&mut self, session: ProgressiveSession) {
        self.progressive.install_stream(session);
    }

    #[cfg(feature = "vistora-tests")]
    fn test_install_progressive_timeline(&mut self, timeline: ProgressiveTimeline) {
        self.progressive.install_timeline(timeline);
    }

    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_progressive_stream_live(&self) -> bool {
        self.progressive.test_stream_live()
    }

    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_progressive_timeline_present(&self) -> bool {
        self.progressive.test_timeline_present()
    }

    #[cfg(all(test, feature = "vistora-tests"))]
    fn test_set_progressive_seek_generation(&mut self, generation: u64) {
        self.progressive.test_set_seek_generation(generation);
    }

    #[cfg(test)]
    fn test_progressive_input(&self) -> Option<RemuxInput> {
        self.progressive.test_input()
    }

    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_set_build_outcome(&mut self, outcome: WebViewBuildOutcome) {
        self.build_outcome = outcome;
    }
}
