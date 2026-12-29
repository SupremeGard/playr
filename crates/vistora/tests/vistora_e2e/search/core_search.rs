use std::fs;
use std::path::Path;
use std::time::Duration;

use gpui_kit::test::{ElementSnapshot, TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{App, AppContext as _, ElementId, Entity, TestAppContext, Window};
use vistora::test_api::{Page, SearchState, VistoraView};

use crate::harness::core::{
    ShellWindow, WAIT, clear_loopback_env, open_shell, set_loopback_env, wait_for_id, wait_until,
};
use crate::harness::fixture::Fixture;
use crate::harness::mock_http::{self, MockServer};
use crate::harness::seed;
use crate::harness::support::{
    advance_clock, assert_id_absent, assert_id_enabled, assert_id_visible, click_id, element_label,
};

fn recents_flow(cx: &mut TestAppContext, state_root: &Path, library_dir: &Path, mock: &MockServer) {
    let recents_path = seed::profile_dir(state_root, "shell").join("vistora-search-recents.json");
    let _ = fs::remove_file(&recents_path);
    seed::select_profile(state_root, "shell");
    cx.update(|_| vistora::test_api::test_invalidate_tmdb_key_cache());
    local_instant_enter_flow(cx, library_dir, &recents_path, mock);
    remote_ready_enter_flow(cx, &recents_path, mock);
    result_cap_and_click_flow(cx, &recents_path, mock);
}

#[gpui_kit::test]
fn core_search_recents_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let library_dir = fixture.extra_library();
    let library_dir = library_dir.as_path();
    fixture.create_profile("shell", "Shell Tester");
    let state_root = fixture.state();
    seed::seed_core_search_profile(state_root, "shell", library_dir);
    let mock = MockServer::start();
    set_loopback_env(&mock, fixture.tv_cache());
    recents_flow(cx, state_root, library_dir, &mock);
    clear_loopback_env();
    seed::select_profile(state_root, "");
}

#[gpui_kit::test]
fn core_search_mixed_playable_and_metadata_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let library_dir = fixture.extra_library();
    let library_dir = library_dir.as_path();
    fixture.create_profile("shell", "Shell Tester");
    let state_root = fixture.state();
    seed::seed_core_search_profile(state_root, "shell", library_dir);
    seed::select_profile(state_root, "shell");
    cx.update(|_| vistora::test_api::test_invalidate_tmdb_key_cache());
    let mock = MockServer::start();
    set_loopback_env(&mock, fixture.tv_cache());
    mixed_playable_and_metadata_flow(cx, &mock);
    clear_loopback_env();
    seed::select_profile(state_root, "");
}

#[gpui_kit::test]
fn core_search_metadata_only_query_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let library_dir = fixture.extra_library();
    let library_dir = library_dir.as_path();
    fixture.create_profile("shell", "Shell Tester");
    let state_root = fixture.state();
    seed::seed_core_search_profile(state_root, "shell", library_dir);
    seed::select_profile(state_root, "shell");
    cx.update(|_| vistora::test_api::test_invalidate_tmdb_key_cache());
    let mock = MockServer::start();
    set_loopback_env(&mock, fixture.tv_cache());
    metadata_only_query_flow(cx, &mock);
    clear_loopback_env();
    seed::select_profile(state_root, "");
}

