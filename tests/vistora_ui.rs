//! VISTORA UI integration test: mounts the real shell in a headless GPUI
//! window and drives it through navigation, search-focus and a direct-URL
//! submit. Gated behind `vistora-tests` (see `Cargo.toml`); title/catalog
//! search is deliberately excluded (real network) — direct targets resolve
//! synchronously through the same classification the CLI uses.

use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, Entity, TestAppContext, WindowHandle, px, size};
use playr::vistora::test_api::theme;
use playr::vistora::test_api::{Page, SearchState, VistoraView, bind_keys};

#[expect(
    unsafe_code,
    reason = "edition 2024 makes env::set_var unsafe; this binary's single sequential test sets both vars once before construction"
)]
#[gpui_kit::test]
fn vistora_shell_navigation_and_direct_search(cx: &mut TestAppContext) {
    // Isolate user state before constructing the view. Boot boundary
    // exception (issue #85): this binary's single sequential test sets
    // the state home in the env once, before construction; the shell
    // captures it into its explicit `ProfileContext` state root at
    // boot and never re-reads env for profile/state paths afterwards.
    // (`PLAYR_LIBRARY` is read by the shared core library fallback.)
    // One sequential test: env vars are process-global.
    let state = tempfile::tempdir().expect("state tempdir");
    // SAFETY: the only test in this binary; both variables are set once
    // before the view is constructed and never mutated again.
    unsafe {
        std::env::set_var("XDG_STATE_HOME", state.path());
        std::env::set_var("PLAYR_LIBRARY", state.path());
    }

    cx.update(|cx| {
        gpui_kit::init(cx);
        theme::apply(cx);
        bind_keys(cx);
    });

    let mut content: Option<Entity<VistoraView>> = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        let view = cx.new(|cx| VistoraView::new(window, cx));
        content = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    let view = content.expect("window builder ran");
    cx.run_until_parked();

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Home);

        // Sidebar: Settings destination exists and is clickable. The
        // flat sidebar menu (issue #80 B7b: no section groups) registers
        // each item under the single menu's scope ("0") with a
        // composite NamedChild id; the menu element itself carries the
        // integer id `0`, so there is no name scope to enter.
        let settings_id = gpui_kit::ElementId::NamedChild(
            std::sync::Arc::new(gpui_kit::ElementId::from("settings")),
            "0".into(),
        );
        assert!(
            window
                .find_all(settings_id.clone())
                .iter()
                .any(gpui_kit::test::ElementSnapshot::visible),
            "settings sidebar item should be visible"
        );
        window.click(settings_id.clone(), cx);
        assert_eq!(view.read(cx).page(), Page::Settings);

        // Settings frame REVIEW pill (issue #80 B7f): navigates to
        // History through the shell's select handler.
        window.render_frame(cx);
        window.click("settings-frame-history", cx);
        assert_eq!(
            view.read(cx).page(),
            Page::History,
            "frame REVIEW pill should navigate to History"
        );
        window.render_frame(cx);
        window.click(settings_id.clone(), cx);
        assert_eq!(
            view.read(cx).page(),
            Page::Settings,
            "sidebar should return to Settings"
        );

        // Empty submit is a no-op (stays on Settings).
        window.click("search-input", cx);
        assert_eq!(
            window.find("search-input").focused(),
            Some(true),
            "clicking the search field should focus it"
        );
        window.press("enter", cx);
        assert_eq!(view.read(cx).page(), Page::Settings);

        // Direct-media submit: synchronous Ready state, no network.
        window.input("https://example.com/movie.mp4", cx);
        let input = view.read(cx).search_input();
        assert_eq!(
            input.read(cx).value(),
            "https://example.com/movie.mp4",
            "typed text should reach the search input"
        );
        window.press("enter", cx);
    })
    .expect("update_window failed");
    // Input events are delivered on a later frame; drain the executor
    // before asserting the submit landed.
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).page(),
            Page::Search,
            "state={:?}",
            view.read(cx).search_state()
        );
        assert!(matches!(
            view.read(cx).search_state(),
            SearchState::Ready { query, .. } if query == "https://example.com/movie.mp4"
        ));
    });
    sidebar_and_notifications_flow(cx, handle, &view);

    // Command palette (issue #54): open/filter/enter, then esc/click.
    palette_open_filter_enter(cx, handle, &view);
    palette_escape_and_click(cx, handle, &view);

    // PIN gate (issue #58): a protected profile boots locked, wrong PINs
    // are generically refused and throttled, the correct PIN unlocks.
    pin_gate_flow(cx, state.path());

    // Search Idle duplicate input (issue #80 B7d, B6 A21 spike (a)):
    // the page field and the header field render the SAME shell
    // `InputState` at once on the Idle Search page; typing in the
    // page field reaches the shared entity and submits.
    search_idle_duplicate_input(cx);

    // Watchlist toggle + settings save (issue #92): bookmark a direct
    // result, verify it on the Watchlist page, toggle it back off; then
    // edit + save the player setting and verify it in a fresh window.
    watchlist_toggle_flow(cx, state.path());
    settings_save_flow(cx);

    // Player commands through the shell (issue #92): PLAY a direct
    // result, drive the Player-page keyboard transport, prove the
    // Esc/fullscreen and unverified-next gates, then Back to origin.
    player_command_flow(cx);
}

