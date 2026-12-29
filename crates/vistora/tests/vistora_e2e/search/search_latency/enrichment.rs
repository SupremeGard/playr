use std::path::Path;
use std::time::Duration;

use gpui_kit::{AppContext as _, TestAppContext};
use vistora::test_api::SearchState;

use super::mock::{
    KNABEN_ONE_HIT, MockServer, NOT_JSON, WIKI_NO_IMAGE, WIKI_SEARCH, YTS_EMPTY, tmdb_page_json,
};
use super::support::{
    clear_input, hold_enrichment, open_and_type, poll_ready, release_enrichment, settle_search,
};
use crate::harness::seed;
use crate::harness::support::set_process_env;

pub(super) fn tmdb_enrichment_after_ready(
    cx: &mut TestAppContext,
    state_root: &Path,
    server: &MockServer,
) {
    let hold = hold_enrichment(state_root, "enrichment-tmdb-ready.hold");
    server.reset_routes(
        &[
            ("v2/search", KNABEN_ONE_HIT),
            ("list_movies", YTS_EMPTY),
            ("advancedsearch.php", NOT_JSON),
            ("search/movie", &tmdb_page_json("Catalog Movie")),
            ("search/tv", &tmdb_page_json("Catalog Show")),
            ("list=search", WIKI_SEARCH),
            ("prop=pageimages", WIKI_NO_IMAGE),
        ],
        &[],
    );
    set_process_env("PLAYR_TEST_ARTWORK_HOOK", Some("1"));
    set_process_env("PLAYR_TEST_ARTWORK_DELAY_MS", Some("40"));
    seed::select_profile(state_root, "movies-tmdb");
    let (handle, view) = open_and_type(cx, "latency");
    let (state, elapsed) = poll_ready(cx, &view, "latency", Duration::from_millis(700));
    assert!(
        elapsed <= Duration::from_millis(700)
            && matches!(&state, SearchState::Ready { query, .. } if query == "latency"),
        "TMDB metadata/poster enrichment must not delay Ready (elapsed={elapsed:?}, state={state:?})"
    );
    assert_eq!(
        server.count("search/movie") + server.count("search/tv"),
        0,
        "held TMDB enrichment must not have started metadata requests"
    );
    cx.update_window(handle.into(), |_, window, cx| {
        clear_input(window, "latency".len(), cx);
    })
    .expect("clear TMDB latency query");
    release_enrichment(&hold);
    settle_search(cx, Duration::from_millis(80));
    assert_eq!(
        server.count("search/movie") + server.count("search/tv"),
        0,
        "queued TMDB enrichment must stop after the query is cleared"
    );
}
