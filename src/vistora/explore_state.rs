//! Explore/filter state (issue #84 slices 5/12: extracted from
//! VistoraView; GPUI fetch spawn stays on the shell in app.rs).

use gpui_kit::Entity;
use gpui_kit::component::input::InputState;

use super::components::states::LoadState;
use super::services::MediaRef;
use super::services::catalog_service::{CatalogFilters, ExploreSource, PagedCatalog};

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

/// What a "load more" press should fetch (#84: the decision moved
/// from the shell's `load_more_explore`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoadMorePlan {
    /// Nothing loaded yet (or a retry of page 1): first-page fetch.
    FirstPage,
    /// Fetch this TMDB page as a load-more append.
    Next(u32),
}

/// Gate outcome for [`ExploreState::begin_remote_fetch`] (#84).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FetchGate {
    /// The current source is local: silent no-op.
    NotRemote,
    /// Remote but no TMDB key (or no profile ctx): the no-key
    /// outcome was already stated; the shell notifies.
    NoKey,
    /// Fetch begun: the generation to capture and whether the
    /// catalog was reset (pool-revision bump signal).
    Begin { generation: u64, reset: bool },
}

impl ExploreState {
    /// Decide a "load more" press (#84: moved from the shell).
    /// `has_key` is the shell's TMDB-key check over its profile
    /// ctx (no ctx reads as no key). `None` — running fetch,
    /// off-remote, no key, or last page without a prior error to
    /// retry — fetches nothing.
    pub(crate) fn load_more_plan(&self, has_key: bool) -> Option<LoadMorePlan> {
        if !self.can_load_more() || !has_key {
            return None;
        }
        if self.explore_catalog.is_empty() {
            return Some(LoadMorePlan::FirstPage);
        }
        if !self.explore_catalog.has_next() && self.explore_load_error.is_none() {
            return None;
        }
        Some(LoadMorePlan::Next(self.next_page()))
    }

    /// Gate and begin one remote fetch (#84: the remote/key
    /// preamble moved from the shell's `start_explore_fetch`).
    /// The no-key arm states the outcome via
    /// [`Self::note_no_api_key`]; `Begin` carries the
    /// [`Self::begin_fetch`] result.
    pub(crate) fn begin_remote_fetch(&mut self, has_key: bool, load_more: bool) -> FetchGate {
        if !self.explore_source.is_remote() {
            return FetchGate::NotRemote;
        }
        if !has_key {
            self.note_no_api_key();
            return FetchGate::NoKey;
        }
        let (generation, reset) = self.begin_fetch(load_more);
        FetchGate::Begin { generation, reset }
    }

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

#[cfg(test)]
mod tests {
    #[cfg(feature = "vistora-tests")]
    use super::*;

    #[cfg(feature = "vistora-tests")]
    fn explore_test_media(id: &str, title: &str) -> MediaRef {
        MediaRef {
            id: id.to_string(),
            title: title.to_string(),
            ..MediaRef::default()
        }
    }

