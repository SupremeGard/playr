use std::path::{Path, PathBuf};

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{App, AppContext as _, Entity, Pixels, TestAppContext, Window, WindowHandle, px};
use serde_json::Value;
use vistora::test_api::{PlayerMenu, VistoraView};

use super::assert_no_osd;
use crate::harness::fixture::Fixture;
use crate::harness::support::{assert_id_visible, element_bounds, element_label};
use crate::player::player_fullscreen::{open_live_player_window_sized, show_full_chrome};

const TRACKS_PANEL_URL: &str = "https://example.com/player-tracks-panel.mp4";

pub(super) fn menu_script(view: &VistoraView) -> Option<String> {
    view.test_last_player_menu_script()
}

pub(super) fn menu_payload(view: &VistoraView, context: &str) -> Value {
    let script = menu_script(view).unwrap_or_else(|| panic!("{context}: no menu script sent"));
    let json = script
        .strip_prefix("window.__vistora?.setMenu(")
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or_else(|| panic!("{context}: unexpected menu script {script}"));
    assert_ne!(json, "null", "{context}: menu is closed");
    serde_json::from_str(json)
        .unwrap_or_else(|error| panic!("{context}: menu JSON {json}: {error}"))
}

pub(super) fn assert_menu_closed_payload(view: &Entity<VistoraView>, cx: &App, context: &str) {
    assert_eq!(
        menu_script(view.read(cx)),
        Some("window.__vistora?.setMenu(null)".to_string()),
        "{context}: closing sends setMenu(null)"
    );
}

pub(super) fn deliver_menu_action(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    action: &str,
) {
    let session = view.read(cx).test_embedded_session_generation();
    view.update(cx, |view, cx| {
        view.test_deliver_polled_menu_action_for_session(session, action, window, cx);
    });
    window.render_frame(cx);
}

pub(super) fn assert_menu_open(
    window: &Window,
    view: &Entity<VistoraView>,
    cx: &App,
    menu: PlayerMenu,
    context: &str,
) -> Value {
    let trigger_id = match menu {
        PlayerMenu::Tracks => "player-toggle-tracks",
        PlayerMenu::Options => "player-toggle-options",
        PlayerMenu::Chapters => "player-toggle-chapters",
        PlayerMenu::Video => "player-toggle-video",
        PlayerMenu::AudioEffects => "player-toggle-audio-effects",
        PlayerMenu::Info => "player-toggle-info",
        PlayerMenu::Bookmarks => "player-toggle-bookmarks",
    };
    assert_eq!(
        view.read(cx).player_state().active_menu,
        Some(menu),
        "{context}: active menu"
    );
    assert_eq!(
        window.find(trigger_id).checked(),
        Some(true),
        "{context}: trigger stays highlighted"
    );
    let payload = menu_payload(view.read(cx), context);
    let kind = match menu {
        PlayerMenu::Tracks => "tracks",
        PlayerMenu::Options => "options",
        PlayerMenu::Chapters => "chapters",
        PlayerMenu::Video => "video",
        PlayerMenu::AudioEffects => "audio_effects",
        PlayerMenu::Info => "info",
        PlayerMenu::Bookmarks => "bookmarks",
    };
    assert_eq!(payload["kind"], kind, "{context}: payload kind");
    assert_eq!(
        payload["can_embed"],
        Value::Bool(true),
        "{context}: embeddable payload"
    );
    assert!(
        payload.get("position").is_none() && payload.get("position_secs").is_none(),
        "{context}: position is never sent in the menu payload"
    );
    payload
}

pub(super) fn assert_menu_closed(
    window: &Window,
    view: &Entity<VistoraView>,
    cx: &App,
    trigger_id: &'static str,
    context: &str,
) {
    assert_eq!(
        view.read(cx).player_state().active_menu,
        None,
        "{context}: active menu cleared"
    );
    assert_eq!(
        window.find(trigger_id).checked(),
        Some(false),
        "{context}: trigger highlight cleared"
    );
    assert_menu_closed_payload(view, cx, context);
}