fn install_routes(
    mock: &MockServer,
    knaben: &str,
    movie_results: &[String],
    tv_results: &[String],
) {
    mock.reset();
    mock.route(
        "trending/movie/day?page=1",
        &mock_http::tmdb_page(1, 1, &[]),
    );
    mock.route("trending/tv/day?page=1", &mock_http::tmdb_page(1, 1, &[]));
    mock.route("movie/popular?page=1", &mock_http::tmdb_page(1, 1, &[]));
    mock.route("tv/popular?page=1", &mock_http::tmdb_page(1, 1, &[]));
    mock.route("search/tv", &mock_http::tmdb_page(1, 1, tv_results));
    mock.route("search/movie", &mock_http::tmdb_page(1, 1, movie_results));
    mock.route("v2/search", knaben);
    mock.route("list_movies", r#"{"status":"ok","data":{"movies":[]}}"#);
    mock.route("advancedsearch.php", r#"{"response":{"docs":[]}}"#);
    mock.route("list=search", r#"{"query":{"search":[]}}"#);
    mock.route("prop=pageimages", r#"{"query":{"pages":{}}}"#);
    mock.route("search/shows", "[]");
}

fn wait_home_library(cx: &mut TestAppContext, view: &Entity<VistoraView>) {
    let ready = wait_until(cx, WAIT, |cx| {
        cx.update(|cx| view.read(cx).home_section_counts().recently_added_movies >= 1)
    });
    assert!(ready, "search-core local library did not load");
}

fn open_and_type(window: &mut Window, cx: &mut App, query: &str) {
    window.render_frame(cx);
    window.press("/", cx);
    assert_eq!(window.find("search-input").focused(), Some(true));
    window.input(query, cx);
    window.render_frame(cx);
}

fn clear_search_value(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    let input = view.read(cx).search_input();
    input.update(cx, |state, cx| state.set_value(String::new(), window, cx));
    window.render_frame(cx);
}

fn ids_with_prefix(window: &Window, prefix: &str) -> Vec<String> {
    let mut ids: Vec<String> = window
        .elements()
        .into_iter()
        .filter_map(|element| element.path().last().map(ToString::to_string))
        .filter(|id| id.starts_with(prefix))
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

fn visible_ids_with_prefix(window: &Window, prefix: &str) -> Vec<String> {
    let mut ids: Vec<String> = window
        .elements()
        .into_iter()
        .filter(ElementSnapshot::visible)
        .filter_map(|element| element.path().last().map(ToString::to_string))
        .filter(|id| id.starts_with(prefix))
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

fn id_with_label_containing(window: &Window, prefix: &str, needle: &str) -> Option<String> {
    window
        .elements()
        .into_iter()
        .find(|element| {
            element.label().is_some_and(|label| label.contains(needle))
                && element
                    .path()
                    .last()
                    .is_some_and(|id| id.to_string().starts_with(prefix))
        })
        .and_then(|element| element.path().last().map(ToString::to_string))
}

fn wait_for_visible_prefix(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    prefix: &str,
    context: &str,
) -> Vec<String> {
    let mut ids = Vec::new();
    let seen = wait_until(cx, WAIT, |cx| {
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            ids = visible_ids_with_prefix(window, prefix);
            !ids.is_empty()
        })
        .unwrap_or(false)
    });
    assert!(seen, "{context}: no visible element with prefix {prefix}");
    ids
}

fn assert_metadata_ids_absent_after_enrichment(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    ids: &[&str],
) {
    let appeared = wait_until(cx, Duration::from_millis(1000), |cx| {
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            ids.iter().any(|id| {
                !window
                    .find_all(ElementId::from((*id).to_owned()))
                    .is_empty()
            })
        })
        .unwrap_or(false)
    });
    assert!(
        !appeared,
        "metadata-only rows {ids:?} must never be published"
    );
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        for id in ids {
            assert_id_absent(window, id, "metadata-only row must not be published");
        }
    })
    .expect("assert metadata rows absent");
}

fn local_instant_enter_flow(
    cx: &mut TestAppContext,
    library_dir: &Path,
    recents_path: &Path,
    mock: &MockServer,
) {
    install_routes(mock, &mock_http::knaben_page(&[]), &[], &[]);
    let (handle, view) = open_shell(cx);
    wait_home_library(cx, &view);
    let result_id = format!(
        "search-panel-result-{}",
        seed::media_path(library_dir, seed::HARBOR_FILE)
    );
    let poster_card_id = format!(
        "poster-card-{}",
        seed::media_path(library_dir, seed::HARBOR_FILE)
    );
    cx.update_window(handle.into(), |_, window, cx| {
        open_and_type(window, cx, "Harbor");
        assert_id_visible(window, "search-panel", "search dropdown open");
        assert_eq!(
            element_label(window, "search-panel-label-in-your-library").as_deref(),
            Some("In your library")
        );
        assert_id_visible(window, &result_id, "instant local match row");
        window.press("enter", cx);
        window.render_frame(cx);
    })
    .expect("instant local Enter");
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).page(), Page::Search));
    wait_for_id(cx, handle, &poster_card_id, WAIT);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Search);
        assert!(
            matches!(
                view.read(cx).search_state(),
                SearchState::Ready { query, .. } if query == "Harbor"
            ),
            "Enter leaves Harbor results ready on the Search page"
        );
        assert_id_visible(
            window,
            &poster_card_id,
            "Harbor poster card on the Search page",
        );
        assert_eq!(
            element_label(window, &poster_card_id).as_deref(),
            Some("Open Harbor Light")
        );
        assert_eq!(view.read(cx).details_media_title(), None);
        assert_eq!(view.read(cx).status_text(), None);
        assert_eq!(view.read(cx).player_media_title(), None);
        assert_id_absent(window, "search-panel", "Enter closes search overlay");
        assert_eq!(window.find("search-input").focused(), Some(false));
    })
    .expect("instant local Search");
    let recents = wait_for_recents(
        cx,
        recents_path,
        &["Harbor"],
        "explicit Enter on instant local match records recents",
    );
    assert_eq!(recents, ["Harbor"]);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "header-logo");
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Home);
        clear_search_value(window, &view, cx);
        window.press("/", cx);
        window.render_frame(cx);
        assert_id_visible(window, "search-panel-recent-Harbor", "recent Harbor row");
        assert_eq!(
            element_label(window, "search-panel-recent-Harbor").as_deref(),
            Some("Search Harbor")
        );
        window.press("escape", cx);
    })
    .expect("recent Harbor visible");
}

