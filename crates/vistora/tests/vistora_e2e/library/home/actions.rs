use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, Entity, TestAppContext, Window};
use vistora::test_api::{Page, VistoraView};

use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    click_expect_page, click_id, element_label, open_shell_window, scroll_until_visible,
    tab_focus_labels, tab_until_focused_label,
};

#[gpui_kit::test]
fn home_seeded_actions_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let _library = fixture.seeded();
    let state_root = fixture.state();
    seed::select_profile(state_root, "seeded");
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        hero_dots_and_more_info_flow(window, &view, cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        hero_resume_flow(window, &view, cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player, "hero Resume plays");
        assert_eq!(state.player_media_title(), Some(seed::HARBOR_URL));
    });
    cx.update_window(handle.into(), |_, window, cx| {
        watchlist_and_quick_play_flow(window, &view, cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player, "nested quick play plays");
        assert_eq!(state.player_media_title(), Some(seed::HARBOR_URL));
    });
    cx.update_window(handle.into(), |_, window, cx| {
        card_open_flow(window, &view, cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Details, "card click opens details");
        assert_eq!(state.details_media_title(), Some(seed::HARBOR_URL));
    });
    cx.run_until_parked();
}

#[gpui_kit::test]
fn home_seeded_focus_and_keyboard_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let _library = fixture.seeded();
    fixture.select("seeded");

    let (focus_handle, focus_view) = open_shell_window(cx);
    cx.update_window(focus_handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(focus_view.read(cx).page(), Page::Home);
        let labels = tab_focus_labels(window, cx, 160);
        assert!(
            labels
                .iter()
                .any(|label| label == "Resume" || label == "Play"),
            "Tab focus reaches hero Play/Resume, saw: {labels:?}"
        );
        assert!(
            labels.iter().any(|label| label == "More info"),
            "Tab focus reaches hero More info"
        );
        assert!(
            labels.iter().any(|label| label.starts_with("Show slide ")),
            "Tab focus reaches hero dots"
        );
        assert!(
            labels
                .iter()
                .any(|label| label == "Add to watchlist" || label.starts_with("Play ")),
            "Tab focus reaches poster card buttons, saw: {labels:?}"
        );
        let open_label = format!("Open {}", seed::HARBOR_URL);
        assert!(
            labels.iter().any(|label| label == &open_label),
            "Tab focus reaches the poster card open action ({open_label}), saw: {labels:?}"
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();

    let (keyboard_handle, keyboard_view) = open_shell_window(cx);
    cx.update_window(keyboard_handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let open_label = format!("Open {}", seed::HARBOR_URL);
        assert!(
            tab_until_focused_label(window, cx, &open_label, 160),
            "Tab focus should reach the poster card open action"
        );
        window.press("enter", cx);
        assert_eq!(
            keyboard_view.read(cx).page(),
            Page::Details,
            "Enter on a focused poster card opens Details"
        );
        assert_eq!(
            keyboard_view.read(cx).details_media_title(),
            Some(seed::HARBOR_URL)
        );
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

fn hero_dots_and_more_info_flow(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    window.render_frame(cx);
    assert_eq!(view.read(cx).page(), Page::Home);
    assert_eq!(
        element_label(window, "hero-play").as_deref(),
        Some("Resume")
    );
    assert_eq!(
        element_label(window, "hero-details").as_deref(),
        Some("More info")
    );
    assert_eq!(window.find("hero-dot-0").checked(), Some(true));
    click_id(window, cx, "hero-dot-1");
    window.render_frame(cx);
    assert_eq!(window.find("hero-dot-1").checked(), Some(true));
    assert_eq!(window.find("hero-dot-0").checked(), Some(false));
    click_id(window, cx, "hero-details");
    assert_eq!(view.read(cx).page(), Page::Details);
    assert_eq!(
        view.read(cx).details_media_title(),
        Some(seed::SECOND_SLIDE_TITLE),
        "More info opens the slide selected by the dot"
    );
}

fn hero_resume_flow(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    click_expect_page(window, view, cx, "header-logo", Page::Home);
    window.render_frame(cx);
    click_id(window, cx, "hero-dot-0");
    window.render_frame(cx);
    assert_eq!(window.find("hero-dot-0").checked(), Some(true));
    click_id(window, cx, "hero-play");
}

fn watchlist_and_quick_play_flow(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    click_expect_page(window, view, cx, "header-logo", Page::Home);
    window.render_frame(cx);
    let watchlist = format!("poster-watchlist-{}", seed::HARBOR_URL);
    scroll_until_visible(window, cx, &watchlist);
    window.click(watchlist.clone(), cx);
    assert_eq!(
        view.read(cx).page(),
        Page::Home,
        "watchlist does not open card"
    );
    assert!(view.read(cx).watchlist_contains(seed::HARBOR_URL));
    window.render_frame(cx);
    assert_eq!(
        element_label(window, &watchlist).as_deref(),
        Some("Remove from watchlist")
    );
    window.click(watchlist.clone(), cx);
    assert!(!view.read(cx).watchlist_contains(seed::HARBOR_URL));
    assert_eq!(view.read(cx).page(), Page::Home);
    window.render_frame(cx);
    assert_eq!(
        element_label(window, &watchlist).as_deref(),
        Some("Add to watchlist")
    );
    let play = format!("poster-play-{}", seed::HARBOR_URL);
    scroll_until_visible(window, cx, &play);
    window.click(play, cx);
}

fn card_open_flow(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    click_expect_page(window, view, cx, "header-logo", Page::Home);
    window.render_frame(cx);
    let card = format!("poster-card-{}", seed::HARBOR_URL);
    scroll_until_visible(window, cx, &card);
    window.click(card, cx);
}
