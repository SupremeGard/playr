use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext, px};
use vistora::test_api::Page;

use crate::harness::fixture::Fixture;
use crate::harness::support::palette_shortcut;
use crate::harness::ui_helpers::{element_bounds, open_shell_window, open_shell_window_sized};

#[gpui_kit::test]
fn palette_open_filter_enter(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx);
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press(palette_shortcut(), cx);
        assert!(
            view.read(cx).palette_is_open(),
            "the palette shortcut should open the command palette"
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

#[gpui_kit::test]
fn narrow_tiled_palette_keeps_player_video_height(cx: &mut TestAppContext) {
    const QUERY: &str = "https://example.com/narrow-tiled-palette.mp4";
    let fixture = Fixture::new(cx);
    fixture.shell();
    fixture.select("shell");
    let (handle, view) = open_shell_window_sized(cx, 592., 696.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.click("search-input", cx);
        window.input(QUERY, cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        assert_eq!(view.read(cx).page(), Page::Player);
    });
    cx.update_window(handle.into(), |_, window, cx| {
        view.update(cx, |view, cx| {
            view.test_seed_live_embedded_session_state("Narrow Tiled", 42.0);
            cx.notify();
        });
        window.render_frame(cx);
        window.press(palette_shortcut(), cx);
        assert!(
            view.read(cx).palette_is_open(),
            "the palette shortcut should open the command palette"
        );
        window.render_frame(cx);
        assert!(
            window
                .find_all("palette-item-go-home")
                .iter()
                .any(gpui_kit::test::ElementSnapshot::visible),
            "unfiltered palette renders its command rows"
        );
        let header = element_bounds(window, "title-bar");
        let palette = element_bounds(window, "command-palette");
        let video_snapshot = window
            .find_all("player-video")
            .into_iter()
            .next()
            .unwrap_or_else(|| {
                panic!(
                    "player-video is not in the rendered tree; palette={palette:?} viewport={:?}",
                    window.viewport_size()
                )
            });
        let video = video_snapshot.bounds();
        assert!(
            palette.top() >= header.bottom() - px(1.0),
            "palette stays a layout row below the header; header={header:?} palette={palette:?}"
        );
        assert!(
            palette.bottom() <= window.viewport_size().height + px(1.0),
            "palette fits inside the viewport; palette={palette:?} viewport={:?}",
            window.viewport_size()
        );
        assert!(
            video_snapshot.visible(),
            "video stays visible under the palette; palette={palette:?} video={video:?}"
        );
        assert!(
            video.top() >= palette.bottom() - px(1.0),
            "palette remains a layout row above the video, not an overlay; palette={palette:?} video={video:?}"
        );
        assert!(
            video.size.height >= px(160.0),
            "full unfiltered palette must leave usable video height; palette={palette:?} video={video:?} viewport={:?}",
            window.viewport_size()
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn palette_escape_and_click(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx);
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press(palette_shortcut(), cx);
        window.input("sett", cx);
        window.press("enter", cx);
    })
    .expect("open Settings through the command palette");
    cx.run_until_parked();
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

        window.press(palette_shortcut(), cx);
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

        window.press(palette_shortcut(), cx);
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
