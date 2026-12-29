use std::path::Path;
use std::time::Duration;

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, ElementId, Entity, TestAppContext, Window, WindowHandle};
use vistora::test_api::{Page, VistoraView};

use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    advance_clock, assert_id_absent, assert_id_visible, click_id, open_shell_window,
    scroll_until_visible,
};

const AVI_FILE: &str = "Fallback.Film.2024.avi";
const TRANSPORT_KEYS: &str = "kmfnp-123";
const SERVED_MKV_URL: &str = "http://127.0.0.1:3347/The.OC.S01E01.mkv";

type ShellWindow = WindowHandle<Root>;

fn seed_avi_profile(state_root: &Path) -> (tempfile::TempDir, String) {
    let library = tempfile::tempdir().expect("fallback library tempdir");
    seed::create_profile(state_root, "fallback", "Fallback Tester");
    seed::seed_home_profile(state_root, "fallback", library.path());
    let avi = library.path().join(AVI_FILE);
    std::fs::write(&avi, b"fixture video").expect("write avi fixture");
    seed::select_profile(state_root, "fallback");
    (library, avi.display().to_string())
}

fn clear_search_value(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    let input = view.read(cx).search_input();
    input.update(cx, |state, cx| {
        state.set_value(String::new(), window, cx);
    });
    window.render_frame(cx);
}

fn focus_details_play_button(window: &mut Window, cx: &mut App) {
    for _ in 0..24 {
        window.press("tab", cx);
        if window.find("details-play").focused() == Some(true) {
            return;
        }
    }
    panic!("details-play never received keyboard focus");
}

fn open_avi_details(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
    row_id: &str,
) {
    let row = ElementId::from(row_id.to_owned());
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "search-input");
        window.input("Fallback", cx);
        window.render_frame(cx);
        assert_id_visible(window, row_id, "local avi search row");
        window.click(row, cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(view.read(cx).details_media_title(), Some("Fallback Film"));
        assert_eq!(
            window.find("details-back").focused(),
            Some(true),
            "Details owns focus on its Back control before Play"
        );
    })
    .expect("open avi details failed");
    cx.run_until_parked();
}

fn slash_focuses_search_and_opens_panel(window: &mut Window, cx: &mut App, context: &str) {
    window.press("/", cx);
    assert_eq!(
        window.find("search-input").focused(),
        Some(true),
        "slash must focus header search in {context}"
    );
    window.render_frame(cx);
    assert_id_visible(
        window,
        "search-panel",
        &format!("slash must open the layout-row search panel in {context}"),
    );
}

