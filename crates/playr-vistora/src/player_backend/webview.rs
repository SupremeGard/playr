mod scripts;

use std::sync::mpsc;

use gpui_kit::{AnyElement, App, AppContext as _, Entity, IntoElement as _, Window};

use super::super::services::diagnostics_service::WebViewBuildOutcome;
#[cfg(test)]
use super::super::services::remux_service::RemuxInput;
use super::super::services::remux_service::progressive::{
    ProgressiveSeekPlan, ProgressiveSession, ProgressiveTimeline,
};
use super::{
    PlayerBackend, PlayerLoopAction, PlayerPrefsApply, PlayerStateDecode, PlayerStateDecodeRequest,
    PlayerStatePayload, PlayerStatePoll, PlayerStateResponse, ProgressiveSourceLoad,
    ProgressiveState, SurfaceOpenOutcome, SurfaceOpenRequest, parse_state_payload,
};

#[derive(Debug)]
pub(crate) struct IpcCommands {
    receiver: gpui_kit::base::async_util::Receiver<String>,
}

impl IpcCommands {
    pub(crate) const fn new(receiver: gpui_kit::base::async_util::Receiver<String>) -> Self {
        Self { receiver }
    }

    pub(crate) async fn recv(&self) -> Option<String> {
        self.receiver.recv().await.ok()
    }
}

#[derive(Debug)]
pub(crate) struct WebViewBackend {
    webview: Option<Entity<gpui_webview::WebView>>,
    ipc_commands: Option<IpcCommands>,
    build_outcome: WebViewBuildOutcome,
    progressive: ProgressiveState,
}

impl WebViewBackend {
    pub(crate) const fn new() -> Self {
        Self {
            webview: None,
            ipc_commands: None,
            build_outcome: WebViewBuildOutcome::NotAttempted,
            progressive: ProgressiveState::new(),
        }
    }

    fn evaluate(&mut self, script: scripts::BridgeScript, cx: &mut App) {
        let Some(webview) = &self.webview else {
            return;
        };
        let js = script.render();
        webview.update(cx, |view, _| {
            let _ = view.raw().evaluate_script(&js);
        });
    }
}

impl Default for WebViewBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl PlayerBackend for WebViewBackend {
    fn is_mounted(&self) -> bool {
        self.webview.is_some()
    }

    fn surface_element(&self) -> Option<AnyElement> {
        self.webview
            .as_ref()
            .map(|webview| webview.clone().into_any_element())
    }

    fn open_surface(
        &mut self,
        request: SurfaceOpenRequest<'_>,
        window: &mut Window,
        cx: &mut App,
    ) -> SurfaceOpenOutcome {
        let url = match request.source.html_page_url() {
            Ok(url) => url,
            Err(error) => {
                tracing::error!("embedded WebView source mismatch: {error}");
                self.build_outcome = WebViewBuildOutcome::Failed(error.clone());
                return SurfaceOpenOutcome::Failed { error };
            }
        };
        if let Some(existing) = &self.webview {
            existing.update(cx, |view, _| {
                view.load_url(url);
            });
            return SurfaceOpenOutcome::Loaded;
        }
        let (ipc_tx, ipc_rx) = gpui_kit::base::async_util::unbounded::<String>();
        let builder = wry::WebViewBuilder::new()
            .with_autoplay(true)
            .with_url(url)
            .with_ipc_handler(move |request| {
                tracing::info!("ipc message={:?}", request.body());
                let _ = ipc_tx.try_send(request.body().clone());
            });
        match gpui_webview::WebView::build(builder, window, cx) {
            Ok(webview) => {
                tracing::info!("embedded WebView ready");
                self.webview = Some(cx.new(|_| webview));
                self.ipc_commands = Some(IpcCommands::new(ipc_rx));
                self.build_outcome = WebViewBuildOutcome::BuiltOk;
                SurfaceOpenOutcome::Built
            }
            Err(error) => {
                let error = error.to_string();
                tracing::error!("embedded WebView build failed: {error}");
                self.build_outcome = WebViewBuildOutcome::Failed(error.clone());
                SurfaceOpenOutcome::Failed { error }
            }
        }
    }

