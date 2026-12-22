use std::time::Instant;

use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::app_helpers::{
    PlayerKeyAction, chrome_visible, navigation_away_should_close_player, player_key_action,
};
use super::super::navigation::{
    Page, PlayerBack, PlayerCycleSpeed, PlayerFullscreen, PlayerMute, PlayerNextEpisode,
    PlayerPrevEpisode, PlayerSeekBack, PlayerSeekForward, PlayerToggle, PlayerVolumeDown,
    PlayerVolumeUp, Quit,
};
use super::super::state::player_ui_state::{PlayerCommand, percent_seek_target, volume_after_step};

impl VistoraView {
    pub(crate) fn on_quit(&mut self, _: &Quit, _window: &mut Window, cx: &mut Context<Self>) {
        self.persist_player_volume_muted(cx);
        self.record_outgoing_session_facts(cx);
        self.teardown_player_session(cx);
        cx.quit();
    }

    pub(crate) fn on_player_toggle(
        &mut self,
        _: &PlayerToggle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_player_command(PlayerCommand::TogglePlay, window, cx);
    }

    pub(crate) fn on_player_seek_back(
        &mut self,
        _: &PlayerSeekBack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = (self.player_ctl.ui.position_secs - 10.0).max(0.0);
        self.handle_player_command(PlayerCommand::SeekTo(target), window, cx);
    }

    pub(crate) fn on_player_seek_forward(
        &mut self,
        _: &PlayerSeekForward,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut target = self.player_ctl.ui.position_secs + 10.0;
        if self.player_ctl.ui.duration_secs > 0.0 {
            target = target.min(self.player_ctl.ui.duration_secs);
        }
        self.handle_player_command(PlayerCommand::SeekTo(target), window, cx);
    }

    pub(crate) fn on_player_fullscreen(
        &mut self,
        _: &PlayerFullscreen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_player_command(PlayerCommand::Fullscreen, window, cx);
    }

    pub(crate) fn on_player_mute(
        &mut self,
        _: &PlayerMute,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_player_command(PlayerCommand::ToggleMute, window, cx);
    }

    pub(crate) fn on_player_back(
        &mut self,
        _: &PlayerBack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_player_command(PlayerCommand::Escape, window, cx);
    }

    pub(crate) fn on_player_volume_up(
        &mut self,
        _: &PlayerVolumeUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = volume_after_step(self.player_ctl.ui.volume, 0.1);
        self.handle_player_command(PlayerCommand::SetVolume(target), window, cx);
    }

    pub(crate) fn on_player_volume_down(
        &mut self,
        _: &PlayerVolumeDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = volume_after_step(self.player_ctl.ui.volume, -0.1);
        self.handle_player_command(PlayerCommand::SetVolume(target), window, cx);
    }

    pub(crate) fn on_player_cycle_speed(
        &mut self,
        _: &PlayerCycleSpeed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_player_command(PlayerCommand::CycleSpeed, window, cx);
    }

    pub(crate) fn on_player_next_episode(
        &mut self,
        _: &PlayerNextEpisode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_player_command(PlayerCommand::NextEpisode, window, cx);
    }

    pub(crate) fn on_player_prev_episode(
        &mut self,
        _: &PlayerPrevEpisode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_player_command(PlayerCommand::PrevEpisode, window, cx);
    }

    pub(crate) fn on_player_digit_key_down(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.pin_locked()
            || self.palette_ctl.palette.is_open()
            || !matches!(self.page, Page::Player)
        {
            return;
        }
        let modifiers = event.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform || modifiers.shift {
            return;
        }
        let Some(PlayerKeyAction::Digit(digit)) = player_key_action(&event.keystroke.key) else {
            return;
        };
        if !matches!(window.focused(cx), Some(handle) if handle == self.focus) {
            return;
        }
        let Some(target) = percent_seek_target(digit, self.player_ctl.ui.duration_secs) else {
            return;
        };
        self.handle_player_command(PlayerCommand::SeekTo(target), window, cx);
        cx.stop_propagation();
    }

    pub(crate) fn set_player_fullscreen(&mut self, window: &Window, value: bool) {
        if value == self.player_ctl.player_fullscreen {
            return;
        }
        if window.is_fullscreen() != value {
            window.toggle_fullscreen();
        }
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
            self.focus.focus(window, cx);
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
        if self.player_ctl.player_fullscreen {
            cx.notify();
        }
    }

    pub(crate) fn sync_fullscreen_layout(&mut self, window: &Window) -> bool {
        if self
            .player_ctl
            .should_exit_fullscreen_off_page(matches!(self.page, Page::Player))
        {
            self.set_player_fullscreen(window, false);
        } else {
            self.player_ctl
                .trust_window_exit(window.is_fullscreen(), Instant::now());
        }
        let fullscreen_player = self.page == Page::Player && self.player_ctl.player_fullscreen;
        let desired = chrome_visible(
            fullscreen_player,
            self.player_ctl.ui.playing,
            self.player_ctl.ui.can_embed,
            self.player_ctl.last_pointer_activity.elapsed(),
        );
        self.player_ctl.ui.chrome_progress = self.player_ctl.sync_chrome(desired, Instant::now());
        fullscreen_player
    }

    pub(crate) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            return;
        }
        if navigation_away_should_close_player(self.player_ctl.backend.is_mounted(), Page::Search) {
            self.close_player(cx);
        }
        let page_changed = self.page != Page::Search;
        self.navigation.clear();
        if page_changed {
            self.reset_page_scroll();
        }
        self.page = Page::Search;
        self.palette_ctl.close_notifications();
        self.palette_ctl.close_profile_menu();
        let handle = gpui_kit::Focusable::focus_handle(self.search_ctl.input.read(cx), cx);
        handle.focus(window, cx);
        cx.notify();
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

    pub(crate) fn toggle_profile_menu(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            return;
        }
        self.palette_ctl.toggle_profile_menu();
        cx.notify();
    }
}
