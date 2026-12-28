use std::time::Instant;

use gpui_kit::{AppContext as _, Context, Window};

use super::super::app::VistoraView;
use super::super::services::profile_service::{self, PinVerify};
use super::super::services::profile_snapshot::{self, ProfileSnapshot};
use super::super::services::settings_service::{self, UserSettings};
use super::super::services::{ProfileContext, visibility_service};
use super::super::state::profiles_state::PinSubmitGate;

struct PinUnlockLoad {
    settings: UserSettings,
    profile_ctx: ProfileContext,
    lists: ProfileSnapshot,
}

fn load_pin_unlock_state(
    state_root: Option<&std::path::Path>,
    visibility: visibility_service::VisibilityPolicy,
) -> super::super::services::error::Result<PinUnlockLoad> {
    let settings = settings_service::load_for_boot(state_root)?;
    let slug = profile_service::parse_profile_slug(Some(&settings.profile));
    let profile_ctx =
        ProfileContext::with_state_root(slug, state_root.map(std::path::Path::to_path_buf));
    let lists = profile_snapshot::load(&profile_ctx, visibility);
    Ok(PinUnlockLoad {
        settings,
        profile_ctx,
        lists,
    })
}

impl VistoraView {
    pub(crate) fn switch_profile_from_pin_gate(&mut self, slug: &str, cx: &mut Context<Self>) {
        let allowed = self
            .profiles_ctl
            .pin_gate
            .as_ref()
            .is_some_and(|gate| gate.corrupt && gate.slug != slug);
        if !allowed {
            return;
        }
        if let Some(gate) = &mut self.profiles_ctl.pin_gate {
            gate.message = None;
        }
        cx.notify();
        self.switch_profile_flushing_pending(slug, cx);
    }

    pub(crate) fn submit_pin_gate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let slug = {
            let Some(gate) = &mut self.profiles_ctl.pin_gate else {
                return;
            };
            match gate.begin_submit(Instant::now()) {
                PinSubmitGate::Busy => return,
                PinSubmitGate::Throttled => {
                    Self::clear_input(&self.profiles_ctl.pin_gate_input.clone(), window, cx);
                    cx.notify();
                    return;
                }
                PinSubmitGate::Ready(slug) => slug,
            }
        };
        let pin = Self::raw_input_value(&self.profiles_ctl.pin_gate_input.clone(), cx);
        Self::clear_input(&self.profiles_ctl.pin_gate_input.clone(), window, cx);
        cx.notify();
        let state_root = self.profiles_ctl.state_root.clone();
        let task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    profile_service::verify_pin(state_root.as_deref(), &slug, &pin)
                })
                .await;
            let updated = this.update_in(cx, |view, _window, cx| {
                view.complete_pin_gate(result, cx);
            });
            if updated.is_err() {
                tracing::debug!("PIN gate completion ignored: view closed");
            }
        });
        task.detach();
    }

    fn complete_pin_gate(
        &mut self,
        result: super::super::services::error::Result<PinVerify>,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(PinVerify::Correct | PinVerify::Unprotected) => {
                self.finish_pin_unlock(cx);
                return;
            }
            rest => {
                if let Some(gate) = &mut self.profiles_ctl.pin_gate {
                    gate.apply_failure_outcome(&rest);
                }
            }
        }
        cx.notify();
    }

    fn finish_pin_unlock(&mut self, cx: &mut Context<Self>) {
        let Some(expected_slug) = self
            .profiles_ctl
            .pin_gate
            .as_ref()
            .map(|gate| gate.slug.clone())
        else {
            return;
        };
        let state_root = self.profiles_ctl.state_root.clone();
        let visibility = self.profiles_ctl.visibility;
        Self::spawn_background_task(
            cx,
            move || load_pin_unlock_state(state_root.as_deref(), visibility),
            move |view, window, cx, result| {
                view.apply_pin_unlock(expected_slug, result, window, cx);
            },
        );
    }

    fn apply_pin_unlock(
        &mut self,
        expected_slug: String,
        result: super::super::services::error::Result<PinUnlockLoad>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .profiles_ctl
            .pin_gate
            .as_ref()
            .map(|gate| gate.slug.as_str())
            != Some(expected_slug.as_str())
        {
            return;
        }
        let Some(gate) = self.profiles_ctl.take_pin_gate() else {
            return;
        };
        match result {
            Ok(unlock) => self.apply_unlocked_state(unlock, window, cx),
            Err(error) => {
                let message = self.profiles_ctl.fail_boot(error.to_string());
                self.settings_ctl.settings = UserSettings {
                    profile: gate.slug.clone(),
                    ..UserSettings::default()
                };
                self.apply_accessibility_settings(cx);
                self.set_status_error(message, cx);
            }
        }
        cx.notify();
    }

    fn apply_unlocked_state(
        &mut self,
        unlock: PinUnlockLoad,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let PinUnlockLoad {
            settings,
            profile_ctx,
            lists,
        } = unlock;
        let ProfileSnapshot {
            recents,
            recent_commands,
            watchlist,
            collections,
            ratings,
        } = lists;
        self.settings_ctl.settings = settings;
        self.profiles_ctl.profile_ctx = Some(profile_ctx);
        self.seed_settings_inputs(window, cx);
        self.explore_ctl.catalog_filters = self.settings_ctl.settings.catalog_filters.clone();
        let query = self.explore_ctl.catalog_filters.query.clone();
        self.explore_ctl
            .explore_query
            .update(cx, |state, cx| state.set_value(query, window, cx));
        self.search_ctl.set_recents(recents);
        self.palette_ctl.set_recent_commands(recent_commands);
        self.watchlist_ctl.replace_watchlist(watchlist);
        self.collections_ctl.apply_ratings(ratings);
        self.collections_ctl.replace_collections(collections);
        self.load_history(cx);
        self.load_downloads(cx);
        self.load_library(cx);
        self.load_diagnostics(cx);
        self.load_trending(cx);
    }

    pub(super) fn seed_settings_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (input, value) in self.settings_ctl.seed_pairs() {
            input.update(cx, |state, cx| {
                state.set_value(value, window, cx);
            });
        }
        self.apply_accessibility_settings(cx);
    }
}