/// Sidebar toggle + notifications popover (issue #80 B7b): the header
/// toggle button is gone with the frame restructure, so Ctrl+B is the
/// collapse path; the header bell toggles the honest empty-state
/// panel and Esc closes it off the Player page.
fn sidebar_and_notifications_flow(
    cx: &mut TestAppContext,
    handle: WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-b", cx);
        assert!(view.read(cx).collapsed());

        window.render_frame(cx);
        window.click("header-notifications", cx);
        assert!(
            view.read(cx).notifications_is_open(),
            "bell should open the notifications popover"
        );
        window.render_frame(cx);
        assert!(
            window
                .find_all("notifications-panel")
                .iter()
                .any(gpui_kit::test::ElementSnapshot::visible),
            "notifications panel should be visible while open"
        );
        window.press("escape", cx);
        assert!(
            !view.read(cx).notifications_is_open(),
            "escape should close the notifications popover"
        );
    })
    .expect("update_window failed");
}

/// Duplicate-input spike flow (issue #80 B7d): open a fresh shell,
/// navigate to Search (Idle), assert both the header field and the
/// page field are mounted, click the page field, type a direct URL,
/// and submit — the shared entity must carry the text and land a
/// synchronous Ready state, exactly like the header-field flow.
fn search_idle_duplicate_input(cx: &mut TestAppContext) {
    let mut content: Option<Entity<VistoraView>> = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        let view = cx.new(|cx| VistoraView::new(window, cx));
        content = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    let view = content.expect("window builder ran");
    cx.run_until_parked();

    let search_id = gpui_kit::ElementId::NamedChild(
        std::sync::Arc::new(gpui_kit::ElementId::from("search")),
        "0".into(),
    );
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(search_id, cx);
        assert_eq!(view.read(cx).page(), Page::Search);
        window.render_frame(cx);
        assert!(
            window
                .find_all("search-page-input")
                .iter()
                .any(gpui_kit::test::ElementSnapshot::visible),
            "page search field should be visible on Idle Search"
        );
        assert!(
            window
                .find_all("search-input")
                .iter()
                .any(gpui_kit::test::ElementSnapshot::visible),
            "header search field should stay mounted beside the page field"
        );
        window.click("search-page-input", cx);
        assert_eq!(
            window.find("search-page-input").focused(),
            Some(true),
            "clicking the page field should focus it"
        );
        window.input("https://example.com/page-input.mp4", cx);
        let input = view.read(cx).search_input();
        assert_eq!(
            input.read(cx).value(),
            "https://example.com/page-input.mp4",
            "typed text should reach the shared search input"
        );
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(matches!(
            view.read(cx).search_state(),
            SearchState::Ready { query, .. } if query == "https://example.com/page-input.mp4"
        ));
    });
}