fn remote_ready_enter_flow(cx: &mut TestAppContext, recents_path: &Path, mock: &MockServer) {
    let release = "The O.C. Season 01 S01 (1080p WEB-DL x265 HEVC EAC3 Dolby Digital Plus) NoGroup";
    let knaben = mock_http::knaben_page(&[release]);
    let movie_rows = vec![mock_http::tmdb_movie(
        998,
        "The O.C. Movie Metadata",
        2003,
        6.8,
        &[18],
    )];
    let tv_rows = vec![mock_http::tmdb_tv(
        999,
        "The O.C. Metadata",
        2003,
        7.6,
        &[18],
    )];
    install_routes(mock, &knaben, &movie_rows, &tv_rows);
    let (handle, view) = open_shell(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_and_type(window, cx, "The O.C.");
    })
    .expect("type The O.C.");
    advance_clock(cx, Duration::from_millis(380));
    wait_for_visible_prefix(cx, handle, "search-panel-result-", "remote search row");
    assert_metadata_ids_absent_after_enrichment(
        cx,
        handle,
        &[
            "search-panel-result-tmdb-movie-998",
            "search-panel-result-tmdb-tv-999",
        ],
    );
    cx.update_window(handle.into(), |_, window, cx| {
        assert_remote_dropdown(window, &view, cx);
    })
    .expect("ready remote Enter");
    cx.update(|cx| {
        assert_eq!(view.read(cx).page(), Page::Search);
        assert!(
            matches!(
                view.read(cx).search_state(),
                SearchState::Ready { query, .. } if query == "The O.C."
            ),
            "ready title Enter keeps the ready results without refetching"
        );
    });
    cx.run_until_parked();
    assert_remote_ready_search_page(cx, handle, &view);
    let recents = wait_for_recents(
        cx,
        recents_path,
        &["The O.C.", "Harbor"],
        "explicit Enter on ready remote result records recents",
    );
    assert_eq!(recents, ["The O.C.", "Harbor"]);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "header-logo");
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Home);
        clear_search_value(window, &view, cx);
        window.press("/", cx);
        window.render_frame(cx);
        assert_id_visible(
            window,
            "search-panel-recent-The O.C.",
            "recent The O.C. row",
        );
        assert_id_visible(
            window,
            "search-panel-recent-Harbor",
            "older recent Harbor row",
        );
        window.press("escape", cx);
    })
    .expect("recents dropdown after remote Enter");
}