fn assert_control_bar_unchanged(window: &Window, baseline_height: Pixels, context: &str) {
    assert_id_visible(
        window,
        "player-seek-bar",
        &format!("{context}: seek bar stays in the control bar"),
    );
    assert_eq!(
        element_bounds(window, "player-control-bar").size.height,
        baseline_height,
        "{context}: control bar height stays at baseline"
    );
    let card = element_bounds(window, "player-control-pill");
    let bar = element_bounds(window, "player-control-bar");
    assert!(
        card.top() >= bar.top() && card.bottom() <= bar.bottom(),
        "{context}: no menu strip replaces the card content; card={card:?} bar={bar:?}"
    );
}

pub(super) fn assert_options_open(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    baseline_height: Pixels,
    title: &str,
) {
    window.click("player-toggle-options", cx);
    window.render_frame(cx);
    let payload = assert_menu_open(
        window,
        view,
        cx,
        PlayerMenu::Options,
        &format!("{title} options"),
    );
    assert_eq!(payload["loop_a"], Value::Null);
    assert_eq!(payload["loop_b"], Value::Null);
    assert_eq!(payload["loop_status"], Value::Null);
    assert_eq!(
        element_label(window, "player-toggle-options").as_deref(),
        Some("Playback options")
    );
    assert_control_bar_unchanged(window, baseline_height, &format!("{title} options open"));
    assert_no_osd(window);

    deliver_menu_action(window, view, cx, "loop_set_a");
    let state = view.read(cx).player_state().clone();
    assert_eq!(state.loop_a, Some(12.0), "options loop A marks position");
    let payload = menu_payload(view.read(cx), "after loop set A");
    assert_eq!(payload["loop_a"].as_f64(), Some(12.0));
    assert_eq!(payload["loop_a_label"].as_str(), Some("0:12"));
    assert_eq!(payload["loop_status"].as_str(), Some("A 0:12 · B unset"));

    deliver_menu_action(window, view, cx, "chapter:30");
    assert_eq!(
        view.read(cx).player_state().position_secs,
        30.0,
        "polled chapter action seeks the player"
    );
    deliver_menu_action(window, view, cx, "loop_set_b");
    let state = view.read(cx).player_state().clone();
    assert_eq!(state.loop_b, Some(30.0), "options loop B marks position");
    assert_eq!(
        state.active_menu,
        Some(PlayerMenu::Options),
        "chapter seek keeps the options menu open"
    );
    let payload = menu_payload(view.read(cx), "after loop set B");
    assert_eq!(payload["loop_b"].as_f64(), Some(30.0));
    assert_eq!(payload["loop_b_label"].as_str(), Some("0:30"));
    assert_eq!(payload["loop_status"].as_str(), Some("Loop A–B 0:12–0:30"));
    assert_control_bar_unchanged(window, baseline_height, &format!("{title} loop set"));

    deliver_menu_action(window, view, cx, "loop_clear");
    let state = view.read(cx).player_state().clone();
    assert_eq!(state.loop_a, None, "clear loop clears A");
    assert_eq!(state.loop_b, None, "clear loop clears B");
    let payload = menu_payload(view.read(cx), "after loop clear");
    assert_eq!(payload["loop_a"], Value::Null);
    assert_eq!(payload["loop_b"], Value::Null);
    assert_eq!(payload["loop_status"], Value::Null);
    assert_eq!(state.active_menu, Some(PlayerMenu::Options));
    assert_no_osd(window);
}