/// PIN-gate flow (issue #58), run inside the single sequential UI test
/// above (env vars are process-global, so this cannot be its own test):
/// create a PIN-protected profile, boot a fresh shell on it, and drive
/// the gate — wrong PIN refused, immediate retry throttled, correct PIN
/// after the backoff unlocks into the normal shell.
fn pin_gate_flow(cx: &mut TestAppContext, state_home: &std::path::Path) {
    use playr::vistora::test_api::profile_service::{self, Avatar};

    profile_service::create(Some(state_home), "alice", "Alice", Avatar::Orbit)
        .expect("create alice");
    profile_service::set_pin(Some(state_home), "alice", "2468").expect("set alice PIN");
    profile_service::set_default(Some(state_home), "alice").expect("select alice");

    let mut content: Option<Entity<VistoraView>> = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        let view = cx.new(|cx| VistoraView::new(window, cx));
        content = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    let view = content.expect("window builder ran");
    cx.run_until_parked();

    let settings_id = gpui_kit::ElementId::NamedChild(
        std::sync::Arc::new(gpui_kit::ElementId::from("settings")),
        "0".into(),
    );

    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            view.read(cx).pin_gate_is_active(),
            "PIN-protected profile must boot behind the gate"
        );
        assert_eq!(
            window.find("pin-gate-input").focused(),
            Some(true),
            "gate PIN field should take focus"
        );
        assert!(
            window
                .find_all(settings_id.clone())
                .iter()
                .all(|snapshot| !snapshot.visible()),
            "no shell navigation may be visible behind the gate"
        );

        assert_locked_profile_persists_nothing(cx, &view, state_home);

        // Wrong PIN: generic refusal, still gated.
        window.input("0000", cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let view_state = view.read(cx);
        assert!(view_state.pin_gate_is_active(), "wrong PIN stays gated");
        assert_eq!(view_state.pin_gate_message(), Some("Incorrect PIN"));
    });

    // Correct PIN immediately: refused by the 1s backoff, not hashed.
    cx.update_window(handle.into(), |_, window, cx| {
        window.input("2468", cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let view_state = view.read(cx);
        assert!(
            view_state.pin_gate_is_active(),
            "throttled attempt stays gated"
        );
        let message = view_state.pin_gate_message().expect("throttle message");
        assert!(message.contains("Try again in"), "got: {message}");
    });

    // After the backoff expires, the correct PIN unlocks the shell.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    cx.update_window(handle.into(), |_, window, cx| {
        window.input("2468", cx);
        window.press("enter", cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let view_state = view.read(cx);
        assert!(
            !view_state.pin_gate_is_active(),
            "correct PIN must unlock the gate"
        );
        assert_eq!(view_state.page(), Page::Home);
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .find_all(settings_id)
                .iter()
                .any(gpui_kit::test::ElementSnapshot::visible),
            "shell navigation returns after unlock"
        );
    })
    .expect("update_window failed");

    // Reset the canonical profile field for test isolation (no env
    // write: `set_default` persists only the canonical field, issue #85 S9).
    profile_service::set_default(Some(state_home), "").expect("back to default profile");
}

/// Issue #112: a PIN-locked profile schedules no writes and persists
/// nothing through the watchlist/rating/settings handlers.
fn assert_locked_profile_persists_nothing(
    cx: &mut gpui_kit::App,
    view: &Entity<VistoraView>,
    state_home: &std::path::Path,
) {
    view.update(cx, |view, cx| {
        view.toggle_watchlist_direct("blocked-movie", cx);
        view.rate_media_direct("blocked-movie", true, cx);
        view.save_settings_direct(cx);
    });
    assert!(
        !view.read(cx).watchlist_contains("blocked-movie"),
        "locked-profile toggle leaves controller state untouched"
    );
    assert_eq!(
        view.read(cx).queued_persist_count(),
        0,
        "locked-profile actions schedule no writes"
    );
    let alice_dir = state_home.join("playr").join("profiles").join("alice");
    for file in [
        "vistora-watchlist.json",
        "vistora-ratings.json",
        "vistora-settings.json",
    ] {
        assert!(
            !alice_dir.join(file).exists(),
            "locked profile must persist nothing: {file}"
        );
    }
}

/// Palette flow 1 (issue #54): Ctrl+K opens over the current page
/// (Search, from the direct submit above) without navigating and
/// focuses the filter field; typing filters; Enter runs the
/// selected command (Go to Settings) and closes.
fn palette_open_filter_enter(
    cx: &mut TestAppContext,
    handle: WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Command palette (issue #54): Ctrl+K opens it over the current
        // page (Search, from the direct submit above) without navigating,
        // and focuses the palette filter field.
        window.press("ctrl-k", cx);
        assert!(
            view.read(cx).palette_is_open(),
            "ctrl-k should open the command palette"
        );
        assert_eq!(
            view.read(cx).page(),
            Page::Search,
            "opening the palette must not leave the current page"
        );
        assert_eq!(
            window.find("palette-input").focused(),
            Some(true),
            "opening the palette should focus its filter field"
        );
        window.render_frame(cx);
        assert!(
            window
                .find_all("command-palette")
                .iter()
                .any(gpui_kit::test::ElementSnapshot::visible),
            "palette panel should render below the header while open"
        );
        assert!(
            window
                .find_all("palette-item-go-home")
                .iter()
                .any(gpui_kit::test::ElementSnapshot::visible),
            "go-home palette row should be visible"
        );

        // Typing filters the rows; Enter runs the selected command
        // (Go to Settings) through the existing navigation path.
        window.input("sett", cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(
            view.read(cx).page(),
            Page::Settings,
            "palette Enter should navigate to Settings"
        );
        assert!(
            !view.read(cx).palette_is_open(),
            "running a command should close the palette"
        );
    });
}

