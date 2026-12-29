mod fallback;
mod fullscreen_focus;

use std::path::Path;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, ElementId, Entity, TestAppContext, Window, px};
use vistora::test_api::{Page, SearchState, VistoraView};

use crate::harness::core::{WAIT, clear_loopback_env, set_loopback_env, wait_for_id};
use crate::harness::seed;
use crate::harness::support::{
    assert_id_absent, assert_id_visible, click_id, element_bounds, element_label,
    open_shell_window, scroll_until_visible,
};

const FIRST_URL: &str = "https://example.com/player-before.mp4";
const SECOND_URL: &str = "https://example.com/kmfnp-123.mp4";
const LOCAL_URL: &str = "https://example.com/player-local.mp4";
const ENTER_URL: &str = "https://example.com/player-enter.mp4";
const STALE_URL: &str = "https://example.com/player-stale.mp4";

fn clear_search(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    let input = view.read(cx).search_input();
    input.update(cx, |state, cx| {
        state.set_value(String::new(), window, cx);
    });
    window.render_frame(cx);
}

pub fn player_search_flow(cx: &mut TestAppContext, state_root: &Path, library_dir: &Path) {
    click_typing_enter_flow(cx, state_root);
    slash_layout_escape_and_row_flow(cx, state_root, library_dir);
    local_enter_flow(cx, state_root, library_dir);
    stale_focus_on_player_entry_flow(cx, state_root);
    direct_player_commands_dismiss_header_search_flow(cx, state_root);
    fullscreen_focus::fullscreen_from_header_control_keeps_root_keys_flow(cx, state_root);
    fallback::player_fallback_and_serve_slash_flow(cx, state_root);
}

