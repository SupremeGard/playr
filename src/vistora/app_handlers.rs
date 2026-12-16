//! Page/shell callback construction extracted from `app.rs`
//! (issue #126): every `build_*_handlers` associated function that
//! clones the view entity into the typed handler values the pages
//! receive. Inherent impl placement in a sibling module changes no
//! behaviour; state ownership stays in the `*_state` controllers.

use std::rc::Rc;

use gpui_kit::Entity;
use gpui_kit::component::input::InputState;

use super::app::{PageHandlers, VistoraView};
use super::app_helpers::toggle_autoplay_next_episode;
use super::components;
use super::components::states::LoadState;
use super::pages;
use super::services::playback_decision::PlaybackMode;
use super::services::settings_service;
use super::state::player_ui_state::{next_subtitle_offset, next_subtitle_size};
use super::state::settings_form_state::{store_subtitle_delay_pref, store_subtitle_size_pref};

impl VistoraView {
    /// Player-page and playback-mode cycle callbacks.
    fn build_player_handlers(
        entity: &Entity<Self>,
    ) -> (
        pages::player::PlayerHandler,
        pages::settings::SettingsHandler,
    ) {
        let on_player: pages::player::PlayerHandler = {
            let entity = entity.clone();
            Rc::new(move |command, window, cx| {
                entity.update(cx, |view, cx| {
                    view.handle_player_command(command, window, cx);
                });
            })
        };
        let on_cycle_playback: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.settings_ctl.settings.playback_mode =
                        view.settings_ctl.settings.playback_mode.next();
                    view.settings_ctl.settings.embedded_player =
                        view.settings_ctl.settings.playback_mode != PlaybackMode::AlwaysExternal;
                    cx.notify();
                });
            })
        };
        (on_player, on_cycle_playback)
    }

    /// Explore/Search filter-state callbacks. The Explore handler also
    /// mirrors the dispatched query back into the search-within input
    /// (only differs on Clear, which resets the filters wholesale), so
    /// the retained field and `catalog_filters.query` never drift.
    fn build_filter_handlers(
        entity: &Entity<Self>,
        explore_query: &Entity<InputState>,
        preset_name_input: &Entity<InputState>,
    ) -> (
        components::filter_bar::SetFiltersHandler,
        components::filter_bar::SetFiltersHandler,
        pages::explore::SetSourceHandler,
        pages::explore::LoadMoreHandler,
        components::filter_bar::SavePresetHandler,
        components::filter_bar::DeletePresetHandler,
    ) {
        let on_set_filters: components::filter_bar::SetFiltersHandler = {
            let entity = entity.clone();
            let explore_query = explore_query.clone();
            Rc::new(move |filters, window, cx| {
                let query = filters.query.clone();
                entity.update(cx, |view, cx| {
                    // Issue #37: on a remote source the kind filter maps
                    // to the fetched TMDB media_type, so changing it
                    // restarts paging at page 1 (other filters/sort/query
                    // stay client-side over the accumulated pages).
                    let kind_changed = filters.kind != view.explore_ctl.catalog_filters.kind;
                    view.explore_ctl.catalog_filters = filters;
                    // Issue #61: the Explore/Library set persists on
                    // every bar change (PIN/boot guarded inside).
                    view.persist_catalog_filters(cx);
                    if kind_changed && view.explore_ctl.explore_source.is_remote() {
                        view.start_explore_fetch(1, false, cx);
                    }
                    cx.notify();
                });
                explore_query.update(cx, |state, cx| {
                    if &*state.value() != query.as_str() {
                        state.set_value(query, window, cx);
                    }
                });
            })
        };
        let on_set_search_filters: components::filter_bar::SetFiltersHandler = {
            let entity = entity.clone();
            Rc::new(move |filters, _window, cx| {
                entity.update(cx, |view, cx| {
                    view.explore_ctl.search_filters = filters;
                    cx.notify();
                });
            })
        };
        let on_set_explore_source: pages::explore::SetSourceHandler = {
            let entity = entity.clone();
            Rc::new(move |source, _window, cx| {
                entity.update(cx, |view, cx| {
                    view.select_explore_source(source, cx);
                });
            })
        };
        let on_load_more_explore: pages::explore::LoadMoreHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.load_more_explore(cx);
                });
            })
        };
        // Issue #61 preset save/delete: mutate the persisted preset
        // list (PIN/boot guarded inside the view methods) and clear
        // the name field after a save attempt.
        let on_save_filter_preset: components::filter_bar::SavePresetHandler = {
            let entity = entity.clone();
            let preset_name_input = preset_name_input.clone();
            Rc::new(move |name, filters, window, cx| {
                entity.update(cx, |view, cx| {
                    view.persist_filter_preset(&name, filters, cx);
                    cx.notify();
                });
                preset_name_input.update(cx, |state, cx| {
                    if !state.value().is_empty() {
                        state.set_value(String::new(), window, cx);
                    }
                });
            })
        };
        let on_delete_filter_preset: components::filter_bar::DeletePresetHandler = {
            let entity = entity.clone();
            Rc::new(move |name, _window, cx| {
                entity.update(cx, |view, cx| {
                    view.remove_filter_preset_by_name(name, cx);
                    cx.notify();
                });
            })
        };
        (
            on_set_filters,
            on_set_search_filters,
            on_set_explore_source,
            on_load_more_explore,
            on_save_filter_preset,
            on_delete_filter_preset,
        )
    }

    /// Build every page/shell callback from the view's entity handle.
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
        let (on_save_settings, on_toggle_hash_setting, on_cycle_quality) =
            Self::build_settings_save_handlers(entity);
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
        ) = Self::build_settings_playback_handlers(entity);
        let (
            on_profile_action,
            on_storage_action,
            on_collection_action,
            on_set_watchlist_tab,
            on_toggle_explore_filters,
        ) = Self::build_misc_handlers(entity);
        (
            on_select.clone(),
            on_notifications,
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
                cycle_subtitle_size: on_cycle_subtitle_size,
                subtitle_delay_down: on_subtitle_delay_down,
                subtitle_delay_up: on_subtitle_delay_up,
                report: on_report,
                rate: on_rate,
                player: on_player,
                rescan_library: on_rescan_library,
                cancel_library_scan: on_cancel_library_scan,
                toggle_duplicate_view: on_toggle_duplicate_view,
                toggle_hash_duplicates: on_toggle_hash_duplicates,
                hash_duplicate_action: on_hash_duplicate_action,
                toggle_hash_setting: on_toggle_hash_setting,
                set_watchlist_tab: on_set_watchlist_tab,
                toggle_explore_filters: on_toggle_explore_filters,
                select_page: on_select.clone(),
            },
        )
    }

    /// Sidebar select + header-bell callbacks.
    fn build_frame_handlers(
        entity: &Entity<Self>,
    ) -> (
        components::sidebar::SelectHandler,
        components::topbar::NotificationsHandler,
    ) {
        let on_select: components::sidebar::SelectHandler = {
            let entity = entity.clone();
            Rc::new(move |page, _window, cx| {
                entity.update(cx, |view, cx| {
                    view.navigate_to_page(page, cx);
                });
            })
        };
        // Header bell (issue #80 B7b): toggles the notifications popover.
        // (The sidebar toggle button left the header with the frame
        // restructure; Ctrl/Cmd+B still drives `on_toggle_sidebar`.)
        let on_notifications: components::topbar::NotificationsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.palette_ctl.toggle_notifications();
                    cx.notify();
                });
            })
        };
        (on_select, on_notifications)
    }

    /// Poster-card + details callbacks (open/watch/play/report/rate).
    fn build_card_handlers(
        entity: &Entity<Self>,
    ) -> (
        components::poster_card::OpenHandler,
        components::poster_card::WatchlistHandler,
        components::poster_card::PlayHandler,
        pages::details::ReportHandler,
        pages::details::RatingHandler,
    ) {
        let on_open: components::poster_card::OpenHandler = {
            let entity = entity.clone();
            Rc::new(move |media, _window, cx| {
                entity.update(cx, |view, cx| view.open_details(&media, cx));
            })
        };
        let on_watch: components::poster_card::WatchlistHandler = {
            let entity = entity.clone();
            Rc::new(move |media, _window, cx| {
                entity.update(cx, |view, cx| view.toggle_watchlist(&media, cx));
            })
        };
        let on_play: components::poster_card::PlayHandler = {
            let entity = entity.clone();
            Rc::new(move |media, window, cx| {
                entity.update(cx, |view, cx| view.play_media(&media, window, cx));
            })
        };
        let on_report: pages::details::ReportHandler = {
            let entity = entity.clone();
            Rc::new(move |media, _window, cx| {
                entity.update(cx, |view, cx| {
                    match view.report_title(&media.title, &media.source_label) {
                        Ok(()) => {
                            view.set_status(format!("Reported “{}” for admin review", media.title));
                        }
                        Err(message) => {
                            view.set_status_error(format!(
                                "Couldn’t report “{}”: {message}",
                                media.title
                            ));
                        }
                    }
                    cx.notify();
                });
            })
        };
        let on_rate: pages::details::RatingHandler = {
            let entity = entity.clone();
            Rc::new(move |media, value, _window, cx| {
                entity.update(cx, |view, cx| view.rate_media(&media, value, cx));
            })
        };
        (on_open, on_watch, on_play, on_report, on_rate)
    }

    /// Search-page callbacks (recent pick + clear recents).
    fn build_search_handlers(
        entity: &Entity<Self>,
        search_input: &Entity<InputState>,
    ) -> (
        pages::search::RecentHandler,
        pages::search::ClearRecentsHandler,
    ) {
        let on_recent_search: pages::search::RecentHandler = {
            let entity = entity.clone();
            let search_input = search_input.clone();
            Rc::new(move |query, window, cx| {
                let query = query.to_string();
                // `set_value` does not emit `InputEvent::Change`, so no
                // debounced search is scheduled for the filled text; the
                // explicit submit below is the only search.
                search_input.update(cx, |state, cx| {
                    state.set_value(query.clone(), window, cx);
                });
                entity.update(cx, |view, cx| {
                    // Clicking a recent is an explicit submit (#64).
                    view.submit_search(&query, true, cx);
                });
            })
        };
        // Clear search recents (issue #64): distinct from the
        // palette's own recent commands (#54) — this clears only the
        // search-query recents list.
        let on_clear_search_recents: pages::search::ClearRecentsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.clear_recent_searches(cx);
                });
            })
        };
        (on_recent_search, on_clear_search_recents)
    }

    /// Settings save + duplicate-hash/quality rows.
    fn build_settings_save_handlers(
        entity: &Entity<Self>,
    ) -> (
        pages::settings::SettingsHandler,
        pages::settings::SettingsHandler,
        pages::settings::SettingsHandler,
    ) {
        let on_save_settings: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, Self::save_settings);
            })
        };
        // Settings-page row (issue #62): flip in-memory like the
        // autoplay toggle; the form's Save persists it.
        let on_toggle_hash_setting: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.settings_ctl.settings.hash_duplicates =
                        !view.settings_ctl.settings.hash_duplicates;
                    cx.notify();
                });
            })
        };
        let on_cycle_quality: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.settings_ctl.settings.quality_cap =
                        match view.settings_ctl.settings.quality_cap {
                            None => Some(720),
                            Some(720) => Some(1080),
                            Some(1080) => Some(2160),
                            _ => None,
                        };
                    cx.notify();
                });
            })
        };
        (on_save_settings, on_toggle_hash_setting, on_cycle_quality)
    }

    /// Library scan + duplicates-view callbacks (issue #62).
    fn build_library_handlers(
        entity: &Entity<Self>,
    ) -> (
        pages::library::RescanHandler,
        pages::library::RescanHandler,
        pages::library::RescanHandler,
        pages::library::RescanHandler,
        pages::library::RescanHandler,
    ) {
        let on_rescan_library: pages::library::RescanHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    // The button is disabled while a scan runs; stay
                    // guarded here too so a stray activation can never
                    // spawn a second overlapping scan.
                    if view.library_ctl.library_state != LoadState::Loading {
                        view.library_ctl.library_state = LoadState::Loading;
                        view.load_library(cx);
                        cx.notify();
                    }
                });
            })
        };
        let on_cancel_library_scan: pages::library::RescanHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.cancel_library_scan(cx);
                });
            })
        };
        // Issue #62 Library duplicates handlers: the shell owns the
        // view toggle, the hashing opt-in toggle, and the hash job.
        let on_toggle_duplicate_view: pages::library::RescanHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.toggle_duplicate_view(cx);
                });
            })
        };
        let on_toggle_hash_duplicates: pages::library::RescanHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.toggle_hash_duplicates(cx);
                });
            })
        };
        let on_hash_duplicate_action: pages::library::RescanHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.hash_duplicate_action(cx);
                });
            })
        };
        (
            on_rescan_library,
            on_cancel_library_scan,
            on_toggle_duplicate_view,
            on_toggle_hash_duplicates,
            on_hash_duplicate_action,
        )
    }

    /// Settings playback rows (issue #55): autoplay, countdown,
    /// subtitle size/delay steppers.
    fn build_settings_playback_handlers(
        entity: &Entity<Self>,
    ) -> (
        pages::settings::SettingsHandler,
        pages::settings::SettingsHandler,
        pages::settings::SettingsHandler,
        pages::settings::SettingsHandler,
        pages::settings::SettingsHandler,
    ) {
        let on_toggle_autoplay: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    toggle_autoplay_next_episode(&mut view.settings_ctl.settings);
                    cx.notify();
                });
            })
        };
        let on_cycle_autoplay_countdown: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.settings_ctl.settings.autoplay_countdown_secs =
                        settings_service::next_autoplay_countdown_secs(
                            view.settings_ctl.settings.autoplay_countdown_secs,
                        );
                    cx.notify();
                });
            })
        };
        let on_cycle_subtitle_size: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    let next = next_subtitle_size(view.settings_ctl.settings.subtitle_size);
                    store_subtitle_size_pref(&mut view.settings_ctl.settings, next);
                    cx.notify();
                });
            })
        };
        let on_subtitle_delay_down: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    let next =
                        next_subtitle_offset(view.settings_ctl.settings.subtitle_delay_secs, -0.5);
                    store_subtitle_delay_pref(&mut view.settings_ctl.settings, next);
                    cx.notify();
                });
            })
        };
        let on_subtitle_delay_up: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    let next =
                        next_subtitle_offset(view.settings_ctl.settings.subtitle_delay_secs, 0.5);
                    store_subtitle_delay_pref(&mut view.settings_ctl.settings, next);
                    cx.notify();
                });
            })
        };
        (
            on_toggle_autoplay,
            on_cycle_autoplay_countdown,
            on_cycle_subtitle_size,
            on_subtitle_delay_down,
            on_subtitle_delay_up,
        )
    }

    /// Profile/storage/collection actions plus watchlist-tab and
    /// explore-filters session view state (B7d).
    fn build_misc_handlers(
        entity: &Entity<Self>,
    ) -> (
        pages::settings::ProfileActionHandler,
        pages::settings::StorageActionHandler,
        components::collections::CollectionActionHandler,
        pages::watchlist::SetTabHandler,
        pages::explore::ToggleFiltersHandler,
    ) {
        let on_profile_action: pages::settings::ProfileActionHandler = {
            let entity = entity.clone();
            Rc::new(move |action, window, cx| {
                entity.update(cx, |view, cx| {
                    view.handle_profile_action(action, window, cx);
                });
            })
        };
        let on_storage_action: pages::settings::StorageActionHandler = {
            let entity = entity.clone();
            Rc::new(move |action, window, cx| {
                entity.update(cx, |view, cx| {
                    view.handle_storage_action(action, window, cx);
                });
            })
        };
        let on_collection_action: components::collections::CollectionActionHandler = {
            let entity = entity.clone();
            Rc::new(move |action, window, cx| {
                entity.update(cx, |view, cx| {
                    view.handle_collection_action(action, window, cx);
                });
            })
        };
        // B7d session view state: Watchlist tab + Explore filters
        // visibility, same entity-update shape as the toggles above.
        let on_set_watchlist_tab: pages::watchlist::SetTabHandler = {
            let entity = entity.clone();
            Rc::new(move |tab, _window, cx| {
                entity.update(cx, |view, cx| {
                    view.watchlist_ctl.watchlist_tab = tab;
                    cx.notify();
                });
            })
        };
        let on_toggle_explore_filters: pages::explore::ToggleFiltersHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    view.explore_ctl.explore_filters_visible =
                        !view.explore_ctl.explore_filters_visible;
                    cx.notify();
                });
            })
        };
        (
            on_profile_action,
            on_storage_action,
            on_collection_action,
            on_set_watchlist_tab,
            on_toggle_explore_filters,
        )
    }
}
