use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, Entity, TestAppContext, WindowHandle};
use playr_vistora::test_api::{Page, VistoraView};

pub(super) fn palette_open_filter_enter(
    cx: &mut TestAppContext,
    handle: WindowHandle<gpui_kit::base::Root>,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-k", cx);
        assert!(
            view.read(cx).palette_is_open(),
            "ctrl-k should open the command palette"
        );
        assert_eq!(
            view.read(cx).page(),
            Page::Home,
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

pub(super) fn palette_escape_and_click(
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
