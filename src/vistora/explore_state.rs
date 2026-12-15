//! Explore/filter state (issue #84 slices 5/12: extracted from
//! VistoraView; GPUI fetch spawn stays on the shell in app.rs).

use gpui_kit::component::input::InputState;
use gpui_kit::Entity;

use super::components::states::LoadState;
use super::services::catalog_service::{CatalogFilters, ExploreSource, PagedCatalog};
use super::services::MediaRef;

/// Explore/filter-cluster state (issue #84 slice 5: extracted
/// verbatim from VistoraView; GPUI-spawning fetch/filter methods stay
/// on the shell for now).
#[derive(Debug)]
#[allow(
    clippy::struct_field_names,
    reason = "field names extracted verbatim from VistoraView (issue #84 slice 5)"
)]
pub(crate) struct ExploreState {
    /// Explore search-within field; its text mirrors
    /// `catalog_filters.query` (subscription writes in, the filter
    /// handler writes back on Clear so the field empties with it).
    pub(crate) explore_query: Entity<InputState>,
    /// Preset-name field for the filter-bar preset row (issue #61);
    /// retained like `explore_query`, shared by Explore and Library.
    pub(crate) filter_preset_name: Entity<InputState>,
    pub(crate) catalog_filters: CatalogFilters,
    /// Explore source tab (issue #37): Library by default.
    pub(crate) explore_source: ExploreSource,
    /// Whether the Explore filter bar is shown (issue #80 B7d, B6
    /// A21: the frame's Filters button toggles it). Session-only
    /// view state, shown by default like the pre-B7d always-inline bar.
    pub(crate) explore_filters_visible: bool,
    /// Accumulated TMDB pages for the remote Explore sources.
    pub(crate) explore_catalog: PagedCatalog,
    /// Initial remote-page load state for Explore.
    pub(crate) explore_remote_state: LoadState,
    /// A "load more" fetch is in flight.
    pub(crate) explore_loading_more: bool,
    /// Last remote Explore fetch failure note (items are kept).
    pub(crate) explore_load_error: Option<String>,
    /// Stale-completion guard for remote Explore fetches: bumped on
    /// every fetch start and source switch; completions capturing an
    /// old value are no-ops.
    pub(crate) explore_generation: u64,
    pub(crate) search_filters: CatalogFilters,
}

/// Outcome of [`ExploreState::apply_fetch_outcome`] (issue #84).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FetchApplied {
    Stale,
    Complete,
    Failed,
}

impl ExploreState {
    /// Begin a remote Explore fetch (issue #37): bump the generation
    /// (stale completions become no-ops) and state the loading side.
    /// A first-page fetch (`load_more == false`) resets the
    /// accumulated catalog and clears any stale load error; a
    /// load-more fetch keeps the items on screen. Returns the new
    /// generation and whether the catalog was reset (the shell bumps
    /// the pool revision on reset).
    pub(crate) fn begin_fetch(&mut self, load_more: bool) -> (u64, bool) {
        self.explore_generation += 1;
        let generation = self.explore_generation;
        if load_more {
            self.explore_loading_more = true;
            (generation, false)
        } else {
            self.explore_loading_more = false;
            self.explore_remote_state = LoadState::Loading;
            self.explore_catalog.reset();
            self.explore_load_error = None;
            (generation, true)
        }
    }

    /// Apply a finished remote Explore fetch (issue #37): a stale
    /// generation (a newer fetch or a source switch intervened)
    /// changes nothing; otherwise clear the loading flags and either
    /// append the fetched page or state the failure (accumulated
    /// items are kept either way). The shell bumps the pool revision
    /// on `Complete` and notifies on `Complete`/`Failed`.
    pub(crate) fn apply_fetch_outcome(
        &mut self,
        generation: u64,
        result: Result<(Vec<MediaRef>, u32, u32), ()>,
    ) -> FetchApplied {
        if self.explore_generation != generation {
            return FetchApplied::Stale;
        }
        self.explore_loading_more = false;
        self.explore_remote_state = LoadState::Ready;
        if let Ok((items, total_pages, fetched_page)) = result {
            self.explore_load_error = None;
            self.explore_catalog
                .append_page(fetched_page, total_pages, items);
            FetchApplied::Complete
        } else {
            // Keep any accumulated items; the page re-offers
            // the same button as Retry.
            self.explore_load_error =
                Some("TMDB could not be reached. Check your connection and try again.".to_string());
            FetchApplied::Failed
        }
    }

    /// State the no-TMDB-key outcome (issue #37): the remote page is
    /// ready (not loading), no load-more is in flight, and no stale
    /// load error survives. The shell notifies.
    pub(crate) fn note_no_api_key(&mut self) {
        self.explore_remote_state = LoadState::Ready;
        self.explore_loading_more = false;
        self.explore_load_error = None;
    }

    /// Whether "load more" may fetch another page (issue #37): a
    /// remote source with no fetch already running. The shell adds
    /// the TMDB-key check.
    pub(crate) fn can_load_more(&self) -> bool {
        self.explore_source.is_remote()
            && !self.explore_loading_more
            && self.explore_remote_state != LoadState::Loading
    }

    /// The next TMDB page to fetch (issue #37): the catalog's next
    /// page, or one past the highest loaded page when at/past the
    /// last known page (the load-more retry shape).
    pub(crate) fn next_page(&self) -> u32 {
        self.explore_catalog
            .next_page()
            .unwrap_or_else(|| self.explore_catalog.page() + 1)
    }

    /// Switch the Explore source tab (issue #37): assign the new
    /// source; for the local Library, invalidate any in-flight
    /// remote fetch (generation bump + clear the fetch state, so a
    /// late completion becomes a no-op in
    /// [`Self::apply_fetch_outcome`]). Remote sources leave the
    /// fetch state to [`Self::begin_fetch`] via the shell's fetch
    /// start. Returns whether the source actually changed.
    pub(crate) fn switch_source(&mut self, source: ExploreSource) -> bool {
        let changed = self.explore_source != source;
        self.explore_source = source;
        if !source.is_remote() {
            self.explore_generation += 1;
            self.explore_loading_more = false;
            self.explore_remote_state = LoadState::Ready;
            self.explore_load_error = None;
        }
        changed
    }
}