fn assert_remote_dropdown(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    window.render_frame(cx);
    assert!(
        matches!(
            view.read(cx).search_state(),
            SearchState::Ready { query, .. } if query == "The O.C."
        ),
        "loopback Knaben search is Ready before Enter"
    );
    let rows = visible_ids_with_prefix(window, "search-panel-result-");
    assert_eq!(rows.len(), 1, "only playable rows in dropdown: {rows:?}");
    let row_id = rows[0].clone();
    assert_id_visible(window, &row_id, "remote The O.C. result row");
    let row_label = element_label(window, &row_id).unwrap_or_default();
    assert!(
        row_label.contains("The O.C."),
        "clean row label: {row_label:?}"
    );
    for raw in ["Season 01", "NoGroup", "WEB-DL", "1080p"] {
        assert!(
            !row_label.contains(raw),
            "no raw release fragment {raw:?}: {row_label:?}"
        );
    }
    assert_id_absent(
        window,
        "search-panel-result-tmdb-movie-998",
        "metadata-only movie row absent from dropdown",
    );
    assert_id_absent(
        window,
        "search-panel-result-tmdb-tv-999",
        "metadata-only series row absent from dropdown",
    );
    assert_id_absent(
        window,
        "search-panel-play-link",
        "title query is not a direct link",
    );
    window.press("enter", cx);
    window.render_frame(cx);
}

fn assert_remote_ready_search_page(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Search);
        assert!(
            matches!(
                view.read(cx).search_state(),
                SearchState::Ready { query, .. } if query == "The O.C."
            ),
            "ready title Enter keeps the ready results on the Search page"
        );
        let card_id = id_with_label_containing(window, "poster-card-", "Open The O.C.")
            .expect("The O.C. poster card on the Search page");
        assert_id_visible(window, &card_id, "The O.C. poster card on the Search page");
        assert_eq!(
            element_label(window, &card_id).as_deref(),
            Some("Open The O.C. · S01")
        );
        assert_id_absent(
            window,
            "poster-card-tmdb-movie-998",
            "metadata-only movie card absent from Search page",
        );
        assert_id_absent(
            window,
            "poster-card-tmdb-tv-999",
            "metadata-only series card absent from Search page",
        );
        assert_eq!(view.read(cx).details_media_title(), None);
        assert_eq!(view.read(cx).status_text(), None);
        assert_eq!(view.read(cx).player_media_title(), None);
        assert_id_absent(window, "status-toast", "no toast on ready result Enter");
        assert_id_absent(window, "search-panel", "ready Enter closes search panel");
        assert_id_absent(window, "details-title", "title Enter stays off Details");
        assert_eq!(window.find("search-input").focused(), Some(false));
    })
    .expect("ready remote Search");
}

fn result_cap_and_click_flow(cx: &mut TestAppContext, recents_path: &Path, mock: &MockServer) {
    let titles: Vec<String> = (1..=8)
        .map(|index| format!("Cap Show {index} 2020 1080p"))
        .collect();
    let title_refs: Vec<&str> = titles.iter().map(String::as_str).collect();
    let knaben = mock_http::knaben_page(&title_refs);
    let tv_rows = vec![mock_http::tmdb_tv(
        9909,
        "Cap Show Metadata",
        2020,
        7.0,
        &[18],
    )];
    install_routes(mock, &knaben, &[], &tv_rows);
    let (handle, view) = open_shell(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_and_type(window, cx, "Cap Show");
    })
    .expect("type Cap Show");
    advance_clock(cx, Duration::from_millis(380));
    wait_for_visible_prefix(cx, handle, "search-panel-result-", "capped search rows");
    assert_metadata_ids_absent_after_enrichment(
        cx,
        handle,
        &[
            "search-panel-result-tmdb-tv-9909",
            "search-panel-result-tmdb-movie-9909",
        ],
    );
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let rows = visible_ids_with_prefix(window, "search-panel-result-");
        assert_eq!(rows.len(), 6, "six-row dropdown cap applied: {rows:?}");
        for index in 1..=6 {
            let needle = format!("Cap Show {index}");
            let row_id = id_with_label_containing(window, "search-panel-result-", &needle)
                .unwrap_or_else(|| panic!("result {index} within the six-row cap is rendered"));
            let label = element_label(window, &row_id).unwrap_or_default();
            assert!(label.contains(&needle), "label: {label:?}");
        }
        for index in 7..=8 {
            let needle = format!("Cap Show {index}");
            assert!(
                id_with_label_containing(window, "search-panel-result-", &needle).is_none(),
                "result {index} beyond the six-row cap is not rendered"
            );
        }
        assert_id_absent(
            window,
            "search-panel-result-tmdb-tv-9909",
            "metadata-only row absent from dropdown",
        );
        let first_row = id_with_label_containing(window, "search-panel-result-", "Cap Show 1")
            .expect("first capped result row");
        assert_id_visible(window, &first_row, "first capped result row");
        window.click(ElementId::from(first_row), cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(view.read(cx).details_media_title(), Some("Cap Show 1"));
        assert_eq!(view.read(cx).status_text(), None);
        assert_eq!(view.read(cx).player_media_title(), None);
        assert_id_absent(window, "search-panel", "row click closes search panel");
        window.render_frame(cx);
        click_id(window, cx, "details-back");
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Home);
    })
    .expect("capped results and row click");
    cx.run_until_parked();
    let recents = wait_for_recents(
        cx,
        recents_path,
        &["Cap Show", "The O.C.", "Harbor"],
        "result row click records the query in recents",
    );
    assert_eq!(recents, ["Cap Show", "The O.C.", "Harbor"]);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "search-input");
        window.render_frame(cx);
        assert_eq!(window.find("search-input").focused(), Some(true));
        window.press("enter", cx);
        window.render_frame(cx);
    })
    .expect("multi-result title Enter");
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).page(), Page::Search));
    cx.update_window(handle.into(), |_, window, cx| {
        assert_cap_search_page(window, &view, cx);
    })
    .expect("multi-result Search page");
}

