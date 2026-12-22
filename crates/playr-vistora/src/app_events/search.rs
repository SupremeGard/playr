use gpui_kit::component::WindowExt as _;
use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::components;
use super::super::navigation::Page;
use super::super::services::MediaRef;
use super::super::state::search_state::{SearchState, SearchSubmitPlan, plan_search_submit};

impl VistoraView {
    pub(crate) fn clear_search_recents_keep_focus(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clear_recent_searches(cx);
        let handle = gpui_kit::Focusable::focus_handle(self.search_ctl.input.read(cx), cx);
        handle.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn on_search_enter(
        &mut self,
        raw: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.pin_locked() {
            return;
        }
        let query = raw.trim();
        if query.is_empty() {
            return;
        }
        if self.page == Page::Search {
            self.submit_search(query, true, cx);
            return;
        }
        let direct = matches!(plan_search_submit(query), SearchSubmitPlan::Direct { .. });
        let ready_for_query = matches!(
            &self.search_ctl.state,
            SearchState::Ready { query: ready, .. } if ready == query
        );
        if ready_for_query {
            self.record_recent_search(query, true, cx);
            if let Some(top) = self.search_ctl.results.first().cloned() {
                if direct {
                    self.play_search_result(&top, window, cx);
                } else {
                    self.open_search_result(&top, window, cx);
                }
            }
            return;
        }
        if !direct
            && let Some(top) =
                components::search_panel::local_matches(&self.library_ctl.library, query)
                    .first()
                    .copied()
                    .cloned()
        {
            self.record_recent_search(query, true, cx);
            self.open_search_result(&top, window, cx);
            return;
        }
        self.submit_search(query, true, cx);
        if direct && let Some(top) = self.search_ctl.results.first().cloned() {
            self.play_search_result(&top, window, cx);
        }
    }

    pub(crate) fn open_search_result(
        &mut self,
        media: &MediaRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.pin_locked() {
            return;
        }
        self.record_search_activation(cx);
        self.cancel_search_debounce();
        self.search_ctl.bump_revision();
        self.dismiss_header_search(window, cx);
        self.open_details(media, window, cx);
    }

    pub(crate) fn play_search_result(
        &mut self,
        media: &MediaRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.pin_locked() {
            return;
        }
        self.record_search_activation(cx);
        self.cancel_search_debounce();
        self.search_ctl.bump_revision();
        self.play_media(media, window, cx);
        self.dismiss_header_search(window, cx);
    }

    fn record_search_activation(&mut self, cx: &mut Context<Self>) {
        let query = self.search_ctl.input.read(cx).value().trim().to_string();
        if !query.is_empty() {
            self.record_recent_search(&query, true, cx);
        }
    }

    pub(crate) fn play_search_link(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.pin_locked() {
            return;
        }
        let query = query.trim().to_string();
        if query.is_empty()
            || !matches!(plan_search_submit(&query), SearchSubmitPlan::Direct { .. })
        {
            return;
        }
        self.submit_search(&query, true, cx);
        if let Some(top) = self.search_ctl.results.first().cloned() {
            self.play_search_result(&top, window, cx);
        }
    }

    pub(crate) fn on_shell_key_down(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if event.keystroke.key != "/"
            || self.profiles_ctl.pin_locked()
            || self.palette_ctl.palette.is_open()
            || (self.page == Page::Player && self.player_ctl.player_fullscreen)
        {
            return;
        }
        let modifiers = event.keystroke.modifiers;
        if modifiers.control || modifiers.alt || modifiers.platform || modifiers.shift {
            return;
        }
        if window.has_focused_input(cx) {
            return;
        }
        self.focus_header_search(window, cx);
        cx.stop_propagation();
    }
}
