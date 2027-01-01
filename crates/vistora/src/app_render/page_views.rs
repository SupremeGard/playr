use gpui_kit::{App, IntoElement, Window};

use super::super::app::{PageHandlers, VistoraView};
use super::super::components::collections::CollectionSummary;
use super::super::components::states::LoadState;
use super::super::pages;
use super::super::services::{MediaRef, library_service, ratings_service};
use super::super::state::collections_state::{
    CollectionMembersKey, collection_summaries, pool_index, resolve_collection_members,
};
use super::super::state::details_state::EpisodesState;
use super::super::state::home_state::{
    HomeDerivationInputs, HomeDerivations, HomeKey, derive_home,
};
use super::PageGrid;

struct HistoryPageRequest {
    continue_only: bool,
    viewport_width: f32,
}

impl VistoraView {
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

    pub(crate) fn home_derivations(&self) -> HomeDerivations {
        let key = HomeKey {
            history_rev: self.history_ctl.history_rev,
            pool_rev: self.library_ctl.pool_rev,
            watchlist_rev: self.watchlist_ctl.watchlist_rev,
            ratings_rev: self.collections_ctl.ratings_rev,
            visibility: self.profiles_ctl.visibility,
        };
        self.home_ctl.derivations_or_compute(key, || {
            derive_home(&HomeDerivationInputs {
                history: &self.history_ctl.history,
                library: &self.library_ctl.library,
                trending_movies: &self.trending_ctl.trending_movies,
                trending_tv: &self.trending_ctl.trending_tv,
                popular_movies: &self.trending_ctl.popular_movies,
                popular_tv: &self.trending_ctl.popular_tv,
                watchlist: &self.watchlist_ctl.watchlist,
                ratings: &self.collections_ctl.ratings,
                allow: self.profiles_ctl.visibility,
            })
        })
    }

    pub(super) fn render_collection_page(
        &self,
        handlers: &PageHandlers,
        viewport_width: f32,
        watchlisted: &dyn Fn(&str) -> bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let collection = self.collections_ctl.collections.iter().find(|collection| {
            self.collections_ctl.selected_collection.as_deref() == Some(collection.id.as_str())
        });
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
        let back_label = self.collection_back_label();
        pages::collection::render(
            &pages::collection::CollectionRenderInputs {
                collection,
                members: &members,
                rename_target: self.collections_ctl.collection_rename_target.as_deref(),
                delete_target: self.collections_ctl.collection_delete_target.as_deref(),
                rename_input: &self.collections_ctl.collection_rename_input,
                watchlisted,
                viewport_width,
                on_open: handlers.open.clone(),
                on_toggle_watchlist: handlers.watch.clone(),
                on_action: &handlers.collection_action,
                back_label: &back_label,
            },
            cx,
        )
        .into_any_element()
    }

    pub(super) fn render_home_page(
        &self,
        handlers: &PageHandlers,
        window: &mut Window,
        watchlisted: &dyn Fn(&str) -> bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let collection_summaries = self.collection_summaries_now();
        let derivations = self.home_derivations();
        let viewport_width = window.viewport_size().width.as_f32();
        let has_tmdb_key = self.has_tmdb_key_snapshot();
        pages::home::render(
            &pages::home::HomeRenderInputs {
                history: &self.history_ctl.history,
                history_loading: self.history_ctl.history_state == LoadState::Loading,
                library: &self.library_ctl.library,
                trending_movies: &self.trending_ctl.trending_movies,
                trending_tv: &self.trending_ctl.trending_tv,
                popular_tv: &self.trending_ctl.popular_tv,
                trending_loading: self.trending_ctl.trending_state == LoadState::Loading,
                library_loading: self.library_ctl.library_state == LoadState::Loading,
                has_tmdb_key,
                viewport_width,
                env_reduce_motion: self.env_reduce_motion,
                watchlisted,
                derivations: &derivations,
                collection_summaries: &collection_summaries,
                on_collection: &handlers.collection_action,
                on_open: handlers.open.clone(),
                on_toggle_watchlist: handlers.watch.clone(),
                on_play: handlers.play.clone(),
                on_navigate: handlers.select_page.clone(),
            },
            window,
            cx,
        )
        .into_any_element()
    }