pub(super) fn assert_tracks_panel(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    baseline_height: Pixels,
    title: &str,
) {
    window.click("player-toggle-tracks", cx);
    window.render_frame(cx);
    let payload = assert_menu_open(
        window,
        view,
        cx,
        PlayerMenu::Tracks,
        &format!("{title} tracks"),
    );
    assert_eq!(
        payload["audio_label"],
        Value::Null,
        "unknown audio count reports the default track"
    );
    assert_eq!(payload["subtitle_available"], true);
    assert_eq!(payload["subtitle_note"], Value::Null);
    assert_eq!(
        payload["chapters"].as_array().map(Vec::len),
        Some(0),
        "tracks payload omits chapter rows"
    );
    assert_control_bar_unchanged(window, baseline_height, &format!("{title} tracks open"));
    assert_no_osd(window);

    assert_tracks_audio_section(window, view, cx);
    assert_tracks_subtitle_controls(window, view, cx);

    window.click("player-toggle-tracks", cx);
    window.render_frame(cx);
    assert_menu_closed(
        window,
        view,
        cx,
        "player-toggle-tracks",
        &format!("{title} tracks close"),
    );
    assert_control_bar_unchanged(window, baseline_height, &format!("{title} tracks closed"));
}

fn assert_tracks_audio_section(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    view.update(cx, |view, cx| {
        view.test_seed_live_player_audio_tracks(3, Some(0), cx);
        cx.notify();
    });
    window.render_frame(cx);
    let payload = menu_payload(view.read(cx), "after seeding audio tracks");
    assert_eq!(payload["audio_track_count"], 3);
    assert_eq!(payload["audio_active"], 0);
    assert_eq!(payload["audio_label"].as_str(), Some("1/3"));

    deliver_menu_action(window, view, cx, "cycle_audio_track");
    assert_eq!(
        view.read(cx).player_state().audio_active,
        Some(1),
        "polled cycle audio action advances the active track"
    );
    let payload = menu_payload(view.read(cx), "after cycling audio");
    assert_eq!(payload["audio_active"], 1);
    assert_eq!(payload["audio_label"].as_str(), Some("2/3"));
}

fn assert_tracks_subtitle_controls(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    let payload = menu_payload(view.read(cx), "tracks subtitle state");
    assert_eq!(payload["subtitles_enabled"], true);
    assert_eq!(payload["subtitle_offset_label"].as_str(), Some("0.0s"));
    assert_eq!(payload["subtitle_size_label"].as_str(), Some("100%"));

    deliver_menu_action(window, view, cx, "toggle_subtitles");
    assert!(
        !view.read(cx).player_state().subtitles_enabled,
        "tracks subtitle toggle disables subtitles"
    );
    let payload = menu_payload(view.read(cx), "subtitles disabled");
    assert_eq!(payload["subtitles_enabled"], false);
    assert_eq!(
        payload["subtitle_offset_earlier_disabled"],
        Value::Bool(true)
    );
    assert_eq!(payload["subtitle_offset_later_disabled"], Value::Bool(true));

    deliver_menu_action(window, view, cx, "toggle_subtitles");
    deliver_menu_action(window, view, cx, "sub_offset_later");
    deliver_menu_action(window, view, cx, "cycle_subtitle_size");
    let state = view.read(cx).player_state().clone();
    assert!(state.subtitles_enabled);
    assert_eq!(state.subtitle_offset_secs, 0.1);
    assert_eq!(state.subtitle_size_percent, 125);
    let payload = menu_payload(view.read(cx), "subtitle controls updated");
    assert_eq!(payload["subtitle_offset_secs"].as_f64(), Some(0.1));
    assert_eq!(payload["subtitle_offset_label"].as_str(), Some("+0.1s"));
    assert_eq!(payload["subtitle_size_percent"], 125);
    assert_eq!(payload["subtitle_size_label"].as_str(), Some("125%"));

    deliver_menu_action(window, view, cx, "sub_offset_earlier");
    assert_eq!(view.read(cx).player_state().subtitle_offset_secs, 0.0);
    let payload = menu_payload(view.read(cx), "subtitle offset reset");
    assert_eq!(payload["subtitle_offset_label"].as_str(), Some("0.0s"));
}