/// Palette flow 2 (issue #54): filtered rows, Esc closes without
/// navigating, and clicking a row runs its command.
fn palette_escape_and_click(
    cx: &mut TestAppContext,
    handle: WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.find_all("palette-input").is_empty(),
            "palette input should be gone after running a command"
        );
        assert!(
            window.find_all("command-palette").is_empty(),
            "palette panel should be gone after running a command"
        );

        // Reopen and filter so only the Settings row remains. (The
        // input's Change event lands on a later frame, so the filtered
        // assertions run after `run_until_parked` below.)
        window.press("ctrl-k", cx);
        assert!(view.read(cx).palette_is_open());
        window.input("sett", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .find_all("palette-item-go-settings")
                .iter()
                .any(gpui_kit::test::ElementSnapshot::visible),
            "filtered settings row should be visible"
        );
        assert!(
            !window
                .find_all("palette-item-go-home")
                .iter()
                .any(gpui_kit::test::ElementSnapshot::visible),
            "typing should filter out the home row"
        );

        // Esc: closes without navigating and without leaking the keypress.
        window.press("escape", cx);
        assert!(
            !view.read(cx).palette_is_open(),
            "escape should close the palette"
        );
        assert_eq!(
            view.read(cx).page(),
            Page::Settings,
            "escape from the palette must not navigate"
        );

        // Mouse path: reopen and click a row directly.
        window.press("ctrl-k", cx);
        assert!(view.read(cx).palette_is_open());
        window.render_frame(cx);
        window.click("palette-item-go-home", cx);
        assert!(
            !view.read(cx).palette_is_open(),
            "clicking a row should close the palette"
        );
        assert_eq!(
            view.read(cx).page(),
            Page::Home,
            "clicking the home row should navigate home"
        );
    })
    .expect("update_window failed");
}

/// Composite sidebar item id for `name` (see the settings-id comment in
/// the main test): the flat menu registers each item under scope "0".
fn sidebar_id(name: &'static str) -> gpui_kit::ElementId {
    gpui_kit::ElementId::NamedChild(
        std::sync::Arc::new(gpui_kit::ElementId::from(name)),
        "0".into(),
    )
}

/// Open a fresh shell window (the `search_idle_duplicate_input`
/// pattern) and drain its first frames.
fn open_shell_window(
    cx: &mut TestAppContext,
) -> (WindowHandle<gpui_kit::base::Root>, Entity<VistoraView>) {
    let mut content: Option<Entity<VistoraView>> = None;
    let handle = cx.open_window(size(px(1280.), px(800.)), |window, cx| {
        let view = cx.new(|cx| VistoraView::new(window, cx));
        content = Some(view.clone());
        gpui_kit::base::Root::new(view, window, cx)
    });
    let view = content.expect("window builder ran");
    cx.run_until_parked();
    (handle, view)
}

