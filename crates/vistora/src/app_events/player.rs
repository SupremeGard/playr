use std::time::Instant;

use gpui_kit::AppContext as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::app_downloads::flush_downloads_snapshot;
use super::super::app_helpers::player_chrome_desired;
use super::super::navigation::{Page, Quit};
use super::super::player_shell::{HoldInput, HoldRelease};
use super::super::services::playback::player_keymap::ShortcutAction;
use super::super::state::player_shortcuts::{
    PlayerShortcutContext, PlayerShortcutPlan, chord_from_keystroke, player_shortcuts_allowed,
    shortcut_plan,
};
use super::super::state::player_ui_state::{
    PlayerCommand, ShuttleAction, percent_seek_target, volume_after_step,
};
use super::navigation::TransitionFocus;

impl VistoraView {
    pub(crate) fn quit_vistora(&mut self, cx: &mut Context<Self>) {
        self.persist_player_volume_muted(cx);
        self.record_outgoing_session_facts(cx);
        self.teardown_player_session(cx);
        self.system_integration.shutdown();
        let entries = self.downloads_ctl.entries.clone();
        let profile_ctx = self.profile_ctx().cloned();
        let writes_blocked = self.profiles_ctl.writes_blocked();
        let queue = self.persistence.clone();
        let shutdown = self.downloads_runtime.shutdown();
        let task = cx.spawn(async move |this, cx| {
            let finish = cx.background_spawn(async move {
                #[cfg(all(test, feature = "vistora-tests"))]
                shutdown.await;
                #[cfg(not(all(test, feature = "vistora-tests")))]
                shutdown.wait();
                if writes_blocked {
                    return;
                }
                let Some(ctx) = profile_ctx else {
                    return;
                };
                if let Some((report, message)) = flush_downloads_snapshot(&queue, &ctx, entries) {
                    tracing::warn!(
                        ?report,
                        "downloads: could not persist entries on quit: {message}"
                    );
                }
            });
            finish.await;
            let _ = this.update(cx, |view, cx| {
                #[cfg(not(all(test, feature = "vistora-tests")))]
                let _ = view;
                #[cfg(all(test, feature = "vistora-tests"))]
                view.test_quit_requests
                    .set(view.test_quit_requests.get().saturating_add(1));
                cx.quit();
            });
        });
        task.detach();
    }

    pub(crate) fn on_quit(&mut self, _: &Quit, _window: &mut Window, cx: &mut Context<Self>) {
        self.quit_vistora(cx);
    }

    pub(crate) fn native_shuttle_supported(&self) -> bool {
        self.player_ctl.backend.capabilities().transport().shuttle
    }

    pub(crate) fn on_player_keyboard_activity(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page != Page::Player
            || self.profiles_ctl.pin_locked()
            || self.palette_ctl.palette.is_open()
            || self.shortcuts_overlay_open
            || window.has_active_sheet(cx)
        {
            return;
        }
        if self.wake_player_controls(Instant::now(), cx) {
            cx.notify();
        }
    }

