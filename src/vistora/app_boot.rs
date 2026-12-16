//! Shell construction and boot wiring extracted from `app.rs` (issue #126):
//! retained input/form constructors, controller-state constructors, `new`
//! and the post-construction boot sequence (`finish_boot`). Inherent impl
//! placement in a sibling module changes no behaviour; state ownership
//! stays in the `*_ctl` cluster states.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::{AppContext as _, Context, Entity, Subscription, Window};

use super::app::VistoraView;
use super::app_helpers::{ProfileInputs, SettingsInputs, StatusMessage};
use super::components::states::LoadState;
use super::navigation::Page;
use super::pages;
use super::pages::search::SearchState;
use super::player_shell::{ChromePhase, PlayerShellState};
use super::services::catalog_service::{CatalogFilters, ExploreSource, PagedCatalog};
use super::services::command_palette::PaletteState;
use super::services::diagnostics_service;
use super::services::library_service;
use super::services::profile_service::Avatar;
use super::services::settings_service::UserSettings;
use super::services::storage_service;
use super::services::visibility_service;
use super::state::collections_state::CollectionsState;
use super::state::details_state::DetailsState;
use super::state::explore_state::ExploreState;
use super::state::history_state::HistoryState;
use super::state::home_state::HomeState;
use super::state::library_state::LibraryState;
use super::state::palette_state::PaletteShellState;
use super::state::player_ui_state::PlayerUiState;
use super::state::profiles_state::{BootPlan, ProfilesState};
use super::state::search_state::ShellSearchState;
use super::state::settings_form_state::SettingsFormState;
use super::state::trending_state::TrendingState;
use super::state::watchlist_state::WatchlistState;

