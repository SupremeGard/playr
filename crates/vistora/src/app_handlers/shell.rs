use std::rc::Rc;

use gpui_kit::Entity;
use gpui_kit::component::input::InputState;

use super::super::app::VistoraView;
use super::super::components;
use super::super::pages;
use super::super::services::playback_decision::PlaybackMode;

impl VistoraView {
    pub(super) fn build_player_handlers(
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

    pub(super) fn build_filter_handlers(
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
                let applied = entity.update(cx, |view, cx| {
                    if view.profiles_ctl.writes_blocked() {
                        return false;
                    }
                    let kind_changed = filters.kind != view.explore_ctl.catalog_filters.kind;
                    view.explore_ctl.catalog_filters = filters;
                    view.persist_catalog_filters(cx);
                    if kind_changed && view.explore_ctl.explore_source.is_remote() {
                        view.start_explore_fetch(1, false, cx);
                    }
                    cx.notify();
                    true
                });
                if applied {
                    explore_query.update(cx, |state, cx| {
                        if &*state.value() != query.as_str() {
                            state.set_value(query, window, cx);
                        }
                    });
                }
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

    pub(super) fn build_search_result_handlers(
        entity: &Entity<Self>,
    ) -> (
        components::poster_card::OpenHandler,
        components::poster_card::PlayHandler,
    ) {
        let on_open: components::poster_card::OpenHandler = {
            let entity = entity.clone();
            Rc::new(move |media, window, cx| {
                entity.update(cx, |view, cx| {
                    view.open_search_result(&media, window, cx);
                });
            })
        };
        let on_play: components::poster_card::PlayHandler = {
            let entity = entity.clone();
            Rc::new(move |media, window, cx| {
                entity.update(cx, |view, cx| {
                    view.play_search_result(&media, window, cx);
                });
            })
        };
        (on_open, on_play)
    }

    pub(super) fn build_frame_handlers(
        entity: &Entity<Self>,
    ) -> (
        components::sidebar::SelectHandler,
        components::topbar::NotificationsHandler,
    ) {
        let on_select: components::sidebar::SelectHandler = {
            let entity = entity.clone();
            Rc::new(move |page, window, cx| {
                entity.update(cx, |view, cx| {
                    if view.header_search_focused(window, cx) {
                        view.dismiss_header_search(window, cx);
                    }
                    view.navigate_to_page(page, window, cx);
                });
            })
        };
        let on_notifications: components::topbar::NotificationsHandler = {
            let entity = entity.clone();
            Rc::new(move |window, cx| {
                entity.update(cx, |view, cx| {
                    if view.header_search_focused(window, cx) {
                        view.dismiss_header_search(window, cx);
                    }
                    view.palette_ctl.close_profile_menu();
                    view.palette_ctl.toggle_notifications();
                    cx.notify();
                });
            })
        };
        (on_select, on_notifications)
    }

    pub(super) fn build_card_handlers(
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
            Rc::new(move |media, window, cx| {
                entity.update(cx, |view, cx| view.open_details(&media, window, cx));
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
                entity.update(cx, |view, cx| {
                    if view.header_search_focused(window, cx) {
                        view.dismiss_header_search(window, cx);
                    }
                    view.play_media(&media, window, cx);
                });
            })
        };
        let on_report: pages::details::ReportHandler = {
            let entity = entity.clone();
            Rc::new(move |media, _window, cx| {
                entity.update(cx, |view, cx| {
                    match view.report_title(&media.title, &media.source_label) {
                        Ok(()) => {
                            view.set_status(
                                format!("Reported “{}” for admin review", media.title),
                                cx,
                            );
                        }
                        Err(message) => {
                            view.set_status_error(
                                format!("Couldn’t report “{}”: {message}", media.title),
                                cx,
                            );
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

    pub(super) fn build_search_handlers(
        entity: &Entity<Self>,
        search_input: &Entity<InputState>,
    ) -> (
        components::search_panel::RecentHandler,
        components::search_panel::ClearRecentsHandler,
    ) {
        let on_recent_search: components::search_panel::RecentHandler = {
            let entity = entity.clone();
            let search_input = search_input.clone();
            Rc::new(move |query, window, cx| {
                let query = query.to_string();
                search_input.update(cx, |state, cx| {
                    state.set_value(query.clone(), window, cx);
                });
                entity.update(cx, |view, cx| {
                    view.submit_search(&query, true, cx);
                });
                let handle = gpui_kit::Focusable::focus_handle(search_input.read(cx), cx);
                handle.focus(window, cx);
            })
        };
        let on_clear_search_recents: components::search_panel::ClearRecentsHandler = {
            let entity = entity.clone();
            Rc::new(move |window, cx| {
                entity.update(cx, |view, cx| {
                    view.clear_search_recents_keep_focus(window, cx);
                });
            })
        };
        (on_recent_search, on_clear_search_recents)
    }

    pub(crate) fn build_profile_menu_handler(
        entity: &Entity<Self>,
    ) -> components::topbar::ProfileMenuHandler {
        let entity = entity.clone();
        Rc::new(move |window, cx| {
            entity.update(cx, |view, cx| {
                if view.header_search_focused(window, cx) {
                    view.dismiss_header_search(window, cx);
                }
                view.toggle_profile_menu(window, cx);
            });
        })
    }

    pub(crate) fn build_play_link_handler(
        entity: &Entity<Self>,
    ) -> components::search_panel::PlayLinkHandler {
        let entity = entity.clone();
        Rc::new(move |query, window, cx| {
            entity.update(cx, |view, cx| view.play_search_link(&query, window, cx));
        })
    }

    pub(super) fn build_download_link_handler(
        entity: &Entity<Self>,
    ) -> components::search_panel::DownloadLinkHandler {
        let entity = entity.clone();
        Rc::new(move |query, window, cx| {
            entity.update(cx, |view, cx| {
                view.download_search_link(&query, window, cx);
            });
        })
    }

    pub(super) fn build_download_details_handler(
        entity: &Entity<Self>,
    ) -> pages::details::DownloadHandler {
        let entity = entity.clone();
        Rc::new(move |media, window, cx| {
            entity.update(cx, |view, cx| view.download_details(&media, window, cx));
        })
    }

    pub(super) fn build_downloads_action_handler(
        entity: &Entity<Self>,
    ) -> pages::downloads::ActionHandler {
        let entity = entity.clone();
        Rc::new(move |action, window, cx| {
            entity.update(cx, |view, cx| {
                view.handle_download_action(action, window, cx);
            });
        })
    }

    pub(super) fn build_details_back_handler(entity: &Entity<Self>) -> pages::details::BackHandler {
        let entity = entity.clone();
        Rc::new(move |window, cx| {
            entity.update(cx, |view, cx| view.back_from_details(window, cx));
        })
    }
}