pub(super) fn assert_chapters_menu_open(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    baseline_height: Pixels,
    title: &str,
) -> Value {
    window.click("player-toggle-chapters", cx);
    window.render_frame(cx);
    let payload = assert_menu_open(
        window,
        view,
        cx,
        PlayerMenu::Chapters,
        &format!("{title} chapters"),
    );
    let chapters = payload["chapters"]
        .as_array()
        .unwrap_or_else(|| panic!("{title}: chapters array missing: {payload}"));
    assert_eq!(chapters.len(), 2, "{title}: two probed chapters");
    assert_eq!(chapters[0]["start_secs"].as_f64(), Some(0.0));
    assert_eq!(chapters[0]["title"].as_str(), Some("Opening"));
    assert_eq!(chapters[1]["start_secs"].as_f64(), Some(300.0));
    assert_eq!(chapters[1]["title"].as_str(), Some("Part Two"));
    assert_eq!(payload["current_chapter"], 0);
    assert_control_bar_unchanged(window, baseline_height, &format!("{title} chapters open"));
    assert_no_osd(window);
    payload
}

pub(super) fn assert_chapter_navigation(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
) {
    let before = menu_payload(view.read(cx), "before chapter seek");
    deliver_menu_action(window, view, cx, "chapter:300");
    let state = view.read(cx).player_state().clone();
    assert_eq!(
        state.position_secs, 300.0,
        "chapter click seeks to its start"
    );
    assert_eq!(
        state.active_menu,
        Some(PlayerMenu::Chapters),
        "chapter seek keeps the chapters menu open"
    );
    let after = menu_payload(view.read(cx), "after chapter seek");
    assert_eq!(
        after["current_chapter"], 1,
        "current chapter highlight advances with the new position"
    );
    assert_eq!(after["chapters"], before["chapters"]);
    assert_eq!(after["kind"], "chapters");
    deliver_menu_action(window, view, cx, "chapter:not-a-number");
    assert_eq!(
        view.read(cx).player_state().position_secs,
        300.0,
        "malformed chapter action is ignored"
    );
}

pub(super) fn assert_menu_switching(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    baseline_height: Pixels,
    title: &str,
) {
    window.click("player-toggle-tracks", cx);
    window.render_frame(cx);
    assert_menu_open(
        window,
        view,
        cx,
        PlayerMenu::Tracks,
        &format!("{title} tracks from chapters"),
    );
    assert_eq!(window.find("player-toggle-chapters").checked(), Some(false));
    assert_control_bar_unchanged(window, baseline_height, &format!("{title} tracks switch"));

    window.click("player-toggle-chapters", cx);
    window.render_frame(cx);
    assert_menu_open(
        window,
        view,
        cx,
        PlayerMenu::Chapters,
        &format!("{title} chapters reopen"),
    );
    assert_eq!(window.find("player-toggle-tracks").checked(), Some(false));
    assert_control_bar_unchanged(window, baseline_height, &format!("{title} chapters switch"));

    window.click("player-toggle-options", cx);
    window.render_frame(cx);
    assert_menu_open(
        window,
        view,
        cx,
        PlayerMenu::Options,
        &format!("{title} options reopen"),
    );
    assert_eq!(window.find("player-toggle-chapters").checked(), Some(false));
    assert_control_bar_unchanged(window, baseline_height, &format!("{title} options switch"));

    window.click("player-toggle-options", cx);
    window.render_frame(cx);
    assert_menu_closed(
        window,
        view,
        cx,
        "player-toggle-options",
        &format!("{title} options close"),
    );
    assert_control_bar_unchanged(window, baseline_height, &format!("{title} options closed"));
}

pub(super) fn assert_menu_dismissal(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    title: &str,
) {
    window.click("player-toggle-tracks", cx);
    window.render_frame(cx);
    assert_menu_open(
        window,
        view,
        cx,
        PlayerMenu::Tracks,
        &format!("{title} tracks before polled close"),
    );
    deliver_menu_action(window, view, cx, "close");
    assert_menu_closed(
        window,
        view,
        cx,
        "player-toggle-tracks",
        &format!("{title} polled close closes tracks"),
    );
    assert_id_visible(window, "player-seek-bar", "polled close keeps the seek bar");

    window.click("player-toggle-options", cx);
    window.render_frame(cx);
    assert_menu_open(
        window,
        view,
        cx,
        PlayerMenu::Options,
        &format!("{title} options before toggle close"),
    );
    window.click("player-toggle-options", cx);
    window.render_frame(cx);
    assert_menu_closed(
        window,
        view,
        cx,
        "player-toggle-options",
        &format!("{title} options toggle close"),
    );
    assert_id_visible(window, "player-seek-bar", "toggle close keeps the seek bar");

    window.click("player-toggle-chapters", cx);
    window.render_frame(cx);
    assert_menu_open(
        window,
        view,
        cx,
        PlayerMenu::Chapters,
        &format!("{title} chapters before polled close"),
    );
    deliver_menu_action(window, view, cx, "close");
    assert_menu_closed(
        window,
        view,
        cx,
        "player-toggle-chapters",
        &format!("{title} chapters polled close"),
    );
    assert_id_visible(
        window,
        "player-seek-bar",
        "chapters polled close keeps the seek bar",
    );
}

