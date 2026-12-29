use std::path::Path;

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, Entity, Role, TestAppContext, Window, px};
use vistora::test_api::{Page, VistoraView};

use crate::harness::core::{
    ShellWindow, WAIT, assert_player_failed_no_source, back_from_player, clear_loopback_env,
    click_visible_expect_loading, deliver_failed_serve, open_shell, queue_serve, reset_serve,
    set_loopback_env, wait_for_episodes_finished, wait_for_id,
};
use crate::harness::fixture::Fixture;
use crate::harness::mock_http::{self, MockServer};
use crate::harness::seed;
use crate::harness::support::{
    advance_clock, assert_id_absent, assert_id_enabled, assert_id_visible,
    assert_single_player_back, click_id, element_bounds, element_label, scroll_until_visible,
};

#[gpui_kit::test]
fn core_tv_play_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let library_dir = fixture.extra_library();
    let library_dir = library_dir.as_path();
    fixture.create_profile("tv", "TV Tester");
    let state_root = fixture.state();
    let mock = MockServer::start();
    set_loopback_env(&mock, fixture.tv_cache());
    seed::seed_core_tv_profile(state_root, "tv", library_dir);
    install_routes(&mock);
    seed::select_profile(state_root, "tv");
    let (handle, view) = open_shell(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "header-nav-tv-shows");
        assert_eq!(view.read(cx).page(), Page::TvShows);
    })
    .expect("open TV shows");
    let local_card = format!(
        "poster-card-{}",
        seed::media_path(library_dir, seed::CORE_TV_EPISODE_ONE)
    );
    wait_for_id(cx, handle, &local_card, WAIT);
    wait_for_id(cx, handle, "poster-card-tmdb-tv-9301", WAIT);
    wait_for_id(cx, handle, "poster-card-tmdb-tv-9302", WAIT);
    local_tv_flow(cx, handle, &view, library_dir);
    remote_tv_flow(cx, handle, &view, &mock);
    reset_serve(cx, &view);
    clear_loopback_env();
    seed::select_profile(state_root, "");
}

fn install_routes(mock: &MockServer) {
    mock.reset();
    mock.route(
        "trending/tv/day?page=1",
        &mock_http::tmdb_page(
            1,
            1,
            &[mock_http::tmdb_tv(
                9301,
                "Loop Trending Show",
                2023,
                8.7,
                &[18],
            )],
        ),
    );
    mock.route(
        "tv/popular?page=1",
        &mock_http::tmdb_page(
            1,
            1,
            &[mock_http::tmdb_tv(
                9302,
                "Loop Popular Show",
                2024,
                8.1,
                &[18],
            )],
        ),
    );
    mock.route(
        "trending/movie/day?page=1",
        &mock_http::tmdb_page(1, 1, &[]),
    );
    mock.route("movie/popular?page=1", &mock_http::tmdb_page(1, 1, &[]));
    mock.route("search/shows", "[]");
}

fn local_tv_flow(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
    library_dir: &Path,
) {
    let path = seed::media_path(library_dir, seed::CORE_TV_EPISODE_ONE);
    let card = format!("poster-card-{path}");
    let quick_play = format!("poster-play-{path}");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            element_label(window, "tv-shows-series-signal-lost-heading").as_deref(),
            Some(seed::TV_SERIES_TITLE)
        );
        scroll_until_visible(window, cx, &card);
        assert_eq!(
            element_label(window, &card).as_deref(),
            Some("Open Signal Lost · S01E01")
        );
        window.click(card.clone(), cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(view.read(cx).details_media_title(), Some("Signal Lost"));
        assert_eq!(view.read(cx).status_text(), None);
        assert_eq!(view.read(cx).player_media_title(), None);
        let meta = element_label(window, "details-meta").unwrap_or_default();
        assert!(meta.contains("S01E01"), "local episode meta: {meta:?}");
        assert_id_enabled(window, "details-play", "local episode Play enabled");
        click_id(window, cx, "details-back");
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::TvShows);

        scroll_until_visible(window, cx, &quick_play);
        assert_id_visible(window, &quick_play, "local episode quick play visible");
        window.click(quick_play.clone(), cx);
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player, "quick play enters Player");
        assert_eq!(state.player_media_title(), Some("Signal Lost"));
        assert_eq!(state.player_state().title, "Signal Lost");
        assert_eq!(state.player_media_episode_label(), Some("S01E01"));
        assert!(
            state.player_state().has_next_episode,
            "local series quick play should expose the next local episode"
        );
        assert!(
            !state.player_state().has_prev_episode,
            "the first local episode has no previous episode"
        );
        assert!(
            state.player_state().buffering,
            "local open enters the loading state while HTML prepares off-thread"
        );
        assert_id_visible(window, "player-back", "Player Back visible");
        assert_single_player_back(window, "local quick play");
    })
    .expect("local TV details and quick play");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert!(
            state
                .status_text()
                .is_some_and(|text| text.contains("Embedded player unavailable")),
            "local open path fell back honestly: {:?}",
            state.status_text()
        );
        assert!(
            !state.player_state().buffering,
            "failed headless WebView build leaves the loading state"
        );
        assert_single_player_back(window, "local quick play fallback");
    })
    .expect("local fallback state");
    back_from_player(
        cx,
        handle,
        view,
        Page::TvShows,
        "local episode quick play Back",
    );
    advance_clock(cx, std::time::Duration::from_secs(4));
}

