use std::time::Duration;

use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::app_helpers::mini_player_should_show;
use super::super::navigation::Page;
use super::super::pages::player::PlayerMenuTriggerBounds;
use super::super::player_backend::{
    MenuPresentation, PlayerPrefsApply, PlayerStateDecode, PlayerStateDecodeRequest,
    PlayerStatePollResult, PlayerStateResponse, TrackSelection,
};
use super::super::player_shell::{
    AudioSeed, ChromePhase, HOLD_SPEED, SnapshotTracker, serve_generation_is_current,
};
#[cfg(feature = "vistora-tests")]
use super::super::player_snapshot::PlayerSnapshot;

pub(crate) const PLAYER_POLL_ACTIVE_INTERVAL: Duration = Duration::from_millis(200);
pub(crate) const PLAYER_POLL_IDLE_INTERVAL: Duration = Duration::from_millis(700);
pub(crate) const PLAYER_POLL_MENU_INTERVAL: Duration = Duration::from_millis(100);
const POLL_RESPONSE_WAIT_SLICES: u8 = 35;
const POLL_RESPONSE_WAIT_SLICE: Duration = Duration::from_millis(20);

pub(crate) fn player_poll_interval(
    playing: bool,
    chrome_phase: ChromePhase,
    chrome_progress: f32,
    mini_player_visible: bool,
    menu_open: bool,
) -> Duration {
    if menu_open {
        return PLAYER_POLL_MENU_INTERVAL;
    }
    let active = playing
        && (chrome_phase != ChromePhase::Hidden || chrome_progress > 0.0 || mini_player_visible);
    if active {
        PLAYER_POLL_ACTIVE_INTERVAL
    } else {
        PLAYER_POLL_IDLE_INTERVAL
    }
}

pub(crate) fn menu_open_uses_fast_poll(
    active_menu_open: bool,
    menu_presentation: MenuPresentation,
) -> bool {
    active_menu_open && menu_presentation == MenuPresentation::WebViewHtml
}

pub(crate) fn player_menu_bridge_payload(
    page: Page,
    menu_presentation: MenuPresentation,
    active_menu_payload: Option<String>,
) -> Option<String> {
    (page == Page::Player && menu_presentation == MenuPresentation::WebViewHtml)
        .then_some(active_menu_payload)
        .flatten()
}

impl VistoraView {
    pub(crate) fn sync_player_controls_inset(&mut self, cx: &mut Context<Self>) {
        let inset_px = if self.page == Page::Player && self.player_ctl.ui.chrome_progress > 0.0 {
            self.player_chrome_bounds
                .get()
                .map_or(0.0, |bounds| f32::from(bounds.size.height).max(0.0))
        } else {
            0.0
        };
        self.player_ctl.backend.set_controls_inset(inset_px, cx);
    }

    pub(crate) fn sync_player_menu(&mut self, cx: &mut Context<Self>) {
        let menu_presentation = self.player_ctl.backend.capabilities().menu;
        if menu_presentation == MenuPresentation::GpuiPanel {
            return;
        }
        let anchor_center = if self.page == Page::Player {
            let menu = self.player_ctl.ui.active_menu;
            let bounds = cx.try_global::<PlayerMenuTriggerBounds>();
            menu.zip(bounds)
                .and_then(|(menu, bounds)| bounds.anchor_center_x(menu))
        } else {
            None
        };
        self.player_ctl.backend.set_menu_anchor(anchor_center, cx);
        let payload = if self.page == Page::Player {
            self.player_ctl.ui.active_menu_payload()
        } else {
            None
        };
        let payload = player_menu_bridge_payload(self.page, menu_presentation, payload);
        self.player_ctl.backend.set_menu(payload.as_deref(), cx);
        let no_vpn_overlay = self.page == Page::Player
            && self.player_ctl.player_fullscreen
            && self.no_vpn_indicator_visible();
        self.player_ctl
            .backend
            .set_no_vpn_overlay(no_vpn_overlay, cx);
    }

