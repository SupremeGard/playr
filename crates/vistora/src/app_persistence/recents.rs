use gpui_kit::Context;

use super::super::app::VistoraView;
use super::super::persistence::{PersistErrorReport, PersistPayload};

impl VistoraView {
    pub(crate) fn record_recent_search(
        &mut self,
        query: &str,
        explicit: bool,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        if !self.search_ctl.record_explicit(query, explicit) {
            return;
        }
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        self.schedule_state_write(
            cx,
            &ctx,
            PersistPayload::SearchRecents(self.search_ctl.recent.clone()),
            PersistErrorReport::Silent,
        );
    }

    pub(crate) fn clear_recent_searches(&mut self, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        if !self.search_ctl.clear_recents() {
            return;
        }
        if let Some(ctx) = self.profile_ctx().cloned() {
            self.schedule_state_write(
                cx,
                &ctx,
                PersistPayload::SearchRecents(self.search_ctl.recent.clone()),
                PersistErrorReport::Silent,
            );
        }
        cx.notify();
    }

    pub(crate) fn record_recent_command(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.profiles_ctl.writes_blocked() {
            return;
        }
        if !self.palette_ctl.record_recent(id) {
            return;
        }
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        self.schedule_state_write(
            cx,
            &ctx,
            PersistPayload::CommandRecents(self.palette_ctl.recent_commands.clone()),
            PersistErrorReport::Silent,
        );
    }
}