fn assert_cap_search_page(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    window.render_frame(cx);
    assert!(
        matches!(
            view.read(cx).search_state(),
            SearchState::Ready { query, .. } if query == "Cap Show"
        ),
        "Cap Show results stay ready on the Search page"
    );
    for index in 1..=8 {
        let needle = format!("Open Cap Show {index}");
        assert!(
            id_with_label_containing(window, "poster-card-", &needle).is_some(),
            "Search page renders poster card for match {index}"
        );
    }
    assert_id_absent(
        window,
        "poster-card-tmdb-tv-9909",
        "metadata-only card absent from Search page",
    );
    assert_id_absent(window, "search-panel", "Enter closes search panel");
    assert_eq!(window.find("search-input").focused(), Some(false));
}

fn mixed_playable_and_metadata_flow(cx: &mut TestAppContext, mock: &MockServer) {
    let knaben = mock_http::knaben_page(&["Mixed Film 2024 1080p"]);
    let movie_rows = vec![mock_http::tmdb_movie(
        777,
        "Mixed Film Movie Metadata",
        2024,
        7.5,
        &[18],
    )];
    let tv_rows = vec![mock_http::tmdb_tv(
        778,
        "Mixed Film Series Metadata",
        2024,
        7.1,
        &[18],
    )];
    install_routes(mock, &knaben, &movie_rows, &tv_rows);
    let (handle, view) = open_shell(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_and_type(window, cx, "Mixed Film");
    })
    .expect("type Mixed Film");
    advance_clock(cx, Duration::from_millis(380));
    wait_for_visible_prefix(cx, handle, "search-panel-result-", "mixed search row");
    assert_metadata_ids_absent_after_enrichment(
        cx,
        handle,
        &[
            "search-panel-result-tmdb-movie-777",
            "search-panel-result-tmdb-tv-778",
        ],
    );
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let rows = visible_ids_with_prefix(window, "search-panel-result-");
        assert_eq!(rows.len(), 1, "only playable rows in dropdown: {rows:?}");
        let row_id = id_with_label_containing(window, "search-panel-result-", "Mixed Film")
            .expect("playable Mixed Film row");
        assert_id_visible(window, &row_id, "playable Mixed Film row");
        assert_id_absent(
            window,
            "search-panel-result-tmdb-movie-777",
            "metadata-only movie row absent from dropdown",
        );
        assert_id_absent(
            window,
            "search-panel-result-tmdb-tv-778",
            "metadata-only series row absent from dropdown",
        );
        window.click(ElementId::from(row_id), cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(view.read(cx).details_media_title(), Some("Mixed Film"));
        assert_id_absent(window, "search-panel", "playable row click opens Details");
        window.render_frame(cx);
        click_id(window, cx, "details-back");
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Home);
    })
    .expect("mixed playable row click");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "search-input");
        window.render_frame(cx);
        window.press("enter", cx);
        window.render_frame(cx);
    })
    .expect("mixed title Enter");
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).page(), Page::Search));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            matches!(
                view.read(cx).search_state(),
                SearchState::Ready { query, .. } if query == "Mixed Film"
            ),
            "mixed query stays ready on the Search page"
        );
        let card_id = id_with_label_containing(window, "poster-card-", "Open Mixed Film")
            .expect("playable Mixed Film poster card");
        assert_id_visible(window, &card_id, "playable Mixed Film card");
        assert_id_absent(
            window,
            "poster-card-tmdb-movie-777",
            "metadata-only movie card absent from Search page",
        );
        assert_id_absent(
            window,
            "poster-card-tmdb-tv-778",
            "metadata-only series card absent from Search page",
        );
        let media_id = card_id
            .strip_prefix("poster-card-")
            .expect("poster card id carries media id");
        let play_id = format!("search-play-{media_id}");
        assert_id_visible(window, &play_id, "playable card Play button");
        assert_id_enabled(window, &play_id, "playable card Play button");
    })
    .expect("mixed Search page");
}