    pub(super) fn render_details_page(
        &self,
        handlers: &PageHandlers,
        viewport_width: f32,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let back_label = self.details_back_label();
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
                local_library: &self.library_ctl.library,
                collections: &self.collections_ctl.collections,
                collection_new_name_input: &self.collections_ctl.collection_new_name_input,
                on_collection: &handlers.collection_action,
                on_play: handlers.play.clone(),
                on_toggle_watchlist: handlers.watch.clone(),
                on_rate: handlers.rate.clone(),
                on_report: handlers.report.clone(),
                on_download: handlers.download_details.clone(),
                on_back: handlers.details_back.clone(),
                back_label: &back_label,
                back_focus: &self.details_back_focus,
                viewport_width,
            },
            cx,
        )
        .into_any_element()
    }

    pub(super) fn render_watchlist_page(
        &self,
        handlers: &PageHandlers,
        grid: PageGrid,
        watchlisted: &dyn Fn(&str) -> bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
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
                columns: grid.columns,
                viewport_width: grid.viewport_width,
                watchlisted,
                on_open: handlers.open.clone(),
                on_toggle_watchlist: handlers.watch.clone(),
                on_play: handlers.play.clone(),
            },
            cx,
        )
        .into_any_element()
    }

    pub(super) fn render_continue_watching_page(
        &self,
        handlers: &PageHandlers,
        viewport_width: f32,
        watchlisted: &dyn Fn(&str) -> bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        self.render_history_with(
            HistoryPageRequest {
                continue_only: true,
                viewport_width,
            },
            handlers,
            watchlisted,
            cx,
        )
    }

    pub(super) fn render_history_page(
        &self,
        handlers: &PageHandlers,
        viewport_width: f32,
        watchlisted: &dyn Fn(&str) -> bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        self.render_history_with(
            HistoryPageRequest {
                continue_only: false,
                viewport_width,
            },
            handlers,
            watchlisted,
            cx,
        )
    }

    fn render_history_with(
        &self,
        page: HistoryPageRequest,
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
                continue_only: page.continue_only,
                pool: &pool,
                snapshot: &stats,
                viewport_width: page.viewport_width,
                watchlisted,
                on_open: handlers.open.clone(),
                on_toggle_watchlist: handlers.watch.clone(),
                on_play: handlers.play.clone(),
            },
            cx,
        )
        .into_any_element()
    }

    pub(super) fn render_library_page(
        &self,
        handlers: &PageHandlers,
        grid: PageGrid,
        watchlisted: &dyn Fn(&str) -> bool,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let stats = self.history_ctl.stats_now();
        let collection_summaries = self.collection_summaries_now();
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
                columns: grid.columns,
                viewport_width: grid.viewport_width,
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

    pub(super) fn render_statistics_page(
        &self,
        viewport_width: f32,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        let stats = self.history_ctl.stats_now();
        pages::statistics::render(&stats, &self.history_ctl.history_state, viewport_width, cx)
            .into_any_element()
    }

    pub(super) fn render_downloads_page(
        &self,
        handlers: &PageHandlers,
        grid: PageGrid,
        cx: &mut App,
    ) -> gpui_kit::AnyElement {
        pages::downloads::render(
            &pages::downloads::DownloadsRenderInputs {
                entries: &self.downloads_ctl.entries,
                shares: &self.downloads_ctl.shares,
                unprotected_entries: &self.downloads_ctl.unprotected_entries,
                unprotected_shares: &self.downloads_ctl.unprotected_shares,
                add_input: &self.downloads_ctl.add_input,
                share_input: &self.downloads_ctl.share_input,
                export_input: &self.downloads_ctl.export_input,
                add_error: self.downloads_ctl.add_error.as_deref(),
                share_dialog_open: self.downloads_ctl.share_dialog_open,
                share_busy: self.downloads_ctl.share_busy,
                share_error: self.downloads_ctl.share_error.as_deref(),
                share_feedback: self.downloads_ctl.share_feedback.as_deref(),
                export_dialog: self.downloads_ctl.export_dialog.as_ref(),
                export_feedback: self.downloads_ctl.export_feedback.as_deref(),
                remove_confirm: self.downloads_ctl.remove_confirm.as_ref(),
                download_dir_label: &self.downloads_ctl.download_dir_label,
                seeding_policy: self.settings_ctl.settings.seeding_policy,
                download_limit_bps: self.settings_ctl.settings.download_limit_bps,
                upload_limit_bps: self.settings_ctl.settings.upload_limit_bps,
                columns: grid.columns,
                viewport_width: grid.viewport_width,
                on_action: handlers.downloads_action.clone(),
            },
            cx,
        )
        .into_any_element()
    }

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

    pub(super) fn watchlisted(&self, id: &str) -> bool {
        self.watchlist_ctl
            .watchlist
            .iter()
            .any(|item| item.id == id)
    }
}