    /// Build an `ExploreState` with dummy input entities in a
    /// headless GPUI window (the two `Entity<InputState>` fields
    /// cannot be constructed without a context; same harness shape
    /// as `tests/vistora_ui.rs`). Gated on `vistora-tests`, which
    /// enables gpui-kit's `test-support`.
    #[cfg(feature = "vistora-tests")]
    fn explore_state_fixture(cx: &mut gpui_kit::TestAppContext) -> super::ExploreState {
        use gpui_kit::AppContext as _;

        struct FixtureView;
        impl gpui_kit::Render for FixtureView {
            fn render(
                &mut self,
                _window: &mut gpui_kit::Window,
                _cx: &mut gpui_kit::Context<Self>,
            ) -> impl gpui_kit::IntoElement {
                gpui_kit::div()
            }
        }

        let mut created = None;
        let _handle = cx.open_window(
            gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(240.)),
            |window, cx| {
                let view = cx.new(|_| FixtureView);
                created = Some((
                    cx.new(|cx| super::InputState::new(window, cx)),
                    cx.new(|cx| super::InputState::new(window, cx)),
                ));
                gpui_kit::base::Root::new(view, window, cx)
            },
        );
        let (explore_query, filter_preset_name) = created.expect("window builder ran");
        super::ExploreState {
            explore_query,
            filter_preset_name,
            catalog_filters: super::CatalogFilters::default(),
            explore_source: super::ExploreSource::Library,
            explore_filters_visible: true,
            explore_catalog: super::PagedCatalog::new(),
            explore_remote_state: super::LoadState::Ready,
            explore_loading_more: false,
            explore_load_error: None,
            explore_generation: 0,
            search_filters: super::CatalogFilters::default(),
        }
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn explore_load_more_plan_and_begin_remote_fetch_gates(cx: &mut gpui_kit::TestAppContext) {
        let mut state = explore_state_fixture(cx);
        // Local source: no load-more plan, fetch gate refuses silently.
        assert_eq!(
            state.load_more_plan(true),
            None,
            "the local Library source never load-mores"
        );
        assert_eq!(
            state.begin_remote_fetch(true, false),
            super::FetchGate::NotRemote,
            "a local-source fetch is a silent no-op"
        );
        assert_eq!(state.explore_generation, 0, "a refused fetch bumps nothing");

        state.explore_source = super::ExploreSource::Trending;
        // No key: refused (and the no-key outcome is stated).
        assert_eq!(
            state.load_more_plan(false),
            None,
            "no TMDB key refuses load-more"
        );
        assert_eq!(
            state.begin_remote_fetch(false, false),
            super::FetchGate::NoKey,
            "a remote fetch without a key states the no-key outcome"
        );
        assert_eq!(
            state.explore_remote_state,
            super::LoadState::Ready,
            "the no-key outcome leaves the page ready"
        );

        // Empty catalog with a key: first-page retry plan.
        assert_eq!(
            state.load_more_plan(true),
            Some(super::LoadMorePlan::FirstPage),
            "an empty remote catalog plans a first-page fetch"
        );
        match state.begin_remote_fetch(true, false) {
            super::FetchGate::Begin { generation, reset } => {
                assert_eq!((generation, reset), (1, true), "first page begins + resets");
            }
            other => panic!("expected Begin, got {other:?}"),
        }

        // Loaded page 1 of 3: next-page plan; load-more begin keeps items.
        state.apply_fetch_outcome(1, Ok((vec![explore_test_media("a", "A")], 3, 1)));
        assert_eq!(
            state.load_more_plan(true),
            Some(super::LoadMorePlan::Next(2)),
            "a loaded catalog plans the next page"
        );
        match state.begin_remote_fetch(true, true) {
            super::FetchGate::Begin { generation, reset } => {
                assert_eq!(
                    (generation, reset),
                    (2, false),
                    "load-more begins without a reset"
                );
            }
            other => panic!("expected Begin, got {other:?}"),
        }
        assert!(
            state.explore_loading_more,
            "load-more begin marks the in-flight flag"
        );

        // Last page loaded, no error to retry: no plan.
        state.apply_fetch_outcome(2, Ok((vec![explore_test_media("b", "B")], 2, 2)));
        assert_eq!(
            state.load_more_plan(true),
            None,
            "the last page without an error plans nothing"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn explore_fetch_begin_first_page_and_stale(cx: &mut gpui_kit::TestAppContext) {
        let mut state = explore_state_fixture(cx);
        state.explore_source = super::ExploreSource::Trending;
        state
            .explore_catalog
            .append_page(1, 3, vec![explore_test_media("a", "A")]);
        state.explore_load_error = Some("stale".to_string());

        let (generation, reset) = state.begin_fetch(false);
        assert_eq!(
            (generation, reset),
            (1, true),
            "a first-page begin bumps generation 0 -> 1 and resets"
        );
        assert_eq!(
            state.explore_generation, 1,
            "state generation matches the returned generation"
        );
        assert!(
            !state.explore_loading_more,
            "a first-page begin is not a load-more"
        );
        assert_eq!(
            state.explore_remote_state,
            super::LoadState::Loading,
            "a first-page begin marks the remote page loading"
        );
        assert!(
            state.explore_catalog.is_empty() && state.explore_catalog.page() == 0,
            "a first-page begin resets the accumulated catalog"
        );
        assert!(
            state.explore_load_error.is_none(),
            "a first-page begin clears the stale load error"
        );

        let applied = state.apply_fetch_outcome(0, Ok((vec![explore_test_media("b", "B")], 3, 1)));
        assert_eq!(
            applied,
            super::FetchApplied::Stale,
            "a superseded generation applies as Stale"
        );
        assert_eq!(
            state.explore_generation, 1,
            "a stale outcome leaves the generation alone"
        );
        assert_eq!(
            state.explore_remote_state,
            super::LoadState::Loading,
            "a stale outcome leaves the loading state alone"
        );
        assert!(
            state.explore_catalog.is_empty(),
            "a stale outcome appends nothing"
        );
        assert!(
            state.explore_load_error.is_none(),
            "a stale outcome leaves the load error alone"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn explore_fetch_apply_complete_and_failed(cx: &mut gpui_kit::TestAppContext) {
        let mut state = explore_state_fixture(cx);
        state.explore_source = super::ExploreSource::Trending;
        state.begin_fetch(false);

        let (generation, reset) = state.begin_fetch(true);
        assert_eq!(
            (generation, reset),
            (2, false),
            "a load-more begin bumps generation 1 -> 2 without resetting"
        );
        assert!(
            state.explore_loading_more,
            "a load-more begin marks the load-more in flight"
        );

        let failed = state.apply_fetch_outcome(generation, Err(()));
        assert_eq!(
            failed,
            super::FetchApplied::Failed,
            "a current failure applies as Failed"
        );
        assert!(
            !state.explore_loading_more,
            "a failed outcome clears the load-more flag"
        );
        assert_eq!(
            state.explore_remote_state,
            super::LoadState::Ready,
            "a failed outcome marks the remote page ready"
        );
        assert_eq!(
            state.explore_load_error.as_deref(),
            Some("TMDB could not be reached. Check your connection and try again."),
            "a failed outcome states the TMDB-unreachable error"
        );

        let (generation, _) = state.begin_fetch(true);
        let complete =
            state.apply_fetch_outcome(generation, Ok((vec![explore_test_media("b", "B")], 3, 1)));
        assert_eq!(
            complete,
            super::FetchApplied::Complete,
            "a current success applies as Complete"
        );
        assert!(!state.explore_loading_more, "completion clears load-more");
        assert_eq!(
            state.explore_remote_state,
            super::LoadState::Ready,
            "completion marks the remote page ready"
        );
        assert!(
            state.explore_load_error.is_none(),
            "completion clears the load error"
        );
        assert_eq!(
            state.explore_catalog.page(),
            1,
            "completion appends the fetched page"
        );
        assert_eq!(
            state.explore_catalog.items().len(),
            1,
            "completion keeps the fetched item"
        );
        assert_eq!(
            state.explore_catalog.items()[0].id,
            "b",
            "completion appends the fetched item"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn explore_fetch_no_api_key_can_load_more_and_next_page(cx: &mut gpui_kit::TestAppContext) {
        let mut state = explore_state_fixture(cx);
        assert!(
            !state.can_load_more(),
            "the Library source never loads more"
        );

        state.explore_source = super::ExploreSource::Popular;
        assert!(
            state.can_load_more(),
            "a remote, ready, idle state can load more"
        );
        state.explore_remote_state = super::LoadState::Loading;
        assert!(
            !state.can_load_more(),
            "a loading first page blocks load-more"
        );
        state.explore_remote_state = super::LoadState::Ready;
        state.explore_loading_more = true;
        assert!(
            !state.can_load_more(),
            "an in-flight load-more blocks another load-more"
        );

        state.explore_load_error = Some("stale".to_string());
        state.note_no_api_key();
        assert_eq!(
            state.explore_remote_state,
            super::LoadState::Ready,
            "the no-key note marks the remote page ready"
        );
        assert!(
            !state.explore_loading_more,
            "the no-key note clears the load-more flag"
        );
        assert!(
            state.explore_load_error.is_none(),
            "the no-key note clears the load error"
        );

        assert_eq!(state.next_page(), 1, "an empty catalog retries from page 1");
        state
            .explore_catalog
            .append_page(1, 3, vec![explore_test_media("a", "A")]);
        assert_eq!(state.next_page(), 2, "page 1 of 3 continues at page 2");
        state
            .explore_catalog
            .append_page(3, 3, vec![explore_test_media("c", "C")]);
        assert_eq!(
            state.next_page(),
            4,
            "at the last page the fallback is one past the loaded page"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn explore_switch_source_transitions(cx: &mut gpui_kit::TestAppContext) {
        let mut state = explore_state_fixture(cx);
        state.explore_generation = 5;
        state.explore_loading_more = true;
        state.explore_remote_state = super::LoadState::Loading;
        state.explore_load_error = Some("stale".to_string());

        let changed = state.switch_source(super::ExploreSource::Library);
        assert!(!changed, "re-selecting Library reports no change");
        assert_eq!(
            state.explore_source,
            super::ExploreSource::Library,
            "switching to Library assigns the source"
        );
        assert_eq!(
            state.explore_generation, 6,
            "switching to Library still bumps the generation (current semantics)"
        );
        assert!(
            !state.explore_loading_more,
            "switching to Library clears the load-more flag"
        );
        assert_eq!(
            state.explore_remote_state,
            super::LoadState::Ready,
            "switching to Library marks the remote page ready"
        );
        assert!(
            state.explore_load_error.is_none(),
            "switching to Library clears the load error"
        );

        let changed = state.switch_source(super::ExploreSource::Trending);
        assert!(changed, "Library -> Trending reports a change");
        assert_eq!(
            state.explore_source,
            super::ExploreSource::Trending,
            "switching to Trending assigns the source"
        );
        assert_eq!(
            state.explore_generation, 6,
            "switching to a remote source leaves the generation to begin_fetch"
        );

        state.explore_loading_more = true;
        state.explore_remote_state = super::LoadState::Loading;
        state.explore_load_error = Some("stale".to_string());
        let changed = state.switch_source(super::ExploreSource::Trending);
        assert!(!changed, "re-selecting Trending reports no change");
        assert_eq!(
            state.explore_generation, 6,
            "re-selecting a remote source does not bump the generation here"
        );
        assert!(
            state.explore_loading_more,
            "re-selecting a remote source leaves the fetch flags to begin_fetch"
        );
        assert_eq!(
            state.explore_remote_state,
            super::LoadState::Loading,
            "re-selecting a remote source leaves the remote state alone"
        );

        let changed = state.switch_source(super::ExploreSource::Popular);
        assert!(changed, "Trending -> Popular reports a change");
        assert_eq!(
            state.explore_generation, 6,
            "a remote-to-remote switch still leaves the generation alone"
        );
    }
}
