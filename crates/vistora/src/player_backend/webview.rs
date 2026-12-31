mod scripts;

use std::sync::mpsc;

use gpui_kit::{AnyElement, App, AppContext as _, Entity, IntoElement as _, Window};

use super::super::services::diagnostics_service::WebViewBuildOutcome;
use super::super::services::remux_service::progressive::VideoCropInsets;
#[cfg(all(test, feature = "vistora-tests"))]
use super::CaptureOutcome;
use super::{
    BackendCapabilities, CaptureAction, CapturePending, PlayerBackend, PlayerLoopAction,
    PlayerPrefsApply, PlayerStatePayload, PlayerStatePoll, ProgressiveSourceLoad, ProgressiveState,
    SeekPreview, SurfaceOpenOutcome, SurfaceOpenRequest, TrackSelection,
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

#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum MenuSync {
    #[default]
    Unsynced,
    Closed,
    Open(String),
}

impl MenuSync {
    const fn payload(&self) -> Option<&str> {
        match self {
            Self::Open(json) => Some(json.as_str()),
            Self::Unsynced | Self::Closed => None,
        }
    }
}

#[derive(Debug)]
pub(crate) struct WebViewBackend {
    webview: Option<Entity<gpui_webview::WebView>>,
    ipc_commands: Option<IpcCommands>,
    build_outcome: WebViewBuildOutcome,
    progressive: ProgressiveState,
    video_crop: Option<VideoCropInsets>,
    seek_preview: Option<SeekPreview>,
    controls_inset: Option<f32>,
    menu_sync: MenuSync,
    menu_anchor_center: Option<f32>,
    presentation_visible: Option<bool>,
    #[cfg(test)]
    capabilities_override: Option<BackendCapabilities>,
    #[cfg(all(test, feature = "vistora-tests"))]
    capture_outcomes: std::collections::VecDeque<CaptureOutcome>,
    #[cfg(all(test, feature = "vistora-tests"))]
    capture_actions: Vec<CaptureAction>,
    #[cfg(any(test, feature = "vistora-tests"))]
    last_subtitle_source: Option<(Option<String>, bool)>,
}

impl WebViewBackend {
    pub(crate) const fn new() -> Self {
        Self {
            webview: None,
            ipc_commands: None,
            build_outcome: WebViewBuildOutcome::NotAttempted,
            progressive: ProgressiveState::new(),
            video_crop: None,
            seek_preview: None,
            controls_inset: None,
            menu_sync: MenuSync::Unsynced,
            menu_anchor_center: None,
            presentation_visible: None,
            #[cfg(test)]
            capabilities_override: None,
            #[cfg(all(test, feature = "vistora-tests"))]
            capture_outcomes: std::collections::VecDeque::new(),
            #[cfg(all(test, feature = "vistora-tests"))]
            capture_actions: Vec::new(),
            #[cfg(any(test, feature = "vistora-tests"))]
            last_subtitle_source: None,
        }
    }

    #[cfg(all(test, feature = "vistora-tests"))]
    fn capture_stub(&mut self, action: CaptureAction) -> Option<CapturePending> {
        self.capture_actions.push(action);
        let outcome = self.capture_outcomes.pop_front()?;
        let (sender, receiver) = gpui_kit::base::async_util::unbounded();
        sender
            .try_send(outcome)
            .expect("fresh unbounded capture receiver accepts one outcome");
        Some(receiver)
    }

