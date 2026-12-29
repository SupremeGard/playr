use std::path::Path;
use std::time::Duration;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, TestAppContext};
use vistora::test_api::SearchState;

use super::mock::{KNABEN_ONE_HIT, MockServer, NOT_JSON, WIKI_NO_IMAGE, WIKI_SEARCH, YTS_EMPTY};
use super::support::{
    clear_input, hold_enrichment, open_and_type, poll_ready, release_enrichment, settle_search,
};
use crate::harness::seed;
use crate::harness::support::assert_id_visible;

pub(super) fn catalog_ready_before_slow_enrichment(
    cx: &mut TestAppContext,
    state_root: &Path,
    server: &MockServer,
) {
    let hold = hold_enrichment(state_root, "enrichment-catalog-ready.hold");
    server.reset_routes(
        &[
            ("v2/search", KNABEN_ONE_HIT),
            ("list_movies", YTS_EMPTY),
            ("advancedsearch.php", NOT_JSON),
            ("list=search", WIKI_SEARCH),
            ("prop=pageimages", WIKI_NO_IMAGE),
        ],
        &[("list=search", 800), ("prop=pageimages", 800)],
    );
    seed::select_profile(state_root, "shell");
    let (handle, view) = open_and_type(cx, "latency");
    let (state, elapsed) = poll_ready(cx, &view, "latency", Duration::from_millis(700));
    assert!(
        elapsed <= Duration::from_millis(700)
            && matches!(&state, SearchState::Ready { query, .. } if query == "latency"),
        "catalog result must become Ready before slow serial artwork enrichment (elapsed={elapsed:?}, state={state:?})"
    );
    assert_eq!(
        server.count("list=search") + server.count("prop=pageimages"),
        0,
        "held enrichment must not have started provider poster lookups"
    );
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let labels: Vec<String> = window
            .elements()
            .iter()
            .filter_map(|element| element.label().map(str::to_string))
            .collect();
        assert!(
            labels.iter().any(|label| label.contains("Latency Film")),
            "catalog hit should be rendered in the search dropdown: {labels:?}"
        );
        clear_input(window, "latency".len(), cx);
    })
    .expect("clear latency query");
    release_enrichment(&hold);
    settle_search(cx, Duration::from_millis(80));
    assert_eq!(
        server.count("list=search") + server.count("prop=pageimages"),
        0,
        "cancelling before release must prevent new provider/artwork work"
    );
}

pub(super) fn local_survives_catalog_failure(
    cx: &mut TestAppContext,
    state_root: &Path,
    server: &MockServer,
    library_dir: &Path,
) {
    server.reset_routes(
        &[
            ("v2/search", NOT_JSON),
            ("list_movies", NOT_JSON),
            ("advancedsearch.php", NOT_JSON),
            ("list=search", WIKI_SEARCH),
            ("prop=pageimages", WIKI_NO_IMAGE),
        ],
        &[],
    );
    seed::select_profile(state_root, "seeded");
    let (handle, view) = open_and_type(cx, "Harbor");
    let (state, elapsed) = poll_ready(cx, &view, "Harbor", Duration::from_millis(1200));
    assert!(
        matches!(&state, SearchState::Ready { query, .. } if query == "Harbor"),
        "local results must publish promptly (elapsed={elapsed:?}, state={state:?})"
    );
    cx.run_until_parked();
    assert!(
        server.count("advancedsearch.php") >= 1,
        "catalog/archive fallback failure path should have run"
    );
    let state = cx.update(|cx| view.read(cx).search_state().clone());
    assert!(
        matches!(&state, SearchState::Ready { query, .. } if query == "Harbor"),
        "local results must survive completed catalog/archive failure, got {state:?}"
    );
    let local_row = format!(
        "poster-card-{}",
        seed::media_path(library_dir, seed::HARBOR_FILE)
    );
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_visible(
            window,
            &local_row,
            "local result stays visible after catalog failure",
        );
        clear_input(window, "Harbor".len(), cx);
    })
    .expect("clear Harbor query");
    cx.run_until_parked();
}
