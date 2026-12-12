//! VISTORA UI integration test: mounts the real shell in a headless GPUI
//! window and drives it through navigation, search-focus and a direct-URL
//! submit. Gated behind `vistora-tests` (see `Cargo.toml`); title/catalog
//! search is deliberately excluded (real network) — direct targets resolve
//! synchronously through the same classification the CLI uses.

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{px, size, AppContext as _, Entity, TestAppContext};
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
        // sidebar registers the item under its section scope ("3-0", the
        // fourth group) with a composite NamedChild id.
        let settings_id = gpui_kit::ElementId::NamedChild(
            std::sync::Arc::new(gpui_kit::ElementId::from("settings")),
            "3-0".into(),
        );
        let scoped = window.within("3-0");
        assert!(
            scoped
                .find_all(settings_id.clone())
                .iter()
                .any(gpui_kit::test::ElementSnapshot::visible),
            "settings sidebar item should be visible"
        );
        drop(scoped);
        window.within("3-0").click(settings_id, cx);
        assert_eq!(view.read(cx).page(), Page::Settings);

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
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        // Sidebar toggle from the top bar.
        window.click("toggle-sidebar", cx);
        assert!(view.read(cx).collapsed());
    })
    .expect("update_window failed");
}
