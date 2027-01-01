use gpui_kit::base::h_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::{
    App, InteractiveElement as _, IntoElement, ParentElement as _, StatefulInteractiveElement as _,
    Styled as _, TestSupportExt as _, Window, div,
};

use super::super::app::{PageHandlers, VistoraView};
use super::super::app_helpers::grid_columns;
use super::super::components::poster_card::{POSTER_WIDTH_COMPACT_REMS, POSTER_WIDTH_REMS};
use super::super::components::states::LoadState;
use super::super::navigation::Page;
use super::super::pages;
use super::super::services::settings_service::{self, is_unprotected};
use super::super::theme;
use super::PageGrid;

impl VistoraView {
    fn render_settings_page(
        &self,
        handlers: &PageHandlers,
        viewport_width: f32,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let profiles = pages::settings::ProfilesSection {
            profiles: &self.profiles_ctl.profiles,
            current_slug: &self.profiles_ctl.current_profile.slug,
            ignored_entries: self.profiles_ctl.profiles_ignored,
            new_avatar: self.profiles_ctl.profile_new_avatar,
            rename_target: self.profiles_ctl.profile_rename_target.as_deref(),
            delete_target: self.profiles_ctl.profile_delete_target.as_deref(),
            message: self.profiles_ctl.profile_message.as_deref(),
            new_slug_input: &self.profiles_ctl.profile_new_slug,
            new_name_input: &self.profiles_ctl.profile_new_name,
            rename_input: &self.profiles_ctl.profile_rename_input,
            delete_input: &self.profiles_ctl.profile_delete_input,
            pin_target: self.profiles_ctl.profile_pin_target.as_deref(),
            pin_reset_armed: self.profiles_ctl.pin_reset_armed,
            pin_current_input: &self.profiles_ctl.profile_pin_current,
            pin_new_input: &self.profiles_ctl.profile_pin_new,
            pin_confirm_input: &self.profiles_ctl.profile_pin_confirm,
            on_action: handlers.profile_action.clone(),
        };
        let storage = pages::settings::StorageSection {
            cap_input: &self.settings_ctl.settings_artwork_cap,
            backup_input: &self.settings_ctl.settings_backup_path,
            confirm: self.settings_ctl.storage_confirm,
            message: self.settings_ctl.storage_message.as_deref(),
            on_action: handlers.storage_action.clone(),
        };
        pages::settings::render(
            &pages::settings::SettingsRenderInputs {
                settings: &self.settings_ctl.settings,
                effective_torrent_discovery: settings_service::effective_torrent_discovery_config(
                    self.profile_ctx(),
                    self.settings_ctl.settings.torrent_discovery,
                )
                .mode(),
                player_input: &self.settings_ctl.settings_player,
                subtitle_input: &self.settings_ctl.settings_subtitle,
                library_input: &self.settings_ctl.settings_library,
                ytdlp_input: &self.settings_ctl.settings_ytdlp,
                tmdb_input: &self.settings_ctl.settings_tmdb,
                opensubtitles_input: &self.settings_ctl.settings_opensubtitles,
                screenshots_folder_input: &self.settings_ctl.settings_capture_screenshots,
                recordings_folder_input: &self.settings_ctl.settings_capture_recordings,
                vpn_input: &self.settings_ctl.settings_vpn,
                allow_no_vpn_focus: &self.allow_no_vpn_focus,
                diagnostics: self.details_ctl.diagnostics.as_ref(),
                profiles: &profiles,
                storage: &storage,
                on_save: handlers.save_settings.clone(),
                on_cycle_quality: handlers.cycle_quality.clone(),
                on_cycle_playback: handlers.cycle_playback.clone(),
                on_toggle_autoplay: handlers.toggle_autoplay.clone(),
                on_cycle_autoplay_countdown: handlers.cycle_autoplay_countdown.clone(),
                on_playback_settings: handlers.playback_settings.clone(),
                on_toggle_hash_duplicates: handlers.toggle_hash_setting.clone(),
                on_toggle_torrent_discovery: handlers.toggle_torrent_discovery.clone(),
                on_toggle_allow_no_vpn: handlers.toggle_allow_no_vpn.clone(),
                on_cycle_subtitle_size: handlers.cycle_subtitle_size.clone(),
                on_subtitle_delay_down: handlers.subtitle_delay_down.clone(),
                on_subtitle_delay_up: handlers.subtitle_delay_up.clone(),
                on_subtitle_style: handlers.subtitle_style.clone(),
                on_audio_settings: handlers.audio_settings.clone(),
                on_capture_settings: handlers.capture_settings.clone(),
                on_transfer_settings: handlers.transfer_settings.clone(),
                shortcut_editing: &self.settings_ctl.shortcuts_editing,
                on_accessibility_settings: handlers.accessibility_settings.clone(),
                on_shortcut_settings: handlers.shortcut_settings.clone(),
                page_scroll: self.settings_ctl.page_scroll.clone(),
                on_select_page: handlers.select_page.clone(),
                viewport_width,
            },
            cx,
        )
        .into_any_element()
    }

