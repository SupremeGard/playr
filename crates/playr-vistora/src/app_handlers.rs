mod settings;
mod shell;

use gpui_kit::Entity;
use gpui_kit::component::input::InputState;

use super::app::{PageHandlers, VistoraView};
use super::components;

impl VistoraView {
    pub(crate) fn build_handlers(
        entity: &Entity<Self>,
        explore_query: &Entity<InputState>,
        preset_name_input: &Entity<InputState>,
        search_input: &Entity<InputState>,
    ) -> (
        components::sidebar::SelectHandler,
        components::topbar::NotificationsHandler,
        PageHandlers,
    ) {
        let (on_select, on_notifications) = Self::build_frame_handlers(entity);
        let handlers = Self::build_page_handlers(
            entity,
            explore_query,
            preset_name_input,
            search_input,
            on_select.clone(),
        );
        (on_select, on_notifications, handlers)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "page handler wiring passes every UI action in one place"
    )]
    fn build_page_handlers(
        entity: &Entity<Self>,
        explore_query: &Entity<InputState>,
        preset_name_input: &Entity<InputState>,
        search_input: &Entity<InputState>,
        on_select: components::sidebar::SelectHandler,
    ) -> PageHandlers {
        let (on_open, on_watch, on_play, on_report, on_rate) = Self::build_card_handlers(entity);
        let (on_player, on_cycle_playback) = Self::build_player_handlers(entity);
        let (
            on_set_filters,
            on_set_search_filters,
            on_set_explore_source,
            on_load_more_explore,
            on_save_filter_preset,
            on_delete_filter_preset,
        ) = Self::build_filter_handlers(entity, explore_query, preset_name_input);
        let (on_recent_search, on_clear_search_recents) =
            Self::build_search_handlers(entity, search_input);
        let (
            on_save_settings,
            on_toggle_hash_setting,
            on_cycle_quality,
            on_toggle_torrent_discovery,
        ) = Self::build_settings_save_handlers(entity);
        let (
            on_rescan_library,
            on_cancel_library_scan,
            on_toggle_duplicate_view,
            on_toggle_hash_duplicates,
            on_hash_duplicate_action,
        ) = Self::build_library_handlers(entity);
        let (
            on_toggle_autoplay,
            on_cycle_autoplay_countdown,
            on_cycle_subtitle_size,
            on_subtitle_delay_down,
            on_subtitle_delay_up,
            on_subtitle_style,
            on_audio_settings,
            on_capture_settings,
            on_playback_settings,
        ) = Self::build_settings_playback_handlers(entity);
        let (on_accessibility_settings, on_shortcut_settings) = (
            settings::build_accessibility_handlers(entity),
            settings::build_shortcut_handlers(entity),
        );
        let on_transfer_settings = settings::build_transfer_settings_handlers(entity);
        let (
            on_profile_action,
            on_storage_action,
            on_collection_action,
            on_set_watchlist_tab,
            on_toggle_explore_filters,
        ) = Self::build_misc_handlers(entity);
        let on_play_search_link = Self::build_play_link_handler(entity);
        let on_download_search_link = Self::build_download_link_handler(entity);
        let on_download_details = Self::build_download_details_handler(entity);
        let on_downloads_action = Self::build_downloads_action_handler(entity);
        let (search_open, search_play) = Self::build_search_result_handlers(entity);
        let on_details_back = Self::build_details_back_handler(entity);
        PageHandlers {
            open: on_open,
            watch: on_watch,
            play: on_play,

            set_filters: on_set_filters,
            set_search_filters: on_set_search_filters,
            set_explore_source: on_set_explore_source,
            load_more_explore: on_load_more_explore,
            save_filter_preset: on_save_filter_preset,
            delete_filter_preset: on_delete_filter_preset,
            recent_search: on_recent_search,
            clear_search_recents: on_clear_search_recents,
            profile_action: on_profile_action,
            storage_action: on_storage_action,
            collection_action: on_collection_action,
            save_settings: on_save_settings,
            cycle_quality: on_cycle_quality,
            cycle_playback: on_cycle_playback,
            toggle_autoplay: on_toggle_autoplay,
            cycle_autoplay_countdown: on_cycle_autoplay_countdown,
            playback_settings: on_playback_settings,
            cycle_subtitle_size: on_cycle_subtitle_size,
            subtitle_delay_down: on_subtitle_delay_down,
            subtitle_delay_up: on_subtitle_delay_up,
            subtitle_style: on_subtitle_style,
            audio_settings: on_audio_settings,
            capture_settings: on_capture_settings,
            accessibility_settings: on_accessibility_settings,
            shortcut_settings: on_shortcut_settings,
            transfer_settings: on_transfer_settings,
            report: on_report,
            rate: on_rate,
            player: on_player,
            rescan_library: on_rescan_library,
            cancel_library_scan: on_cancel_library_scan,
            toggle_duplicate_view: on_toggle_duplicate_view,
            toggle_hash_duplicates: on_toggle_hash_duplicates,
            hash_duplicate_action: on_hash_duplicate_action,
            toggle_hash_setting: on_toggle_hash_setting,
            toggle_torrent_discovery: on_toggle_torrent_discovery,
            set_watchlist_tab: on_set_watchlist_tab,
            toggle_explore_filters: on_toggle_explore_filters,
            select_page: on_select,
            play_search_link: on_play_search_link,
            download_search_link: on_download_search_link,
            download_details: on_download_details,
            downloads_action: on_downloads_action,
            search_open,
            search_play,
            details_back: on_details_back,
        }
    }
}