fn remote_tv_flow(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
    mock: &MockServer,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(mock.count("trending/tv/day?page=1") >= 1);
        assert!(mock.count("tv/popular?page=1") >= 1);
        scroll_until_visible(window, cx, "poster-card-tmdb-tv-9301");
        assert_eq!(
            element_label(window, "poster-card-tmdb-tv-9301").as_deref(),
            Some("Open Loop Trending Show")
        );
        assert_id_absent(
            window,
            "poster-play-tmdb-tv-9301",
            "metadata TV trending card has no quick play",
        );
        scroll_until_visible(window, cx, "poster-card-tmdb-tv-9302");
        assert_id_visible(window, "poster-card-tmdb-tv-9302", "popular TV card");
        assert_id_absent(
            window,
            "poster-play-tmdb-tv-9302",
            "metadata TV popular card has no quick play",
        );
        scroll_until_visible(window, cx, "poster-card-tmdb-tv-9301");
        window.click("poster-card-tmdb-tv-9301", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(
            view.read(cx).details_media_title(),
            Some("Loop Trending Show")
        );
        assert_eq!(view.read(cx).status_text(), None);
        assert_eq!(view.read(cx).player_media_title(), None);
        assert_id_absent(window, "status-toast", "remote TV open emits no toast");
        assert_id_visible(window, "details-play", "remote TV Details Play visible");
        assert_id_enabled(window, "details-play", "remote TV Details Play enabled");
        assert_eq!(
            element_label(window, "details-source-note").as_deref(),
            Some("No confirmed source yet — Play will search for a matching source.")
        );
    })
    .expect("remote TV card open Details");

    wait_for_episodes_finished(cx, view);
    let applied = cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.inject_details_episodes(
                &[
                    ("Pilot", 1, 1),
                    ("Second", 1, 2),
                    ("Third", 1, 3),
                    ("New Season", 2, 1),
                    ("Second In S2", 2, 2),
                ],
                &[(1, 1)],
                cx,
            )
        })
    });
    assert!(applied, "episodes injected into remote metadata series");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "details-next-episode");
        assert_id_visible(window, "details-next-episode", "Next-up action visible");
        assert_id_enabled(window, "details-next-episode", "Next-up enabled");
        assert_eq!(
            element_label(window, "details-episode-1-1").as_deref(),
            Some("S01E01 Pilot")
        );
        scroll_until_visible(window, cx, "episode-play-1-1");
        assert_id_enabled(window, "episode-play-1-1", "episode row Play enabled");
    })
    .expect("episodes rendered");
    series_play_coordinates_flow(cx, handle, view);
    player_episodes_flow(cx, handle, view);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).details_media_title(),
            Some("Loop Trending Show")
        );
        click_id(window, cx, "details-back");
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::TvShows);
    })
    .expect("Details Back to TV shows");
    wait_for_id(cx, handle, "poster-card-tmdb-tv-9301", WAIT);
}

fn series_play_coordinates_flow(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
) {
    queue_serve(cx, view, "pending", "");
    click_visible_expect_loading(cx, handle, view, "details-play", "Loop Trending Show");
    assert_title_search_status(cx, view, "Loop Trending Show");
    assert_episode_label(cx, view, "S01E02", "bare series default episode");
    deliver_series_failure(cx, handle, view, "Loop Trending Show");
    back_from_player(cx, handle, view, Page::Details, "series default Play Back");

    queue_serve(cx, view, "pending", "");
    click_visible_expect_loading(
        cx,
        handle,
        view,
        "details-next-episode",
        "Loop Trending Show",
    );
    assert_title_search_status(cx, view, "Loop Trending Show");
    assert_episode_label(cx, view, "S01E02", "next-up episode");
    deliver_series_failure(cx, handle, view, "Loop Trending Show");
    back_from_player(cx, handle, view, Page::Details, "next-up Play Back");

    queue_serve(cx, view, "pending", "");
    click_visible_expect_loading(cx, handle, view, "episode-play-1-1", "Loop Trending Show");
    assert_title_search_status(cx, view, "Loop Trending Show");
    assert_episode_label(cx, view, "S01E01", "episode row coordinates");
    deliver_series_failure(cx, handle, view, "Loop Trending Show");
    back_from_player(cx, handle, view, Page::Details, "episode row Play Back");
}