    fn render_player_page(
        &self,
        handlers: &PageHandlers,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let uses_native_underlay = self.player_ctl.backend.uses_native_underlay();
        let native_video_visible = uses_native_underlay && !window.has_active_sheet(cx);
        let video_slot: gpui_kit::AnyElement = if uses_native_underlay && !native_video_visible {
            div().into_any_element()
        } else {
            self.player_ctl
                .backend
                .surface_element()
                .unwrap_or_else(|| div().into_any_element())
        };
        let backdrop = if native_video_visible && self.player_ctl.ui.can_embed {
            pages::player::VideoBackdrop::NativeUnderlay
        } else {
            pages::player::VideoBackdrop::Paint
        };
        let control_density =
            if window.viewport_size().width.as_f32() < super::super::theme::TABLET_BREAKPOINT_PX {
                pages::player::PlayerControlDensity::Compact
            } else {
                pages::player::PlayerControlDensity::Regular
            };
        let capabilities = self.player_ctl.backend.capabilities();
        let overlay = pages::player::PlayerOverlayPresentation {
            seek_hover: self.player_ctl.seek_hover,
            seek_preview_fallback: capabilities.is_native_surface(),
            seek_preview_card: self.preview_card(),
        };
        let menu_trigger_bounds = window
            .use_keyed_state("player-menu-trigger-bounds", cx, |_, _| {
                pages::player::PlayerMenuTriggerBounds::default()
            })
            .read(cx)
            .clone();
        *cx.default_global::<pages::player::PlayerMenuTriggerBounds>() =
            menu_trigger_bounds.clone();
        pages::player::render(
            &self.player_ctl.ui,
            video_slot,
            handlers.player.clone(),
            pages::player::PlayerPresentation {
                backdrop,
                control_density,
                no_vpn: pages::player::player_no_vpn_indicator(
                    self.no_vpn_indicator_visible(),
                    !self.player_ctl.player_fullscreen,
                ),
                chrome_bounds: std::rc::Rc::clone(&self.player_chrome_bounds),
                page_height: std::rc::Rc::clone(&self.player_page_height),
                seek_bar_bounds: std::rc::Rc::clone(&self.player_seek_bounds),
                viewport_size: window.viewport_size(),
                overlay,
                menu: capabilities.menu,
                subtitle_search_inputs: self
                    .player_ctl
                    .subtitle_search_title_input
                    .clone()
                    .zip(self.player_ctl.subtitle_search_language_input.clone())
                    .map(|(title, language)| pages::player::SubtitleSearchInputs {
                        title,
                        language,
                    }),
                video_filter_input: self.player_ctl.video_filter_input.clone(),
                audio_effects_inputs: self
                    .player_ctl
                    .audio_filter_input
                    .clone()
                    .zip(self.player_ctl.audio_preset_name_input.clone())
                    .map(|(filter, preset_name)| pages::player::AudioEffectsInputs {
                        filter,
                        preset_name,
                    }),
                goto_time_input: self.player_ctl.goto_time_input.clone(),
                menu_trigger_bounds,
            },
            cx,
        )
        .into_any_element()
    }