fn assert_transport_keys_type_into_search(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
) {
    let before = view.read(cx).player_state().clone();
    window.input(TRANSPORT_KEYS, cx);
    assert_eq!(
        view.read(cx).search_input().read(cx).value(),
        TRANSPORT_KEYS,
        "typing must reach the focused Player search input"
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
    assert!(
        !view.read(cx).player_is_fullscreen(),
        "f must not enter fullscreen"
    );
}

fn escape_closes_search_stays_player(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    context: &str,
) {
    window.press("escape", cx);
    window.render_frame(cx);
    assert_id_absent(
        window,
        "search-panel",
        &format!("Escape closes the Player search panel in {context}"),
    );
    assert_eq!(window.find("search-input").focused(), Some(false));
    assert_eq!(
        view.read(cx).page(),
        Page::Player,
        "Escape closes search without leaving Player in {context}"
    );
}

fn assert_fullscreen_blocks_slash_and_exits(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
) {
    window.press("f", cx);
    window.render_frame(cx);
    assert!(view.read(cx).player_is_fullscreen(), "f enters fullscreen");
    assert_eq!(
        view.read(cx).test_root_key_context(window, cx),
        "VistoraPlayer"
    );
    window.press("/", cx);
    window.render_frame(cx);
    assert_ne!(
        window
            .try_find("search-input")
            .and_then(|snapshot| snapshot.focused()),
        Some(true),
        "slash stays blocked in fullscreen Player"
    );
    assert_id_absent(
        window,
        "search-panel",
        "slash must not open the Player search panel in fullscreen",
    );
    window.press("escape", cx);
    window.render_frame(cx);
    assert!(
        !view.read(cx).player_is_fullscreen(),
        "Escape exits fullscreen"
    );
    assert_eq!(view.read(cx).page(), Page::Player);
}

#[gpui_kit::test]
fn avi_fallback_slash_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    let state_root = fixture.state();
    let (_library, avi_path) = seed_avi_profile(state_root);
    let (handle, view) = open_shell_window(cx);
    let row_id = format!("search-panel-result-{avi_path}");
    open_avi_details(cx, handle, &view, &row_id);

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "details-play");
        focus_details_play_button(window, cx);
        assert_eq!(
            window.find("details-play").focused(),
            Some(true),
            "Details Play owns focus before the click"
        );
        window.click("details-play", cx);
        window.render_frame(cx);
        assert!(
            view.read(cx).test_root_focused(window, cx),
            "the Player transition must claim shell-root focus from Details Play"
        );
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert!(
            !state.player_state().can_embed,
            "local avi lands on the non-embeddable Player fallback"
        );
        assert!(!state.player_state().buffering);
        assert_id_visible(
            window,
            "player-open-external-embed",
            "fallback offer visible",
        );
        clear_search_value(window, &view, cx);

        slash_focuses_search_and_opens_panel(window, cx, "avi fallback Player");
        assert_transport_keys_type_into_search(window, &view, cx);
        escape_closes_search_stays_player(window, &view, cx, "avi fallback Player");
        assert_eq!(view.read(cx).page(), Page::Player);
        assert!(!view.read(cx).player_state().can_embed);

        assert_fullscreen_blocks_slash_and_exits(window, &view, cx);
        clear_search_value(window, &view, cx);
        slash_focuses_search_and_opens_panel(window, cx, "post-fullscreen fallback Player");
        escape_closes_search_stays_player(window, &view, cx, "post-fullscreen fallback Player");
    })
    .expect("avi fallback slash flow failed");
    cx.run_until_parked();
}

fn open_metadata_movie_details(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |view, cx| {
            view.inject_catalog_rows(seed::seeded_catalog(), cx);
        });
        window.render_frame(cx);
        scroll_until_visible(window, cx, "poster-card-tmdb-movie-201");
        window
            .within("home-rail-trending")
            .click("poster-card-tmdb-movie-201", cx);
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(view.read(cx).details_media_title(), Some("Drama Candidate"));
        assert_eq!(
            window.find("details-back").focused(),
            Some(true),
            "Details Back owns focus before metadata Play"
        );
    })
    .expect("open metadata details failed");
}

fn queue_serve(cx: &mut TestAppContext, view: &Entity<VistoraView>, kind: &str, payload: &str) {
    cx.update(|cx| {
        view.update(cx, |view, _| view.test_queue_serve_outcome(kind, payload));
    });
}

fn click_details_play_loading(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
    expected_status: &str,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        scroll_until_visible(window, cx, "details-play");
        window.click("details-play", cx);
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert!(state.player_state().buffering, "Play enters loading");
        assert!(
            state
                .status_text()
                .is_some_and(|text| text.contains(expected_status)),
            "loading status expected {expected_status:?}, got {:?}",
            state.status_text()
        );
    })
    .expect("details play loading failed");
}

#[gpui_kit::test]
fn serve_and_remux_slash_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let _library = fixture.seeded();
    let state_root = fixture.state();
    seed::select_profile(state_root, "seeded");
    let (handle, view) = open_shell_window(cx);
    open_metadata_movie_details(cx, handle, &view);
    pending_and_failed_serve_slash_flow(cx, handle, &view);
    remux_preparing_and_failure_slash_flow(cx, handle, &view);
}

