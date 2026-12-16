//! Shell events, keyboard/pointer routing, fullscreen sync, page navigation
//! and command-palette interaction extracted from `app.rs` (issue #126).
//! Inherent impl placement in a sibling module changes no behaviour; state
//! ownership stays in the `*_ctl` cluster states.

use std::rc::Rc;
use std::time::Instant;

use gpui_kit::{Context, Entity, FocusHandle, Window};

use super::app::VistoraView;
use super::app_helpers::{
    PlayerKeyAction, chrome_visible, navigation_away_should_close_player, player_key_action,
};
use super::components;
use super::components::states::LoadState;
use super::navigation::{
    FocusPalette, FocusSearch, Page, PlayerBack, PlayerCycleSpeed, PlayerFullscreen, PlayerMute,
    PlayerNextEpisode, PlayerPrevEpisode, PlayerSeekBack, PlayerSeekForward, PlayerToggle,
    PlayerVolumeDown, PlayerVolumeUp, Quit, ToggleSidebar,
};
use super::pages;
use super::services::MediaKind;
use super::services::command_palette::{PaletteAction, PaletteEffect, PaletteKey};
use super::state::player_ui_state::{PlayerCommand, percent_seek_target, volume_after_step};

impl VistoraView {
    pub(crate) fn on_quit(&mut self, _: &Quit, _window: &mut Window, cx: &mut Context<Self>) {
        self.player_ctl.serve_generation = self.player_ctl.serve_generation.saturating_add(1);
        if let Some(handle) = self.player_ctl.served_player.take() {
            handle.close();
        }
        self.player_ctl.served_live_stats = None;
        self.player_ctl.cleanup_tracked_remux();
        self.player_ctl.cleanup_tracked_player_html();
        cx.quit();
    }