    pub(crate) fn render_mini_strip(
        &self,
        handlers: &PageHandlers,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let uses_native_underlay = self.player_ctl.backend.uses_native_underlay();
        let native_video_visible = uses_native_underlay && !window.has_active_sheet(cx);
        let video_slot: gpui_kit::AnyElement = if uses_native_underlay && !native_video_visible {
            div().into_any_element()
        } else {
            self.player_ctl
                .backend
                .surface_element()
                .unwrap_or_else(|| div().into_any_element())
        };
        let poster_path = self
            .player_ctl
            .player_media
            .as_ref()
            .and_then(|media| media.poster_path.clone());
        let backdrop = if native_video_visible {
            pages::player::VideoBackdrop::NativeUnderlay
        } else {
            pages::player::VideoBackdrop::Paint
        };
        pages::player_mini::render_mini(
            pages::player_mini::MiniRenderInputs {
                state: &self.player_ctl.ui,
                poster_path: poster_path.as_deref(),
                video_slot,
                on_command: handlers.player.clone(),
                backdrop,
                no_vpn: is_unprotected(self.player_ctl.served_vpn_protection.as_ref()),
            },
            cx,
        )
        .into_any_element()
    }

    fn render_explore_page(
        &self,
        handlers: &PageHandlers,
        viewport_width: f32,
        watchlisted: &dyn Fn(&str) -> bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let watched_keys = self.history_ctl.watched_keys();
        pages::explore::render(
            &pages::explore::ExploreRenderInputs {
                library: &self.library_ctl.library,
                library_state: &self.library_ctl.library_state,
                filters: self.explore_ctl.catalog_filters.clone(),
                watched_keys: &watched_keys,
                presets: &self.settings_ctl.settings.filter_presets,
                preset_name_input: &self.explore_ctl.filter_preset_name,
                on_save_preset: &handlers.save_filter_preset,
                on_delete_preset: &handlers.delete_filter_preset,
                viewport_width,
                watchlisted,
                on_open: handlers.open.clone(),
                on_toggle_watchlist: handlers.watch.clone(),
                query_input: &self.explore_ctl.explore_query,
                filters_focus: &self.explore_ctl.explore_filters_focus,
                on_set_filters: handlers.set_filters.clone(),
                source: self.explore_ctl.explore_source,
                remote: &pages::explore::RemoteExplore {
                    catalog: &self.explore_ctl.explore_catalog,
                    state: &self.explore_ctl.explore_remote_state,
                    loading_more: self.explore_ctl.explore_loading_more,
                    load_error: self.explore_ctl.explore_load_error.as_deref(),
                    has_key: self.has_tmdb_key_snapshot(),
                },
                on_set_source: handlers.set_explore_source.clone(),
                on_load_more: handlers.load_more_explore.clone(),
                filters_visible: self.explore_ctl.explore_filters_visible,
                on_toggle_filters: &handlers.toggle_explore_filters,
                on_play: handlers.play.clone(),
            },
            cx,
        )
        .into_any_element()
    }

    fn render_tv_shows_page(
        &self,
        handlers: &PageHandlers,
        columns: usize,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let viewport_width = window.viewport_size().width.as_f32();
        let watchlisted = |id: &str| self.watchlisted(id);
        let watched_episodes = self.history_ctl.completed_episode_coords();
        let has_tmdb_key = self.has_tmdb_key_snapshot();
        pages::tv_shows::render(
            &pages::tv_shows::TvShowsRenderInputs {
                library: &self.library_ctl.library,
                library_state: &self.library_ctl.library_state,
                scan_report: &self.library_ctl.library_scan_report,
                watched_episodes: &watched_episodes,
                trending_tv: &self.trending_ctl.trending_tv,
                popular_tv: &self.trending_ctl.popular_tv,
                trending_loading: self.trending_ctl.trending_state == LoadState::Loading,
                has_tmdb_key,
                viewport_width,
                columns,
                watchlisted: &watchlisted,
                on_open: handlers.open.clone(),
                on_toggle_watchlist: handlers.watch.clone(),
                on_play: handlers.play.clone(),
                on_navigate: handlers.select_page.clone(),
            },
            cx,
        )
        .into_any_element()
    }

