//! Page-render shell methods extracted from `app.rs` (issue #126):
//! palette/notifications panels, PIN gate, page dispatch and every
//! `render_*_page` helper, plus the collection/index lookup helpers
//! they use. Inherent impl placement in a sibling module changes no
//! behaviour; state ownership stays in the `*_ctl` controllers.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
};

use super::app::{PageHandlers, VistoraView};
use super::app_helpers::{SIDEBAR_COLLAPSED_WIDTH_PX, SIDEBAR_EXPANDED_WIDTH_PX, grid_columns};
use super::components;
use super::components::collections::CollectionSummary;
use super::components::states::LoadState;
use super::navigation::Page;
use super::pages;
use super::services::{MediaRef, library_service, metadata_service, ratings_service};
use super::state::collections_state::{
    CollectionMembersKey, collection_summaries, pool_index, resolve_collection_members,
};
use super::state::details_state::EpisodesState;

impl VistoraView {
    /// The palette panel itself (issue #54) — video-bounds solution: the
    /// root render mounts this as a full-width layout row directly
    /// below the header (issue #80 B7b frame stacking; placement is
    /// key-context driven, so Esc behaviour is unchanged in every
    /// state), NEVER as an
    /// absolutely-positioned overlay over the page. A native WebView
    /// surface occludes GPUI content inside its bounds, so an overlay
    /// over live video would be invisible; a layout row instead
    /// *shrinks* the video's bounds (the gpui-webview prepaint
    /// re-geometries the surface every frame without reloading — see
    /// `mini_player_should_show`). Above the page scroll (the full
    /// player) and disjoint from the mini strip below the shell row,
    /// the panel never overlaps a WebView rect in any state while the
    /// exactly-one-mount invariant is untouched. Closing the palette
    /// simply gives the video its space back.
    pub(crate) fn render_palette_panel(
        &self,
        on_run: components::command_palette::PaletteRunHandler,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        components::command_palette::render(
            &self.palette_ctl.palette_input.clone(),
            &self.palette_ctl.palette_commands,
            &self.palette_ctl.palette,
            on_run,
            cx,
        )
        .into_any_element()
    }

