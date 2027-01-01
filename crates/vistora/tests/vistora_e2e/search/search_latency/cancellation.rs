use std::path::Path;
use std::time::Duration;

use gpui_kit::{AppContext as _, TestAppContext};
use vistora::test_api::SearchState;

use super::mock::{KNABEN_EMPTY, MockServer, NOT_JSON, WIKI_NO_IMAGE, WIKI_SEARCH, YTS_EMPTY};
use super::support::{clear_input, open_and_type, settle_search};
use crate::harness::seed;

pub(super) fn superseded_search_stops_enrichment(
    cx: &mut TestAppContext,
    state_root: &Path,
    server: &MockServer,
) {
    server.reset_routes(
        &[
            ("v2/search", KNABEN_EMPTY),
            ("list_movies", YTS_EMPTY),
            ("advancedsearch.php", NOT_JSON),
            ("list=search", WIKI_SEARCH),
            ("prop=pageimages", WIKI_NO_IMAGE),
        ],
        &[],
    );
    seed::select_profile(state_root, "shell");
    let query = "superseded";
    let (handle, view) = open_and_type(cx, query);
    cx.update_window(handle.into(), |_, window, cx| {
        clear_input(window, query.len(), cx);
    })
    .expect("supersede queued search");
    assert!(
        matches!(
            cx.update(|cx| view.read(cx).search_state().clone()),
            SearchState::Idle
        ),
        "clearing the field supersedes the active search"
    );
    settle_search(cx, Duration::from_millis(120));
    assert_eq!(
        server.count("v2/search"),
        0,
        "a cancelled search must not launch queued torrent engines"
    );
    assert_eq!(
        server.count("advancedsearch.php"),
        0,
        "a cancelled catalog search must not start the queued archive fallback"
    );
    assert_eq!(
        server.count("list=search")
            + server.count("prop=pageimages")
            + server.count("search/movie")
            + server.count("search/tv"),
        0,
        "a cancelled catalog search must not start enrichment provider work"
    );
    assert!(
        matches!(
            cx.update(|cx| view.read(cx).search_state().clone()),
            SearchState::Idle
        ),
        "cancelled search stays idle"
    );
}