    #[cfg(not(all(test, feature = "vistora-tests")))]
    fn capture_stub(_action: CaptureAction) -> Option<CapturePending> {
        None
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

    fn reset_synced_bridge_state(&mut self) {
        self.seek_preview = None;
        self.controls_inset = None;
        self.menu_sync = MenuSync::Unsynced;
        self.menu_anchor_center = None;
        self.presentation_visible = None;
    }

    fn update_menu_cache(&mut self, json: Option<&str>) -> Option<scripts::BridgeScript> {
        let next = json
            .map(str::trim)
            .filter(|json| !json.is_empty())
            .map_or(MenuSync::Closed, |json| MenuSync::Open(json.to_string()));
        if self.menu_sync == next {
            return None;
        }
        let script = scripts::BridgeScript::SetMenu {
            json: next.payload().map(str::to_string),
        };
        self.menu_sync = next;
        Some(script)
    }

    #[cfg(all(test, feature = "vistora-tests"))]
    const fn test_menu_anchor_center(&self) -> Option<f32> {
        self.menu_anchor_center
    }

    #[cfg(any(test, feature = "vistora-tests"))]
    fn menu_last_script(&self) -> Option<String> {
        match &self.menu_sync {
            MenuSync::Unsynced => None,
            MenuSync::Closed => Some(scripts::BridgeScript::SetMenu { json: None }.render()),
            MenuSync::Open(json) => Some(
                scripts::BridgeScript::SetMenu {
                    json: Some(json.clone()),
                }
                .render(),
            ),
        }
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

    fn capabilities(&self) -> BackendCapabilities {
        #[cfg(test)]
        if let Some(capabilities) = self.capabilities_override {
            return capabilities;
        }
        BackendCapabilities::webview()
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
        self.reset_synced_bridge_state();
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
        self.video_crop = None;
        self.reset_synced_bridge_state();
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

    fn seek(&mut self, secs: f64, _mode: super::SeekMode, cx: &mut App) {
        self.evaluate(scripts::BridgeScript::Seek(secs), cx);
    }

    fn set_volume(&mut self, volume: f32, cx: &mut App) {
        self.evaluate(scripts::BridgeScript::SetVolume(volume), cx);
    }

    fn toggle_mute(&mut self, cx: &mut App) {
        self.evaluate(scripts::BridgeScript::ToggleMute, cx);
    }

    fn set_audio_device(&mut self, _selection: &super::AudioOutputDeviceSelection, _cx: &mut App) {
        tracing::debug!("WebView backend does not support audio output device selection");
    }

    fn set_volume_ceiling(&mut self, _percent: u32, _cx: &mut App) {
        tracing::debug!("WebView backend does not support volume ceilings above 100%");
    }

    fn set_replay_gain(&mut self, _mode: super::ReplayGainMode, _cx: &mut App) {
        tracing::debug!("WebView backend does not support ReplayGain");
    }

    fn set_audio_channels(&mut self, _layout: super::AudioChannelLayout, _cx: &mut App) {
        tracing::debug!("WebView backend does not support audio channel layouts");
    }

    fn set_audio_passthrough(&mut self, _mode: super::AudioPassthrough, _cx: &mut App) {
        tracing::debug!("WebView backend does not support audio passthrough");
    }

    fn set_audio_delay(&mut self, _secs: f64, _cx: &mut App) {
        tracing::debug!("WebView backend does not support audio delay");
    }

    fn load_external_audio(&mut self, _path: &str, _cx: &mut App) {
        tracing::debug!("WebView backend does not support external audio files");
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

    fn set_subtitle_source(&mut self, url: Option<&str>, enabled: bool, cx: &mut App) {
        #[cfg(any(test, feature = "vistora-tests"))]
        {
            self.last_subtitle_source = Some((url.map(str::to_string), enabled));
        }
        self.evaluate(
            scripts::BridgeScript::SetSubtitleSource {
                url: url.map(str::to_string),
                enabled,
            },
            cx,
        );
    }

    fn set_speed(&mut self, speed: f32, cx: &mut App) {
        self.evaluate(scripts::BridgeScript::SetSpeed(speed), cx);
    }

    fn select_track(&mut self, selection: TrackSelection, cx: &mut App) {
        if let TrackSelection::Audio { index } = selection {
            self.evaluate(scripts::BridgeScript::SelectAudioTrack(index), cx);
            return;
        }
        tracing::debug!("WebView backend does not support this track selection: {selection:?}");
    }

    fn apply_loop(&mut self, action: PlayerLoopAction, cx: &mut App) {
        self.evaluate(scripts::loop_script(action), cx);
    }

    fn apply_prefs(&mut self, prefs: &PlayerPrefsApply, cx: &mut App) {
        for script in scripts::prefs_apply_scripts(prefs) {
            self.evaluate(script, cx);
        }
    }

    fn resume_playback(&mut self, position_secs: f64, cx: &mut App) {
        for script in scripts::resume_playback_scripts(position_secs) {
            self.evaluate(script, cx);
        }
    }

    fn set_video_crop(&mut self, crop: Option<VideoCropInsets>, cx: &mut App) {
        if self.video_crop == crop {
            return;
        }
        self.video_crop = crop;
        if self.webview.is_some() {
            self.evaluate(scripts::BridgeScript::SetVideoCrop(crop), cx);
        }
    }

    fn set_seek_preview(&mut self, preview: Option<SeekPreview>, cx: &mut App) {
        self.seek_preview.clone_from(&preview);
        if self.webview.is_some() {
            self.evaluate(scripts::BridgeScript::SeekPreview(preview), cx);
        }
    }

    fn set_controls_inset(&mut self, inset_px: f32, cx: &mut App) {
        let inset = scripts::normalize_controls_inset(inset_px);
        if self.controls_inset == Some(inset) {
            return;
        }
        self.controls_inset = Some(inset);
        if self.webview.is_some() {
            self.evaluate(scripts::BridgeScript::SetControlsInset(inset), cx);
        }
    }

    fn set_menu(&mut self, json: Option<&str>, cx: &mut App) {
        let Some(script) = self.update_menu_cache(json) else {
            return;
        };
        if self.webview.is_some() {
            self.evaluate(script, cx);
        }
    }

    fn set_menu_anchor(&mut self, center_px: Option<f32>, cx: &mut App) {
        let anchor = scripts::normalize_menu_anchor(center_px);
        if self.menu_anchor_center == anchor {
            return;
        }
        self.menu_anchor_center = anchor;
        if self.webview.is_some() {
            self.evaluate(scripts::BridgeScript::SetMenuAnchor(anchor), cx);
        }
    }

    fn request_state(&mut self, cx: &mut App) -> Option<PlayerStatePoll> {
        let webview = self.webview.clone()?;
        let (tx, rx) = mpsc::channel::<PlayerStatePayload>();
        let script = scripts::BridgeScript::PollState {
            crop: self.video_crop,
            controls_inset: self.controls_inset,
            menu: self.menu_sync.payload().map(str::to_string),
        }
        .render();
        webview.update(cx, |view, _| {
            let _ = view
                .raw()
                .evaluate_script_with_callback(&script, move |json| {
                    let _ = tx.send(PlayerStatePayload::new(json));
                });
        });
        Some(PlayerStatePoll::new(rx))
    }

    fn take_ipc_commands(&mut self) -> Option<IpcCommands> {
        self.ipc_commands.take()
    }

    fn sync_presentation_visible(&mut self, visible: bool, cx: &mut App) {
        if !should_sync_presentation_visibility(self.presentation_visible, visible) {
            return;
        }
        let Some(webview) = self.webview.clone() else {
            return;
        };
        let mut synced = self.presentation_visible;
        webview.update(cx, |view, _| {
            if view.visible() == visible || view.set_visible(visible).is_ok() {
                synced = Some(visible);
            }
        });
        self.presentation_visible = synced;
    }

    fn set_no_vpn_overlay(&mut self, visible: bool, cx: &mut App) {
        if self.webview.is_some() {
            self.evaluate(scripts::BridgeScript::SetNoVpnOverlay(visible), cx);
        }
    }

    fn progressive(&self) -> &ProgressiveState {
        &self.progressive
    }

    fn progressive_mut(&mut self) -> &mut ProgressiveState {
        &mut self.progressive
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
    fn test_set_build_outcome(&mut self, outcome: WebViewBuildOutcome) {
        self.build_outcome = outcome;
    }

    #[cfg(test)]
    fn test_set_capabilities(&mut self, capabilities: BackendCapabilities) {
        self.capabilities_override = Some(capabilities);
    }

    #[cfg(all(test, feature = "vistora-tests"))]
    fn test_push_capture_outcome(&mut self, outcome: CaptureOutcome) {
        self.capture_outcomes.push_back(outcome);
    }

    #[cfg(all(test, feature = "vistora-tests"))]
    fn test_capture_actions(&self) -> Vec<CaptureAction> {
        self.capture_actions.clone()
    }

    fn capture(&mut self, action: CaptureAction) -> Option<CapturePending> {
        #[cfg(all(test, feature = "vistora-tests"))]
        {
            self.capture_stub(action)
        }
        #[cfg(not(all(test, feature = "vistora-tests")))]
        {
            Self::capture_stub(action)
        }
    }

    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_last_seek_preview(&self) -> Option<SeekPreview> {
        self.seek_preview.clone()
    }

    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_last_controls_inset(&self) -> Option<f32> {
        self.controls_inset
    }

    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_last_menu_script(&self) -> Option<String> {
        self.menu_last_script()
    }

    #[cfg(any(test, feature = "vistora-tests"))]
    fn test_last_subtitle_source(&self) -> Option<(Option<String>, bool)> {
        self.last_subtitle_source.clone()
    }
}

#[must_use]
fn should_sync_presentation_visibility(cached: Option<bool>, requested: bool) -> bool {
    cached != Some(requested)
}

#[cfg(test)]
mod presentation_visibility_tests {
    use super::*;

    #[test]
    fn visibility_cache_skips_repeated_values_and_resets_with_surface_lifecycle() {
        assert!(should_sync_presentation_visibility(None, true));
        assert!(should_sync_presentation_visibility(None, false));
        assert!(!should_sync_presentation_visibility(Some(true), true));
        assert!(!should_sync_presentation_visibility(Some(false), false));
        assert!(should_sync_presentation_visibility(Some(true), false));
        assert!(should_sync_presentation_visibility(Some(false), true));

        let mut backend = WebViewBackend::new();
        assert_eq!(backend.presentation_visible, None);
        backend.presentation_visible = Some(true);
        backend.reset_synced_bridge_state();
        assert_eq!(backend.presentation_visible, None);

        backend.presentation_visible = Some(false);
        backend.detach_surface();
        assert_eq!(backend.presentation_visible, None);
    }
}

#[cfg(all(test, feature = "vistora-tests"))]
mod tests {
    use gpui_kit::TestAppContext;

    use super::*;

    #[test]
    fn controls_inset_normalizes_clamps_and_resets_on_detach() {
        let cx = TestAppContext::single();
        let mut backend = WebViewBackend::new();
        cx.update(|cx| {
            assert_eq!(backend.test_last_controls_inset(), None);
            backend.set_controls_inset(96.4, cx);
            assert_eq!(backend.test_last_controls_inset(), Some(96.0));
            backend.set_controls_inset(0.0, cx);
            assert_eq!(backend.test_last_controls_inset(), Some(0.0));
            backend.set_controls_inset(-12.0, cx);
            assert_eq!(
                backend.test_last_controls_inset(),
                Some(0.0),
                "negative inset clamps to zero"
            );
            backend.set_controls_inset(f32::NAN, cx);
            assert_eq!(
                backend.test_last_controls_inset(),
                Some(0.0),
                "non-finite inset clamps to zero"
            );
            backend.set_controls_inset(120.6, cx);
            assert_eq!(backend.test_last_controls_inset(), Some(121.0));
            backend.detach_surface();
            assert_eq!(
                backend.test_last_controls_inset(),
                None,
                "a fresh surface resends the current inset"
            );
        });
    }

    #[test]
    fn menu_anchor_normalizes_caches_and_resets_on_detach() {
        let cx = TestAppContext::single();
        let mut backend = WebViewBackend::new();
        cx.update(|cx| {
            assert_eq!(backend.test_menu_anchor_center(), None);
            backend.set_menu_anchor(Some(885.4), cx);
            assert_eq!(backend.test_menu_anchor_center(), Some(885.0));
            backend.set_menu_anchor(Some(-1.0), cx);
            assert_eq!(backend.test_menu_anchor_center(), None);
            backend.set_menu_anchor(Some(f32::NAN), cx);
            assert_eq!(backend.test_menu_anchor_center(), None);
            backend.set_menu_anchor(Some(320.2), cx);
            assert_eq!(backend.test_menu_anchor_center(), Some(320.0));
            backend.detach_surface();
            assert_eq!(backend.test_menu_anchor_center(), None);
        });
    }

    #[test]
    fn menu_cache_sends_only_changes_and_resets_with_the_surface() {
        let cx = TestAppContext::single();
        let mut backend = WebViewBackend::new();
        cx.update(|cx| {
            assert_eq!(backend.test_last_menu_script(), None);
            backend.set_menu(None, cx);
            assert_eq!(
                backend.test_last_menu_script().as_deref(),
                Some("window.__vistora?.setMenu(null)")
            );
            backend.set_menu(None, cx);
            assert_eq!(
                backend.update_menu_cache(None),
                None,
                "repeated closed state is cached"
            );

            let payload = r#"{"kind":"tracks","audio_label":"1/3"}"#;
            backend.set_menu(Some(payload), cx);
            assert_eq!(
                backend.test_last_menu_script().as_deref(),
                Some(r#"window.__vistora?.setMenu({"kind":"tracks","audio_label":"1/3"})"#)
            );
            assert_eq!(
                backend.update_menu_cache(Some(payload)),
                None,
                "unchanged menu payload is not re-evaluated"
            );
            assert_eq!(
                backend
                    .update_menu_cache(None)
                    .map(|script| script.render()),
                Some("window.__vistora?.setMenu(null)".to_string())
            );
            assert_eq!(backend.update_menu_cache(None), None);

            backend.detach_surface();
            assert_eq!(
                backend.test_last_menu_script(),
                None,
                "detaching forgets the last menu state"
            );
            assert!(
                backend.update_menu_cache(None).is_some(),
                "a fresh surface resends even the closed state"
            );
        });
    }
}