    pub(crate) fn on_toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.collapsed = !self.collapsed;
        cx.notify();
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
        // Keyboard Esc: exit fullscreen only — never leave the
        // player (that is the Back button's job).
        self.handle_player_command(PlayerCommand::Escape, window, cx);
    }

    /// ↑ volume (issue #67 GPUI layer): the same `SetVolume`
    /// command the −/+ buttons emit, stepped/clamped by
    /// [`volume_after_step`] (which also unmutes via the handler,
    /// mirroring the bridge's page-local branch).
    pub(crate) fn on_player_volume_up(
        &mut self,
        _: &PlayerVolumeUp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = volume_after_step(self.player_ctl.ui.volume, 0.1);
        self.handle_player_command(PlayerCommand::SetVolume(target), window, cx);
    }

    /// ↓ volume (issue #67 GPUI layer); see [`Self::on_player_volume_up`].
    pub(crate) fn on_player_volume_down(
        &mut self,
        _: &PlayerVolumeDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = volume_after_step(self.player_ctl.ui.volume, -0.1);
        self.handle_player_command(PlayerCommand::SetVolume(target), window, cx);
    }

    /// `</>` speed cycle (issue #67 GPUI layer): the existing
    /// `CycleSpeed` handler (bridge `setSpeed` + persisted), so the
    /// GPUI and WebView-focus paths share one cycle/persistence.
    pub(crate) fn on_player_cycle_speed(
        &mut self,
        _: &PlayerCycleSpeed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_player_command(PlayerCommand::CycleSpeed, window, cx);
    }

    /// `n` next episode (issue #67 GPUI layer): gated on the
    /// verified-neighbour flag inside `handle_player_command`.
    pub(crate) fn on_player_next_episode(
        &mut self,
        _: &PlayerNextEpisode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_player_command(PlayerCommand::NextEpisode, window, cx);
    }

    /// `p` previous episode (issue #67 GPUI layer); same gate as next.
    pub(crate) fn on_player_prev_episode(
        &mut self,
        _: &PlayerPrevEpisode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.handle_player_command(PlayerCommand::PrevEpisode, window, cx);
    }

    /// Digit seeks 1-9 (issue #67 GPUI layer): parameterized keys
    /// have no unit action, so they route here (the palette-key
    /// precedent), classified by the same [`player_key_action`]
    /// mapping the bridge mirrors in JS. Guards: Player page only,
    /// palette closed, PIN gate clear (issue #58), no
    /// ctrl/alt/platform/shift modifiers, and the root focus handle
    /// itself must hold focus — digits typed into a search field
    /// while the Player page is up must type, not seek. Only fires
    /// when the duration is known ([`percent_seek_target`]).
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

    /// Toggle OS fullscreen for the player, recording the change
    /// time. Our flag is authoritative: the platform toggle is an
    /// async request to the window manager whose effect
    /// `is_fullscreen` only reflects after its reply, so reading it
    /// back immediately (the old code) intermittently desynced the
    /// flag and broke Esc-exits-fullscreen.
    pub(crate) fn set_player_fullscreen(&mut self, window: &Window, value: bool) {
        if value == self.player_ctl.player_fullscreen {
            return;
        }
        window.toggle_fullscreen();
        self.player_ctl
            .apply_fullscreen_toggle(value, Instant::now());
    }

    /// Pointer press anywhere in the shell (GPUI receives these
    /// even over the WebView: gpui-webview forwards presses to
    /// GPUI). On the player page, reclaim GPUI focus for the root
    /// handle: gpui-webview's press forwarding gives the page X
    /// focus + GPUI focus to the WebView handle, after which keys
    /// reach neither GPUI dispatch (wrong focus chain) nor,
    /// under XWayland, the web content reliably — Esc/arrows/
    /// space all went dead until GPUI chrome was clicked. Taking
    /// root focus here hands X focus back to the GPUI window
    /// (gpui-webview releases the page when GPUI focus moves), so
    /// PLAYER_CONTEXT bindings receive every key. The page-local
    /// JS handlers (click toggle etc.) still get the native press
    /// on the surface itself; both paths coexist.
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

    /// GPUI-side pointer activity (moves over chrome; moves over
    /// the WebView surface itself arrive via the bridge idle report
    /// in polling instead). Refreshes the fullscreen chrome timer.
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

    /// Sync fullscreen layout state for this frame and compute the
    /// transport-chrome visibility. Returns whether the chromeless
    /// fullscreen player layout applies.
    ///
    /// Fullscreen is a player-only layout: the video fills the
    /// window with no app chrome around it. The flag stays truthful:
    /// a window-manager exit clears it, and navigating away from the
    /// player exits fullscreen instead of stranding the shell
    /// chromeless. Transport chrome auto-hides while idle during
    /// fullscreen playback (polling notifies every ~700ms, so the
    /// timeout lands without timer plumbing) and returns on the
    /// next pointer move.
    pub(crate) fn sync_fullscreen_layout(&mut self, window: &Window) -> bool {
        if self
            .player_ctl
            .should_exit_fullscreen_off_page(matches!(self.page, Page::Player))
        {
            // Leaving the player always exits fullscreen. Toggle
            // unconditionally on our flag: a still-pending enter
            // request is cancelled by the paired toggle, and a
            // settled window simply toggles off.
            self.set_player_fullscreen(window, false);
        } else {
            // Our toggle settled long ago but the window is not
            // fullscreen: the WM exited it behind our back. Trust
            // the window now (until the grace elapses, is_fullscreen
            // may merely be reporting the pre-toggle state).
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

    pub(crate) fn on_focus_search(
        &mut self,
        _: &FocusSearch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_search(window, cx);
    }

    /// The pre-palette Ctrl+K behaviour, now dispatched by the palette's
    /// "Search…" command (and kept as the keyless `FocusSearch` handler):
    /// browse to Search and focus the topbar search field. Browsing to
    /// Search keeps a live session in the mini-player (issue #34); only a
    /// session with no WebView to mini-mount is closed, exactly as before.
    pub(crate) fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            return; // issue #58: no shell surface is reachable while locked
        }
        if navigation_away_should_close_player(
            self.player_ctl.player_webview.is_some(),
            Page::Search,
        ) {
            self.close_player(cx);
        }
        self.page = Page::Search;
        let handle = gpui_kit::Focusable::focus_handle(self.search_ctl.input.read(cx), cx);
        handle.focus(window, cx);
        cx.notify();
    }

    /// Page switch shared by the sidebar and the palette's Go-to commands
    /// (issue #34): with a live WebView session the session stays mounted
    /// as the mini-player; without one, navigation closes it as before.
    pub(crate) fn navigate_to_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            return; // issue #58: sidebar/palette navigation stays locked
        }
        if navigation_away_should_close_player(self.player_ctl.player_webview.is_some(), page) {
            self.close_player(cx);
        }
        self.page = page;
        // Any navigation (sidebar, palette Go-to, header gear/pill)
        // closes the notifications popover (issue #80 B7b).
        self.palette_ctl.close_notifications();
        cx.notify();
    }

    /// Palette filter edit: re-filter and reset the selection to the top.
    pub(crate) fn on_palette_query_changed(&mut self, query: &str, cx: &mut Context<Self>) {
        if !self.palette_ctl.palette.is_open() {
            return; // stray input event after close: typing must not reopen
        }
        let visible = self.palette_ctl.visible_ids(query);
        self.palette_ctl.palette.set_query(query, visible);
        cx.notify();
    }

    /// Open the palette over the current page (no page switch): snapshot
    /// the command list from current state, remember prior focus, clear
    /// the filter field, and focus it. The panel renders as a row in the
    /// root column (see `Render`), outside every WebView rect.
    fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() || self.palette_ctl.palette.is_open() {
            return; // issue #58: the palette cannot open over the gate
        }
        self.palette_ctl.rebuild_commands(&self.history_ctl.history);
        let visible = self.palette_ctl.visible_ids("");
        // Opening the palette closes the notifications popover (B7b).
        self.palette_ctl.close_notifications();
        self.palette_ctl.palette_prior_focus = window.focused(cx);
        self.palette_ctl.palette.open(visible);
        self.palette_ctl.palette_input.update(cx, |state, cx| {
            state.set_value(String::new(), window, cx);
        });
        let handle = gpui_kit::Focusable::focus_handle(self.palette_ctl.palette_input.read(cx), cx);
        handle.focus(window, cx);
        cx.notify();
    }

    /// Close the palette. With `restore`, focus returns to the element
    /// captured at open (or the root handle when nothing was focused).
    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>, restore: bool) {
        if !self.palette_ctl.palette.is_open() {
            return;
        }
        self.palette_ctl.palette.close();
        let prior = self.palette_ctl.palette_prior_focus.take();
        if restore {
            self.focus_prior_or_root(prior, window, cx);
        }
        cx.notify();
    }

    fn focus_prior_or_root(
        &mut self,
        prior: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match prior {
            Some(handle) => handle.focus(window, cx),
            None => self.focus.focus(window, cx),
        }
    }

    pub(crate) fn on_focus_palette(
        &mut self,
        _: &FocusPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.palette_ctl.palette.is_open() {
            self.close_palette(window, cx, true);
        } else {
            self.open_palette(window, cx);
        }
    }

    /// Palette keys while open (issue #54): ↑/↓ move the selection, Esc
    /// closes and restores prior focus — and because the root carries
    /// `PALETTE_CONTEXT` while open, this Esc can never reach the player
    /// (it never leaves the player, let alone exits fullscreen). Enter is
    /// deliberately not handled here: the palette input's `PressEnter`
    /// subscription runs the selection, exactly like the search field.
    /// Handled keys stop propagating so nothing underneath sees them.
    pub(crate) fn on_palette_key_down(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.palette_ctl.palette.is_open() {
            // Notifications popover (issue #80 B7b): Esc closes it —
            // except on the Player page, where `PlayerBack` owns
            // Escape in `PLAYER_CONTEXT` and must not be stolen from.
            if self.palette_ctl.notifications_open
                && event.keystroke.key == "escape"
                && !matches!(self.page, Page::Player)
            {
                self.palette_ctl.close_notifications();
                cx.notify();
                cx.stop_propagation();
            }
            return;
        }
        let key = match event.keystroke.key.as_str() {
            "up" => PaletteKey::Up,
            "down" => PaletteKey::Down,
            "escape" => PaletteKey::Escape,
            _ => return,
        };
        match self.palette_ctl.palette.handle_key(key) {
            PaletteEffect::Close => {
                // handle_key already closed the reducer state; restore
                // focus like close_palette(restore=true) without the
                // already-closed early return swallowing it.
                let prior = self.palette_ctl.palette_prior_focus.take();
                self.focus_prior_or_root(prior, window, cx);
                cx.notify();
            }
            PaletteEffect::Activate(id) => {
                self.run_palette_command_by_id(&id, window, cx);
            }
            PaletteEffect::None => {}
        }
        cx.stop_propagation();
    }

    /// Run the currently selected palette command (Enter path).
    pub(crate) fn run_selected_palette_command(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.palette_ctl.palette.is_open() {
            return; // a queued PressEnter after close must not re-run
        }
        let Some(id) = self
            .palette_ctl
            .palette
            .selected_id()
            .map(ToString::to_string)
        else {
            return;
        };
        self.run_palette_command_by_id(&id, window, cx);
    }

    /// Close the palette and dispatch one command through the existing
    /// shell actions only — page switches via [`Self::navigate_to_page`],
    /// search focus via [`Self::focus_search`], recent plays via the same
    /// `play_media` path (and `media_from_title` construction) as the
    /// History page, scan via `load_library`, diagnostics via the
    /// Settings page that hosts the section, sidebar via the toggle.
    fn run_palette_command_by_id(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((command, prior)) = self.palette_ctl.take_command_for_run(id) else {
            return;
        };
        self.record_recent_command(&command.id, cx);
        match command.action {
            PaletteAction::GoTo(page) => {
                self.navigate_to_page(page, cx);
                self.focus.focus(window, cx);
            }
            PaletteAction::OpenDiagnostics => {
                self.navigate_to_page(Page::Settings, cx);
                self.focus.focus(window, cx);
            }
            PaletteAction::FocusSearch => self.focus_search(window, cx),
            PaletteAction::ToggleSidebar => {
                self.collapsed = !self.collapsed;
                self.focus_prior_or_root(prior, window, cx);
                cx.notify();
            }
            PaletteAction::ScanLibrary => {
                // Same guard as the Library page's rescan button: never
                // overlap a scan already in flight.
                if self.library_ctl.library_state != LoadState::Loading {
                    self.library_ctl.library_state = LoadState::Loading;
                    self.load_library(cx);
                }
                self.focus_prior_or_root(prior, window, cx);
                cx.notify();
            }
            PaletteAction::PlayRecent {
                title,
                episode_label,
            } => {
                // Mirror the History page's play construction exactly,
                // plus the episode label the history row carries.
                let mut media = components::poster_card::media_from_title(&title, "History");
                if episode_label.is_some() {
                    media.kind = MediaKind::Episode;
                    media.episode_label.clone_from(&episode_label);
                }
                self.play_media(&media, window, cx);
            }
        }
    }

    /// Root key context for this frame: the palette context while the
    /// palette is open (focus trap, issue #54), else the player context
    /// on the Player page, else the general shell context.
    pub(crate) const fn root_key_context(&self) -> &'static str {
        if self.palette_ctl.palette.is_open() {
            super::navigation::PALETTE_CONTEXT
        } else if matches!(self.page, Page::Player) {
            pages::player::PLAYER_CONTEXT
        } else {
            super::navigation::CONTEXT
        }
    }

    /// Row-click handler for the palette panel, built from the shell's
    /// entity handle like every other page callback (see `build_handlers`).
    pub(crate) fn build_palette_run_handler(
        entity: &Entity<Self>,
    ) -> components::command_palette::PaletteRunHandler {
        let entity = entity.clone();
        Rc::new(move |id, window, cx| {
            entity.update(cx, |view, cx| {
                view.run_palette_command_by_id(&id, window, cx);
            });
        })
    }
}