    pub(crate) fn on_player_shortcut_key_down(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .settings_ctl
            .shortcuts_editing
            .capture_action()
            .is_some()
            || self.shortcuts_overlay_open
        {
            return;
        }
        let key = event.keystroke.key.as_str();
        let context = PlayerShortcutContext {
            on_player: self.page == Page::Player,
            pin_locked: self.profiles_ctl.pin_locked(),
            palette_open: self.palette_ctl.palette.is_open(),
            sheet_open: window.has_active_sheet(cx),
            goto_time_open: self.player_ctl.ui.goto_time_open,
            root_focused: matches!(window.focused(cx), Some(handle) if handle == self.focus),
            text_input_focused: window.has_focused_input(cx),
        };
        let unmodified_escape =
            key.eq_ignore_ascii_case("escape") && !event.keystroke.modifiers.modified();
        let player_page_live = context.on_player && !context.pin_locked && !context.palette_open;
        if unmodified_escape && player_page_live {
            if context.sheet_open {
                self.handle_player_command(PlayerCommand::Escape, window, cx);
                cx.stop_propagation();
                return;
            }
            if context.goto_time_open {
                self.handle_player_command(PlayerCommand::CloseGoToTime, window, cx);
                cx.stop_propagation();
                return;
            }
        }
        let action = chord_from_keystroke(&event.keystroke)
            .and_then(|chord| self.settings_ctl.settings.shortcuts.resolve(&chord));
        let fullscreen_from_control = !context.root_focused
            && action == Some(ShortcutAction::ToggleFullscreen)
            && player_shortcuts_allowed(PlayerShortcutContext {
                root_focused: true,
                ..context
            });
        if !player_shortcuts_allowed(context) && !fullscreen_from_control {
            return;
        }
        if unmodified_escape {
            self.handle_player_command(PlayerCommand::Escape, window, cx);
            cx.stop_propagation();
            return;
        }
        let Some(action) = action else {
            return;
        };

        match shortcut_plan(action) {
            PlayerShortcutPlan::TogglePlay | PlayerShortcutPlan::ShuttleReset => {
                self.handle_speed_hold_shortcut(action, event, window, cx);
            }
            PlayerShortcutPlan::Command(command) => {
                self.handle_player_command(command, window, cx);
            }
            PlayerShortcutPlan::SeekStep(direction) => {
                let step = self.player_ctl.ui.seek_step_secs();
                self.handle_player_command(
                    PlayerCommand::SeekBy(step * f64::from(direction)),
                    window,
                    cx,
                );
            }
            PlayerShortcutPlan::VolumeStep(direction) => {
                let target =
                    volume_after_step(self.player_ctl.ui.volume, 0.1 * f32::from(direction));
                self.handle_player_command(PlayerCommand::SetVolume(target), window, cx);
            }
            PlayerShortcutPlan::SeekPercent(digit) => {
                if let Some(target) =
                    percent_seek_target(u32::from(digit), self.player_ctl.ui.duration_secs)
                {
                    self.handle_player_command(PlayerCommand::SeekTo(target), window, cx);
                }
            }
            PlayerShortcutPlan::ToggleOverlay => {
                self.toggle_shortcuts_overlay(window, cx);
            }
        }
        cx.stop_propagation();
    }

    fn handle_speed_hold_shortcut(
        &mut self,
        action: ShortcutAction,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.clone();
        if self.player_ctl.speed_hold.holds_key(&key)
            || event.is_held
            || self.player_ctl.speed_hold.is_active()
        {
            return;
        }
        if self.speed_hold_allowed() {
            let _ = self.press_player_speed_hold(HoldInput::Key(key), cx);
            return;
        }
        self.player_ctl.speed_hold.swallow_key(&key);
        if action == ShortcutAction::ShuttleReset
            && self.player_ctl.ui.can_embed
            && self.native_shuttle_supported()
        {
            self.handle_player_command(PlayerCommand::Shuttle(ShuttleAction::Reset), window, cx);
        } else {
            self.handle_player_command(PlayerCommand::TogglePlay, window, cx);
        }
    }

    pub(crate) fn on_player_shortcut_key_up(
        &mut self,
        event: &gpui_kit::KeyUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if !self.player_ctl.speed_hold.holds_key(key) {
            return;
        }
        let action = if self.page == Page::Player && !self.profiles_ctl.pin_locked() {
            chord_from_keystroke(&event.keystroke)
                .and_then(|chord| self.settings_ctl.settings.shortcuts.resolve(&chord))
        } else {
            None
        };
        let release = self.player_ctl.speed_hold.release_key(key);
        cx.stop_propagation();
        if matches!(release, HoldRelease::Tap)
            && action == Some(ShortcutAction::ShuttleReset)
            && self.player_ctl.ui.can_embed
            && self.native_shuttle_supported()
        {
            self.handle_player_command(PlayerCommand::Shuttle(ShuttleAction::Reset), window, cx);
        } else {
            self.finish_player_speed_hold_release(release, window, cx);
        }
        cx.notify();
    }

