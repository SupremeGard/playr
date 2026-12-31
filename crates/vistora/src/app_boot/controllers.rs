use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use gpui_kit::Entity;
use gpui_kit::component::input::InputState;

use super::super::app::VistoraView;
use super::super::app_helpers::{ProfileInputs, SettingsInputs};
use super::super::components::states::LoadState;
use super::super::player_backend::{PresentationMode, select_player_backend};
use super::super::player_shell::{PlayerShellInputs, PlayerShellState};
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
            page_scroll: gpui_kit::ScrollHandle::new(),
        }
    }

    pub(super) fn new_player_ctl(
        native_player_requested: bool,
        presentation: PresentationMode,
        inputs: PlayerCtlInputs,
    ) -> PlayerShellState {
        PlayerShellState::idle(
            select_player_backend(native_player_requested, presentation),
            PlayerShellInputs {
                subtitle_search_title: Some(inputs.subtitle_search_title),
                subtitle_search_language: Some(inputs.subtitle_search_language),
                video_filter: Some(inputs.video_filter),
                audio_filter: Some(inputs.audio_filter),
                audio_preset_name: Some(inputs.audio_preset_name),
                goto_time: Some(inputs.goto_time),
            },
        )
    }
}
