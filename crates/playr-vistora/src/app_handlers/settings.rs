use std::rc::Rc;

use gpui_kit::Entity;

use super::super::app::VistoraView;
use super::super::app_helpers::toggle_autoplay_next_episode;
use super::super::components;
use super::super::pages;
use super::super::services::settings_service;
use super::super::state::player_ui_state::{next_subtitle_offset, next_subtitle_size};
use super::super::state::settings_form_state::{
    store_subtitle_delay_pref, store_subtitle_size_pref,
};

impl VistoraView {
    pub(super) fn build_settings_save_handlers(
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
        let on_toggle_hash_setting: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    if view.profiles_ctl.writes_blocked() {
                        return;
                    }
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
                    if view.profiles_ctl.writes_blocked() {
                        return;
                    }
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

    pub(super) fn build_library_handlers(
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
                    if view.start_library_rescan(cx) {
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

    pub(super) fn build_settings_playback_handlers(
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
                    if view.profiles_ctl.writes_blocked() {
                        return;
                    }
                    toggle_autoplay_next_episode(&mut view.settings_ctl.settings);
                    cx.notify();
                });
            })
        };
        let on_cycle_autoplay_countdown: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |_window, cx| {
                entity.update(cx, |view, cx| {
                    if view.profiles_ctl.writes_blocked() {
                        return;
                    }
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
                    if view.profiles_ctl.writes_blocked() {
                        return;
                    }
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
                    if view.profiles_ctl.writes_blocked() {
                        return;
                    }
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
                    if view.profiles_ctl.writes_blocked() {
                        return;
                    }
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

    pub(super) fn build_misc_handlers(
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
            Rc::new(move |window, cx| {
                entity.update(cx, |view, cx| {
                    let opening = !view.explore_ctl.explore_filters_visible;
                    view.explore_ctl.explore_filters_visible = opening;
                    if !opening {
                        view.explore_ctl.explore_filters_focus.focus(window, cx);
                    }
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