fn direct_player_commands_dismiss_header_search_flow(cx: &mut TestAppContext, state_root: &Path) {
    seed::select_profile(state_root, "shell");
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "search-input");
        window.input(FIRST_URL, cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Player);
        click_id(window, cx, "search-input");
        assert_eq!(window.find("search-input").focused(), Some(true));
        window.render_frame(cx);
        assert_id_visible(window, "search-panel", "search panel focused on Player");
        view.update(cx, |view, cx| {
            view.test_dispatch_player_fullscreen(window, cx);
        });
        window.render_frame(cx);
        assert!(view.read(cx).player_is_fullscreen());
        assert_eq!(
            view.read(cx).test_root_key_context(window, cx),
            "VistoraPlayer",
            "direct Fullscreen must dismiss focused header search so root stays in player key context"
        );
        assert_id_absent(
            window,
            "search-panel",
            "direct Fullscreen closes search panel",
        );
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(!view.read(cx).player_is_fullscreen());
        assert_eq!(
            window.find("search-input").focused(),
            Some(false),
            "dismissed header search stays unfocused after leaving fullscreen"
        );
        click_id(window, cx, "search-input");
        assert_eq!(window.find("search-input").focused(), Some(true));
        view.update(cx, |view, cx| {
            view.test_dispatch_player_expand(window, cx);
        });
        window.render_frame(cx);
        assert_eq!(
            window.find("search-input").focused(),
            Some(false),
            "direct Expand must dismiss focused header search"
        );
        assert_id_absent(window, "search-panel", "direct Expand closes search panel");
        assert_eq!(
            view.read(cx).test_root_key_context(window, cx),
            "VistoraPlayer",
            "root key context must be the player context after direct Expand"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

fn click_typing_enter_flow(cx: &mut TestAppContext, state_root: &Path) {
    seed::select_profile(state_root, "shell");
    let (handle, view) = open_shell_window(cx);

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "search-input");
        assert_eq!(
            window.find("search-input").focused(),
            Some(true),
            "Home header search focuses before playing"
        );
        window.input(FIRST_URL, cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert_eq!(state.player_media_title(), Some(FIRST_URL));
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_absent(
            window,
            "search-panel",
            "no search panel after entering Player",
        );
        assert_eq!(window.find("search-input").focused(), Some(false));

        click_id(window, cx, "search-input");
        assert_eq!(
            window.find("search-input").focused(),
            Some(true),
            "clicking the topbar search on Player must focus the input"
        );
        window.render_frame(cx);
        assert_id_visible(window, "search-panel", "search dropdown visible on Player");
        clear_search(window, &view, cx);

        let before = view.read(cx).player_state().clone();
        window.input(SECOND_URL, cx);
        assert_eq!(
            view.read(cx).search_input().read(cx).value(),
            SECOND_URL,
            "typing on Player must reach the header search input"
        );
        window.render_frame(cx);
        assert_id_visible(
            window,
            "search-panel-play-link",
            "direct link action visible while typing on Player",
        );

        let after = view.read(cx).player_state();
        assert_eq!(after.playing, before.playing, "k must not toggle play");
        assert_eq!(after.muted, before.muted, "m must not toggle mute");
        assert_eq!(after.volume, before.volume, "volume must not change");
        assert_eq!(after.speed, before.speed, "speed must not cycle");
        assert_eq!(
            after.position_secs, before.position_secs,
            "digits must not seek in the player"
        );
        assert_eq!(
            view.read(cx).player_media_title(),
            Some(FIRST_URL),
            "typing does not replace the active player media"
        );
        assert!(
            !view.read(cx).player_is_fullscreen(),
            "f must not enter fullscreen"
        );

        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert_eq!(
            state.player_media_title(),
            Some(SECOND_URL),
            "Enter on a direct URL result replaces the Player media"
        );
        assert!(matches!(
            state.search_state(),
            SearchState::Ready { query, .. } if query == SECOND_URL
        ));
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_absent(
            window,
            "search-panel",
            "Enter activation closes the Player search panel",
        );
        assert_eq!(window.find("search-input").focused(), Some(false));
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

fn slash_layout_escape_and_row_flow(
    cx: &mut TestAppContext,
    state_root: &Path,
    library_dir: &Path,
) {
    seed::select_profile(state_root, "seeded");
    let (handle, view) = open_shell_window(cx);
    let local_row = format!(
        "search-panel-result-{}",
        seed::media_path(library_dir, seed::HARBOR_FILE)
    );

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "search-input");
        window.input(LOCAL_URL, cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(view.read(cx).page(), Page::Player);
        assert_eq!(view.read(cx).player_media_title(), Some(LOCAL_URL));
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_absent(
            window,
            "search-panel",
            "Player starts without a search panel",
        );

        window.press("/", cx);
        assert_eq!(
            window.find("search-input").focused(),
            Some(true),
            "slash focuses the header search on windowed Player"
        );
        window.render_frame(cx);
        assert_id_visible(
            window,
            "search-panel",
            "slash opens the Player search panel",
        );

        let panel = element_bounds(window, "search-panel");
        let header = element_bounds(window, "title-bar");
        assert!(
            panel.top() >= header.bottom() - px(1.0),
            "Player search panel must sit below the header as a layout row, \
             not overlay the Player video: panel={panel:?} header={header:?}"
        );

        window.press("escape", cx);
        window.render_frame(cx);
        assert_id_absent(
            window,
            "search-panel",
            "Escape closes the Player search panel",
        );
        assert_eq!(window.find("search-input").focused(), Some(false));
        assert_eq!(
            view.read(cx).page(),
            Page::Player,
            "Escape closes search without leaving the Player"
        );
        assert_eq!(view.read(cx).player_media_title(), Some(LOCAL_URL));

        click_id(window, cx, "search-input");
        assert_eq!(window.find("search-input").focused(), Some(true));
        clear_search(window, &view, cx);
        window.input("Harbor", cx);
        window.render_frame(cx);
        assert_id_visible(
            window,
            "search-panel",
            "Player search panel shows local matches",
        );
        assert_id_visible(window, &local_row, "instant local Harbor match on Player");
        window.click(ElementId::from(local_row), cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(view.read(cx).details_media_title(), Some("Harbor Light"));
        assert_id_absent(window, "search-panel", "row activation closes search panel");
        assert_eq!(window.find("search-input").focused(), Some(false));
        assert_eq!(
            view.read(cx).player_media_title(),
            Some(LOCAL_URL),
            "opening Details from a Player search does not tear down the session state"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

fn local_enter_flow(cx: &mut TestAppContext, state_root: &Path, library_dir: &Path) {
    let mock = crate::harness::mock_http::MockServer::start();
    mock.reset_routes(
        &[
            ("v2/search", r#"{"hits":[]}"#),
            ("list_movies", r#"{"status":"ok","data":{"movie_count":0}}"#),
            ("advancedsearch.php", "not json"),
            ("list=search", "not json"),
            ("prop=pageimages", "not json"),
        ],
        &[],
    );
    let tv_cache = tempfile::tempdir().expect("local enter TVMaze cache tempdir");
    set_loopback_env(&mock, tv_cache.path());
    seed::select_profile(state_root, "seeded");
    let (handle, view) = open_shell_window(cx);
    let poster_card_id = format!(
        "poster-card-{}",
        seed::media_path(library_dir, seed::HARBOR_FILE)
    );

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "search-input");
        window.input(ENTER_URL, cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(view.read(cx).page(), Page::Player);
        assert_eq!(view.read(cx).player_media_title(), Some(ENTER_URL));
    });

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "search-input");
        assert_eq!(
            window.find("search-input").focused(),
            Some(true),
            "clicking Player search focuses before local Enter flow"
        );
        clear_search(window, &view, cx);
        window.input("Harbor", cx);
        window.render_frame(cx);
        assert_id_visible(
            window,
            "search-panel",
            "local match panel visible on Player",
        );
        window.press("enter", cx);
    })
    .expect("update_window failed");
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
            "local Enter leaves Harbor results ready on the Search page"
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
        assert_eq!(
            view.read(cx).player_media_title(),
            None,
            "navigating to Search closes the unmounted Player session"
        );
        assert_id_absent(window, "search-panel", "local Enter closes search panel");
        assert_eq!(window.find("search-input").focused(), Some(false));
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert!(
        mock.count("v2/search") > 0,
        "local search catalog used the loopback Knaben mock"
    );
    assert!(
        mock.count("advancedsearch.php") > 0,
        "local search catalog used the loopback Archive mock"
    );
    clear_loopback_env();
}

fn stale_focus_on_player_entry_flow(cx: &mut TestAppContext, state_root: &Path) {
    seed::select_profile(state_root, "shell");
    let (handle, view) = open_shell_window(cx);
    let play_id = format!("search-play-{STALE_URL}");

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-k", cx);
        window.render_frame(cx);
        click_id(window, cx, "palette-item-go-search");
        assert_eq!(view.read(cx).page(), Page::Search);
        window.render_frame(cx);
        click_id(window, cx, "search-input");
        assert_eq!(window.find("search-input").focused(), Some(true));
        window.input(STALE_URL, cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            matches!(
                view.read(cx).search_state(),
                SearchState::Ready { query, .. } if query == STALE_URL
            ),
            "direct search results are ready before clicking Play"
        );
        assert_eq!(
            window.find("search-input").focused(),
            Some(true),
            "header search still owns focus before result Play"
        );
        scroll_until_visible(window, cx, &play_id);
        window.click(ElementId::from(play_id), cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Player);
        assert_eq!(view.read(cx).player_media_title(), Some(STALE_URL));
        assert_id_absent(
            window,
            "search-panel",
            "entering Player from result Play dismisses the stale search panel",
        );
        assert_eq!(
            window.find("search-input").focused(),
            Some(false),
            "entering Player from result Play returns focus to the shell root"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}