    /// Notifications popover panel (issue #80 B7b, B6 A17): an honest
    /// empty state — no notification backend exists yet, so the panel
    /// says so instead of inventing items. Mounted by the root render
    /// as a right-aligned row directly under the header (before the
    /// palette row). Copy is the B2 `shell-states.svg` spec verbatim.
    pub(crate) fn render_notifications_panel(cx: &mut App) -> gpui_kit::AnyElement {
        h_flex()
            .w_full()
            .justify_end()
            .px_4()
            .pb_2()
            .child(
                h_flex()
                    .id("notifications-panel")
                    .w_80()
                    .flex_shrink_0()
                    .items_start()
                    .gap_3()
                    .p_4()
                    .rounded_lg()
                    .bg(cx.theme().secondary)
                    .border_1()
                    .border_color(cx.theme().border)
                    // `StyledExt` shadow helper (gpui-pre box-shadow
                    // style methods: shadow_sm/md/lg/…).
                    .shadow_md()
                    .test_support()
                    .child(
                        Icon::new(IconName::Bell)
                            .size_5()
                            .text_color(cx.theme().muted_foreground),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(cx.theme().foreground)
                                    .child("No notifications yet"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Activity and alerts will show up here."),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// Boot PIN gate element (issue #58), or `None` when unlocked. The
    /// page renders presentationally; the unlock handler funnels back
    /// into `submit_pin_gate` through the shell's entity handle.
    pub(crate) fn render_pin_gate(
        &self,
        entity: &Entity<Self>,
        cx: &mut App,
    ) -> Option<gpui_kit::AnyElement> {
        let gate = self.profiles_ctl.pin_gate.as_ref()?;
        let on_unlock: pages::settings::SettingsHandler = {
            let entity = entity.clone();
            Rc::new(move |window, cx| {
                entity.update(cx, |view, cx| view.submit_pin_gate(window, cx));
            })
        };
        Some(
            pages::settings::render_pin_gate(
                &pages::settings::PinGateInputs {
                    label: &gate.label,
                    message: gate.message.as_deref(),
                    corrupt: gate.corrupt,
                    verifying: gate.verifying,
                    input: &self.profiles_ctl.pin_gate_input,
                    on_unlock,
                },
                cx,
            )
            .into_any_element(),
        )
    }

    /// Page content for the root render: empty while PIN-locked (issue
    /// #58 — the page is not even built), otherwise the current page,
    /// with the player height fix-up.
    pub(crate) fn render_gated_content(
        &self,
        handlers: &PageHandlers,
        window: &mut Window,
        cx: &mut App,
        pin_gate_active: bool,
    ) -> gpui_kit::AnyElement {
        if pin_gate_active {
            return div().into_any_element();
        }
        let content = self.render_page(handlers, window, cx);
        // The player needs a definite height: inside the scroll container
        // its flex-1 video area would otherwise collapse to the WebView's
        // intrinsic (zero) size. Other pages size to their content.
        if self.page == Page::Player {
            div().h_full().child(content).into_any_element()
        } else {
            content
        }
    }

    fn render_settings_page(&self, handlers: &PageHandlers, cx: &mut App) -> gpui_kit::AnyElement {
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
                player_input: &self.settings_ctl.settings_player,
                subtitle_input: &self.settings_ctl.settings_subtitle,
                library_input: &self.settings_ctl.settings_library,
                ytdlp_input: &self.settings_ctl.settings_ytdlp,
                tmdb_input: &self.settings_ctl.settings_tmdb,
                vpn_input: &self.settings_ctl.settings_vpn,
                diagnostics: self.details_ctl.diagnostics.as_ref(),
                profiles: &profiles,
                storage: &storage,
                on_save: handlers.save_settings.clone(),
                on_cycle_quality: handlers.cycle_quality.clone(),
                on_cycle_playback: handlers.cycle_playback.clone(),
                on_toggle_autoplay: handlers.toggle_autoplay.clone(),
                on_cycle_autoplay_countdown: handlers.cycle_autoplay_countdown.clone(),
                on_toggle_hash_duplicates: handlers.toggle_hash_setting.clone(),
                on_cycle_subtitle_size: handlers.cycle_subtitle_size.clone(),
                on_subtitle_delay_down: handlers.subtitle_delay_down.clone(),
                on_subtitle_delay_up: handlers.subtitle_delay_up.clone(),
                page_scroll: self.settings_ctl.page_scroll.clone(),
                on_select_page: handlers.select_page.clone(),
            },
            cx,
        )
        .into_any_element()
    }

    fn render_player_page(&self, handlers: &PageHandlers, cx: &mut App) -> gpui_kit::AnyElement {
        let video_slot: gpui_kit::AnyElement = self.player_ctl.player_webview.as_ref().map_or_else(
            || div().into_any_element(),
            |webview| webview.clone().into_any_element(),
        );
        pages::player::render(&self.player_ctl.ui, video_slot, handlers.player.clone(), cx)
            .into_any_element()
    }

    /// Mini-player strip (issue #34): mounted by the root render on
    /// every non-Player page while a WebView session is live, so the
    /// same entity stays in the tree (and keeps receiving bounds
    /// prepaints) across page switches — see
    /// [`mini_player_should_show`]. Placed in the root column, never
    /// inside the scrolling page container, so the native surface's
    /// bounds always match its painted box.
    pub(crate) fn render_mini_strip(
        &self,
        handlers: &PageHandlers,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let video_slot: gpui_kit::AnyElement = self.player_ctl.player_webview.as_ref().map_or_else(
            || div().into_any_element(),
            |webview| webview.clone().into_any_element(),
        );
        let poster_path = self
            .player_ctl
            .player_media
            .as_ref()
            .and_then(|media| media.poster_path.clone());
        pages::player::render_mini(
            &self.player_ctl.ui,
            poster_path.as_deref(),
            video_slot,
            handlers.player.clone(),
            cx,
        )
        .into_any_element()
    }

    /// Borrowed enrichment refs for the B7d joins (issue #82): the
    /// display-filtered library + catalog vecs Home's hero matches
    /// against, without cloning the refs. Used by the Watchlist and
    /// Continue Watching arms.
    fn enrichment_refs(&self) -> Vec<&MediaRef> {
        self.library_ctl
            .library
            .iter()
            .chain(&self.trending_ctl.trending_movies)
            .chain(&self.trending_ctl.trending_tv)
            .chain(&self.trending_ctl.popular_movies)
            .chain(&self.trending_ctl.popular_tv)
            .collect()
    }

    /// Explore page: library scan state + search-within field wired in,
    /// plus the issue #37 source tab and accumulated remote pages.
    fn render_explore_page(
        &self,
        handlers: &PageHandlers,
        columns: usize,
        watchlisted: &dyn Fn(&str) -> bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let watched_keys = self.history_ctl.watched_keys();
        let stats = self.history_ctl.stats_now();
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
                columns,
                watchlisted,
                on_open: handlers.open.clone(),
                on_toggle_watchlist: handlers.watch.clone(),
                query_input: &self.explore_ctl.explore_query,
                on_set_filters: handlers.set_filters.clone(),
                source: self.explore_ctl.explore_source,
                remote: &pages::explore::RemoteExplore {
                    catalog: &self.explore_ctl.explore_catalog,
                    state: &self.explore_ctl.explore_remote_state,
                    loading_more: self.explore_ctl.explore_loading_more,
                    load_error: self.explore_ctl.explore_load_error.as_deref(),
                    has_key: self
                        .profile_ctx()
                        .is_some_and(metadata_service::has_api_key),
                },
                on_set_source: handlers.set_explore_source.clone(),
                on_load_more: handlers.load_more_explore.clone(),
                history: &self.history_ctl.history,
                popular: &stats.most_watched,
                filters_visible: self.explore_ctl.explore_filters_visible,
                on_toggle_filters: &handlers.toggle_explore_filters,
                on_play: handlers.play.clone(),
            },
            cx,
        )
        .into_any_element()
    }