pub(super) fn assert_escape_dismisses_menu_before_fullscreen(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    title: &str,
) {
    window.press("f", cx);
    window.render_frame(cx);
    assert!(
        view.read(cx).player_is_fullscreen(),
        "{title}: f enters fullscreen before the Escape precedence check"
    );
    assert!(
        window.is_fullscreen(),
        "{title}: OS fullscreen active before the Escape precedence check"
    );
    let baseline_height = element_bounds(window, "player-control-bar").size.height;
    window.click("player-toggle-options", cx);
    window.render_frame(cx);
    assert_menu_open(
        window,
        view,
        cx,
        PlayerMenu::Options,
        &format!("{title} options in fullscreen"),
    );
    assert_control_bar_unchanged(window, baseline_height, &format!("{title} fullscreen menu"));
    window.press("escape", cx);
    window.render_frame(cx);
    assert_menu_closed(
        window,
        view,
        cx,
        "player-toggle-options",
        &format!("{title} Escape keeps fullscreen"),
    );
    assert!(
        view.read(cx).player_is_fullscreen(),
        "{title}: Escape with an open menu keeps fullscreen"
    );
    assert!(
        window.is_fullscreen(),
        "{title}: Escape with an open menu keeps OS fullscreen"
    );
    assert_id_visible(
        window,
        "player-seek-bar",
        &format!("{title}: seek bar stays visible after Escape closes the menu"),
    );
}

pub(super) fn assert_compact_menus_fit(
    window: &mut Window,
    view: &Entity<VistoraView>,
    cx: &mut App,
    baseline_height: Pixels,
) {
    for (toggle, menu, kind) in [
        ("player-toggle-tracks", PlayerMenu::Tracks, "tracks"),
        ("player-toggle-options", PlayerMenu::Options, "options"),
        ("player-toggle-chapters", PlayerMenu::Chapters, "chapters"),
    ] {
        window.click(toggle, cx);
        window.render_frame(cx);
        let payload = assert_menu_open(window, view, cx, menu, &format!("compact 390x844 {kind}"));
        assert_eq!(payload["kind"], kind);
        assert_control_bar_unchanged(
            window,
            baseline_height,
            &format!("compact 390x844 {kind} open"),
        );
        window.click(toggle, cx);
        window.render_frame(cx);
        assert_menu_closed(
            window,
            view,
            cx,
            toggle,
            &format!("compact 390x844 {kind} closed"),
        );
        assert_control_bar_unchanged(
            window,
            baseline_height,
            &format!("compact 390x844 {kind} closed"),
        );
        assert_no_osd(window);
    }
}

