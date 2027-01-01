use std::path::Path;
use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, Entity, TestAppContext, Window, px};
use vistora::test_api::{Page, SearchState, VistoraView};

use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{
    advance_clock, assert_id_absent, assert_id_visible, click_id, element_bounds, element_label,
    open_shell_window, open_shell_window_sized, palette_shortcut,
};

const DIRECT_QUERY: &str = "https://example.com/inline-search.mp4";
const LINK_QUERY: &str = "https://example.com/play-link.mp4";
const PALETTE_SEARCH_QUERY: &str = "https://example.com/legacy-search.mp4";

#[gpui_kit::test]
fn inline_search_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell_recents();
    let state_root = fixture.state();
    seed::select_profile(state_root, "shell");
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        inline_search_recents_and_typing(window, &view, cx);
    })
    .expect("update_window failed");
    advance_clock(cx, Duration::from_millis(300));
    assert_recents_cleared(state_root);
    cx.update_window(handle.into(), |_, window, cx| {
        inline_search_ready_escape_and_play(window, &view, cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player, "Enter plays the top result");
        assert_eq!(state.player_media_title(), Some(DIRECT_QUERY));
    });
    play_this_link_button_flow(cx);
}

fn inline_search_recents_and_typing(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    window.render_frame(cx);
    assert_eq!(view.read(cx).page(), Page::Home);
    window.press("/", cx);
    assert_eq!(window.find("search-input").focused(), Some(true));
    assert_eq!(view.read(cx).page(), Page::Home);
    window.render_frame(cx);
    assert_eq!(
        element_label(window, "search-input").as_deref(),
        Some("Search titles or paste a link"),
        "header search field exposes an accessible name"
    );
    assert_id_visible(window, "search-panel", "search dropdown");
    assert_id_visible(
        window,
        "search-panel-label-recent-searches",
        "Recent searches heading",
    );
    assert_eq!(
        element_label(window, "search-panel-label-recent-searches").as_deref(),
        Some("Recent searches")
    );
    assert_id_visible(
        window,
        "search-panel-recent-Harbor Light",
        "seeded recent search",
    );
    assert_id_visible(
        window,
        "search-panel-clear-recents",
        "clear recent searches",
    );
    assert_id_visible(window, "search-panel-paste-tip", "paste link tip");
    click_id(window, cx, "search-panel-clear-recents");
    window.render_frame(cx);
    assert_id_absent(
        window,
        "search-panel-recent-Harbor Light",
        "cleared recent search row",
    );
    assert_id_visible(
        window,
        "search-panel-no-recents",
        "honest empty recents copy",
    );
    assert_id_visible(window, "search-panel-paste-tip", "paste tip stays");
    assert_eq!(window.find("search-input").focused(), Some(true));
    window.press("escape", cx);
    assert_eq!(window.find("search-input").focused(), Some(false));
    window.render_frame(cx);
    assert_id_absent(window, "search-panel", "escape closes dropdown");
    assert_eq!(view.read(cx).page(), Page::Home);
    window.press("/", cx);
    assert_eq!(window.find("search-input").focused(), Some(true));
    window.input(DIRECT_QUERY, cx);
    window.render_frame(cx);
}

fn inline_search_ready_escape_and_play(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
) {
    window.render_frame(cx);
    assert_eq!(view.read(cx).page(), Page::Home);
    assert!(
        matches!(
            view.read(cx).search_state(),
            SearchState::Ready { query, .. } if query == DIRECT_QUERY
        ),
        "typing runs the direct search after debounce, got {:?}",
        view.read(cx).search_state()
    );
    assert_id_visible(
        window,
        &format!("search-panel-result-{DIRECT_QUERY}"),
        "typed result row",
    );
    assert_id_visible(window, "search-panel-play-link", "Play this link action");
    assert_eq!(
        element_label(window, "search-panel-play-link").as_deref(),
        Some("Play this link")
    );
    window.press("escape", cx);
    assert_eq!(window.find("search-input").focused(), Some(false));
    window.render_frame(cx);
    assert_id_absent(window, "search-panel", "escape closes dropdown");
    assert_eq!(
        view.read(cx).page(),
        Page::Home,
        "escape blurs without leaving the current page"
    );
    window.press("/", cx);
    assert_eq!(window.find("search-input").focused(), Some(true));
    window.press("enter", cx);
}