/// Watchlist-toggle flow (issue #92): a direct-URL result's poster-card
/// bookmark (`poster-watchlist-{id}` in `poster_card.rs`, id == the query
/// for direct results) saves the title; the Watchlist page then shows
/// the bookmark inside its card, and toggling it off again (from
/// Search) leaves the page empty.
fn watchlist_toggle_flow(cx: &mut TestAppContext, state_home: &std::path::Path) {
    const QUERY: &str = "https://example.com/movie.mp4";

    let (handle, view) = open_shell_window(cx);

    let search_id = sidebar_id("search");
    let watchlist_id = sidebar_id("watchlist");
    let bookmark_id = gpui_kit::ElementId::from(format!("poster-watchlist-{QUERY}"));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(search_id.clone(), cx);
        assert_eq!(view.read(cx).page(), Page::Search);
        window.render_frame(cx);
        window.click("search-input", cx);
        assert_eq!(
            window.find("search-input").focused(),
            Some(true),
            "clicking the header field should focus it"
        );
        window.input(QUERY, cx);
        assert_eq!(
            view.read(cx).search_input().read(cx).value(),
            QUERY,
            "typed text should reach the search input"
        );
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        assert!(matches!(
            view.read(cx).search_state(),
            SearchState::Ready { query, .. } if query == QUERY
        ));
    });

    // Toggle ON from the result card. Issue #112: the controller state
    // updates immediately on the UI thread while the coalesced write
    // lands off-thread when the executor runs.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_visible(window, &bookmark_id, "result bookmark should be visible");
        window.click(bookmark_id.clone(), cx);
        assert!(
            view.read(cx).watchlist_contains(QUERY),
            "optimistic watchlist state must update before the background write"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert_watchlist_file(state_home, QUERY, true);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(watchlist_id.clone(), cx);
        assert_eq!(view.read(cx).page(), Page::Watchlist);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // The card root's `poster-card-{id}` div id does not reliably
        // appear in snapshots; its bookmark button (inside the card,
        // same media id) does, so it stands in for the card here.
        assert_id_visible(
            window,
            &bookmark_id,
            "saved title's bookmark should be visible inside its Watchlist card",
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();

    // Toggle OFF from Search again; the Watchlist page must be empty:
    // no card remains (the empty-state branch renders instead of cards).
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(search_id, cx);
        assert_eq!(view.read(cx).page(), Page::Search);
        window.render_frame(cx);
        assert_id_visible(
            window,
            &bookmark_id,
            "result bookmark should still be visible after navigating away and back",
        );
        window.click(bookmark_id.clone(), cx);
        assert!(
            !view.read(cx).watchlist_contains(QUERY),
            "optimistic removal updates the controller immediately"
        );
        window.render_frame(cx);
        window.click(watchlist_id, cx);
        assert_eq!(view.read(cx).page(), Page::Watchlist);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    assert_watchlist_file(state_home, QUERY, false);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            !window
                .find_all(bookmark_id.clone())
                .iter()
                .any(gpui_kit::test::ElementSnapshot::visible),
            "toggled-off title's bookmark should be gone from the Watchlist page"
        );
        assert_id_visible(
            window,
            &gpui_kit::ElementId::from("watchlist-tab-all"),
            "watchlist tabs should render on the empty page",
        );
        // No card/bookmark on the Watchlist page means its empty
        // branch rendered (cards render otherwise); the empty-state
        // copy itself is plain-div text with no snapshot identity.
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

/// Assert the default profile's off-thread watchlist file contains (or
/// no longer contains) `query` (issue #112).
fn assert_watchlist_file(state_home: &std::path::Path, query: &str, present: bool) {
    let path = state_home.join("playr").join("vistora-watchlist.json");
    let text = std::fs::read_to_string(&path).expect("watchlist file should be persisted");
    assert_eq!(
        text.contains(query),
        present,
        "watchlist file mismatch (present={present}): {text}"
    );
}

/// Assert `id` has a visible snapshot in the last frame.
fn assert_id_visible(window: &gpui_kit::Window, id: &gpui_kit::ElementId, message: &str) {
    assert!(
        window
            .find_all(id.clone())
            .iter()
            .any(gpui_kit::test::ElementSnapshot::visible),
        "{message}; id: {id:?}"
    );
}

/// Current value of the input whose frame segment is `frame_id`: read
/// from its inner editor snapshot (the frame snapshot's merged value
/// is not reliable; see `text_input_with_value`).
fn input_value(window: &gpui_kit::Window, frame_id: &gpui_kit::ElementId) -> Option<String> {
    let inner_id = gpui_kit::ElementId::from("input-state");
    window
        .elements()
        .iter()
        .find_map(|element| {
            let path = element.path();
            if path.last() == Some(&inner_id) && path.iter().rev().nth(2) == Some(frame_id) {
                element.value().map(str::to_owned)
            } else {
                None
            }
        })
        .or_else(|| {
            window
                .find_all(frame_id.clone())
                .into_iter()
                .find_map(|snapshot| snapshot.value().map(str::to_owned))
        })
}

/// Settings inputs carry no explicit element id (`edit_row` renders a
/// bare `Input::new(input)`), so the frame id is the input default
/// `("input", entity_id)`. The snapshot value is exposed under
/// test-support, and the default player value `vlc` (then the saved
/// `mpv`) is unique among the settings fields, so value identifies it.
fn text_input_with_value(window: &gpui_kit::Window, want: &str) -> gpui_kit::ElementId {
    let inputs: Vec<_> = window
        .elements()
        .into_iter()
        .filter(|element| element.role() == Some(gpui_kit::Role::TextInput))
        .collect();
    // Both the input frame and its inner `input-state` editor carry
    // the value/role (frame semantics come from the inner owner);
    // only the frame id is unique, so prefer non-`input-state` hits.
    let inner_id = gpui_kit::ElementId::from("input-state");
    let found = inputs
        .iter()
        .filter(|element| element.value() == Some(want))
        .min_by_key(|element| element.path().last() == Some(&inner_id));
    let snapshot = found.unwrap_or_else(|| {
        panic!(
            "no text input with value {want:?}; inputs (last id segment, value, label, placeholder): {:?}",
            inputs
                .iter()
                .map(|element| (
                    element.path().last().cloned(),
                    element.value().map(str::to_owned),
                    element.label().map(str::to_owned),
                    element.placeholder().map(str::to_owned),
                ))
                .collect::<Vec<_>>()
        )
    });
    // Normalize to the frame segment: an inner editor's path ends
    // `[..., frame, View, "input-state"]`, and only the frame id is
    // unique (the frame snapshot's merged value is not reliable).
    let last = snapshot
        .path()
        .last()
        .expect("observed element paths are nonempty");
    let frame = if last == &inner_id {
        snapshot
            .path()
            .iter()
            .rev()
            .nth(2)
            .expect("inner editor sits below its input frame segment")
    } else {
        last
    };
    frame.clone()
}

/// A visible element inside the page-scroll container to scroll at:
/// the container div itself (`page-scroll`) is a plain div and does
/// not reliably appear in snapshots, but its observed descendants do.
/// Prefer buttons (wheel over a button still reaches the container).
fn scroll_anchor_id(window: &gpui_kit::Window) -> gpui_kit::ElementId {
    let page_scroll = gpui_kit::ElementId::from("page-scroll");
    let inside = |element: &gpui_kit::test::ElementSnapshot| {
        element.visible() && element.path().contains(&page_scroll)
    };
    let unique_last = |element: &gpui_kit::test::ElementSnapshot| {
        let last = element
            .path()
            .last()
            .expect("observed element paths are nonempty");
        (window.find_all(last.clone()).len() == 1).then(|| last.clone())
    };
    window
        .elements()
        .iter()
        .filter(|element| inside(element) && element.role() == Some(gpui_kit::Role::Button))
        .find_map(&unique_last)
        .or_else(|| {
            window
                .elements()
                .iter()
                .filter(|element| inside(element))
                .find_map(&unique_last)
        })
        .expect("a visible element inside the page scroll container")
}

/// Scroll the page content down in steps until `id` has a visible
/// snapshot (settings rows below the fold are registered but clipped,
/// and the test click requires a visible target).
fn scroll_until_visible(
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
    id: &gpui_kit::ElementId,
) {
    for _ in 0..6 {
        window.render_frame(cx);
        let snapshots = window.find_all(id.clone());
        if snapshots
            .iter()
            .any(gpui_kit::test::ElementSnapshot::visible)
        {
            return;
        }
        // One computed dispatch per pass, sized from the target's
        // current position to land it near the top of the window
        // (repeated small dispatches do not reliably accumulate).
        let target_y = snapshots
            .first()
            .map_or(px(0.), |snapshot| snapshot.bounds().origin.y);
        let anchor = scroll_anchor_id(window);
        window.scroll(
            anchor,
            gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(200.) - target_y)),
            cx,
        );
    }
    window.render_frame(cx);
    assert!(
        window
            .find_all(id.clone())
            .iter()
            .any(gpui_kit::test::ElementSnapshot::visible),
        "element {id:?} never became visible after scrolling the settings page; snapshots: {:?}",
        window
            .find_all(id.clone())
            .iter()
            .map(|s| format!("{:?} visible={}", s.bounds(), s.visible()))
            .collect::<Vec<_>>()
    );
}

