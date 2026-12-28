mod controllers;
mod inputs;

use std::env::var;

use gpui_kit::{AppContext as _, Context, Window};

use self::controllers::ProfilesBoot;
use super::app::VistoraView;
use super::app_helpers::StatusMessage;
use super::components::hero::{REDUCE_MOTION_ENV, env_sets_reduce_motion};
use super::components::states::LoadState;
use super::navigation::Page;
use super::services::storage_service;
use super::services::system_integration::SystemIntegration;
use super::services::visibility_service;
use super::state::collections_state::CollectionsState;
use super::state::details_state::DetailsState;
use super::state::history_state::HistoryState;
use super::state::home_state::HomeState;
use super::state::navigation_state::NavigationHistory;
use super::state::profiles_state::{BootPlan, ProfilesState};

fn boot_presentation_mode(
    env: impl Fn(&str) -> Option<String>,
) -> super::player_backend::PresentationMode {
    super::player_backend::PresentationMode::parse(env("PLAYR_VISTORA_PRESENTATION").as_deref())
}

fn boot_native_player_requested(env_value: Option<&str>) -> bool {
    if cfg!(feature = "vistora-tests") {
        super::player_backend::native_player_requested_from_env(env_value, false)
    } else {
        super::player_backend::native_player_requested(env_value)
    }
}

