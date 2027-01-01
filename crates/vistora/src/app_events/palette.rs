use std::rc::Rc;

use gpui_kit::{Context, Entity, FocusHandle, Window};

use super::super::app::VistoraView;
use super::super::components;
use super::super::navigation::{FocusPalette, Page};
use super::super::pages;
use super::super::services::MediaKind;
use super::super::services::command_palette::{PaletteAction, PaletteEffect, PaletteKey};
use super::super::state::settings_form_state::{SettingsNavigationState, SettingsTab};

impl VistoraView {
    pub(crate) fn on_palette_query_changed(&mut self, query: &str, cx: &mut Context<Self>) {
        if !self.palette_ctl.palette.is_open() {
            return;
        }
        let visible = self.palette_ctl.visible_ids(query);
        self.palette_ctl.palette.set_query(query, visible);
        self.palette_ctl.palette_scroll.scroll_to_item(0);
        cx.notify();
    }

    fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() || self.palette_ctl.palette.is_open() {
            return;
        }
        self.palette_ctl.rebuild_commands(&self.history_ctl.history);
        let visible = self.palette_ctl.visible_ids("");
        self.palette_ctl.close_notifications();
        self.palette_ctl.close_profile_menu();
        self.palette_ctl.palette_prior_focus = window.focused(cx);
        self.palette_ctl.palette.open(visible);
        self.palette_ctl.palette_scroll.scroll_to_item(0);
        self.palette_ctl.palette_input.update(cx, |state, cx| {
            state.set_value(String::new(), window, cx);
        });
        let handle = gpui_kit::Focusable::focus_handle(self.palette_ctl.palette_input.read(cx), cx);
        handle.focus(window, cx);
        cx.notify();
    }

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

    pub(crate) fn on_palette_key_down(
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
        {
            if self.handle_shortcut_capture_key(event, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if self.shortcuts_overlay_open {
            if self.handle_shortcuts_overlay_key(event, window, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if !self.palette_ctl.palette.is_open() {
            if event.keystroke.key == "escape" {
                if self.header_search_focused(window, cx) {
                    self.dismiss_header_search(window, cx);
                    cx.stop_propagation();
                } else if self.palette_ctl.profile_menu_open {
                    self.palette_ctl.close_profile_menu();
                    self.focus_avatar_trigger(window, cx);
                    cx.notify();
                    cx.stop_propagation();
                } else if self.palette_ctl.notifications_open && !matches!(self.page, Page::Player)
                {
                    self.palette_ctl.close_notifications();
                    self.focus_avatar_trigger(window, cx);
                    cx.notify();
                    cx.stop_propagation();
                }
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
                let prior = self.palette_ctl.palette_prior_focus.take();
                self.focus_prior_or_root(prior, window, cx);
                cx.notify();
            }
            PaletteEffect::None => {
                self.palette_ctl
                    .palette_scroll
                    .scroll_to_item(self.palette_ctl.palette.selected_index());
                cx.notify();
            }
        }
        cx.stop_propagation();
    }

    pub(crate) fn run_selected_palette_command(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.palette_ctl.palette.is_open() {
            return;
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

    fn run_palette_command_by_id(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((command, prior)) = self.palette_ctl.take_command_for_run(id) else {
            return;
        };
        self.record_recent_command(&command.id, cx);
        match command.action {
            PaletteAction::GoTo(destination) => {
                let page = Page::from(destination);
                if page == Page::Settings {
                    SettingsNavigationState::request_tab(cx, SettingsTab::General);
                }
                self.navigate_to_page(page, window, cx);
            }
            PaletteAction::OpenDiagnostics => {
                SettingsNavigationState::request_tab(cx, SettingsTab::Diagnostics);
                self.navigate_to_page(Page::Settings, window, cx);
            }
            PaletteAction::FocusSearch => self.focus_search(window, cx),
            PaletteAction::ScanLibrary => {
                self.start_library_rescan(cx);
                self.focus_prior_or_root(prior, window, cx);
                cx.notify();
            }
            PaletteAction::PlayRecent {
                title,
                episode_label,
            } => {
                let mut media = components::poster_card::media_from_title(&title, "History");
                if episode_label.is_some() {
                    media.kind = MediaKind::Episode;
                    media.episode_label.clone_from(&episode_label);
                }
                self.play_media(&media, window, cx);
            }
        }
    }

    pub(crate) fn root_key_context(&self, window: &Window, cx: &Context<Self>) -> &'static str {
        super::root_key_context_for(
            self.palette_ctl.palette.is_open(),
            matches!(self.page, Page::Player),
            self.header_search_focused(window, cx),
        )
    }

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

#[must_use]
pub(crate) const fn root_key_context_for(
    palette_open: bool,
    on_player: bool,
    header_search_focused: bool,
) -> &'static str {
    if palette_open {
        super::super::navigation::PALETTE_CONTEXT
    } else if on_player && !header_search_focused {
        pages::player::PLAYER_CONTEXT
    } else {
        super::super::navigation::CONTEXT
    }
}
