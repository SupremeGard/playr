use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, ElementId, Entity, TestAppContext, Window, px, size};
use vistora::test_api::VistoraView;

use super::support::{navigate_to_movies, seed_card_id};
use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    assert_id_absent, assert_id_visible, click_id, element_bounds, element_label, focused_snapshot,
    open_shell_window_sized, tab_until_focused_label,
};

#[gpui_kit::test]
fn filters_panel_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let library_dir = fixture.movies("movies-layout", "Movies Layout Tester");
    let library_dir = library_dir.as_path();
    let state_root = fixture.state();
    seed::select_profile(state_root, "movies-layout");
    let harbor = seed_card_id(library_dir, seed::MOVIES_HARBOR_FILE);
    let (handle, view) = open_shell_window_sized(cx, 1440., 900.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        navigate_to_movies(window, &view, cx);
        filters_panel_desktop_open_flow(window, &view, cx, &harbor);

        click_id(window, cx, "explore-filters-close");
        window.render_frame(cx);
        assert!(!view.read(cx).explore_filters_visible());
        assert_id_absent(
            window,
            "explore-filters-panel",
            "close action dismisses popover",
        );
        assert_eq!(
            element_label(window, "explore-filters-toggle").as_deref(),
            Some("Show filters")
        );

        click_id(window, cx, "explore-filters-toggle");
        window.render_frame(cx);
        assert!(view.read(cx).explore_filters_visible());
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(!view.read(cx).explore_filters_visible());
        assert_id_absent(window, "explore-filters-panel", "Escape dismisses popover");

        click_id(window, cx, "explore-filters-toggle");
        window.render_frame(cx);
        assert_id_visible(
            window,
            "explore-filters-panel",
            "reopened before outside click",
        );
        window.click("explore-genre-chip-Comedy", cx);
        window.render_frame(cx);
        assert!(
            !view.read(cx).explore_filters_visible(),
            "clicking outside the popover dismisses it"
        );
        assert_id_absent(
            window,
            "explore-filters-panel",
            "outside click closes popover",
        );
        click_id(window, cx, "explore-filters-toggle");
        window.render_frame(cx);
        click_id(window, cx, "explore-clear");
        window.render_frame(cx);
        assert_id_visible(window, "explore-all", "clear after reopen");
        click_id(window, cx, "explore-filters-close");
        window.render_frame(cx);
        assert!(!view.read(cx).explore_filters_visible());
        assert_id_absent(
            window,
            "explore-filters-panel",
            "closed before keyboard flow",
        );
        assert_eq!(
            focused_snapshot(window)
                .and_then(|snapshot| snapshot.label().map(str::to_owned))
                .as_deref(),
            Some("Show filters"),
            "closing with the close action returns focus to the Filters trigger"
        );
        assert!(
            tab_until_focused_label(window, cx, "Show filters", 160),
            "Tab focus reaches the Filters toggle"
        );
        window.press("enter", cx);
        window.render_frame(cx);
        assert!(view.read(cx).explore_filters_visible());
        assert!(
            tab_until_focused_label(window, cx, "Close filters", 64),
            "Tab focus reaches the popover close action"
        );
        window.press("escape", cx);
        window.render_frame(cx);
        assert!(!view.read(cx).explore_filters_visible());
        assert_eq!(
            focused_snapshot(window)
                .and_then(|snapshot| snapshot.label().map(str::to_owned))
                .as_deref(),
            Some("Show filters"),
            "Escape restores focus to the Filters trigger"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
    filters_panel_responsive_flow(cx, handle);
}

fn filters_panel_desktop_open_flow(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    harbor: &str,
) {
    let heading_before = element_bounds(window, "movies-heading");
    let card_before = element_bounds(window, harbor);
    click_id(window, cx, "explore-filters-toggle");
    window.render_frame(cx);
    assert!(view.read(cx).explore_filters_visible());
    assert_id_visible(window, "explore-filters-panel", "filters popover opens");
    assert_id_visible(window, "explore-filters-close", "popover close action");
    assert_eq!(
        window.find_all(ElementId::from("explore-query")).len(),
        1,
        "search-within stays in the toolbar, never duplicated in the panel"
    );
    let panel = element_bounds(window, "explore-filters-panel");
    let toggle = element_bounds(window, "explore-filters-toggle");
    let width = panel.size.width.as_f32();
    let height = panel.size.height.as_f32();
    assert!(
        (384. ..=480.).contains(&width),
        "desktop filters popover is compact (24-30rem), got {width}px: {panel:?}"
    );
    assert!(
        height <= 480.,
        "desktop filters popover height stays under 30rem, got {height}px: {panel:?}"
    );
    assert!(
        (panel.right() - toggle.right()).as_f32().abs() <= 1.5,
        "popover is anchored right-aligned to the Filters button: panel={panel:?} toggle={toggle:?}"
    );
    assert!(
        panel.top() >= toggle.bottom(),
        "popover opens below the Filters button: panel={panel:?} toggle={toggle:?}"
    );
    assert!(
        panel.left() >= px(0.) && panel.right() <= px(1440.),
        "popover stays inside the desktop viewport: {panel:?}"
    );
    assert_eq!(
        element_bounds(window, "movies-heading").origin,
        heading_before.origin,
        "opening the popover never shifts page content"
    );
    assert_eq!(
        element_bounds(window, harbor).origin,
        card_before.origin,
        "poster grid keeps its position while filters are open"
    );
    assert_id_absent(
        window,
        "explore-filters-active-count",
        "no applied-filter count when nothing is active",
    );
    click_id(window, cx, "explore-movies");
    window.render_frame(cx);
    assert_id_visible(
        window,
        "explore-filters-panel",
        "panel stays open on chip click",
    );
    assert_eq!(
        element_label(window, "explore-filters-active-count").as_deref(),
        Some("1 active")
    );
    click_id(window, cx, "explore-clear");
    window.render_frame(cx);
    assert_id_absent(
        window,
        "explore-filters-active-count",
        "clear resets the applied-filter count",
    );
    assert_eq!(window.find("explore-all").checked(), Some(true));
}

fn filters_panel_responsive_flow(
    cx: &mut TestAppContext,
    handle: gpui_kit::WindowHandle<gpui_kit::base::Root>,
) {
    cx.simulate_window_resize(handle.into(), size(px(820.), px(1035.)));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "explore-filters-toggle");
        window.render_frame(cx);
        let panel = element_bounds(window, "explore-filters-panel");
        let toggle = element_bounds(window, "explore-filters-toggle");
        assert!(
            (panel.size.width.as_f32() - 432.).abs() <= 1.5,
            "tablet keeps the compact popover width: {panel:?}"
        );
        assert!(
            (panel.right() - toggle.right()).as_f32().abs() <= 1.5 && panel.right() <= px(820.),
            "tablet popover stays anchored and inside the viewport: {panel:?}"
        );
        window.press("escape", cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    cx.simulate_window_resize(handle.into(), size(px(390.), px(844.)));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "explore-filters-toggle");
        window.render_frame(cx);
        let panel = element_bounds(window, "explore-filters-panel");
        let toggle = element_bounds(window, "explore-filters-toggle");
        let width = panel.size.width.as_f32();
        let height = panel.size.height.as_f32();
        assert!(
            (width - 358.).abs() <= 1.5,
            "phone popover spans the page content width (390 - 2*16): {panel:?}"
        );
        assert!(
            panel.left() >= px(15.) && panel.right() <= px(375.),
            "phone popover respects page padding: {panel:?}"
        );
        assert!(
            panel.top() >= px(0.) && panel.bottom() <= px(844.),
            "phone popover stays inside the viewport: {panel:?}"
        );
        assert!(
            height <= 576.,
            "phone popover stays under its 36rem max height: {panel:?}"
        );
        assert!(
            (panel.right() - toggle.right()).as_f32().abs() <= 1.5,
            "phone popover right-aligns to the Filters button: panel={panel:?} toggle={toggle:?}"
        );
        assert_eq!(
            window.find_all(ElementId::from("explore-query")).len(),
            1,
            "phone search-within stays in the toolbar only"
        );
        click_id(window, cx, "explore-filters-close");
        window.render_frame(cx);
        assert_id_absent(
            window,
            "explore-filters-panel",
            "phone close action dismisses popover",
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}