#[gpui_kit::test]
fn tracks_panel_subtitle_load_flow(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.shell();
    let state_root = fixture.state();
    let (handle, view) = open_live_player_window_sized(
        cx,
        state_root,
        (1280., 800.),
        TRACKS_PANEL_URL,
        "Tracks Panel",
    );
    let dir = tempfile::tempdir().expect("subtitle tempdir");
    let good = dir.path().join("movie.en.srt");
    std::fs::write(&good, "1\n00:00:01,000 --> 00:00:02,000\nHello\n")
        .expect("write good subtitle");
    let bad = dir.path().join("broken.srt");
    std::fs::write(&bad, "not a subtitle\n").expect("write bad subtitle");
    let picked = dir.path().join("picked.fr.srt");
    std::fs::write(&picked, "1\n00:00:03,000 --> 00:00:04,000\nBonjour\n")
        .expect("write picked subtitle");

    assert_tracks_panel_empty(cx, handle, &view);
    let tracked = load_good_subtitle_directly(cx, &view, &good);
    assert_loaded_subtitle_ui(cx, handle, &view);
    assert_bad_subtitle_note(cx, handle, &view, &bad, &tracked);
    assert_picker_load(cx, handle, &view, &tracked, picked);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).player_state().active_menu,
            Some(PlayerMenu::Tracks),
            "tracks menu is open before Back"
        );
        window.click("player-back", cx);
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).player_state().active_menu,
            None,
            "leaving the Player resets the active menu"
        );
        assert_menu_closed_payload(&view, cx, "leaving the Player sends setMenu(null)");
    })
    .expect("leaving the player menu reset failed");
}

fn assert_tracks_panel_empty(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        show_full_chrome(window, view, cx, (1., 1.), "tracks panel");
        let baseline_height = element_bounds(window, "player-control-bar").size.height;
        assert_eq!(
            baseline_height,
            px(112.0),
            "tracks panel flow starts at the 112px control bar baseline"
        );
        window.click("player-toggle-tracks", cx);
        window.render_frame(cx);
        let payload = assert_menu_open(
            window,
            view,
            cx,
            PlayerMenu::Tracks,
            "tracks panel empty state",
        );
        assert_eq!(payload["subtitle_available"], false);
        assert_eq!(payload["audio_label"], Value::Null);
        assert_eq!(payload["subtitle_note"], Value::Null);
        assert_control_bar_unchanged(window, baseline_height, "tracks empty state");
        assert_no_osd(window);
    })
    .expect("open tracks panel failed");
}

fn load_good_subtitle_directly(
    cx: &mut TestAppContext,
    view: &Entity<VistoraView>,
    good: &Path,
) -> PathBuf {
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.test_load_player_subtitle_file(good, cx);
        });
    });
    cx.update(|cx| {
        let view = view.read(cx);
        let state = view.player_state().clone();
        assert!(
            state.subtitle_available,
            "loading a subtitle marks a track available"
        );
        assert!(
            state.subtitles_enabled,
            "loading a subtitle enables subtitles"
        );
        assert_eq!(state.subtitle_note, None, "loading clears any note");
        let (url, enabled) = view
            .test_last_player_subtitle_source()
            .expect("subtitle load updates the player backend");
        assert!(enabled, "subtitle load enables the bridge track");
        let url = url.expect("subtitle load sends a subtitle URL");
        assert!(
            url.starts_with("file://"),
            "subtitle source is a file URL: {url}"
        );
        let payload = menu_payload(view, "after loading subtitle");
        assert_eq!(payload["kind"], "tracks");
        assert_eq!(payload["subtitle_available"], true);
        assert_eq!(payload["subtitles_enabled"], true);
        assert_eq!(payload["subtitle_note"], Value::Null);
        let tracked = view
            .test_tracked_player_subtitle_path()
            .expect("subtitle temp is tracked")
            .to_path_buf();
        let name = tracked
            .file_name()
            .and_then(|name| name.to_str())
            .expect("temp subtitle name");
        assert!(
            url.ends_with(name),
            "bridge URL points at the tracked temp {name}: {url}"
        );
        assert_eq!(
            std::fs::read_to_string(&tracked).expect("read materialized subtitle"),
            "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHello\n"
        );
        tracked
    })
}

fn assert_loaded_subtitle_ui(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let payload = menu_payload(view.read(cx), "loaded subtitle tracks payload");
        assert_eq!(payload["subtitle_available"], true);
        assert_eq!(payload["subtitles_enabled"], true);
        assert_eq!(payload["subtitle_note"], Value::Null);
        assert_eq!(
            view.read(cx).player_state().active_menu,
            Some(PlayerMenu::Tracks),
            "subtitle load keeps the tracks menu open"
        );
        assert_control_bar_unchanged(window, px(112.0), "loaded subtitle");
        assert_no_osd(window);
    })
    .expect("render loaded subtitle state failed");
}