    /// Search page: results narrowed through the shared filter bar.
    fn render_search_page(
        &self,
        handlers: &PageHandlers,
        columns: usize,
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
                columns,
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

    /// Collection detail page (issue #59): the selected collection
    /// resolved through the filtered pools at render time.
    fn render_collection_page(
        &self,
        handlers: &PageHandlers,
        watchlisted: &dyn Fn(&str) -> bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let collection = self.collections_ctl.collections.iter().find(|collection| {
            self.collections_ctl.selected_collection.as_deref() == Some(collection.id.as_str())
        });
        // Issue #82: resolved members are memoized per
        // (collections/watchlist/pool revs, visibility, selection);
        // the pool index is built only on a cache miss.
        let key = CollectionMembersKey {
            watchlist_rev: self.watchlist_ctl.watchlist_rev,
            pool_rev: self.library_ctl.pool_rev,
            visibility: self.profiles_ctl.visibility,
            selected_collection: self.collections_ctl.selected_collection.clone(),
        };
        let members = self.collections_ctl.members_or_compute(&key, || {
            collection.map_or_else(Vec::new, |collection| {
                resolve_collection_members(
                    collection,
                    &self.collection_pool_index(),
                    &self.watchlist_ctl.watchlist,
                    key.visibility,
                )
            })
        });
        pages::collection::render(
            &pages::collection::CollectionRenderInputs {
                collection,
                members: &members,
                rename_target: self.collections_ctl.collection_rename_target.as_deref(),
                delete_target: self.collections_ctl.collection_delete_target.as_deref(),
                rename_input: &self.collections_ctl.collection_rename_input,
                watchlisted,
                on_open: handlers.open.clone(),
                on_toggle_watchlist: handlers.watch.clone(),
                on_action: &handlers.collection_action,
            },
            cx,
        )
        .into_any_element()
    }

    fn render_page(
        &self,
        handlers: &PageHandlers,
        window: &mut Window,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        // Sidebar lane actually mounted this frame: none in OS
        // fullscreen (same predicate `sync_fullscreen_layout`
        // returns, already run by the root render), the 64px rail
        // when collapsed, else the expanded sidebar's 255px.
        let fullscreen_player = self.page == Page::Player && self.player_ctl.player_fullscreen;
        let sidebar_width = if fullscreen_player {
            gpui_kit::px(0.)
        } else if self.collapsed {
            gpui_kit::px(SIDEBAR_COLLAPSED_WIDTH_PX)
        } else {
            gpui_kit::px(SIDEBAR_EXPANDED_WIDTH_PX)
        };
        let columns = grid_columns(window.viewport_size().width, sidebar_width);
        let watchlisted = |id: &str| {
            self.watchlist_ctl
                .watchlist
                .iter()
                .any(|item| item.id == id)
        };
        match self.page {
            Page::Home => self.render_home_page(handlers, &watchlisted, cx),
            Page::Explore => self.render_explore_page(handlers, columns, &watchlisted, cx),
            Page::Search => self.render_search_page(handlers, columns, &watchlisted, cx),
            Page::Details => self.render_details_page(handlers, cx),
            Page::Collection => self.render_collection_page(handlers, &watchlisted, cx),
            Page::Watchlist => self.render_watchlist_page(handlers, columns, &watchlisted, cx),
            Page::ContinueWatching => {
                self.render_continue_watching_page(handlers, &watchlisted, cx)
            }
            Page::History => self.render_history_page(handlers, &watchlisted, cx),
            Page::Statistics => self.render_statistics_page(cx),
            Page::Library => self.render_library_page(handlers, columns, &watchlisted, cx),
            Page::Player => self.render_player_page(handlers, cx),
            Page::Settings => self.render_settings_page(handlers, cx),
        }
    }

    pub(crate) fn render_shell_row(
        &self,
        handlers: &PageHandlers,
        content: gpui_kit::AnyElement,
        fullscreen_player: bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        h_flex()
            .items_stretch()
            .flex_1()
            .min_h_0()
            .when(!fullscreen_player, |this| {
                this.child(components::sidebar::render(
                    self.page,
                    self.collapsed,
                    handlers.select_page.clone(),
                    cx,
                ))
            })
            .child(
                div()
                    .id("page-scroll")
                    .restrict_scroll_to_axis()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_scroll()
                    .track_scroll(&self.settings_ctl.page_scroll)
                    .child(content),
            )
            .into_any_element()
    }

    fn render_home_page(
        &self,
        handlers: &PageHandlers,
        watchlisted: &dyn Fn(&str) -> bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        // Issue #80 B7g: Home's metrics strip reads the same
        // render-time snapshot as Statistics (profile
        // invariant on `stats_service::compute`), and its
        // SEE ALL button navigates through the sidebar's
        // select handler.
        let stats = self.history_ctl.stats_now();
        // Issue #59: Home/Library collection cards, resolved through
        // the filtered pools; empty (and pool-free) with no collections.
        // Issue #82: computed lazily here, not on every page.
        let collection_summaries = self.collection_summaries_now();
        // Issue #125: hero/continue/recommendation/recent
        // derivations memoized by input revision (#65's
        // display policy rides along inside the key).
        let derivations = self.home_derivations();
        pages::home::render(
            &pages::home::HomeRenderInputs {
                history: &self.history_ctl.history,
                library: &self.library_ctl.library,
                trending_movies: &self.trending_ctl.trending_movies,
                trending_tv: &self.trending_ctl.trending_tv,
                popular_movies: &self.trending_ctl.popular_movies,
                popular_tv: &self.trending_ctl.popular_tv,
                trending_loading: self.trending_ctl.trending_state == LoadState::Loading,
                watchlisted,
                derivations: &derivations,
                collection_summaries: &collection_summaries,
                on_collection: &handlers.collection_action,
                on_open: handlers.open.clone(),
                on_toggle_watchlist: handlers.watch.clone(),
                on_play: handlers.play.clone(),
                stats: &stats,
                on_navigate: handlers.select_page.clone(),
            },
            cx,
        )
        .into_any_element()
    }

    fn render_details_page(&self, handlers: &PageHandlers, cx: &mut App) -> gpui_kit::AnyElement {
        pages::details::render(
            &pages::details::DetailsRenderInputs {
                media: self.details_ctl.selected.as_ref(),
                in_watchlist: self
                    .details_ctl
                    .selected
                    .as_ref()
                    .is_some_and(|media| self.watchlisted(&media.id)),
                rating: self.details_ctl.selected.as_ref().and_then(|media| {
                    ratings_service::rating_for(&self.collections_ctl.ratings, media)
                }),
                local_copy: self.details_ctl.local_copy.as_deref(),
                episodes: match &self.details_ctl.episodes_state {
                    EpisodesState::Ready(series) => Some(series),
                    _ => None,
                },
                episodes_loading: matches!(self.details_ctl.episodes_state, EpisodesState::Loading),
                episodes_error: match &self.details_ctl.episodes_state {
                    EpisodesState::Failed(message) => Some(message.as_str()),
                    _ => None,
                },
                episode_data: &self.details_ctl.episode_render_data(),
                collections: &self.collections_ctl.collections,
                collection_new_name_input: &self.collections_ctl.collection_new_name_input,
                on_collection: &handlers.collection_action,
                on_play: handlers.play.clone(),
                on_toggle_watchlist: handlers.watch.clone(),
                on_rate: handlers.rate.clone(),
                on_report: handlers.report.clone(),
            },
            cx,
        )
        .into_any_element()
    }

    fn render_watchlist_page(
        &self,
        handlers: &PageHandlers,
        columns: usize,
        watchlisted: &dyn Fn(&str) -> bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        // Issue #82: the enrichment pool is collected only
        // on a cache miss (see `enriched_or_compute`).
        let enriched = self.watchlist_ctl.enriched_or_compute(
            &self.history_ctl.history,
            self.history_ctl.history_rev,
            self.library_ctl.pool_rev,
            || self.enrichment_refs(),
        );
        pages::watchlist::render(
            &pages::watchlist::WatchlistRenderInputs {
                items: &enriched,
                tab: self.watchlist_ctl.watchlist_tab,
                on_set_tab: &handlers.set_watchlist_tab,
                columns,
                watchlisted,
                on_open: handlers.open.clone(),
                on_toggle_watchlist: handlers.watch.clone(),
                on_play: handlers.play.clone(),
            },
            cx,
        )
        .into_any_element()
    }

    fn render_continue_watching_page(
        &self,
        handlers: &PageHandlers,
        watchlisted: &dyn Fn(&str) -> bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let pool = self.enrichment_refs();
        let stats = self.history_ctl.stats_now();
        pages::history::render(
            &pages::history::HistoryRenderInputs {
                items: &self.history_ctl.history,
                state: &self.history_ctl.history_state,
                continue_only: true,
                pool: &pool,
                snapshot: &stats,
                watchlisted,
                on_open: handlers.open.clone(),
                on_toggle_watchlist: handlers.watch.clone(),
                on_play: handlers.play.clone(),
            },
            cx,
        )
        .into_any_element()
    }

    fn render_history_page(
        &self,
        handlers: &PageHandlers,
        watchlisted: &dyn Fn(&str) -> bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let stats = self.history_ctl.stats_now();
        pages::history::render(
            &pages::history::HistoryRenderInputs {
                items: &self.history_ctl.history,
                state: &self.history_ctl.history_state,
                continue_only: false,
                pool: &[],
                snapshot: &stats,
                watchlisted,
                on_open: handlers.open.clone(),
                on_toggle_watchlist: handlers.watch.clone(),
                on_play: handlers.play.clone(),
            },
            cx,
        )
        .into_any_element()
    }

    fn render_library_page(
        &self,
        handlers: &PageHandlers,
        columns: usize,
        watchlisted: &dyn Fn(&str) -> bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let stats = self.history_ctl.stats_now();
        // Issue #82: collection cards are computed lazily on
        // this arm only (see Page::Home for the #59 note).
        let collection_summaries = self.collection_summaries_now();
        // Issue #62: groups derive from the current
        // (moderation-filtered, PIN-gated) library vec plus
        // scan sizes and in-memory hashes — pure, no IO, and
        // only computed while the Duplicates view shows.
        let duplicate_groups = if self.library_ctl.duplicate_view {
            library_service::group_duplicates(
                &self.library_ctl.library,
                &self.library_ctl.library_sizes,
                &self.library_ctl.duplicate_hashes,
            )
        } else {
            Vec::new()
        };
        let watched_keys = self.history_ctl.watched_keys();
        let watched_episodes = self.history_ctl.completed_episode_coords();
        pages::library::render(
            &pages::library::LibraryRenderInputs {
                directories: &self.library_ctl.library_dirs,
                items: &self.library_ctl.library,
                state: &self.library_ctl.library_state,
                scan_report: &self.library_ctl.library_scan_report,
                scan_progress: &self.library_ctl.library_scan_progress,
                filters: &self.explore_ctl.catalog_filters,
                watched_keys: &watched_keys,
                watched_episodes: &watched_episodes,
                presets: &self.settings_ctl.settings.filter_presets,
                preset_name_input: &self.explore_ctl.filter_preset_name,
                on_set_filters: &handlers.set_filters,
                on_save_preset: &handlers.save_filter_preset,
                on_delete_preset: &handlers.delete_filter_preset,
                columns,
                watchlisted,
                collection_summaries: &collection_summaries,
                collection_new_name_input: &self.collections_ctl.collection_new_name_input,
                on_collection: &handlers.collection_action,
                on_open: handlers.open.clone(),
                on_toggle_watchlist: handlers.watch.clone(),
                on_rescan: handlers.rescan_library.clone(),
                on_cancel_scan: handlers.cancel_library_scan.clone(),
                duplicates: &pages::library::DuplicatesView {
                    showing: self.library_ctl.duplicate_view,
                    groups: &duplicate_groups,
                    hash_enabled: self.settings_ctl.settings.hash_duplicates,
                    hash_running: self.library_ctl.duplicate_hash_running,
                    hash_progress: self.library_ctl.duplicate_hash_progress,
                    hash_message: self.library_ctl.duplicate_hash_message.as_deref(),
                    on_toggle_view: handlers.toggle_duplicate_view.clone(),
                    on_toggle_hashing: handlers.toggle_hash_duplicates.clone(),
                    on_hash_action: handlers.hash_duplicate_action.clone(),
                },
                snapshot: &stats,
                history: &self.history_ctl.history,
                on_select: &handlers.select_page,
            },
            cx,
        )
        .into_any_element()
    }

    fn render_statistics_page(&self, cx: &mut App) -> gpui_kit::AnyElement {
        // Issue #66: statistics are computed on render from the
        // shell's history vec — nothing derived is persisted.
        // Profile invariant (see `stats_service::compute`): this
        // vec only ever holds the active profile's history
        // (load_history never runs while the PIN gate is up, and
        // gated content is not rendered while locked), so the
        // snapshot can never mix profiles.
        let stats = self.history_ctl.stats_now();
        pages::statistics::render(&stats, &self.history_ctl.history_state, cx).into_any_element()
    }

    /// Id → pool-ref index over every already display-filtered vec
    /// the shell holds (issue #59), first pool wins (library first:
    /// local artwork precedence). Thin shell dispatcher over the
    /// collections controller's `pool_index` (#84); built per render
    /// only by callers that need collection resolution.
    fn collection_pool_index(&self) -> std::collections::HashMap<&str, &MediaRef> {
        pool_index(
            &[
                &self.library_ctl.library,
                &self.trending_ctl.trending_movies,
                &self.trending_ctl.trending_tv,
                &self.trending_ctl.popular_movies,
                &self.trending_ctl.popular_tv,
                &self.search_ctl.results,
            ],
            self.explore_ctl.explore_catalog.items(),
        )
    }

    /// Home/Library collection cards for the current state (issue
    /// #59); empty without touching the pools when there are no
    /// collections. Callers invoke it lazily only on Home/Library arms (#82).
    fn collection_summaries_now(&self) -> Vec<CollectionSummary> {
        let visibility = self.profiles_ctl.visibility;
        if self.collections_ctl.collections.is_empty() {
            return Vec::new();
        }
        let (watchlist_rev, pool_rev) =
            (self.watchlist_ctl.watchlist_rev, self.library_ctl.pool_rev);
        if let Some(hit) =
            self.collections_ctl
                .cached_summaries(watchlist_rev, pool_rev, visibility)
        {
            return hit;
        }
        let summaries = collection_summaries(
            &self.collections_ctl.collections,
            &self.collection_pool_index(),
            &self.watchlist_ctl.watchlist,
            visibility,
        );
        self.collections_ctl
            .remember_summaries(watchlist_rev, pool_rev, visibility, &summaries);
        summaries
    }

    fn watchlisted(&self, id: &str) -> bool {
        self.watchlist_ctl
            .watchlist
            .iter()
            .any(|item| item.id == id)
    }
}
