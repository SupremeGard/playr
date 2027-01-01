use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::app_helpers::navigation_away_should_close_player;
use super::super::navigation::Page;
use super::super::state::details_state::EpisodesState;
use super::super::state::navigation_state::NavEntry;
use super::super::state::settings_form_state::{SettingsNavigationState, SettingsTab};

#[derive(Clone, Copy, Debug)]
pub(super) enum TransitionFocus {
    Shell,
    SearchInput,
}

impl VistoraView {
    pub(crate) fn navigate_to_page(
        &mut self,
        page: Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.transition_to_page(page, TransitionFocus::Shell, window, cx);
    }

    pub(super) fn transition_to_page(
        &mut self,
        page: Page,
        focus: TransitionFocus,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.pin_locked() {
            return;
        }
        if navigation_away_should_close_player(self.player_ctl.backend.is_mounted(), page) {
            self.close_player(cx);
        }
        if self.page == Page::Player && page != Page::Player {
            self.interrupt_player_speed_hold(cx);
        }
        let page_changed = page != self.page;
        let previous_page = self.page;
        let leaving_player = self.page == Page::Player && page != Page::Player;
        let mut settings_focus = None;
        let mut reset_settings_scroll = page_changed;
        if page == Page::Settings {
            let previous_tab = SettingsNavigationState::active_tab(cx);
            let pending = SettingsNavigationState::take_pending(cx);
            let entering = previous_page != Page::Settings;
            let requested_tab = if let Some((tab, focus_profiles)) = pending {
                if focus_profiles && tab == SettingsTab::Profiles {
                    settings_focus = Some(SettingsNavigationState::ensure_profile_switch_focus(cx));
                }
                reset_settings_scroll = true;
                Some(tab)
            } else if entering {
                match previous_page {
                    Page::Player => Some(SettingsTab::Subtitles),
                    Page::Library => Some(SettingsTab::General),
                    _ => None,
                }
            } else {
                None
            };
            if let Some(tab) = requested_tab {
                SettingsNavigationState::set_active_tab(cx, tab);
                if entering || tab != previous_tab {
                    reset_settings_scroll = true;
                }
            } else if entering && SettingsNavigationState::raw_active_tab(cx).is_none() {
                SettingsNavigationState::set_active_tab(cx, SettingsTab::NetworkSafety);
            }
            let next_tab = SettingsNavigationState::active_tab(cx);
            if entering || requested_tab.is_some() || next_tab != previous_tab {
                SettingsNavigationState::reveal_tab(cx, next_tab);
            }
            if previous_tab == SettingsTab::Shortcuts && next_tab != SettingsTab::Shortcuts {
                self.settings_ctl.cancel_shortcut_capture();
            }
        }
        self.navigation.clear();
        if reset_settings_scroll {
            self.reset_page_scroll();
        }
        if page != Page::Settings {
            self.settings_ctl.cancel_shortcut_capture();
        }
        if page != Page::Player && self.shortcuts_overlay_open {
            self.close_shortcuts_overlay(window, cx, false);
        }
        self.page = page;
        if leaving_player {
            self.player_ctl.ui.close_menus();
            self.player_ctl.reset_subtitle_search();
            self.player_ctl.ui.close_goto_time();
            self.refresh_sleep_timer_task(cx);
        }
        self.sync_player_menu(cx);
        self.palette_ctl.close_notifications();
        self.palette_ctl.close_profile_menu();
        match focus {
            TransitionFocus::Shell => {
                if let Some(handle) = settings_focus {
                    window.focus(&handle, cx);
                } else {
                    self.focus.focus(window, cx);
                }
            }
            TransitionFocus::SearchInput => {
                let handle = gpui_kit::Focusable::focus_handle(self.search_ctl.input.read(cx), cx);
                handle.focus(window, cx);
            }
        }
        cx.notify();
    }

    pub(crate) fn reset_page_scroll(&mut self) {
        self.settings_ctl
            .page_scroll
            .set_offset(gpui_kit::point(gpui_kit::px(0.), gpui_kit::px(0.)));
    }

    pub(crate) fn remember_current_location(&mut self) {
        if self.page != Page::Player {
            let entry = NavEntry {
                page: self.page,
                scroll_offset: self.settings_ctl.page_scroll.offset(),
                details: (self.page == Page::Details).then(|| self.details_ctl.snapshot()),
                collection_id: (self.page == Page::Collection)
                    .then(|| self.collections_ctl.selected_collection.clone())
                    .flatten(),
            };
            self.navigation.push(entry);
        }
        self.reset_page_scroll();
    }

    #[must_use]
    pub(crate) fn details_back_label(&self) -> String {
        self.navigation
            .last()
            .map_or_else(|| "Back to Home".to_string(), NavEntry::back_label)
    }

    #[must_use]
    pub(crate) fn collection_back_label(&self) -> String {
        self.navigation
            .last()
            .map_or_else(|| "Back to Local library".to_string(), NavEntry::back_label)
    }

    fn restore_previous_location(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(entry) = self.navigation.pop() else {
            return false;
        };
        if entry.page == Page::Details
            && let Some(snapshot) = entry.details
        {
            self.details_ctl.restore(snapshot);
            if matches!(self.details_ctl.episodes_state, EpisodesState::Loading)
                && let Some(media) = self.details_ctl.selected.clone()
            {
                self.spawn_details_episodes_load(&media, cx);
            }
        }
        if entry.page == Page::Collection
            && let Some(collection_id) = entry.collection_id
        {
            self.collections_ctl.selected_collection = Some(collection_id);
        }
        self.page = entry.page;
        self.settings_ctl
            .page_scroll
            .set_offset(entry.scroll_offset);
        self.palette_ctl.close_notifications();
        self.palette_ctl.close_profile_menu();
        true
    }

    fn return_to_previous(&mut self, fallback: Page, window: &mut Window, cx: &mut Context<Self>) {
        if !self.restore_previous_location(cx) {
            self.navigate_to_page(fallback, window, cx);
        }
    }

    pub(crate) fn back_from_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            return;
        }
        self.return_to_previous(Page::Home, window, cx);
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn back_from_collection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            return;
        }
        self.return_to_previous(Page::Library, window, cx);
        self.focus.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn open_collection_page(&mut self, collection_id: String, cx: &mut Context<Self>) {
        if self.profiles_ctl.pin_locked() {
            return;
        }
        self.remember_current_location();
        self.collections_ctl.selected_collection = Some(collection_id);
        self.collections_ctl.collection_rename_target = None;
        self.collections_ctl.collection_delete_target = None;
        self.page = Page::Collection;
        self.palette_ctl.close_notifications();
        self.palette_ctl.close_profile_menu();
        cx.notify();
    }
}
