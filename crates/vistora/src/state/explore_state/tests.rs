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
                cx.focus_handle().tab_stop(true),
            ));
            gpui_kit::base::Root::new(view, window, cx)
        },
    );
    let (explore_query, filter_preset_name, explore_filters_focus) =
        created.expect("window builder ran");
    super::ExploreState {
        explore_query,
        filter_preset_name,
        catalog_filters: super::CatalogFilters::default(),
        explore_source: super::ExploreSource::Library,
        explore_filters_visible: false,
        explore_filters_focus,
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
    assert_eq!(
        state.explore_generation, 1,
        "the no-key outcome invalidates any in-flight fetch for the old catalog"
    );

    assert_eq!(
        state.load_more_plan(true),
        Some(super::LoadMorePlan::FirstPage),
        "an empty remote catalog plans a first-page fetch"
    );
    match state.begin_remote_fetch(true, false) {
        super::FetchGate::Begin { generation, reset } => {
            assert_eq!((generation, reset), (2, true), "first page begins + resets");
        }
        other => panic!("expected Begin, got {other:?}"),
    }

    state.apply_fetch_outcome(2, Ok((vec![explore_test_media("a", "A")], 3, 1)));
    assert_eq!(
        state.load_more_plan(true),
        Some(super::LoadMorePlan::Next(2)),
        "a loaded catalog plans the next page"
    );
    match state.begin_remote_fetch(true, true) {
        super::FetchGate::Begin { generation, reset } => {
            assert_eq!(
                (generation, reset),
                (3, false),
                "load-more begins without a reset"
            );
        }
        other => panic!("expected Begin, got {other:?}"),
    }
    assert!(
        state.explore_loading_more,
        "load-more begin marks the in-flight flag"
    );

    state.apply_fetch_outcome(3, Ok((vec![explore_test_media("b", "B")], 2, 2)));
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

    state
        .explore_catalog
        .append_page(1, 3, vec![explore_test_media("stale", "Stale")]);
    state.explore_load_error = Some("stale".to_string());
    let generation_before = state.explore_generation;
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
    assert!(
        state.explore_catalog.is_empty() && state.explore_catalog.page() == 0,
        "the no-key note resets stale remote rows instead of keeping them for Load more"
    );
    assert_eq!(
        state.explore_generation,
        generation_before + 1,
        "the no-key note invalidates an in-flight fetch for the old catalog"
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