    fn detach_surface(&mut self) {
        self.webview = None;
        self.ipc_commands = None;
    }

    fn build_outcome(&self) -> WebViewBuildOutcome {
        self.build_outcome.clone()
    }

    fn play(&mut self, cx: &mut App) {
        self.evaluate(scripts::BridgeScript::Play, cx);
    }

    fn pause(&mut self, cx: &mut App) {
        self.evaluate(scripts::BridgeScript::Pause, cx);
    }

    fn retry(&mut self, cx: &mut App) {
        self.evaluate(scripts::BridgeScript::Play, cx);
    }

    fn seek(&mut self, secs: f64, cx: &mut App) {
        self.evaluate(scripts::BridgeScript::Seek(secs), cx);
    }

    fn set_volume(&mut self, volume: f32, cx: &mut App) {
        self.evaluate(scripts::BridgeScript::SetVolume(volume), cx);
    }

    fn toggle_mute(&mut self, cx: &mut App) {
        self.evaluate(scripts::BridgeScript::ToggleMute, cx);
    }

    fn set_subtitles(&mut self, enabled: bool, cx: &mut App) {
        self.evaluate(scripts::BridgeScript::SetSubtitles(enabled), cx);
    }

    fn set_subtitle_offset(&mut self, secs: f64, cx: &mut App) {
        self.evaluate(scripts::BridgeScript::SetSubtitleOffset(secs), cx);
    }

    fn set_subtitle_size(&mut self, percent: u32, cx: &mut App) {
        self.evaluate(scripts::BridgeScript::SetSubtitleSize(percent), cx);
    }

    fn set_speed(&mut self, speed: f32, cx: &mut App) {
        self.evaluate(scripts::BridgeScript::SetSpeed(speed), cx);
    }

    fn select_audio_track(&mut self, index: usize, cx: &mut App) {
        self.evaluate(scripts::BridgeScript::SelectAudioTrack(index), cx);
    }

    fn apply_loop(&mut self, action: PlayerLoopAction, cx: &mut App) {
        self.evaluate(scripts::loop_script(action), cx);
    }

    fn apply_prefs(&mut self, prefs: &PlayerPrefsApply, cx: &mut App) {
        for script in scripts::prefs_apply_scripts(prefs) {
            self.evaluate(script, cx);
        }
    }

    fn set_viewport_fill(&mut self, height: u32, cx: &mut App) {
        self.evaluate(scripts::BridgeScript::SetViewportFill(height), cx);
    }

    fn resume_playback(&mut self, position_secs: f64, cx: &mut App) {
        for script in scripts::resume_playback_scripts(position_secs) {
            self.evaluate(script, cx);
        }
    }

    fn request_state(&mut self, fill: u32, cx: &mut App) -> Option<PlayerStatePoll> {
        let webview = self.webview.clone()?;
        let (tx, rx) = mpsc::channel::<PlayerStatePayload>();
        let script = scripts::BridgeScript::PollState { fill }.render();
        webview.update(cx, |view, _| {
            let _ = view
                .raw()
                .evaluate_script_with_callback(&script, move |json| {
                    let _ = tx.send(PlayerStatePayload::new(json));
                });
        });
        Some(PlayerStatePoll::new(rx))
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
        self.ipc_commands.take()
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

    fn load_progressive_source(&mut self, source: ProgressiveSourceLoad<'_>, cx: &mut App) {
        self.evaluate(
            scripts::load_source_script(source.url, source.autoplay, source.source_token),
            cx,
        );
    }

    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_install_ipc_commands(&mut self, commands: IpcCommands) {
        self.ipc_commands = Some(commands);
    }

    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_ipc_commands_present(&self) -> bool {
        self.ipc_commands.is_some()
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