fn play_this_link_button_flow(cx: &mut TestAppContext) {
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        click_id(window, cx, "search-input");
        window.input(LINK_QUERY, cx);
        window.render_frame(cx);
        assert_id_visible(window, "search-panel-play-link", "play this link");
        click_id(window, cx, "search-panel-play-link");
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Player);
        assert_eq!(state.player_media_title(), Some(LINK_QUERY));
    });
}

fn assert_recents_cleared(state_root: &Path) {
    let path = seed::profile_dir(state_root, "shell").join("vistora-search-recents.json");
    let text = std::fs::read_to_string(&path).expect("recents file persisted");
    let parsed: serde_json::Value = serde_json::from_str(&text).expect("recents json");
    assert_eq!(parsed, serde_json::json!([]), "clear recents persists");
}

#[gpui_kit::test]
fn phone_search_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell_recents();
    fixture.select("shell");
    let (handle, view) = open_shell_window_sized(cx, 390., 844.);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).page(), Page::Home);
        assert_id_absent(window, "search-panel", "no search panel before focus");
        let rest = element_bounds(window, "search-input");
        assert!(
            rest.size.width >= px(150.),
            "phone inline search keeps a usable width at rest, got {rest:?}"
        );
        click_id(window, cx, "search-input");
        assert_eq!(
            window.find("search-input").focused(),
            Some(true),
            "clicking the phone search field focuses the input"
        );
        window.render_frame(cx);
        assert_id_visible(window, "search-panel", "phone search dropdown");
        let input = element_bounds(window, "search-input");
        let panel = element_bounds(window, "search-panel");
        assert_eq!(
            input, rest,
            "phone search must keep its bounds on focus: rest={rest:?}, focused={input:?}"
        );
        assert!(
            panel.top() >= input.bottom() && panel.top() - input.bottom() <= px(24.),
            "dropdown sits directly under the field: input={input:?} panel={panel:?}"
        );
        assert_id_visible(
            window,
            "search-panel-recent-Harbor Light",
            "phone recents visible",
        );
        assert_id_visible(window, "search-panel-paste-tip", "phone paste tip visible");
        window.press("escape", cx);
        window.render_frame(cx);
        assert_id_absent(window, "search-panel", "escape closes phone dropdown");
        assert_eq!(window.find("search-input").focused(), Some(false));
        assert_eq!(
            element_bounds(window, "search-input"),
            rest,
            "phone search must keep its bounds on blur"
        );
        window.press("/", cx);
        assert_eq!(
            window.find("search-input").focused(),
            Some(true),
            "slash focuses phone search"
        );
        window.press("escape", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn search_via_palette_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    fixture.select("shell");
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        window.press(palette_shortcut(), cx);
        assert!(view.read(cx).palette_is_open());
        window.render_frame(cx);
        click_id(window, cx, "palette-item-go-search");
        assert!(!view.read(cx).palette_is_open());
        assert_eq!(view.read(cx).page(), Page::Search);
        window.render_frame(cx);
        assert_id_visible(
            window,
            "search-page-input",
            "palette-opened search page field",
        );
        click_id(window, cx, "search-page-input");
        assert_eq!(window.find("search-page-input").focused(), Some(true));
        window.input(PALETTE_SEARCH_QUERY, cx);
        window.press("enter", cx);
    })
    .expect("update_window failed");
    cx.run_until_parked();
    cx.update(|cx| {
        let state = view.read(cx);
        assert_eq!(state.page(), Page::Search);
        assert!(matches!(
            state.search_state(),
            SearchState::Ready { query, .. } if query == PALETTE_SEARCH_QUERY
        ));
    });
}