fn metadata_only_query_flow(cx: &mut TestAppContext, mock: &MockServer) {
    let knaben = mock_http::knaben_page(&[]);
    let movie_rows = vec![mock_http::tmdb_movie(
        888,
        "Metadata Only Movie",
        2024,
        7.4,
        &[18],
    )];
    let tv_rows = vec![mock_http::tmdb_tv(
        889,
        "Metadata Only Show",
        2024,
        7.2,
        &[18],
    )];
    install_routes(mock, &knaben, &movie_rows, &tv_rows);
    let (handle, view) = open_shell(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_and_type(window, cx, "Metadata Only");
    })
    .expect("type Metadata Only");
    advance_clock(cx, Duration::from_millis(380));
    let ready = wait_until(cx, WAIT, |cx| {
        cx.update(|cx| {
            matches!(
                view.read(cx).search_state(),
                SearchState::Ready { query, .. } if query == "Metadata Only"
            )
        })
    });
    assert!(ready, "metadata-only query reaches Ready");
    assert_metadata_ids_absent_after_enrichment(
        cx,
        handle,
        &[
            "search-panel-result-tmdb-movie-888",
            "search-panel-result-tmdb-tv-889",
        ],
    );
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            matches!(
                view.read(cx).search_state(),
                SearchState::Ready { query, .. } if query == "Metadata Only"
            ),
            "metadata-only query is Ready with no playable results"
        );
        assert!(
            visible_ids_with_prefix(window, "search-panel-result-").is_empty(),
            "metadata-only query renders no result row"
        );
        assert_id_absent(
            window,
            "search-panel-result-tmdb-movie-888",
            "metadata-only movie row absent from dropdown",
        );
        assert_id_absent(
            window,
            "search-panel-result-tmdb-tv-889",
            "metadata-only series row absent from dropdown",
        );
        window.press("enter", cx);
        window.render_frame(cx);
    })
    .expect("metadata-only Enter");
    cx.run_until_parked();
    cx.update(|cx| assert_eq!(view.read(cx).page(), Page::Search));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            matches!(
                view.read(cx).search_state(),
                SearchState::Ready { query, .. } if query == "Metadata Only"
            ),
            "metadata-only Enter leaves an honest Ready no-match state, not Failed"
        );
        assert!(
            ids_with_prefix(window, "poster-card-").is_empty(),
            "metadata-only Search page renders no poster card"
        );
        assert_id_absent(
            window,
            "poster-card-tmdb-movie-888",
            "metadata-only movie card absent from Search page",
        );
        assert_id_absent(
            window,
            "poster-card-tmdb-tv-889",
            "metadata-only series card absent from Search page",
        );
        assert_id_absent(window, "search-panel", "Enter closes search panel");
    })
    .expect("metadata-only Search page");
}

fn wait_for_recents(
    cx: &mut TestAppContext,
    path: &Path,
    expected: &[&str],
    context: &str,
) -> Vec<String> {
    let mut last = Vec::new();
    let matched = wait_until(cx, WAIT, |cx| {
        cx.run_until_parked();
        last = read_recents(path);
        last.iter().map(String::as_str).eq(expected.iter().copied())
    });
    assert!(
        matched,
        "{context}: recents at {} were {last:?}, expected {expected:?}",
        path.display()
    );
    last
}

fn read_recents(path: &Path) -> Vec<String> {
    let Ok(text) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    value.as_array().map_or_else(Vec::new, |items| {
        items
            .iter()
            .filter_map(|item| item.as_str().map(ToString::to_string))
            .collect()
    })
}