fn player_episodes_flow(cx: &mut TestAppContext, handle: ShellWindow, view: &Entity<VistoraView>) {
    cx.update(|cx| cx.set_reduce_motion(true));
    episodes_chip_and_escape_flow(cx, handle, view);
    episode_row_play_flow(cx, handle, view);
    cx.update(|cx| cx.set_reduce_motion(false));
}

fn episodes_chip_and_escape_flow(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
) {
    queue_serve(cx, view, "pending", "");
    click_visible_expect_loading(
        cx,
        handle,
        view,
        "details-next-episode",
        "Loop Trending Show",
    );
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_episodes_chip_and_nav(window);
        window.press("f", cx);
        window.render_frame(cx);
        assert!(view.read(cx).player_is_fullscreen(), "f enters fullscreen");
        window.click("player-episodes-button", cx);
        window.render_frame(cx);
        assert_episodes_sheet_contents(window);
        window.press("k", cx);
        assert!(
            !view.read(cx).player_state().playing,
            "player shortcuts are ignored while the episodes sheet is open"
        );
        assert_id_visible(
            window,
            "player-episodes-sheet",
            "sheet stays open after hidden shortcut",
        );
        window.press("escape", cx);
        window.render_frame(cx);
        assert_id_absent(
            window,
            "player-episodes-sheet",
            "escape closes the episodes sheet",
        );
        assert_eq!(
            view.read(cx).page(),
            Page::Player,
            "escape closes only the sheet"
        );
        assert!(
            view.read(cx).player_is_fullscreen(),
            "escape closing the sheet keeps fullscreen"
        );
        assert_eq!(view.read(cx).player_media_episode_label(), Some("S01E02"));
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(
            !view.read(cx).player_is_fullscreen(),
            "escape exits fullscreen again once the sheet is closed"
        );
        assert_eq!(view.read(cx).page(), Page::Player);
    })
    .expect("episodes chip and escape flow failed");
}

fn assert_episodes_chip_and_nav(window: &Window) {
    assert_id_visible(window, "player-episodes-button", "episodes chip visible");
    assert_eq!(
        element_label(window, "player-episodes-button").as_deref(),
        Some("S01E02 · Episodes")
    );
    assert_id_visible(
        window,
        "player-toggle-tracks",
        "Audio & subtitles toggle visible",
    );
    assert_eq!(
        element_label(window, "player-toggle-tracks").as_deref(),
        Some("Audio & subtitles")
    );
    assert_id_visible(
        window,
        "player-toggle-options",
        "playback options toggle visible",
    );
    assert_id_absent(window, "player-osd", "no OSD banner in episode player");
    assert_id_absent(
        window,
        "player-speed-hold",
        "no inline speed-hold banner in episode player",
    );
    assert_id_visible(
        window,
        "player-prev-episode",
        "previous episode control visible",
    );
    assert_id_visible(
        window,
        "player-next-episode",
        "next episode control visible",
    );
    assert_eq!(
        element_label(window, "player-prev-episode").as_deref(),
        Some("Previous episode")
    );
    assert_eq!(
        element_label(window, "player-next-episode").as_deref(),
        Some("Next episode")
    );
}

fn assert_episodes_sheet_contents(window: &Window) {
    assert_id_visible(window, "player-episodes-sheet", "episodes sheet open");
    let viewport = window.viewport_size();
    let sheet = element_bounds(window, "player-episodes-sheet");
    assert!(
        (sheet.size.width - viewport.width).abs() <= px(1.0),
        "episodes sheet spans the full window instead of a side panel; sheet={sheet:?} viewport={viewport:?}"
    );
    assert_eq!(
        element_label(window, "player-episodes-show-title").as_deref(),
        Some("Loop Trending Show")
    );
    assert_eq!(
        element_label(window, "player-episodes-subtitle").as_deref(),
        Some("S01E02 · 1 of 5 watched")
    );
    assert_eq!(window.find_by_label("Season 1").role(), Some(Role::Tab));
    assert_eq!(window.find_by_label("Season 2").role(), Some(Role::Tab));
    assert_eq!(
        element_label(window, "player-episodes-season-summary").as_deref(),
        Some("3 episodes")
    );
    let current = window.find("player-episode-1-2");
    assert!(current.visible());
    assert_eq!(current.label(), Some("S01E02 Second, currently playing"));
    let watched = window.find("player-episode-1-1");
    assert!(watched.visible());
    assert_eq!(watched.label(), Some("S01E01 Pilot, watched"));
    let first = element_bounds(window, "player-episode-1-1");
    let second = element_bounds(window, "player-episode-1-2");
    assert_eq!(
        first.top(),
        second.top(),
        "wide episode cards render in a two-column grid"
    );
    assert!(
        first.right() <= second.left(),
        "episode cards sit side by side"
    );
}

