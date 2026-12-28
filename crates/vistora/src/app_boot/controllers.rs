use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use gpui_kit::Entity;
use gpui_kit::component::input::InputState;

use super::super::app::VistoraView;
use super::super::app_helpers::{ProfileInputs, SettingsInputs};
use super::super::components::states::LoadState;
use super::super::player_backend::{PresentationMode, select_player_backend};
use super::super::player_shell::{ChromePhase, PlayerShellState, SeekRun, SpeedHold};
use super::super::services::ProfileContext;
use super::super::services::catalog_service::{CatalogFilters, ExploreSource, PagedCatalog};
use super::super::services::command_palette::PaletteState;
use super::super::services::downloads_service;
use super::super::services::library_service;
use super::super::services::profile_service::{Avatar, Profile, ProfileList};
use super::super::services::settings_service::UserSettings;
use super::super::services::state_lock::StateLockGuard;
use super::super::services::visibility_service;
use super::super::state::downloads_state::DownloadsState;
use super::super::state::explore_state::ExploreState;
use super::super::state::library_state::LibraryState;
use super::super::state::palette_state::PaletteShellState;
use super::super::state::player_ui_state::PlayerUiState;
use super::super::state::profiles_state::{PinGateState, ProfilesState};
use super::super::state::search_state::{SearchState, ShellSearchState};
use super::super::state::settings_form_state::SettingsFormState;
use super::super::state::trending_state::TrendingState;
use super::super::state::watchlist_state::{WatchlistState, WatchlistTab};

pub(super) struct ProfilesBoot {
    pub(super) current_profile: Profile,
    pub(super) profile_list: ProfileList,
    pub(super) profile_boot_error: Option<String>,
    pub(super) profile_ctx: Option<ProfileContext>,
    pub(super) state_root: Option<PathBuf>,
    pub(super) state_lock: Option<StateLockGuard>,
    pub(super) pin_gate: Option<PinGateState>,
}

pub(super) struct PlayerCtlInputs {
    pub(super) subtitle_search_title: Entity<InputState>,
    pub(super) subtitle_search_language: Entity<InputState>,
    pub(super) video_filter: Entity<InputState>,
    pub(super) audio_filter: Entity<InputState>,
    pub(super) audio_preset_name: Entity<InputState>,
    pub(super) goto_time: Entity<InputState>,
}

impl VistoraView {
    pub(super) fn new_profiles_ctl(
        boot: ProfilesBoot,
        profile_inputs: ProfileInputs,
        pin_gate_input: Entity<InputState>,
        visibility: visibility_service::VisibilityPolicy,
    ) -> ProfilesState {
        ProfilesState {
            current_profile: boot.current_profile,
            profiles: boot.profile_list.profiles,
            profiles_ignored: boot.profile_list.ignored_entries,
            profile_new_avatar: Avatar::default(),
            profile_new_slug: profile_inputs.new_slug,
            profile_new_name: profile_inputs.new_name,
            profile_rename_input: profile_inputs.rename,
            profile_delete_input: profile_inputs.delete,
            profile_rename_target: None,
            profile_delete_target: None,
            profile_message: None,
            profile_boot_error: boot.profile_boot_error,
            profile_ctx: boot.profile_ctx,
            state_root: boot.state_root,
            _state_lock: boot.state_lock,
            pin_gate: boot.pin_gate,
            pin_gate_input,
            profile_pin_current: profile_inputs.pin_current,
            profile_pin_new: profile_inputs.pin_new,
            profile_pin_confirm: profile_inputs.pin_confirm,
            profile_pin_target: None,
            pin_reset_armed: false,
            pin_panel_busy: false,
            storage_operation_in_progress: false,
            visibility,
        }
    }

    pub(super) fn new_downloads_ctl(
        add_input: Entity<InputState>,
        share_input: Entity<InputState>,
        export_input: Entity<InputState>,
    ) -> DownloadsState {
        let (download_root, download_dir_label) = downloads_service::download_root_and_label();
        DownloadsState::new(
            add_input,
            share_input,
            export_input,
            download_root,
            download_dir_label,
        )
    }