fn assert_bad_subtitle_note(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    view: &Entity<VistoraView>,
    bad: &Path,
    tracked: &Path,
) {
    cx.update(|cx| {
        view.update(cx, |view, cx| {
            view.test_load_player_subtitle_file(bad, cx);
        });
    });
    cx.update(|cx| {
        let view = view.read(cx);
        let state = view.player_state().clone();
        let note = state
            .subtitle_note
            .as_deref()
            .expect("invalid subtitle sets an error note");
        assert!(note.contains("Couldn’t load subtitle"), "{note}");
        assert!(
            state.subtitle_available,
            "failed load keeps the previous working subtitle"
        );
        assert_eq!(
            view.test_tracked_player_subtitle_path(),
            Some(tracked),
            "failed load keeps the previous tracked temp"
        );
        let payload = menu_payload(view, "bad subtitle note payload");
        let payload_note = payload["subtitle_note"]
            .as_str()
            .expect("payload carries the subtitle note");
        assert!(
            payload_note.contains("Couldn’t load subtitle"),
            "{payload_note}"
        );
        assert_eq!(payload["subtitle_available"], true);
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            view.read(cx).player_state().active_menu,
            Some(PlayerMenu::Tracks),
            "subtitle note keeps the tracks menu open"
        );
        assert_control_bar_unchanged(window, px(112.0), "bad subtitle note");
    })
    .expect("render subtitle error note failed");
}

fn assert_picker_load(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    view: &Entity<VistoraView>,
    tracked: &Path,
    picked: PathBuf,
) {
    open_subtitle_picker(cx, handle, view);
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    cx.update(|cx| {
        let view = view.read(cx);
        let state = view.player_state().clone();
        let note = state.subtitle_note.as_deref().unwrap_or_default();
        assert!(
            note.contains("Couldn’t load subtitle"),
            "cancelled picker keeps the existing note: {note:?}"
        );
        assert_eq!(
            view.test_tracked_player_subtitle_path(),
            Some(tracked),
            "cancelled picker keeps the tracked subtitle"
        );
        let payload = menu_payload(view, "cancelled picker payload");
        assert_eq!(payload["subtitle_note"].as_str(), Some(note));
    });
    open_subtitle_picker(cx, handle, view);
    cx.simulate_path_prompt_response(move |options| {
        assert!(options.files);
        assert!(!options.directories);
        assert!(!options.multiple);
        assert_eq!(options.prompt.as_deref(), Some("Load subtitle"));
        Some(vec![picked])
    });
    cx.run_until_parked();
    cx.update(|cx| {
        let view = view.read(cx);
        let state = view.player_state().clone();
        assert_eq!(state.subtitle_note, None, "picked subtitle clears the note");
        assert_eq!(state.active_menu, Some(PlayerMenu::Tracks));
        let (url, enabled) = view
            .test_last_player_subtitle_source()
            .expect("picked subtitle updates the backend");
        assert!(enabled);
        assert!(url.is_some());
        assert_ne!(
            view.test_tracked_player_subtitle_path(),
            Some(tracked),
            "picked subtitle replaces the tracked temp"
        );
        let new_tracked = view
            .test_tracked_player_subtitle_path()
            .expect("picked subtitle temp tracked");
        assert!(new_tracked.starts_with(std::env::temp_dir()));
        let payload = menu_payload(view, "picked subtitle payload");
        assert_eq!(payload["subtitle_note"], Value::Null);
        assert_eq!(payload["subtitle_available"], true);
        assert_eq!(payload["subtitles_enabled"], true);
    });
}

fn open_subtitle_picker(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        deliver_menu_action(window, view, cx, "load_subtitle");
    })
    .expect("open subtitle picker failed");
    assert!(
        cx.did_prompt_for_paths(),
        "load_subtitle IPC opens the path prompt"
    );
}