fn episode_row_play_flow(cx: &mut TestAppContext, handle: ShellWindow, view: &Entity<VistoraView>) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("player-episodes-button", cx);
        window.render_frame(cx);
        assert_id_visible(window, "player-episodes-sheet", "episodes sheet reopened");
        window.click("player-episode-season-2", cx);
        window.render_frame(cx);
        assert_eq!(
            element_label(window, "player-episodes-season-summary").as_deref(),
            Some("2 episodes"),
            "clicked season updates the season summary"
        );
        assert_id_visible(window, "player-episode-2-1", "season 2 row visible");
        assert_eq!(
            window.find("player-episode-2-1").label(),
            Some("S02E01 New Season")
        );
        assert_id_absent(
            window,
            "player-episode-1-2",
            "season 1 rows hidden while season 2 is selected",
        );
        window.click("player-episode-season-1", cx);
        window.render_frame(cx);
        assert_eq!(
            element_label(window, "player-episodes-season-summary").as_deref(),
            Some("3 episodes"),
            "clicking season 1 restores its episode count"
        );
        assert_id_visible(window, "player-episode-1-3", "season 1 rows visible again");
        window.click("player-episode-1-2", cx);
        window.render_frame(cx);
        assert_id_absent(
            window,
            "player-episodes-sheet",
            "clicking the current episode closes the sheet",
        );
        assert_eq!(
            view.read(cx).player_media_episode_label(),
            Some("S01E02"),
            "clicking the current episode does not restart playback"
        );
        window.click("player-episodes-button", cx);
        window.render_frame(cx);
    })
    .expect("episodes sheet season tabs failed");

    queue_serve(cx, view, "pending", "");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("player-episode-1-3", cx);
        window.render_frame(cx);
        assert_id_absent(
            window,
            "player-episodes-sheet",
            "clicking an episode row closes the sheet",
        );
        assert_eq!(
            view.read(cx).page(),
            Page::Player,
            "clicking an episode row plays in place"
        );
        assert_eq!(view.read(cx).player_media_episode_label(), Some("S01E03"));
        assert_eq!(
            view.read(cx).player_state().episode_label.as_deref(),
            Some("S01E03")
        );
        assert_eq!(
            element_label(window, "player-episodes-button").as_deref(),
            Some("S01E03 · Episodes")
        );
    })
    .expect("episode row click flow failed");

    queue_serve(cx, view, "pending", "");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("player-next-episode", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).player_media_episode_label(),
            Some("S02E01"),
            "clicking the next-episode arrow advances to the next verified episode"
        );
    })
    .expect("next episode arrow click failed");

    std::thread::sleep(std::time::Duration::from_millis(700));
    queue_serve(cx, view, "pending", "");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("player-prev-episode", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).player_media_episode_label(),
            Some("S01E03"),
            "clicking the previous-episode arrow returns to the previous verified episode"
        );
    })
    .expect("previous episode arrow click failed");

    back_from_player(cx, handle, view, Page::Details, "episodes sheet row Back");
}

fn assert_title_search_status(cx: &mut TestAppContext, view: &Entity<VistoraView>, title: &str) {
    cx.update(|cx| {
        let expected = format!("Looking for a playable source for “{title}”…");
        assert_eq!(
            view.read(cx).status_text(),
            Some(expected.as_str()),
            "metadata-only series Play uses the title search path"
        );
    });
}

fn assert_episode_label(
    cx: &mut TestAppContext,
    view: &Entity<VistoraView>,
    expected: &str,
    context: &str,
) {
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).player_media_episode_label(),
            Some(expected),
            "{context}"
        );
    });
}

fn deliver_series_failure(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
    title: &str,
) {
    deliver_failed_serve(cx, view, title);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_player_failed_no_source(window, view, cx, title);
    })
    .expect("failed series serve");
}