impl VistoraView {
    /// Explore search-within field and its subscription: every edit
    /// mirrors the text into `catalog_filters.query` (the pure service
    /// trims/matches it in `apply`).
    fn new_explore_query(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("Search within your library…"));
        let subscription = cx.subscribe_in(&input, window, |this, state, event, _window, cx| {
            if matches!(event, InputEvent::Change | InputEvent::PressEnter { .. }) {
                this.explore_ctl.catalog_filters.query = state.read(cx).value().to_string();
                cx.notify();
            }
        });
        (input, subscription)
    }

    /// Retained Settings form fields, seeded from the loaded settings.
    /// `backup_dir` is the state directory the backup-path prefill
    /// resolves against (issue #85): the boot-resolved profile's dir,
    /// or — only on boot error, when there is no ctx — the boot-captured
    /// tolerant fallback dir, preserving the prefill exactly.
    fn new_settings_inputs(
        window: &mut Window,
        cx: &mut Context<Self>,
        settings: &UserSettings,
        backup_dir: &std::path::Path,
    ) -> SettingsInputs {
        let player =
            cx.new(|cx| InputState::new(window, cx).default_value(settings.player.clone()));
        let subtitle = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.subtitle_lang.clone().unwrap_or_default())
        });
        let library = cx
            .new(|cx| InputState::new(window, cx).default_value(settings.library_dirs.join("; ")));
        let ytdlp = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.ytdlp_bin.clone().unwrap_or_default())
        });
        let tmdb_key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .default_value(settings.tmdb_api_key.clone().unwrap_or_default())
        });
        let vpn = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(settings.vpn_iface.clone().unwrap_or_default())
        });
        let artwork_cap = cx.new(|cx| {
            InputState::new(window, cx).default_value(settings.artwork_cache_cap_mib.to_string())
        });
        let backup_path = cx.new(|cx| {
            InputState::new(window, cx).default_value(
                storage_service::default_backup_path(backup_dir)
                    .display()
                    .to_string(),
            )
        });
        SettingsInputs {
            player,
            subtitle,
            library,
            ytdlp,
            tmdb_key,
            vpn,
            artwork_cap,
            backup_path,
        }
    }

    /// Retained Profiles form fields (issue #57).
    fn new_profile_inputs(window: &mut Window, cx: &mut Context<Self>) -> ProfileInputs {
        let new_slug =
            cx.new(|cx| InputState::new(window, cx).placeholder("New profile slug (e.g. alice)"));
        let new_name =
            cx.new(|cx| InputState::new(window, cx).placeholder("Display name (optional)"));
        let rename = cx.new(|cx| {
            InputState::new(window, cx).placeholder("Display name (blank shows the slug)")
        });
        let delete =
            cx.new(|cx| InputState::new(window, cx).placeholder("Type the slug to confirm"));
        let pin_current = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Current PIN")
        });
        let pin_new = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("New PIN")
        });
        let pin_confirm = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Confirm new PIN")
        });
        ProfileInputs {
            new_slug,
            new_name,
            rename,
            delete,
            pin_current,
            pin_new,
            pin_confirm,
        }
    }

    fn new_search_input(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        let search = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search titles, paste a URL or magnet, or name a local file…")
        });
        let subscription =
            cx.subscribe_in(
                &search,
                window,
                |this, state, event, _window, cx| match event {
                    InputEvent::PressEnter { .. } => {
                        let query = state.read(cx).value().to_string();
                        this.submit_search(&query, true, cx);
                    }
                    InputEvent::Change => {
                        let query = state.read(cx).value().to_string();
                        this.on_search_text_changed(&query, cx);
                    }
                    _ => {}
                },
            );
        (search, subscription)
    }

    fn new_palette_input(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        // Command-palette filter field (issue #54): same retained-input
        // pattern as the topbar search. Typing only re-filters (Change);
        // Enter arrives as PressEnter and runs the selected command.
        // Up/Down/Escape are handled by the root key-down listener.
        let palette_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Type a command…  ↑↓ to move, Enter to run, Esc to close")
        });
        let palette_subscription = cx.subscribe_in(
            &palette_input,
            window,
            |this, state, event, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    this.run_selected_palette_command(window, cx);
                }
                InputEvent::Change => {
                    let query = state.read(cx).value().to_string();
                    this.on_palette_query_changed(&query, cx);
                }
                _ => {}
            },
        );
        (palette_input, palette_subscription)
    }

    fn new_filter_preset_input(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        // Preset-name field (issue #61): Enter saves the current
        // Explore/Library filter set under the typed name.
        let filter_preset_name =
            cx.new(|cx| InputState::new(window, cx).placeholder("Preset name"));
        let filter_preset_subscription = cx.subscribe_in(
            &filter_preset_name,
            window,
            |this, _state, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_filter_preset_name(window, cx);
                }
            },
        );
        (filter_preset_name, filter_preset_subscription)
    }

    fn new_pin_gate_input(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Subscription) {
        // Boot PIN-gate field (issue #58): masked, Enter submits. Only
        // rendered while `pin_gate` is set; created unconditionally like
        // every other retained input.
        let pin_gate_input =
            cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("PIN"));
        let pin_gate_subscription = cx.subscribe_in(
            &pin_gate_input,
            window,
            |this, _state, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_pin_gate(window, cx);
                }
            },
        );

        (pin_gate_input, pin_gate_subscription)
    }

    fn new_library_ctl(pin_locked: bool) -> LibraryState {
        LibraryState {
            library: Vec::new(),
            library_dirs: Vec::new(),
            library_state: if pin_locked {
                LoadState::Ready
            } else {
                LoadState::Loading
            },
            library_generation: 0,
            library_scan_report: library_service::ScanReport::default(),
            library_scan_progress: library_service::ScanProgress::default(),
            library_scan_cancel: None,
            library_sizes: BTreeMap::new(),
            duplicate_view: false,
            duplicate_hashes: library_service::HashCache::new(),
            duplicate_hash_running: false,
            duplicate_hash_progress: library_service::HashProgress::default(),
            duplicate_hash_generation: 0,
            duplicate_hash_cancel: None,
            duplicate_hash_message: None,
            duplicate_hash_playback_blocked: std::sync::Arc::new(AtomicBool::new(false)),
            pool_rev: 0,
        }
    }

    const fn new_search_ctl(input: Entity<InputState>, recent: Vec<String>) -> ShellSearchState {
        ShellSearchState {
            input,
            state: SearchState::Idle,
            results: Vec::new(),
            revision: 0,
            recent,
        }
    }

    fn new_palette_ctl(
        input: Entity<InputState>,
        recent_commands: Vec<String>,
    ) -> PaletteShellState {
        PaletteShellState {
            palette_input: input,
            palette: PaletteState::new(),
            palette_commands: Vec::new(),
            recent_commands,
            palette_prior_focus: None,
            notifications_open: false,
        }
    }

    const fn new_trending_ctl(pin_locked: bool) -> TrendingState {
        TrendingState {
            trending_movies: Vec::new(),
            trending_state: if pin_locked {
                LoadState::Ready
            } else {
                LoadState::Loading
            },
            trending_tv: Vec::new(),
            popular_movies: Vec::new(),
            popular_tv: Vec::new(),
        }
    }

    fn new_explore_ctl(
        explore_query: Entity<InputState>,
        filter_preset_name: Entity<InputState>,
        settings: &UserSettings,
    ) -> ExploreState {
        ExploreState {
            explore_query,
            filter_preset_name,
            catalog_filters: settings.catalog_filters.clone(),
            explore_source: ExploreSource::Library,
            explore_filters_visible: true,
            explore_catalog: PagedCatalog::new(),
            explore_remote_state: LoadState::Ready,
            explore_loading_more: false,
            explore_load_error: None,
            explore_generation: 0,
            search_filters: CatalogFilters::default(),
        }
    }

    fn new_settings_ctl(inputs: SettingsInputs, settings: UserSettings) -> SettingsFormState {
        SettingsFormState {
            settings,
            settings_player: inputs.player,
            settings_subtitle: inputs.subtitle,
            settings_library: inputs.library,
            settings_ytdlp: inputs.ytdlp,
            settings_tmdb: inputs.tmdb_key,
            settings_vpn: inputs.vpn,
            settings_artwork_cap: inputs.artwork_cap,
            settings_backup_path: inputs.backup_path,
            storage_confirm: None,
            storage_message: None,
            page_scroll: gpui_kit::ScrollHandle::new(),
        }
    }

    fn new_player_ctl() -> PlayerShellState {
        PlayerShellState {
            ui: PlayerUiState::default(),
            player_completed: false,
            player_session_started_at: None,
            autoplay_consumed_generation: None,
            up_next_pending: None,
            player_rate: 1.0,
            player_prefs_apply_stage: 0,
            player_audio_track_seed_pending: false,
            player_return_page: None,
            external_launch_in_progress: false,
            pending_fallback_position: None,
            pending_resume_secs: None,
            player_media: None,
            player_webview: None,
            player_polling: false,
            player_ipc_rx: None,
            last_esc_seq: 0,
            last_fs_seq: 0,
            last_spd_seq: 0,
            last_nxt_seq: 0,
            last_prv_seq: 0,
            last_ipc_at: None,
            last_back_at: None,
            last_fullscreen_at: None,
            last_cycle_speed_at: None,
            last_episode_nav_at: None,
            player_fullscreen: false,
            fullscreen_set_at: None,
            chrome_phase: ChromePhase::Visible,
            last_pointer_activity: Instant::now(),
            last_page_key: String::new(),
            last_mouse_pos: None,
            served_player: None,
            served_live_stats: None,
            webview_build_outcome: diagnostics_service::WebViewBuildOutcome::NotAttempted,
            remuxed_player_path: None,
            tracked_player_html_path: None,
            player_subtitle_lang: None,
            player_subtitle_explicit: false,
            serve_generation: 0,
        }
    }

    fn finish_boot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Issue #61: seed the search-within field from the restored
        // filter set's query (`set_value` emits no `Change`, so the
        // subscription does not echo it back).
        let boot_query = self.explore_ctl.catalog_filters.query.clone();
        if !boot_query.is_empty() {
            self.explore_ctl.explore_query.update(cx, |state, cx| {
                state.set_value(boot_query, window, cx);
            });
        }
        if self.profiles_ctl.profile_boot_error.is_none() && self.profiles_ctl.pin_gate.is_none() {
            self.load_history(cx);
        }
        // Issue #58: while PIN-locked, every load stays deferred until
        // `finish_pin_unlock` runs them after a correct PIN. (The
        // boot-error path keeps its existing library/diagnostics/
        // trending loads in the branch below — unchanged by this gate.)
        if self.profiles_ctl.pin_gate.is_none() {
            self.load_library(cx);
            self.load_diagnostics(cx);
            self.load_trending(cx);
        } else {
            let handle =
                gpui_kit::Focusable::focus_handle(self.profiles_ctl.pin_gate_input.read(cx), cx);
            handle.focus(window, cx);
        }
        // Issue #68 startup orphan sweep: background and
        // unconditional — PIN/boot gates do not apply because it
        // touches only machine temp space under our own known temp
        // names, never profile data (see `storage_service`).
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
        self.tasks.push(sweep_task);
    }

    /// Retained collection name inputs shared by Library and Details.
    fn new_collection_inputs(
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Entity<InputState>) {
        let new_name = cx.new(|cx| InputState::new(window, cx).placeholder("New collection name"));
        let rename = cx.new(|cx| InputState::new(window, cx).placeholder("Collection name"));
        (new_name, rename)
    }

    /// Build the shell and kick off the initial background loads.
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (search, subscription) = Self::new_search_input(window, cx);
        let focus = cx.focus_handle().tab_stop(true);
        let (palette_input, palette_subscription) = Self::new_palette_input(window, cx);
        let (explore_query, explore_query_subscription) = Self::new_explore_query(window, cx);
        let (filter_preset_name, filter_preset_subscription) =
            Self::new_filter_preset_input(window, cx);
        let (pin_gate_input, pin_gate_subscription) = Self::new_pin_gate_input(window, cx);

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
            ..
        } = boot_plan;
        let (collection_new_name, collection_rename) = Self::new_collection_inputs(window, cx);
        let settings_inputs = Self::new_settings_inputs(window, cx, &settings, &backup_dir);
        let profile_inputs = Self::new_profile_inputs(window, cx);
        let (persistence, quit_subscription) = Self::new_persistence(cx);

        let mut view = Self {
            page: Page::Home,
            collapsed: false,
            focus,
            _subscriptions: vec![
                subscription,
                explore_query_subscription,
                filter_preset_subscription,
                palette_subscription,
                pin_gate_subscription,
                quit_subscription,
            ],
            tasks: Vec::new(),
            history_ctl: HistoryState::new(if profile_boot_error.is_some() || pin_gate.is_some() {
                LoadState::Ready
            } else {
                LoadState::Loading
            }),
            library_ctl: Self::new_library_ctl(pin_gate.is_some()),
            search_ctl: Self::new_search_ctl(search, initial_recents),
            palette_ctl: Self::new_palette_ctl(palette_input, initial_recent_commands),
            details_ctl: DetailsState::new(),
            trending_ctl: Self::new_trending_ctl(pin_gate.is_some()),
            explore_ctl: Self::new_explore_ctl(explore_query, filter_preset_name, &settings),
            settings_ctl: Self::new_settings_ctl(settings_inputs, settings),
            player_ctl: Self::new_player_ctl(),
            watchlist_ctl: WatchlistState {
                watchlist: initial_watchlist,
                watchlist_rev: 0,
                watchlist_tab: pages::watchlist::WatchlistTab::All,
                visible_watchlist_cache: std::cell::RefCell::new(None),
                enriched_cache: std::cell::RefCell::new(None),
            },
            collections_ctl: CollectionsState::new(
                initial_collections,
                initial_ratings,
                collection_new_name,
                collection_rename,
            ),
            home_ctl: HomeState::new(),
            status: profile_boot_error.clone().map(StatusMessage::error),
            profiles_ctl: ProfilesState {
                current_profile,
                profiles: profile_list.profiles,
                profiles_ignored: profile_list.ignored_entries,
                profile_new_avatar: Avatar::default(),
                profile_new_slug: profile_inputs.new_slug,
                profile_new_name: profile_inputs.new_name,
                profile_rename_input: profile_inputs.rename,
                profile_delete_input: profile_inputs.delete,
                profile_rename_target: None,
                profile_delete_target: None,
                profile_message: None,
                profile_boot_error,
                profile_ctx,
                state_root,
                pin_gate,
                pin_gate_input,
                profile_pin_current: profile_inputs.pin_current,
                profile_pin_new: profile_inputs.pin_new,
                profile_pin_confirm: profile_inputs.pin_confirm,
                profile_pin_target: None,
                visibility,
            },
            persistence,
        };
        view.finish_boot(window, cx);
        view
    }
}