    pub(crate) fn start_player_polling(&mut self, cx: &mut Context<Self>) {
        if self.player_ctl.player_polling {
            return;
        }
        self.player_ctl.player_polling = true;
        let session = self.player_ctl.embedded_session_generation;
        let task = cx.spawn(async move |this, cx| {
            let mut started = false;
            let mut empty_polls: u32 = 0;
            let mut had_error_note = false;
            loop {
                let interval = this
                    .update(cx, |view, _| {
                        if !view.player_ctl.embedded_session_is_current(session) {
                            return None;
                        }
                        let mini_visible = mini_player_should_show(
                            view.player_ctl.backend.is_mounted(),
                            view.page,
                        );
                        let menu_presentation = view.player_ctl.backend.capabilities().menu;
                        Some(player_poll_interval(
                            view.player_ctl.ui.playing,
                            view.player_ctl.chrome_phase,
                            view.player_ctl.ui.chrome_progress,
                            mini_visible,
                            menu_open_uses_fast_poll(
                                view.player_ctl.ui.active_menu.is_some(),
                                menu_presentation,
                            ),
                        ))
                    })
                    .ok()
                    .flatten();
                let Some(interval) = interval else {
                    break;
                };
                cx.background_executor().timer(interval).await;
                let request = this
                    .update_in(cx, |view, _window, cx| {
                        if !view.player_ctl.embedded_session_is_current(session) {
                            return None;
                        }
                        if !view.player_ctl.backend.is_mounted() {
                            view.player_ctl.player_polling = false;
                            view.player_ctl.dispose_seek_preview();
                            return None;
                        }
                        if !started {
                            view.player_ctl.backend.play(cx);
                        }
                        view.player_ctl.backend.request_state(cx)
                    })
                    .unwrap_or_default();
                let Some(request) = request else {
                    break;
                };
                started = true;
                let mut received = None;
                for _ in 0..POLL_RESPONSE_WAIT_SLICES {
                    match request.try_recv() {
                        PlayerStatePollResult::Response(payload) => {
                            received = Some(payload);
                            break;
                        }
                        PlayerStatePollResult::Empty => {
                            cx.background_executor()
                                .timer(POLL_RESPONSE_WAIT_SLICE)
                                .await;
                        }
                        PlayerStatePollResult::Disconnected => break,
                    }
                }
                let _ = this.update_in(cx, |view, window, cx| {
                    view.apply_polled_player_response(
                        PlayerStateResponse::Poll(received),
                        SnapshotTracker {
                            session,
                            empty_polls: &mut empty_polls,
                            had_error_note: &mut had_error_note,
                        },
                        window,
                        cx,
                    );
                });
            }
        });
        self.player_ctl.player_poll_task = Some(task);
    }

    #[cfg(feature = "vistora-tests")]
    pub(crate) fn handle_polled_player_snapshot(
        &mut self,
        snapshot: &PlayerSnapshot,
        tracker: SnapshotTracker<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.apply_polled_player_response(
            PlayerStateResponse::Snapshot(Box::new(snapshot.clone())),
            tracker,
            window,
            cx,
        );
    }

