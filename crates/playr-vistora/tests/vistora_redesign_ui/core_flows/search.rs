use std::fs;
use std::path::Path;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, ElementId, Entity, TestAppContext, Window};
use playr_vistora::test_api::{Page, SearchState, VistoraView};

use super::mock::{self, MockServer};
use super::{ShellWindow, WAIT, open_shell, wait_for_id, wait_until};
use crate::seed;
use crate::support::{advance_clock, assert_id_absent, assert_id_visible, click_id, element_label};

pub(super) fn run(
    cx: &mut TestAppContext,
    state_root: &Path,
    library_dir: &Path,
    mock: &MockServer,
) {
    let recents_path = seed::profile_dir(state_root, "shell").join("vistora-search-recents.json");
    let _ = fs::remove_file(&recents_path);
    seed::select_profile(state_root, "shell");
    local_instant_enter_flow(cx, library_dir, &recents_path, mock);
    remote_ready_enter_flow(cx, &recents_path, mock);
    result_cap_and_click_flow(cx, &recents_path, mock);
}

fn install_routes(mock: &MockServer, tv_results: &[String]) {
    mock.reset();
    mock.route("trending/movie/day?page=1", &mock::tmdb_page(1, 1, &[]));
    mock.route("trending/tv/day?page=1", &mock::tmdb_page(1, 1, &[]));
    mock.route("movie/popular?page=1", &mock::tmdb_page(1, 1, &[]));
    mock.route("tv/popular?page=1", &mock::tmdb_page(1, 1, &[]));
    mock.route("search/tv", &mock::tmdb_page(1, 1, tv_results));
    mock.route("search/movie", &mock::tmdb_page(1, 1, &[]));
    mock.route("v2/search", r#"{"hits":[]}"#);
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

fn local_instant_enter_flow(
    cx: &mut TestAppContext,
    library_dir: &Path,
    recents_path: &Path,
    mock: &MockServer,
) {
    install_routes(mock, &[]);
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
    install_routes(mock, &[mock::tmdb_tv(999, "The O.C.", 2003, 7.6, &[18])]);
    let (handle, view) = open_shell(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_and_type(window, cx, "The O.C.");
    })
    .expect("type The O.C.");
    advance_clock(cx, Duration::from_millis(380));
    wait_for_id(cx, handle, "search-panel-result-tmdb-tv-999", WAIT);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            matches!(
                view.read(cx).search_state(),
                SearchState::Ready { query, .. } if query == "The O.C."
            ),
            "loopback TMDB search is Ready before Enter"
        );
        assert_id_visible(
            window,
            "search-panel-result-tmdb-tv-999",
            "remote The O.C. result row",
        );
        let row_label =
            element_label(window, "search-panel-result-tmdb-tv-999").unwrap_or_default();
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
            "search-panel-play-link",
            "title query is not a direct link",
        );
        window.press("enter", cx);
        window.render_frame(cx);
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
        assert_id_visible(
            window,
            "poster-card-tmdb-tv-999",
            "The O.C. poster card on the Search page",
        );
        assert_eq!(
            element_label(window, "poster-card-tmdb-tv-999").as_deref(),
            Some("Open The O.C.")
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
    let rows: Vec<String> = (1..=8)
        .map(|index| mock::tmdb_tv(9900 + index, &format!("Cap Show {index}"), 2020, 7.0, &[18]))
        .collect();
    install_routes(mock, &rows);
    let (handle, view) = open_shell(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_and_type(window, cx, "Cap Show");
    })
    .expect("type Cap Show");
    advance_clock(cx, Duration::from_millis(380));
    wait_for_id(cx, handle, "search-panel-result-tmdb-tv-9901", WAIT);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_visible(
            window,
            "search-panel-result-tmdb-tv-9901",
            "first capped result row",
        );
        for index in 2..=6 {
            let id = format!("search-panel-result-tmdb-tv-{}", 9900 + index);
            assert!(
                !window.find_all(ElementId::from(id)).is_empty(),
                "result {index} within the six-row cap is rendered"
            );
        }
        for index in 7..=8 {
            let id = format!("search-panel-result-tmdb-tv-{}", 9900 + index);
            assert!(
                window.find_all(ElementId::from(id)).is_empty(),
                "result {index} beyond the six-row cap is not rendered"
            );
        }
        let first_label =
            element_label(window, "search-panel-result-tmdb-tv-9901").unwrap_or_default();
        assert!(first_label.contains("Cap Show 1"), "label: {first_label:?}");
        window.click("search-panel-result-tmdb-tv-9901", cx);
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
        window.render_frame(cx);
        assert!(
            matches!(
                view.read(cx).search_state(),
                SearchState::Ready { query, .. } if query == "Cap Show"
            ),
            "Cap Show results stay ready on the Search page"
        );
        for index in 1..=8 {
            let id = format!("poster-card-tmdb-tv-{}", 9900 + index);
            assert!(
                !window.find_all(ElementId::from(id.clone())).is_empty(),
                "Search page renders poster card for match {index}"
            );
        }
        assert_id_absent(window, "search-panel", "Enter closes search panel");
        assert_eq!(window.find("search-input").focused(), Some(false));
    })
    .expect("multi-result Search page");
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
