use std::time::Instant;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::app_helpers::{
    PlayerKeyAction, PlayerTransportKey, player_chrome_desired, player_key_action,
    player_transport_key_action,
};
use super::super::navigation::{
    Page, PlayerBack, PlayerCycleSpeed, PlayerFullscreen, PlayerMute, PlayerNextEpisode,
    PlayerPrevEpisode, PlayerSeekBack, PlayerSeekForward, PlayerToggleInfo, PlayerVolumeDown,
    PlayerVolumeUp, Quit,
};
use super::super::player_shell::HoldInput;
use super::super::state::player_ui_state::{
    FrameStepDirection, PlayerCommand, ShuttleAction, percent_seek_target, volume_after_step,
};
use super::navigation::TransitionFocus;

impl VistoraView {
    pub(crate) fn quit_vistora(&mut self, cx: &mut Context<Self>) {
        self.persist_player_volume_muted(cx);
        self.record_outgoing_session_facts(cx);
        self.teardown_player_session(cx);
        cx.quit();
    }

    pub(crate) fn on_quit(&mut self, _: &Quit, _window: &mut Window, cx: &mut Context<Self>) {
        self.quit_vistora(cx);
    }

    pub(crate) fn on_player_seek_back(
        &mut self,
        _: &PlayerSeekBack,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let step = self.player_ctl.ui.seek_step_secs();
        self.handle_player_command(PlayerCommand::SeekBy(-step), window, cx);
    }

    pub(crate) fn on_player_seek_forward(
        &mut self,
        _: &PlayerSeekForward,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let step = self.player_ctl.ui.seek_step_secs();
        self.handle_player_command(PlayerCommand::SeekBy(step), window, cx);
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

    pub(crate) fn on_player_toggle_info(
        &mut self,
        _: &PlayerToggleInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_player_command(PlayerCommand::ToggleInfo, window, cx);
    }

    pub(crate) fn on_player_digit_key_down(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.pin_locked()
            || self.palette_ctl.palette.is_open()
            || self.player_ctl.ui.goto_time_open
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

    pub(crate) fn on_player_speed_hold_key_down(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if !matches!(key, "space" | "k") {
            return;
        }
        if self.page != Page::Player
            || self.profiles_ctl.pin_locked()
            || self.palette_ctl.palette.is_open()
            || window.has_active_sheet(cx)
            || self.player_ctl.ui.goto_time_open
        {
            return;
        }
        let modifiers = event.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform || modifiers.shift {
            return;
        }
        if !matches!(window.focused(cx), Some(handle) if handle == self.focus) {
            return;
        }
        if self.player_ctl.speed_hold.holds_key(key)
            || event.is_held
            || self.player_ctl.speed_hold.is_active()
        {
            cx.stop_propagation();
            return;
        }
        if self.speed_hold_allowed() {
            let _ = self.press_player_speed_hold(HoldInput::Key(key.to_string()), cx);
        } else {
            self.player_ctl.speed_hold.swallow_key(key);
            if key == "k" && self.player_ctl.ui.can_embed && self.native_shuttle_supported() {
                self.handle_player_command(
                    PlayerCommand::Shuttle(ShuttleAction::Reset),
                    window,
                    cx,
                );
            } else {
                self.handle_player_command(PlayerCommand::TogglePlay, window, cx);
            }
        }
        cx.stop_propagation();
    }

    pub(crate) fn on_player_speed_hold_key_up(
        &mut self,
        event: &gpui_kit::KeyUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        if !matches!(key, "space" | "k") || !self.player_ctl.speed_hold.holds_key(key) {
            return;
        }
        let release = self.player_ctl.speed_hold.release_key(key);
        cx.stop_propagation();
        if matches!(release, super::super::player_shell::HoldRelease::Tap)
            && key == "k"
            && self.player_ctl.ui.can_embed
            && self.native_shuttle_supported()
        {
            self.handle_player_command(PlayerCommand::Shuttle(ShuttleAction::Reset), window, cx);
        } else {
            self.finish_player_speed_hold_release(release, window, cx);
        }
        cx.notify();
    }

    pub(crate) fn native_shuttle_supported(&self) -> bool {
        self.player_ctl.backend.capabilities().transport().shuttle
    }

    pub(crate) fn on_player_transport_key_down(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.pin_locked()
            || self.palette_ctl.palette.is_open()
            || self.page != Page::Player
            || window.has_active_sheet(cx)
        {
            return;
        }
        let key = event.keystroke.key.as_str();
        if self.player_ctl.ui.goto_time_open {
            if key == "escape" {
                self.handle_player_command(PlayerCommand::CloseGoToTime, window, cx);
                cx.stop_propagation();
            }
            return;
        }
        if !matches!(window.focused(cx), Some(handle) if handle == self.focus) {
            return;
        }
        let modifiers = event.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform {
            return;
        }
        let Some(action) = player_transport_key_action(key, modifiers.shift) else {
            return;
        };
        let command = match action {
            PlayerTransportKey::ShuttleSlower => PlayerCommand::Shuttle(ShuttleAction::Slower),
            PlayerTransportKey::ShuttleFaster => PlayerCommand::Shuttle(ShuttleAction::Faster),
            PlayerTransportKey::FrameBack => PlayerCommand::FrameStep(FrameStepDirection::Back),
            PlayerTransportKey::FrameForward => {
                PlayerCommand::FrameStep(FrameStepDirection::Forward)
            }
            PlayerTransportKey::PrevChapter => PlayerCommand::PrevChapter,
            PlayerTransportKey::NextChapter => PlayerCommand::NextChapter,
            PlayerTransportKey::GoToTime => PlayerCommand::OpenGoToTime,
            PlayerTransportKey::AddBookmark => PlayerCommand::AddBookmark,
        };
        self.handle_player_command(command, window, cx);
        cx.stop_propagation();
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

    pub(crate) fn toggle_profile_menu(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            return;
        }
        self.palette_ctl.toggle_profile_menu();
        cx.notify();
    }
}