impl VistoraView {
    fn finish_boot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let boot_query = self.explore_ctl.catalog_filters.query.clone();
        if !boot_query.is_empty() {
            self.explore_ctl.explore_query.update(cx, |state, cx| {
                state.set_value(boot_query, window, cx);
            });
        }
        if self.profiles_ctl.profile_boot_error.is_none() && self.profiles_ctl.pin_gate.is_none() {
            self.load_history(cx);
            self.load_downloads(cx);
        }
        if self.profiles_ctl.pin_gate.is_none() {
            if !self.profiles_ctl.boot_blocked() {
                self.load_library(cx);
                self.load_diagnostics(cx);
                self.load_trending(cx);
            }
            self.focus.focus(window, cx);
        } else {
            let handle =
                gpui_kit::Focusable::focus_handle(self.profiles_ctl.pin_gate_input.read(cx), cx);
            handle.focus(window, cx);
        }
        if !self.profiles_ctl.boot_blocked() {
            let sweep_task = cx.spawn(async move |_this, cx| {
                let report = cx
                    .background_spawn(async { storage_service::sweep_expired_temps() })
                    .await;
                if report.removed_entries > 0 || report.refused_roots > 0 {
                    tracing::info!(
                        removed = report.removed_entries,
                        refused = report.refused_roots,
                        "storage: startup expired-temp sweep"
                    );
                }
            });
            sweep_task.detach();
        }
        if self.status.is_some() {
            self.schedule_status_dismiss(cx);
        }
    }

    pub(super) const fn boot_history_state(blocked: bool) -> LoadState {
        if blocked {
            LoadState::Ready
        } else {
            LoadState::Loading
        }
    }

    /// Build the shell and kick off the initial background loads.
    #[expect(
        clippy::too_many_lines,
        reason = "boot wires every shell input, controller, and subscription in one constructor"
    )]
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        #[cfg(feature = "native-player")]
        super::player_backend::init_decode_override(var("PLAYR_VISTORA_HWDEC").ok().as_deref());
        let native_player_requested =
            boot_native_player_requested(var("PLAYR_VISTORA_NATIVE_PLAYER").ok().as_deref());
        let presentation = boot_presentation_mode(|name| var(name).ok());
        let (search, subscription) = Self::new_search_input(window, cx);
        let focus = cx.focus_handle().tab_stop(true);
        let (palette_input, palette_subscription) = Self::new_palette_input(window, cx);
        let (explore_query, explore_query_subscription) = Self::new_explore_query(window, cx);
        let (filter_preset_name, filter_preset_subscription) =
            Self::new_filter_preset_input(window, cx);
        let (pin_gate_input, pin_gate_subscription) = Self::new_pin_gate_input(window, cx);
        let (downloads_input, downloads_subscription) = Self::new_downloads_input(window, cx);
        let (share_input, export_input, share_subscription, export_subscription) =
            Self::new_share_dialog_inputs(window, cx);
        let (subtitle_search_title, subtitle_search_language, subtitle_search_subscriptions) =
            Self::new_player_subtitle_search_inputs(window, cx);
        let (video_filter_input, video_filter_subscription) =
            Self::new_player_video_filter_input(window, cx);
        let (audio_filter_input, audio_preset_name_input, audio_effects_subscriptions) =
            Self::new_player_audio_effects_inputs(window, cx);
        let (goto_time_input, goto_time_subscription) =
            Self::new_player_goto_time_input(window, cx);

        let visibility = visibility_service::VisibilityPolicy::from_env();
        let boot_plan = ProfilesState::boot_plan(visibility);
        let (backup_dir, state_root) = (boot_plan.backup_dir(), boot_plan.state_root.clone());
        let BootPlan {
            settings,
            profile_boot_error,
            profile_ctx,
            pin_gate,
            current_profile,
            profile_list,
            initial_recents,
            initial_recent_commands,
            initial_watchlist,
            initial_collections,
            initial_ratings,
            state_lock,
            ..
        } = boot_plan;
        let (collection_new_name, collection_rename) = Self::new_collection_inputs(window, cx);
        let settings_inputs = Self::new_settings_inputs(window, cx, &settings, &backup_dir);
        let profile_inputs = Self::new_profile_inputs(window, cx);
        let (persistence, quit_subscription) = Self::new_persistence(cx);
        let focus_lost_subscription = Self::focus_lost_subscription(window, cx);
        let boot_blocked = profile_boot_error.is_some() || pin_gate.is_some();
        let status = profile_boot_error.clone().map(StatusMessage::error);
        let system_reduce_motion = cx.reduce_motion();
        let shortcuts_overlay_focus = cx.focus_handle().tab_stop(true);
        let (system_integration, media_commands_receiver) = SystemIntegration::new();

        let mut view = Self {
            page: Page::Home,
            focus,
            avatar_focus: cx.focus_handle().tab_stop(true),
            details_back_focus: cx.focus_handle().tab_stop(true),
            navigation: NavigationHistory::new(),
            env_reduce_motion: env_sets_reduce_motion(var(REDUCE_MOTION_ENV).ok().as_deref()),
            system_reduce_motion,
            root_underlay_active: false,
            window_was_active: false,
            shortcuts_overlay_open: false,
            shortcuts_overlay_prior_focus: None,
            shortcuts_overlay_focus,
            shortcuts_overlay_scroll: gpui_kit::ScrollHandle::new(),
            player_chrome_bounds: std::rc::Rc::new(std::cell::Cell::new(None)),
            player_seek_bounds: std::rc::Rc::new(std::cell::Cell::new(None)),
            _subscriptions: vec![
                subscription,
                explore_query_subscription,
                filter_preset_subscription,
                palette_subscription,
                pin_gate_subscription,
                downloads_subscription,
                share_subscription,
                export_subscription,
                quit_subscription,
                focus_lost_subscription,
            ]
            .into_iter()
            .chain(subtitle_search_subscriptions)
            .chain(std::iter::once(video_filter_subscription))
            .chain(audio_effects_subscriptions)
            .chain(std::iter::once(goto_time_subscription))
            .collect(),
            search_debounce_task: None,
            history_ctl: HistoryState::new(Self::boot_history_state(boot_blocked)),
            downloads_ctl: Self::new_downloads_ctl(downloads_input, share_input, export_input),
            library_ctl: Self::new_library_ctl(boot_blocked),
            search_ctl: Self::new_search_ctl(search, initial_recents),
            palette_ctl: Self::new_palette_ctl(palette_input, initial_recent_commands),
            details_ctl: DetailsState::new(),
            trending_ctl: Self::new_trending_ctl(boot_blocked),
            explore_ctl: Self::new_explore_ctl(explore_query, filter_preset_name, &settings, cx),
            settings_ctl: Self::new_settings_ctl(settings_inputs, settings),
            player_ctl: Self::new_player_ctl(
                native_player_requested,
                presentation,
                subtitle_search_title,
                subtitle_search_language,
                video_filter_input,
                audio_filter_input,
                audio_preset_name_input,
                goto_time_input,
            ),
            watchlist_ctl: Self::new_watchlist_ctl(initial_watchlist),
            collections_ctl: CollectionsState::new(
                initial_collections,
                initial_ratings,
                collection_new_name,
                collection_rename,
            ),
            home_ctl: HomeState::new(),
            status,
            status_generation: 0,
            status_task: None,
            profiles_ctl: Self::new_profiles_ctl(
                ProfilesBoot {
                    current_profile,
                    profile_list,
                    profile_boot_error,
                    profile_ctx,
                    state_root,
                    state_lock,
                    pin_gate,
                },
                profile_inputs,
                pin_gate_input,
                visibility,
            ),
            persistence,
            system_integration,
            media_commands_task: None,
        };
        if let Some(mut receiver) = media_commands_receiver {
            let task = cx.spawn(async move |this, cx| {
                while let Ok(command) = receiver.recv().await {
                    let _ = this.update_in(cx, |view, window, cx| {
                        view.handle_media_remote_command(command, window, cx);
                    });
                }
            });
            view.media_commands_task = Some(task);
        }
        view.apply_accessibility_settings(cx);
        view.finish_boot(window, cx);
        view
    }
}

#[cfg(test)]
mod tests {
    use super::boot_presentation_mode;
    use crate::player_backend::PresentationMode;

    fn env_with(value: Option<&str>) -> impl Fn(&str) -> Option<String> {
        let value = value.map(str::to_string);
        move |name| {
            (name == "PLAYR_VISTORA_PRESENTATION")
                .then(|| value.clone())
                .flatten()
        }
    }

    #[test]
    fn boot_presentation_parses_override_and_defaults_to_auto() {
        assert_eq!(
            boot_presentation_mode(env_with(None)),
            PresentationMode::Auto
        );
        assert_eq!(
            boot_presentation_mode(env_with(Some("software"))),
            PresentationMode::Software
        );
        assert_eq!(
            boot_presentation_mode(env_with(Some("gpu"))),
            PresentationMode::Gpu
        );
        assert_eq!(
            boot_presentation_mode(env_with(Some(" Auto "))),
            PresentationMode::Auto
        );
    }
}