/// Player-command flow (issue #92): submit a direct result and press
/// its PLAY button (`build_handlers`' play handler → `play_media`).
/// The headless test platform cannot build a native `WebView`, so the
/// play lands on the explicit fallback presentation (`can_embed`
/// is `false`, never a silent external launch); that is the state the
/// Player-page keyboard bindings and the Back button still drive
/// through `handle_player_command`. Covers, through the real shell:
/// fresh-boot defaults, toggle-play (`k`), ±10s seek (arrows),
/// volume steps (arrows) + mute (`m`), speed cycle (`,`), fullscreen
/// (`f`), Esc-exits-fullscreen-without-leaving, the unverified-next
/// refusal status (`n`), and Back returning to the Search origin
/// while closing the session.
fn player_command_flow(cx: &mut TestAppContext) {
    const QUERY: &str = "https://example.com/shell-player.mp4";

    let (handle, view) = open_shell_window(cx);

    // Fresh-window boot (issue #92): default profile boots ungated at
    // Home with every overlay closed and search Idle.
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(
            state.page(),
            Page::Home,
            "fresh shell must boot to Home, got {:?}",
            state.page()
        );
        assert!(
            !state.pin_gate_is_active(),
            "default profile must boot without the PIN gate"
        );
        assert!(
            matches!(state.search_state(), SearchState::Idle),
            "fresh search must be Idle, got {:?}",
            state.search_state()
        );
        assert!(!state.palette_is_open(), "palette must start closed");
        assert!(
            !state.notifications_is_open(),
            "notifications must start closed"
        );
        assert!(
            state.player_media_title().is_none(),
            "no player session may exist at boot"
        );
    });

    // Direct submit, then PLAY from the result card.
    let search_id = sidebar_id("search");
    // The Search grid renders its own Play button under the card
    // (`search-play-{id}` in `render_result_cell`), below the fold.
    let play_id = gpui_kit::ElementId::from(format!("search-play-{QUERY}"));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(search_id, cx);
        assert_eq!(view.read(cx).page(), Page::Search);
        window.render_frame(cx);
        window.click("search-input", cx);
        window.input(QUERY, cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // The PLAY button sits in the card caption below the artwork,
        // under the fold at this window size: scroll it into view.
        scroll_until_visible(window, cx, &play_id);
        window.click(play_id, cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();

    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(
            state.page(),
            Page::Player,
            "PLAY should present the player page"
        );
        assert!(
            !state.player_state().can_embed,
            "the headless test platform builds no native WebView, so play \
             must land on the fallback presentation, never launch externally"
        );
        assert_eq!(
            state.player_state().title,
            QUERY,
            "player title should be the played direct target"
        );
        assert_eq!(
            state.player_media_title(),
            Some(QUERY),
            "the session media should be bound to the played target"
        );
        assert!(
            !state.player_is_fullscreen(),
            "a fresh presentation must not start fullscreen"
        );
    });

    player_transport_keys_flow(cx, handle, &view);
    player_escape_gate_and_back_flow(cx, handle, &view);
}

