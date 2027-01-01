use std::path::Path;
use std::time::Duration;

use gpui_kit::{AppContext as _, TestAppContext};
use vistora::test_api::SearchState;

use super::mock::{MockServer, NOT_JSON, WIKI_NO_IMAGE, WIKI_SEARCH};
use super::support::{clear_input, open_and_type, poll_state, settle_search};
use crate::harness::seed;
use crate::harness::support::set_process_env;

pub(super) fn catalog_failure_without_local_is_failed(
    cx: &mut TestAppContext,
    state_root: &Path,
    server: &MockServer,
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
    seed::select_profile(state_root, "shell");
    let (handle, view) = open_and_type(cx, "NoLocalBackend");
    let (state, elapsed) = poll_state(cx, &view, Duration::from_millis(1500), |state| {
        matches!(state, SearchState::Failed { query, .. } if query == "NoLocalBackend")
            || matches!(state, SearchState::Ready { query, .. } if query == "NoLocalBackend")
    });
    assert!(
        matches!(&state, SearchState::Failed { query, message } if query == "NoLocalBackend" && !message.is_empty()),
        "catalog failure with no local hits must surface Failed with the backend error, not blank Ready (elapsed={elapsed:?}, state={state:?})"
    );
    settle_search(cx, Duration::from_millis(80));
    let state = cx.update(|cx| view.read(cx).search_state().clone());
    assert!(
        matches!(&state, SearchState::Failed { query, .. } if query == "NoLocalBackend"),
        "targetless metadata rows must not recover Failed to blank Ready, got {state:?}"
    );
    cx.update_window(handle.into(), |_, window, cx| {
        clear_input(window, "NoLocalBackend".len(), cx);
    })
    .expect("clear NoLocalBackend query");
    cx.run_until_parked();
}

pub(super) fn catalog_failure_with_failing_tmdb_stays_failed(
    cx: &mut TestAppContext,
    state_root: &Path,
    server: &MockServer,
) {
    server.reset_routes(
        &[
            ("v2/search", NOT_JSON),
            ("list_movies", NOT_JSON),
            ("advancedsearch.php", NOT_JSON),
            ("search/movie", NOT_JSON),
            ("search/tv", NOT_JSON),
            ("list=search", WIKI_SEARCH),
            ("prop=pageimages", WIKI_NO_IMAGE),
        ],
        &[],
    );
    seed::select_profile(state_root, "movies-tmdb");
    cx.update(|_| vistora::test_api::test_invalidate_tmdb_key_cache());
    set_process_env("PLAYR_TEST_ARTWORK_HOOK", Some("1"));
    let (handle, view) = open_and_type(cx, "NoTmdbRecovery");
    let (state, elapsed) = poll_state(cx, &view, Duration::from_millis(1500), |state| {
        matches!(state, SearchState::Failed { query, .. } if query == "NoTmdbRecovery")
            || matches!(state, SearchState::Ready { query, .. } if query == "NoTmdbRecovery")
    });
    assert!(
        matches!(&state, SearchState::Failed { query, message } if query == "NoTmdbRecovery" && !message.is_empty()),
        "catalog failure without local hits should surface Failed before enrichment (elapsed={elapsed:?}, state={state:?})"
    );
    settle_search(cx, Duration::from_millis(80));
    let state = cx.update(|cx| view.read(cx).search_state().clone());
    assert!(
        matches!(&state, SearchState::Failed { query, .. } if query == "NoTmdbRecovery"),
        "targetless metadata rows must not recover Failed to blank Ready, got {state:?}"
    );
    assert_eq!(
        server.count("search/movie") + server.count("search/tv"),
        0,
        "failed catalog with no playable hits must not collect targetless TMDB rows"
    );
    cx.update_window(handle.into(), |_, window, cx| {
        clear_input(window, "NoTmdbRecovery".len(), cx);
    })
    .expect("clear NoTmdbRecovery query");
    cx.run_until_parked();
}