    pub(super) fn new_library_ctl(pin_locked: bool) -> LibraryState {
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

    pub(super) fn new_search_ctl(
        input: Entity<InputState>,
        recent: Vec<String>,
    ) -> ShellSearchState {
        ShellSearchState {
            input,
            state: SearchState::Idle,
            results: Vec::new(),
            revision: 0,
            recent,
            cancel: std::sync::Arc::new(AtomicBool::new(false)),
        }
    }

    pub(super) fn new_palette_ctl(
        input: Entity<InputState>,
        recent_commands: Vec<String>,
    ) -> PaletteShellState {
        PaletteShellState {
            palette_input: input,
            palette: PaletteState::new(),
            palette_commands: Vec::new(),
            palette_scroll: gpui_kit::ScrollHandle::new(),
            recent_commands,
            palette_prior_focus: None,
            notifications_open: false,
            profile_menu_open: false,
        }
    }

    pub(super) const fn new_watchlist_ctl(
        watchlist: Vec<super::super::services::watchlist_service::WatchlistItem>,
    ) -> WatchlistState {
        WatchlistState {
            watchlist,
            watchlist_rev: 0,
            watchlist_tab: WatchlistTab::All,
            visible_watchlist_cache: std::cell::RefCell::new(None),
            enriched_cache: std::cell::RefCell::new(None),
        }
    }

    pub(super) const fn new_trending_ctl(pin_locked: bool) -> TrendingState {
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

    pub(super) fn new_explore_ctl(
        explore_query: Entity<InputState>,
        filter_preset_name: Entity<InputState>,
        settings: &UserSettings,
        cx: &gpui_kit::App,
    ) -> ExploreState {
        ExploreState {
            explore_query,
            filter_preset_name,
            catalog_filters: settings.catalog_filters.clone(),
            explore_source: ExploreSource::Library,
            explore_filters_visible: false,
            explore_filters_focus: cx.focus_handle().tab_stop(true),
            explore_catalog: PagedCatalog::new(),
            explore_remote_state: LoadState::Ready,
            explore_loading_more: false,
            explore_load_error: None,
            explore_generation: 0,
            search_filters: CatalogFilters::default(),
        }
    }

    pub(super) fn new_settings_ctl(
        inputs: SettingsInputs,
        settings: UserSettings,
    ) -> SettingsFormState {
        SettingsFormState {
            settings,
            settings_player: inputs.player,
            settings_subtitle: inputs.subtitle,
            settings_library: inputs.library,
            settings_ytdlp: inputs.ytdlp,
            settings_tmdb: inputs.tmdb_key,
            settings_opensubtitles: inputs.opensubtitles_key,
            settings_vpn: inputs.vpn,
            settings_artwork_cap: inputs.artwork_cap,
            settings_backup_path: inputs.backup_path,
            settings_capture_screenshots: inputs.capture_screenshots_folder,
            settings_capture_recordings: inputs.capture_recordings_folder,
            storage_confirm: None,
            storage_message: None,
            shortcuts_editing: crate::state::player_shortcuts::ShortcutEditingState::default(),
            shortcut_hints_cache: crate::state::player_shortcuts::ShortcutHintsCache::new(),
            page_scroll: gpui_kit::ScrollHandle::new(),
        }
    }

    pub(super) fn new_player_ctl(
        native_player_requested: bool,
        presentation: PresentationMode,
        inputs: PlayerCtlInputs,
    ) -> PlayerShellState {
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
            backend: select_player_backend(native_player_requested, presentation),
            player_poll_task: None,
            player_polling: false,
            player_ipc_task: None,
            embedded_session_generation: 0,
            last_esc_seq: 0,
            last_fs_seq: 0,
            last_spd_seq: 0,
            last_nxt_seq: 0,
            last_prv_seq: 0,
            last_menu_event_id: 0,
            last_ipc_at: None,
            last_back_at: None,
            last_fullscreen_at: None,
            last_cycle_speed_at: None,
            last_episode_nav_at: None,
            player_fullscreen: false,
            fullscreen_set_at: None,
            chrome_phase: ChromePhase::Visible,
            seek_run: SeekRun::default(),
            seek_hover: None,
            last_seek_preview: None,
            preview: crate::services::player_preview::TimelinePreviewState::new(),
            preview_source: None,
            preview_image: None,
            preview_debounce_task: None,
            preview_scale_factor: 1.0,
            #[cfg(feature = "native-player")]
            preview_results_task: None,
            #[cfg(feature = "native-player")]
            preview_worker: None,
            speed_hold: SpeedHold::default(),
            player_wheel: crate::state::player_ui_state::WheelAccumulator::default(),
            sleep_timer_active: None,
            sleep_timer_task: None,
            sleep_timer_generation: 0,
            sleep_timer_continue_for_autoplay: false,
            player_feedback_generation: 0,
            player_feedback_task: None,
            last_pointer_activity: Instant::now(),
            last_page_key: String::new(),
            last_mouse_pos: None,
            served_player: None,
            served_live_stats: None,
            source_proxy: None,
            serve_cancel: None,
            serve_pending_task: None,
            remuxed_player_path: None,
            remux_cancel: None,
            progressive_monitor_task: None,
            tracked_player_html_path: None,
            tracked_player_subtitle_path: None,
            player_subtitle_lang: None,
            player_subtitle_explicit: false,
            serve_generation: 0,
            subtitle_search_title_input: Some(inputs.subtitle_search_title),
            subtitle_search_language_input: Some(inputs.subtitle_search_language),
            video_filter_input: Some(inputs.video_filter),
            audio_filter_input: Some(inputs.audio_filter),
            audio_preset_name_input: Some(inputs.audio_preset_name),
            goto_time_input: Some(inputs.goto_time),
            subtitle_search_cancel: None,
            subtitle_search_task: None,
            subtitle_search_generation: 0,
            subtitle_search_base_url_override: None,
        }
    }
}