/// Keyboard transport (issue #92): toggle/seek/volume/mute/speed
/// through the Player-page key bindings on the fallback presentation.
fn player_transport_keys_flow(
    cx: &mut TestAppContext,
    handle: WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
) {
    // Keyboard transport through the Player-page bindings. Those
    // bindings live on the shell ROOT focus handle, but focus is
    // still in the header search field from the submit (a pointer
    // press on the page would reclaim root focus in the real app,
    // but the harness cannot click a non-observed div, and the
    // disabled transport buttons swallow mouse-down). Tab through
    // focusables until the focused handle owns no snapshot endpoint
    // — the root handle, whose element carries no id — which is
    // self-calibrating against focus-order changes.
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let focused_endpoint_count = |window: &gpui_kit::Window| {
            window
                .elements()
                .iter()
                .filter(|e| e.focused() == Some(true))
                .count()
        };
        let mut root_focused = false;
        for _ in 0..80 {
            window.press("tab", cx);
            if window.focused(cx).is_some() && focused_endpoint_count(window) == 0 {
                root_focused = true;
                break;
            }
        }
        assert!(
            root_focused,
            "tabbing should reach the root focus handle (no snapshot endpoint focused)"
        );

        window.press("k", cx);
        assert!(
            view.read(cx).player_state().playing,
            "k should toggle play on through the shell handler"
        );
        window.press("k", cx);
        assert!(
            !view.read(cx).player_state().playing,
            "a second k should toggle play back off"
        );

        window.press("right", cx);
        window.press("right", cx);
        assert_eq!(
            view.read(cx).player_state().position_secs,
            20.0,
            "two seek-forward presses should advance 20s with unknown duration"
        );
        window.press("left", cx);
        assert_eq!(
            view.read(cx).player_state().position_secs,
            10.0,
            "seek-back should step back 10s"
        );

        window.press("down", cx);
        let volume = view.read(cx).player_state().volume;
        assert!(
            (volume - 0.9).abs() < 1e-6,
            "volume-down from full should land at 0.9, got {volume}"
        );
        window.press("down", cx);
        window.press("up", cx);
        let volume = view.read(cx).player_state().volume;
        assert!(
            (volume - 0.9).abs() < 1e-6,
            "down then up should return to 0.9, got {volume}"
        );

        window.press("m", cx);
        assert!(
            view.read(cx).player_state().muted,
            "m should mute through the shell handler"
        );
        window.press("m", cx);
        assert!(
            !view.read(cx).player_state().muted,
            "a second m should unmute"
        );

        window.press(",", cx);
        assert_eq!(
            view.read(cx).player_state().speed,
            1.25,
            "comma should cycle speed 1.0 -> 1.25"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

/// Esc/fullscreen semantics, the unverified-episode gate, and Back
/// to the origin page with session teardown (issue #92).
fn player_escape_gate_and_back_flow(
    cx: &mut TestAppContext,
    handle: WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Esc semantics: exit fullscreen, never leave the player.
        window.press("f", cx);
        assert!(
            view.read(cx).player_is_fullscreen(),
            "f should enter fullscreen through the shell handler"
        );
        window.press("escape", cx);
        assert!(
            !view.read(cx).player_is_fullscreen(),
            "escape should exit fullscreen"
        );
        assert_eq!(
            view.read(cx).page(),
            Page::Player,
            "escape must never leave the player (that is Back's job)"
        );

        // Unverified neighbour: `n` refuses with a status, never guesses.
        window.press("n", cx);
        let status = view.read(cx).status_text().unwrap_or_default().to_string();
        assert!(
            status.contains("No next episode listed"),
            "unverified next episode should refuse via status, got: {status:?}"
        );
        assert_eq!(
            view.read(cx).page(),
            Page::Player,
            "a refused episode navigation must stay on the player"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();

    // Back (button path through `build_player_handlers`): the Escape
    // above stamped the shared Back/Escape debounce slot, so wait it
    // out (600ms) before the Back press — a duplicate delivery inside
    // the window is dropped by design, not a lost click.
    std::thread::sleep(std::time::Duration::from_millis(700));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("player-back", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(
            state.page(),
            Page::Search,
            "Back should return to the page playback started from"
        );
        assert!(
            state.player_media_title().is_none(),
            "Back must close/clear the player session media"
        );
        assert_eq!(
            state.player_state().title,
            "",
            "Back must reset the player presentation state"
        );
        assert!(
            !state.player_state().playing,
            "a reset player must not report playing"
        );
        assert_eq!(
            state.player_state().position_secs,
            0.0,
            "a reset player must report position 0"
        );
    });
}

/// Settings-save flow (issue #92): replace the player field's default
/// value, click SAVE (`settings-save`), then prove persistence by
/// reading the player field's value back in a second fresh window.
fn settings_save_flow(cx: &mut TestAppContext) {
    let (handle, view) = open_shell_window(cx);

    let settings_id = sidebar_id("settings");
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(settings_id.clone(), cx);
        assert_eq!(view.read(cx).page(), Page::Settings);
        window.render_frame(cx);
        let player_id = text_input_with_value(window, "vlc");
        scroll_until_visible(window, cx, &player_id);
        window.click(player_id.clone(), cx);
        assert_eq!(
            window.find(player_id.clone()).focused(),
            Some(true),
            "clicking the player field should focus it"
        );
        window.press("ctrl-a", cx);
        window.input("mpv", cx);
        window.render_frame(cx);
        assert_eq!(
            input_value(window, &player_id).as_deref(),
            Some("mpv"),
            "typing should replace the default player value"
        );
        let save_id = gpui_kit::ElementId::from("settings-save");
        scroll_until_visible(window, cx, &save_id);
        window.click("settings-save", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();

    // Second fresh window: the saved value must be reloaded from disk.
    // (The "Settings saved" status strip is plain-div text whose
    // painted-text record depends on which frame last repainted;
    // persistence read back below is the stronger proof.)
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click(settings_id, cx);
        assert_eq!(view.read(cx).page(), Page::Settings);
        window.render_frame(cx);
        let player_id = text_input_with_value(window, "mpv");
        scroll_until_visible(window, cx, &player_id);
        window.render_frame(cx);
        assert!(
            window.find(player_id.clone()).visible(),
            "reloaded player field should be visible after scrolling to it"
        );
        assert_eq!(
            input_value(window, &player_id).as_deref(),
            Some("mpv"),
            "saved player value should persist into a fresh window"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}