    fn render_search_page(
        &self,
        handlers: &PageHandlers,
        grid: PageGrid,
        watchlisted: &dyn Fn(&str) -> bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let watched_keys = self.history_ctl.watched_keys();
        pages::search::render(
            &pages::search::SearchRenderInputs {
                state: &self.search_ctl.state,
                results: &self.search_ctl.results,
                recents: &self.search_ctl.recent,
                filters: self.explore_ctl.search_filters.clone(),
                watched_keys: &watched_keys,
                columns: grid.columns,
                viewport_width: grid.viewport_width,
                watchlisted,
                on_open: handlers.open.clone(),
                on_toggle_watchlist: handlers.watch.clone(),
                on_play: handlers.play.clone(),
                on_set_filters: handlers.set_search_filters.clone(),
                on_recent_search: handlers.recent_search.clone(),
                on_clear_recents: handlers.clear_search_recents.clone(),
                search_input: &self.search_ctl.input,
            },
            cx,
        )
        .into_any_element()
    }

    pub(super) fn render_page(
        &self,
        handlers: &PageHandlers,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let viewport_width = window.viewport_size().width;
        let rem_size = window.rem_size();
        let viewport_width_px = viewport_width.as_f32();
        let page_padding_rems = theme::page_padding_rems(viewport_width_px);
        let poster_columns = grid_columns(
            viewport_width,
            rem_size,
            page_padding_rems,
            POSTER_WIDTH_REMS,
        );
        let search_columns = grid_columns(
            viewport_width,
            rem_size,
            page_padding_rems,
            POSTER_WIDTH_COMPACT_REMS,
        );
        let tv_shows_card_width_rems = if theme::is_narrow(viewport_width_px) {
            POSTER_WIDTH_COMPACT_REMS
        } else {
            POSTER_WIDTH_REMS
        };
        let tv_shows_columns = grid_columns(
            viewport_width,
            rem_size,
            page_padding_rems,
            tv_shows_card_width_rems,
        );
        let poster_grid = PageGrid {
            viewport_width: viewport_width_px,
            columns: poster_columns,
        };
        let search_grid = PageGrid {
            viewport_width: viewport_width_px,
            columns: search_columns,
        };
        let watchlisted = |id: &str| {
            self.watchlist_ctl
                .watchlist
                .iter()
                .any(|item| item.id == id)
        };
        match self.page {
            Page::Home => self.render_home_page(handlers, window, &watchlisted, cx),
            Page::Explore => self.render_explore_page(
                handlers,
                window.viewport_size().width.as_f32(),
                &watchlisted,
                cx,
            ),
            Page::TvShows => self.render_tv_shows_page(handlers, tv_shows_columns, window, cx),
            Page::Search => self.render_search_page(handlers, search_grid, &watchlisted, cx),
            Page::Details => self.render_details_page(handlers, viewport_width_px, cx),
            Page::Collection => {
                self.render_collection_page(handlers, viewport_width_px, &watchlisted, cx)
            }
            Page::Watchlist => self.render_watchlist_page(handlers, poster_grid, &watchlisted, cx),
            Page::ContinueWatching => {
                self.render_continue_watching_page(handlers, viewport_width_px, &watchlisted, cx)
            }
            Page::History => {
                self.render_history_page(handlers, viewport_width_px, &watchlisted, cx)
            }
            Page::Downloads => self.render_downloads_page(handlers, poster_grid, cx),
            Page::Statistics => self.render_statistics_page(viewport_width_px, cx),
            Page::Library => self.render_library_page(handlers, poster_grid, &watchlisted, cx),
            Page::Player => self.render_player_page(handlers, window, cx),
            Page::Settings => self.render_settings_page(handlers, viewport_width_px, cx),
        }
    }

    pub(crate) fn render_shell_row(
        &self,
        content: gpui_kit::AnyElement,
        background: bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let mut row = h_flex().items_stretch().flex_1().min_h_0().min_w_0();
        if background {
            row = row.bg(cx.theme().background);
        }
        row.child(
            div()
                .id("page-scroll")
                .test_support()
                .restrict_scroll_to_axis()
                .flex_1()
                .w_full()
                .min_w_0()
                .min_h_0()
                .overflow_y_scroll()
                .track_scroll(&self.settings_ctl.page_scroll)
                .child(content),
        )
        .into_any_element()
    }
}