    fn apply_polled_player_response(
        &mut self,
        response: PlayerStateResponse,
        tracker: SnapshotTracker<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let PlayerStateDecode::Snapshot(snapshot) =
            self.player_ctl
                .backend
                .decode_state(PlayerStateDecodeRequest {
                    session_current: self.player_ctl.embedded_session_is_current(tracker.session),
                    response,
                })
        else {
            return;
        };
        let snapshot = snapshot.as_ref();
        if self.try_auto_remux_after_runtime_media_error(snapshot.error_code, cx) {
            return;
        }
        let progressive_awaiting = self.player_ctl.backend.progressive_awaiting_media();
        let generation_before = self.player_ctl.serve_generation;
        let was_completed = self.player_ctl.player_completed;
        let prefs_just_applied = self.player_ctl.prefs_apply_pending();
        if prefs_just_applied {
            let prefs = PlayerPrefsApply::from_ui(&self.player_ctl.ui);
            self.player_ctl.backend.apply_prefs(&prefs, cx);
            self.player_ctl.mark_prefs_applied();
        }
        let pending = self.player_ctl.apply_player_snapshot(
            snapshot,
            tracker,
            !prefs_just_applied,
            self.settings_ctl
                .settings
                .playback_mode
                .allows_fallback_offer(),
        );
        self.sync_system_integration();
        self.player_ctl.ui.recording.tick(std::time::Instant::now());
        if self.player_ctl.speed_hold.holding() {
            self.player_ctl.ui.speed = HOLD_SPEED;
            self.player_ctl.player_rate = HOLD_SPEED;
        }
        self.player_ctl
            .clear_prefs_stage_after_snapshot(prefs_just_applied);
        if let AudioSeed::Applied(index) = self
            .player_ctl
            .consume_audio_seed(snapshot.audio_count, self.settings_ctl.settings.audio_track)
        {
            self.player_ctl
                .backend
                .select_track(TrackSelection::Audio { index }, cx);
            self.player_ctl.ui.audio_active = Some(index);
        }
        for command in pending {
            self.handle_player_command(command, window, cx);
        }
        self.player_ctl.clear_autoplay_marker_if_not_completed();
        let completed_transition = !was_completed && self.player_ctl.player_completed;
        if completed_transition && self.trigger_sleep_timer_boundary(cx) {
            self.sync_player_menu(cx);
            cx.notify();
            return;
        }
        self.maybe_autoplay_next_episode(completed_transition, window, cx);
        self.tick_up_next(window, cx);
        if self.player_ctl.backend.is_mounted()
            && self.player_ctl.ui.can_embed
            && !self.player_ctl.player_completed
            && serve_generation_is_current(generation_before, self.player_ctl.serve_generation)
            && let Some(pos) = self.player_ctl.take_resume_seek(snapshot.duration)
        {
            if self.player_ctl.backend.has_progressive_timeline() {
                self.seek_progressive_stream(pos, cx);
            } else {
                self.player_ctl.backend.resume_playback(pos, cx);
            }
        }
        if progressive_awaiting && self.player_ctl.ui.can_embed {
            self.player_ctl.ui.buffering = true;
        }
        self.sync_player_controls_inset(cx);
        self.sync_player_menu(cx);
        cx.notify();
    }

