//! VISTORA UI integration test: mounts the real shell in a headless GPUI
//! window and drives it through navigation, search-focus and a direct-URL
//! submit. Gated behind `vistora-tests` (see `Cargo.toml`); title/catalog
//! search is deliberately excluded (real network) — direct targets resolve
//! synchronously through the same classification the CLI uses.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{px, size, AppContext as _, Entity, TestAppContext, WindowHandle};
use playr::vistora::app::VistoraView;
use playr::vistora::navigation::{bind_keys, Page};
use playr::vistora::pages::search::SearchState;
use playr::vistora::theme;

#[gpui_kit::test]
fn vistora_shell_navigation_and_direct_search(cx: &mut TestAppContext) {
    // Isolate user state before constructing the view (history + library
    // resolve paths from the environment at call time). One sequential
    // test: env vars are process-global.
    let state = tempfile::tempdir().expect("state tempdir");
    std::env::set_var("XDG_STATE_HOME", state.path());
    std::env::set_var("PLAYR_LIBRARY", state.path());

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
    pin_gate_flow(cx);

    // Search Idle duplicate input (issue #80 B7d, B6 A21 spike (a)):
    // the page field and the header field render the SAME shell
    // `InputState` at once on the Idle Search page; typing in the
    // page field reaches the shared entity and submits.
    search_idle_duplicate_input(cx);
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
fn pin_gate_flow(cx: &mut TestAppContext) {
    use playr::vistora::services::profile_service::{self, Avatar};

    profile_service::create("alice", "Alice", Avatar::Orbit).expect("create alice");
    profile_service::set_pin("alice", "2468").expect("set alice PIN");
    profile_service::set_default("alice").expect("select alice");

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
    profile_service::set_default("").expect("back to default profile");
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