    pub(crate) fn set_player_fullscreen(&mut self, window: &Window, value: bool) {
        if value == self.player_ctl.player_fullscreen {
            return;
        }
        if window.is_fullscreen() != value {
            window.toggle_fullscreen();
        }
        self.player_ctl.last_pointer_activity = Instant::now();
        self.player_ctl
            .apply_fullscreen_toggle(value, Instant::now());
    }

    pub(crate) fn on_player_pointer_down(
        &mut self,
        _: &gpui_kit::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page == Page::Player {
            self.player_ctl.last_pointer_activity = Instant::now();
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn on_pointer_move(
        &mut self,
        event: &gpui_kit::MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.player_ctl.last_mouse_pos == Some(event.position) {
            return;
        }
        self.player_ctl.last_mouse_pos = Some(event.position);
        self.player_ctl.last_pointer_activity = Instant::now();
        if self.page == Page::Player {
            cx.notify();
        }
    }

    pub(crate) fn sync_fullscreen_layout(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let window_active = window.is_window_active();
        if self.window_was_active && !window_active && self.player_ctl.speed_hold.is_active() {
            self.interrupt_player_speed_hold(cx);
        }
        self.window_was_active = window_active;
        let reduce_motion = cx.reduce_motion();
        let now = Instant::now();
        let on_player = matches!(self.page, Page::Player);
        if self.player_ctl.should_exit_fullscreen_off_page(on_player) {
            self.set_player_fullscreen(window, false);
        } else {
            self.player_ctl
                .trust_window_exit(window.is_fullscreen(), now);
        }
        if !on_player {
            self.player_ctl.seek_hover = None;
            self.clear_seek_preview(cx);
            self.sync_player_controls_inset(cx);
            return false;
        }
        let fullscreen_player = self.player_ctl.player_fullscreen;
        let idle = now.saturating_duration_since(self.player_ctl.last_pointer_activity);
        let desired = player_chrome_desired(
            self.player_ctl.ui.can_embed,
            idle,
            self.player_ctl.ui.active_menu.is_some(),
        );
        if reduce_motion {
            self.player_ctl.sync_chrome_instant(desired);
        } else {
            self.player_ctl.ui.chrome_progress = self.player_ctl.sync_chrome(desired, now);
        }
        self.sync_player_controls_inset(cx);
        if self.player_ctl.ui.chrome_progress <= 0.0
            || matches!(
                self.player_ctl.chrome_phase,
                super::super::player_shell::ChromePhase::Hidden
            )
        {
            self.player_ctl.seek_hover = None;
            self.clear_seek_preview(cx);
        }
        if matches!(
            self.player_ctl.chrome_phase,
            super::super::player_shell::ChromePhase::Animating { .. }
        ) {
            window.request_animation_frame();
        }
        fullscreen_player
    }

    pub(crate) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.transition_to_page(Page::Search, TransitionFocus::SearchInput, window, cx);
    }

    pub(crate) fn focus_header_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked()
            || (self.page == Page::Player && self.player_ctl.player_fullscreen)
        {
            return;
        }
        self.palette_ctl.close_notifications();
        self.palette_ctl.close_profile_menu();
        let handle = gpui_kit::Focusable::focus_handle(self.search_ctl.input.read(cx), cx);
        handle.focus(window, cx);
        cx.notify();
    }

    #[must_use]
    pub(crate) fn header_search_focused(&self, window: &Window, cx: &Context<Self>) -> bool {
        let handle = gpui_kit::Focusable::focus_handle(self.search_ctl.input.read(cx), cx);
        handle.is_focused(window)
    }

    pub(crate) fn dismiss_header_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn on_focus_lost_claim_root(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() || self.palette_ctl.palette.is_open() {
            return;
        }
        self.focus.focus(window, cx);
        window.defer(cx, |window, _| window.refresh());
    }

    pub(super) fn focus_avatar_trigger(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.avatar_focus.focus(window, cx);
    }

    pub(crate) fn toggle_profile_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            return;
        }
        self.palette_ctl.toggle_profile_menu();
        if self.palette_ctl.profile_menu_open {
            self.profile_menu_focus.focus(window, cx);
        } else {
            self.focus_avatar_trigger(window, cx);
        }
        cx.notify();
    }
}