    fn try_auto_remux_after_runtime_media_error(
        &mut self,
        error_code: i64,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.player_ctl.ui.can_embed
            || self.player_ctl.remuxed_player_path.is_some()
            || self.player_ctl.remux_cancel.is_some()
            || self.player_ctl.served_player.is_some()
            || self.player_ctl.backend.has_progressive_timeline()
        {
            return false;
        }
        let Some(media) = self.player_ctl.player_media.clone() else {
            return false;
        };
        let Some(target) = media.play_target.as_deref() else {
            return false;
        };
        let Some(route) =
            super::super::app_helpers::auto_remux_route_after_runtime_error(target, error_code)
        else {
            return false;
        };
        tracing::debug!(
            "embedded media error {error_code} for “{}” ({target}); retrying via {route:?} remux",
            media.title
        );
        match route {
            super::super::app_helpers::AutoRemuxRoute::LocalFile => {
                self.start_local_remux(&media, target, cx);
            }
            super::super::app_helpers::AutoRemuxRoute::Remote => {
                self.start_remote_remux(&media, target, cx);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn poll_interval_active_while_playing_with_visible_chrome_or_mini() {
        assert_eq!(
            player_poll_interval(true, ChromePhase::Visible, 1.0, false, false),
            PLAYER_POLL_ACTIVE_INTERVAL,
            "playing with visible Player chrome polls actively"
        );
        assert_eq!(
            player_poll_interval(
                true,
                ChromePhase::Animating {
                    from: 0.0,
                    to: 1.0,
                    started: std::time::Instant::now()
                },
                0.1,
                false,
                false
            ),
            PLAYER_POLL_ACTIVE_INTERVAL,
            "playing while chrome animates polls actively"
        );
        assert_eq!(
            player_poll_interval(true, ChromePhase::Hidden, 0.5, false, false),
            PLAYER_POLL_ACTIVE_INTERVAL,
            "nonzero chrome progress counts as visible"
        );
        assert_eq!(
            player_poll_interval(true, ChromePhase::Hidden, 0.0, true, false),
            PLAYER_POLL_ACTIVE_INTERVAL,
            "visible mini-player strip polls actively"
        );
    }

    #[test]
    fn poll_interval_idle_when_paused_or_chrome_hidden() {
        assert_eq!(
            player_poll_interval(false, ChromePhase::Visible, 1.0, true, false),
            PLAYER_POLL_IDLE_INTERVAL,
            "paused playback uses idle cadence"
        );
        assert_eq!(
            player_poll_interval(true, ChromePhase::Hidden, 0.0, false, false),
            PLAYER_POLL_IDLE_INTERVAL,
            "playing with hidden chrome on the Player page uses idle cadence"
        );
        assert_eq!(
            player_poll_interval(true, ChromePhase::Hidden, -0.1, false, false),
            PLAYER_POLL_IDLE_INTERVAL,
            "nonpositive chrome progress is hidden"
        );
    }

    #[test]
    fn poll_interval_menu_open_uses_fast_cadence_even_when_paused() {
        assert_eq!(
            player_poll_interval(true, ChromePhase::Visible, 1.0, false, true),
            PLAYER_POLL_MENU_INTERVAL,
            "open menu polls at menu cadence while playing"
        );
        assert_eq!(
            player_poll_interval(false, ChromePhase::Hidden, 0.0, false, true),
            PLAYER_POLL_MENU_INTERVAL,
            "paused menu still polls at menu cadence"
        );
        assert_eq!(
            player_poll_interval(false, ChromePhase::Visible, 1.0, true, true),
            PLAYER_POLL_MENU_INTERVAL,
            "menu cadence wins over idle/active branches"
        );
    }

    #[test]
    fn only_webview_open_menus_use_fast_poll_cadence() {
        assert!(menu_open_uses_fast_poll(
            true,
            MenuPresentation::WebViewHtml
        ));
        assert!(!menu_open_uses_fast_poll(
            false,
            MenuPresentation::WebViewHtml
        ));
        assert!(!menu_open_uses_fast_poll(true, MenuPresentation::GpuiPanel));
        assert!(!menu_open_uses_fast_poll(
            false,
            MenuPresentation::GpuiPanel
        ));

        let native_open_menu = player_poll_interval(
            false,
            ChromePhase::Hidden,
            0.0,
            false,
            menu_open_uses_fast_poll(true, MenuPresentation::GpuiPanel),
        );
        assert_eq!(
            native_open_menu, PLAYER_POLL_IDLE_INTERVAL,
            "native GPUI menu keeps the normal cadence"
        );
        let webview_open_menu = player_poll_interval(
            false,
            ChromePhase::Hidden,
            0.0,
            false,
            menu_open_uses_fast_poll(true, MenuPresentation::WebViewHtml),
        );
        assert_eq!(
            webview_open_menu, PLAYER_POLL_MENU_INTERVAL,
            "WebView HTML menu keeps the 100ms cadence"
        );
    }

    #[test]
    fn menu_bridge_payload_is_only_for_webview_player_page() {
        let payload = Some("{\"kind\":\"tracks\"}".to_string());
        assert_eq!(
            player_menu_bridge_payload(
                Page::Player,
                MenuPresentation::WebViewHtml,
                payload.clone()
            ),
            payload
        );
        assert_eq!(
            player_menu_bridge_payload(Page::Player, MenuPresentation::GpuiPanel, payload.clone()),
            None
        );
        assert_eq!(
            player_menu_bridge_payload(Page::Home, MenuPresentation::WebViewHtml, payload),
            None
        );
    }
}
