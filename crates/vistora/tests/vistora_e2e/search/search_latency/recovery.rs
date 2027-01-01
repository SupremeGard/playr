use std::path::Path;
use std::time::Duration;

use gpui_kit::{AppContext as _, TestAppContext};
use vistora::test_api::SearchState;

use super::mock::{MockServer, NOT_JSON, WIKI_NO_IMAGE, WIKI_SEARCH, tmdb_page_json_count};
use super::support::{clear_input, open_and_type, poll_state};
use crate::harness::seed;
use crate::harness::support::set_process_env;

pub(super) fn catalog_failure_with_tmdb_rows_stays_failed(
    cx: &mut TestAppContext,
    state_root: &Path,
    server: &MockServer,
) {
    server.reset_routes(
        &[
            ("v2/search", NOT_JSON),
            ("list_movies", NOT_JSON),
            ("advancedsearch.php", NOT_JSON),
            ("search/movie", &tmdb_page_json_count("Recovery Movie", 1)),
            ("search/tv", &tmdb_page_json_count("Recovery Show", 1)),
            ("list=search", WIKI_SEARCH),
            ("prop=pageimages", WIKI_NO_IMAGE),
        ],
        &[("search/movie", 300), ("search/tv", 300)],
    );
    seed::select_profile(state_root, "movies-tmdb");
    cx.update(|_| vistora::test_api::test_invalidate_tmdb_key_cache());
    set_process_env("PLAYR_TEST_ARTWORK_HOOK", Some("1"));
    set_process_env("PLAYR_TEST_ARTWORK_DELAY_MS", None);
    let (handle, view) = open_and_type(cx, "RecoveryQuery");
    let (state, elapsed) = poll_state(
        cx,
        &view,
        Duration::from_millis(450),
        |state| matches!(state, SearchState::Failed { query, .. } if query == "RecoveryQuery"),
    );
    assert!(
        matches!(&state, SearchState::Failed { query, .. } if query == "RecoveryQuery"),
        "catalog failure with no local hits should surface Failed before async TMDB rows arrive (elapsed={elapsed:?}, state={state:?})"
    );
    let (state, elapsed) = poll_state(
        cx,
        &view,
        Duration::from_millis(2500),
        |state| matches!(state, SearchState::Ready { query, .. } if query == "RecoveryQuery"),
    );
    assert!(
        matches!(&state, SearchState::Failed { query, .. } if query == "RecoveryQuery"),
        "targetless TMDB metadata rows must not clear Failed into Ready (elapsed={elapsed:?}, state={state:?})"
    );
    cx.update_window(handle.into(), |_, window, cx| {
        clear_input(window, "RecoveryQuery".len(), cx);
    })
    .expect("clear RecoveryQuery query");
    cx.run_until_parked();
}