fn pending_and_failed_serve_slash_flow(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
) {
    queue_serve(cx, view, "pending", "");
    click_details_play_loading(cx, handle, view, "Looking for a playable source");
    cx.update_window(handle.into(), |_, window, cx| {
        clear_search_value(window, view, cx);
        slash_focuses_search_and_opens_panel(window, cx, "pending serve Player");
        escape_closes_search_stays_player(window, view, cx, "pending serve Player");
        assert!(view.read(cx).player_state().buffering);
    })
    .expect("pending serve slash failed");
    cx.run_until_parked();

    cx.update(|cx| {
        view.update(cx, |view, _| {
            view.test_deliver_pending_serve_outcome(
                "failed_no_match",
                "no match for \"Drama Candidate\"",
            );
        });
    });
    advance_clock(cx, Duration::from_millis(60));
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let note = view
            .read(cx)
            .player_state()
            .error_note
            .clone()
            .unwrap_or_default();
        assert!(
            note.contains("No playable source found"),
            "failure note: {note:?}"
        );
        assert_id_visible(window, "player-retry", "Retry visible in failed Player");
        clear_search_value(window, view, cx);
        slash_focuses_search_and_opens_panel(window, cx, "failed serve Player");
        assert_transport_keys_type_into_search(window, view, cx);
        escape_closes_search_stays_player(window, view, cx, "failed serve Player");
        assert!(
            view.read(cx)
                .player_state()
                .error_note
                .as_deref()
                .is_some_and(|note| note.contains("No playable source found")),
            "Escape keeps the failed serve state"
        );
        window.click("player-back", cx);
    })
    .expect("failed serve slash failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Details);
        assert_eq!(view.read(cx).details_media_title(), Some("Drama Candidate"));
    })
    .expect("back to details failed");
}

fn remux_preparing_and_failure_slash_flow(
    cx: &mut TestAppContext,
    handle: ShellWindow,
    view: &Entity<VistoraView>,
) {
    queue_serve(cx, view, "serving", SERVED_MKV_URL);
    cx.update(|cx| {
        view.update(cx, |view, _| {
            view.test_queue_stream_remux_result("pending", "");
        });
    });
    click_details_play_loading(cx, handle, view, "Looking for a playable source");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert!(
            state.player_state().buffering,
            "pending remux stays loading"
        );
        assert!(
            state
                .status_text()
                .is_some_and(|text| text.contains("Preparing")),
            "remux preparing status: {:?}",
            state.status_text()
        );
        assert!(view.read(cx).test_served_session_live());
        clear_search_value(window, view, cx);
        slash_focuses_search_and_opens_panel(window, cx, "remux preparing Player");
        escape_closes_search_stays_player(window, view, cx, "remux preparing Player");
        assert!(view.read(cx).player_state().buffering);
    })
    .expect("remux preparing slash failed");

    cx.update(|cx| {
        view.update(cx, |view, _| {
            view.test_deliver_pending_stream_remux_outcome("error", "fixture remux failed");
        });
    });
    advance_clock(cx, Duration::from_millis(60));
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert!(
            !state.player_state().can_embed,
            "failed remux shows fallback"
        );
        let note = state.player_state().embed_note.clone().unwrap_or_default();
        assert!(
            note.contains("Couldn’t prepare"),
            "remux failure note: {note:?}"
        );
        assert_id_visible(
            window,
            "player-open-external-embed",
            "remux fallback offer visible",
        );
        clear_search_value(window, view, cx);
        slash_focuses_search_and_opens_panel(window, cx, "remux failure fallback Player");
        escape_closes_search_stays_player(window, view, cx, "remux failure fallback Player");
        view.update(cx, |view, _| view.test_reset_serve_outcomes());
    })
    .expect("remux failure slash failed");
    cx.run_until_parked();
}
