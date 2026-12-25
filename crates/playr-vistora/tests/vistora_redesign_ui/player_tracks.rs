use std::path::{Path, PathBuf};

use gpui_kit::base::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    App, AppContext as _, ElementId, Entity, Pixels, Role, TestAppContext, Window, WindowHandle, px,
};
use playr_vistora::test_api::{PlayerMenu, VistoraView};

use super::{assert_active_menu, assert_no_osd};
use crate::player_fullscreen::{open_live_player_window_sized, show_full_chrome};
use crate::support::{assert_id_absent, assert_id_visible, element_bounds, element_label};

const TRACKS_PANEL_URL: &str = "https://example.com/player-tracks-panel.mp4";

fn assert_loop_marker_state(window: &Window, a: bool, b: bool, clear_enabled: bool, context: &str) {
    assert_eq!(
        window.find("player-loop-set-a").checked(),
        Some(a),
        "{context}: loop A state"
    );
    assert_eq!(
        window.find("player-loop-set-b").checked(),
        Some(b),
        "{context}: loop B state"
    );
    let clear_disabled = window.find("player-loop-clear").disabled();
    if clear_enabled {
        assert_ne!(clear_disabled, Some(true), "{context}: loop clear enabled");
    } else {
        assert_eq!(clear_disabled, Some(true), "{context}: loop clear disabled");
    }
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
    assert_active_menu(view, cx, Some(PlayerMenu::Options), "options panel opens");
    assert_player_menu_geometry(
        window,
        "player-options-panel",
        baseline_height,
        &format!("{title} options menu"),
    );
    for (id, reason) in [
        ("player-options-panel", "options panel opens"),
        ("player-options-close", "options menu close action"),
        ("player-loop-set-a", "loop A appears in options"),
        ("player-loop-set-b", "loop B appears in options"),
        ("player-loop-clear", "loop clear appears in options"),
    ] {
        assert_id_visible(window, id, reason);
    }
    assert_eq!(
        element_label(window, "player-options-close").as_deref(),
        Some("Close playback options")
    );
    for (id, reason) in [
        (
            "player-sub-offset-earlier",
            "subtitle controls moved to the tracks panel",
        ),
        (
            "player-sub-offset-later",
            "subtitle controls moved to the tracks panel",
        ),
        ("player-sub-size", "subtitle size moved to the tracks panel"),
        (
            "player-load-subtitle",
            "subtitle picker moved to the tracks panel",
        ),
        (
            "player-cycle-audio-track",
            "audio track moved to the tracks panel",
        ),
        ("player-tracks-panel", "tracks panel stays closed"),
    ] {
        assert_id_absent(window, id, reason);
    }
    assert_eq!(
        element_label(window, "player-loop-clear").as_deref(),
        Some("Clear loop")
    );
    assert_eq!(
        element_label(window, "player-loop-set-a").as_deref(),
        Some("Set loop A")
    );
    assert_eq!(
        element_label(window, "player-loop-set-b").as_deref(),
        Some("Set loop B")
    );
    assert_loop_marker_state(window, false, false, false, "options just opened");
    window.click("player-loop-set-a", cx);
    window.render_frame(cx);
    assert_eq!(
        view.read(cx).player_state().loop_a,
        Some(12.0),
        "options panel loop A marks the current position"
    );
    assert_loop_marker_state(window, true, false, true, "after setting A");
    assert_id_visible(
        window,
        "player-loop-status",
        "loop status reflects marker A",
    );
    let status = element_label(window, "player-loop-status").unwrap_or_default();
    assert!(
        status.contains("A 0:12"),
        "options panel loop status reflects marker A; got {status:?}"
    );
    let menu_height = element_bounds(window, "player-control-bar").size.height;
    assert!(
        menu_height <= baseline_height + px(18.),
        "{title}: loop status keeps the slim control bar height; baseline={baseline_height:?} menu={menu_height:?}"
    );
}

fn assert_menu_panel_identity(window: &Window, panel_id: &str, context: &str) {
    let title = match panel_id {
        "player-tracks-panel" => "Audio & subtitles",
        "player-options-panel" => "Playback options",
        "player-chapter-list" => "Chapters",
        other => panic!("unknown player menu panel id {other}"),
    };
    let snapshot = window.find(ElementId::from(panel_id.to_owned()));
    assert_eq!(
        snapshot.role(),
        Some(Role::Group),
        "{context}: {panel_id} exposes the menu-strip group"
    );
    assert_eq!(
        snapshot.label(),
        Some(title),
        "{context}: {panel_id} carries its visible title as the accessible name"
    );
}

fn assert_chapter_rail_single_row(window: &Window, context: &str) {
    let rail = element_bounds(window, "player-chapter-rail");
    assert!(
        rail.size.width > px(0.),
        "{context}: chapter rail keeps layout width; rail={rail:?}"
    );
    assert!(
        rail.size.height <= px(28.),
        "{context}: chapter rail stays one row without vertical growth; rail={rail:?}"
    );
}

pub(super) fn assert_player_menu_geometry(
    window: &Window,
    panel_id: &str,
    baseline_height: Pixels,
    context: &str,
) {
    let viewport = window.viewport_size();
    let panel = element_bounds(window, panel_id);
    let bar = element_bounds(window, "player-control-bar");
    let card = element_bounds(window, "player-control-pill");
    assert_menu_panel_identity(window, panel_id, context);
    assert_id_absent(
        window,
        "player-seek-bar",
        &format!("{context}: {panel_id} replaces the seek bar while open"),
    );
    let height_delta = bar.size.height - baseline_height;
    assert!(
        height_delta.abs() <= px(18.),
        "{context}: {panel_id} keeps the control bar near baseline; delta={height_delta:?} bar={bar:?} baseline={baseline_height:?}"
    );
    let width = panel.size.width.as_f32();
    assert!(
        width > 0. && width <= bar.size.width.as_f32(),
        "{context}: {panel_id} fits the control bar width; panel={panel:?} bar={bar:?}"
    );
    assert!(
        panel.size.height >= px(36.) && panel.size.height <= px(44.),
        "{context}: {panel_id} stays a compact one-row menu strip; panel={panel:?}"
    );
    if panel_id == "player-chapter-list" {
        assert_chapter_rail_single_row(window, context);
    }
    assert!(
        panel.left() >= card.left() - px(1.)
            && panel.right() <= card.right() + px(1.)
            && panel.top() >= card.top() - px(1.)
            && panel.bottom() <= card.bottom() + px(1.),
        "{context}: {panel_id} renders inside the control card; panel={panel:?} card={card:?}"
    );
    assert!(
        panel.left() >= bar.left() - px(1.)
            && panel.right() <= bar.right() + px(1.)
            && panel.top() >= bar.top() - px(1.)
            && panel.bottom() <= bar.bottom() + px(1.),
        "{context}: {panel_id} stays inside the control bar; panel={panel:?} bar={bar:?}"
    );
    assert!(
        panel.left() >= px(0.)
            && panel.right() <= viewport.width
            && panel.top() >= px(0.)
            && panel.bottom() <= viewport.height,
        "{context}: {panel_id} stays inside the viewport; panel={panel:?} viewport={viewport:?}"
    );
}

pub(super) fn assert_compact_menu_fits(window: &Window, panel_id: &str, context: &str) {
    let viewport = window.viewport_size();
    let panel = element_bounds(window, panel_id);
    let bar = element_bounds(window, "player-control-bar");
    let card = element_bounds(window, "player-control-pill");
    assert_menu_panel_identity(window, panel_id, context);
    assert_id_absent(
        window,
        "player-seek-bar",
        &format!("{context}: {panel_id} replaces the seek bar while open"),
    );
    assert!(
        panel.size.width > px(0.) && panel.size.width <= bar.size.width,
        "{context}: {panel_id} fits the narrow control bar; panel={panel:?} bar={bar:?}"
    );
    assert!(
        panel.size.height <= px(140.),
        "{context}: wrapped {panel_id} stays compact; panel={panel:?}"
    );
    if panel_id == "player-chapter-list" {
        assert_chapter_rail_single_row(window, context);
    }
    assert!(
        panel.left() >= card.left() - px(1.)
            && panel.right() <= card.right() + px(1.)
            && panel.top() >= card.top() - px(1.)
            && panel.bottom() <= card.bottom() + px(1.),
        "{context}: wrapped {panel_id} stays inside the control card; panel={panel:?} card={card:?}"
    );
    assert!(
        panel.left() >= px(0.)
            && panel.right() <= viewport.width
            && panel.top() >= px(0.)
            && panel.bottom() <= viewport.height,
        "{context}: wrapped {panel_id} stays inside the viewport; panel={panel:?} viewport={viewport:?}"
    );
    assert!(
        bar.left() >= px(0.)
            && bar.right() <= viewport.width
            && bar.bottom() <= viewport.height + px(1.),
        "{context}: narrow control bar stays inside the viewport; bar={bar:?} viewport={viewport:?}"
    );
}

pub(super) fn assert_compact_menus_fit(window: &mut Window, cx: &mut App, baseline_height: Pixels) {
    for (toggle, panel, close) in [
        (
            "player-toggle-tracks",
            "player-tracks-panel",
            "player-tracks-close",
        ),
        (
            "player-toggle-options",
            "player-options-panel",
            "player-options-close",
        ),
        (
            "player-toggle-chapters",
            "player-chapter-list",
            "player-chapters-close",
        ),
    ] {
        window.click(toggle, cx);
        window.render_frame(cx);
        assert_compact_menu_fits(window, panel, &format!("compact 390x844 {panel}"));
        window.click(close, cx);
        window.render_frame(cx);
        assert_id_absent(
            window,
            panel,
            &format!("compact {panel} closes via its close control"),
        );
        assert_id_visible(
            window,
            "player-seek-bar",
            &format!("compact {panel} close restores the seek bar"),
        );
        assert_eq!(
            element_bounds(window, "player-control-bar").size.height,
            baseline_height,
            "compact menu close restores the baseline control bar height"
        );
    }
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
    window.click("player-toggle-options", cx);
    window.render_frame(cx);
    assert_eq!(
        view.read(cx).player_state().active_menu,
        Some(PlayerMenu::Options),
        "{title}: options menu opens in fullscreen"
    );
    assert_id_visible(
        window,
        "player-options-panel",
        "options menu visible in fullscreen",
    );
    assert_id_absent(
        window,
        "player-seek-bar",
        "options menu replaces the seek bar in fullscreen",
    );
    window.press("escape", cx);
    window.render_frame(cx);
    assert_eq!(
        view.read(cx).player_state().active_menu,
        None,
        "{title}: Escape dismisses the open menu before leaving fullscreen"
    );
    assert_id_absent(
        window,
        "player-options-panel",
        "Escape hides the options menu in fullscreen",
    );
    assert_id_visible(
        window,
        "player-seek-bar",
        "Escape restores the seek bar in fullscreen",
    );
    assert!(
        view.read(cx).player_is_fullscreen(),
        "{title}: Escape with an open menu keeps fullscreen"
    );
    assert!(
        window.is_fullscreen(),
        "{title}: Escape with an open menu keeps OS fullscreen"
    );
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
    let state = view.read(cx).player_state().clone();
    assert_eq!(
        state.active_menu,
        Some(PlayerMenu::Tracks),
        "tracks panel opens"
    );
    assert_eq!(
        window.find("player-toggle-tracks").checked(),
        Some(true),
        "captions button reports the open panel"
    );
    for (id, reason) in [
        ("player-tracks-panel", "tracks panel visible"),
        ("player-tracks-close", "tracks menu close action"),
        (
            "player-load-subtitle",
            "subtitle file picker always available",
        ),
    ] {
        assert_id_visible(window, id, reason);
    }
    assert_eq!(
        element_label(window, "player-tracks-close").as_deref(),
        Some("Close audio & subtitles")
    );
    assert_player_menu_geometry(
        window,
        "player-tracks-panel",
        baseline_height,
        &format!("{title} tracks menu"),
    );
    assert_id_absent(window, "player-options-panel", "options panel hidden");
    assert_id_absent(
        window,
        "player-loop-set-a",
        "loop controls hidden while tracks open",
    );
    assert_tracks_subtitle_controls(window, view, cx);
    assert_tracks_audio_section(window, view, cx);

    window.click("player-toggle-tracks", cx);
    window.render_frame(cx);
    assert_eq!(
        view.read(cx).player_state().active_menu,
        None,
        "closed tracks panel clears the active menu"
    );
    assert_id_absent(window, "player-tracks-panel", "tracks panel closes");
    assert_id_visible(
        window,
        "player-seek-bar",
        "seek bar returns when the tracks panel closes",
    );
    assert_eq!(
        element_bounds(window, "player-control-bar").size.height,
        baseline_height,
        "closing the tracks panel restores the baseline control bar height"
    );
    assert_eq!(
        window.find("player-toggle-tracks").checked(),
        Some(false),
        "closed tracks panel clears the captions highlight"
    );
}

fn assert_tracks_subtitle_controls(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    for (id, reason) in [
        ("player-toggle-subtitles", "subtitle toggle in tracks panel"),
        (
            "player-sub-offset-earlier",
            "subtitle earlier control in tracks panel",
        ),
        (
            "player-sub-offset-later",
            "subtitle later control in tracks panel",
        ),
        ("player-sub-size", "subtitle size in tracks panel"),
    ] {
        assert_id_visible(window, id, reason);
    }
    assert_eq!(
        element_label(window, "player-toggle-subtitles").as_deref(),
        Some("Subtitles on")
    );
    assert_eq!(
        element_label(window, "player-sub-size").as_deref(),
        Some("Subtitle size")
    );
    assert_eq!(
        element_label(window, "player-load-subtitle").as_deref(),
        Some("Load subtitle file")
    );
    assert_eq!(
        window.find("player-toggle-subtitles").checked(),
        Some(true),
        "enabled subtitles show the subtitle toggle as on"
    );
    window.click("player-toggle-subtitles", cx);
    window.render_frame(cx);
    assert!(
        !view.read(cx).player_state().subtitles_enabled,
        "tracks panel subtitle toggle disables subtitles"
    );
    assert_eq!(
        element_label(window, "player-toggle-subtitles").as_deref(),
        Some("Subtitles off")
    );
    assert_eq!(
        window.find("player-toggle-subtitles").checked(),
        Some(false),
        "disabled subtitles show the subtitle toggle as off"
    );
    window.click("player-toggle-subtitles", cx);
    window.click("player-sub-offset-later", cx);
    window.click("player-sub-size", cx);
    window.render_frame(cx);
    let state = view.read(cx).player_state().clone();
    assert!(state.subtitles_enabled);
    assert_eq!(state.subtitle_offset_secs, 0.5);
    assert_eq!(state.subtitle_size_percent, 125);
    assert_eq!(
        window.find("player-toggle-subtitles").checked(),
        Some(true),
        "re-enabled subtitles show the subtitle toggle as on"
    );
}

fn assert_tracks_audio_section(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App) {
    assert_id_absent(
        window,
        "player-cycle-audio-track",
        "unknown audio track count shows no fake track control",
    );
    assert_id_visible(
        window,
        "player-audio-default",
        "single/unknown audio shows honest muted text",
    );
    assert_eq!(
        element_label(window, "player-audio-default").as_deref(),
        Some("Default audio track")
    );
    view.update(cx, |view, cx| {
        view.test_seed_live_player_audio_tracks(3, Some(0));
        cx.notify();
    });
    window.render_frame(cx);
    assert_id_visible(
        window,
        "player-cycle-audio-track",
        "multi-track audio exposes the cycle control",
    );
    assert_eq!(
        element_label(window, "player-cycle-audio-track").as_deref(),
        Some("Audio track")
    );
    window.click("player-cycle-audio-track", cx);
    window.render_frame(cx);
    assert_eq!(
        view.read(cx).player_state().audio_active,
        Some(1),
        "audio button cycles the active track"
    );
}

pub(super) fn tracks_panel_subtitle_load_flow(cx: &mut TestAppContext, state_root: &Path) {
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
    assert_loaded_subtitle_ui(cx, handle);
    assert_bad_subtitle_note(cx, handle, &view, &bad, &tracked);
    assert_picker_load(cx, handle, &view, &tracked, picked);
    cx.update_window(handle.into(), |_, window, cx| {
        assert_escape_dismisses_menu_before_fullscreen(window, &view, cx, "tracks panel flow");
    })
    .expect("escape menu fullscreen flow failed");
}

fn assert_tracks_panel_empty(
    cx: &mut TestAppContext,
    handle: WindowHandle<Root>,
    view: &Entity<VistoraView>,
) {
    cx.update_window(handle.into(), |_, window, cx| {
        show_full_chrome(window, view, cx, (1., 1.), "tracks panel");
        let baseline_height = element_bounds(window, "player-control-bar").size.height;
        window.click("player-toggle-tracks", cx);
        window.render_frame(cx);
        assert_id_visible(window, "player-tracks-panel", "tracks panel opens");
        assert_player_menu_geometry(
            window,
            "player-tracks-panel",
            baseline_height,
            "tracks panel empty state",
        );
        assert_id_absent(
            window,
            "player-toggle-subtitles",
            "no subtitle toggle without an available track",
        );
        assert_id_absent(
            window,
            "player-sub-offset-earlier",
            "no subtitle offset without an available track",
        );
        assert_id_visible(
            window,
            "player-subtitles-unavailable",
            "tracks panel states missing subtitles honestly",
        );
        assert_eq!(
            element_label(window, "player-subtitles-unavailable").as_deref(),
            Some("No subtitles for this video.")
        );
        assert_id_visible(
            window,
            "player-load-subtitle",
            "subtitle picker is always available",
        );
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
        let state = view.player_state();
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

fn assert_loaded_subtitle_ui(cx: &mut TestAppContext, handle: WindowHandle<Root>) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_visible(
            window,
            "player-toggle-subtitles",
            "subtitle toggle appears after loading",
        );
        assert_eq!(
            element_label(window, "player-toggle-subtitles").as_deref(),
            Some("Subtitles on")
        );
        assert_eq!(
            window.find("player-toggle-subtitles").checked(),
            Some(true),
            "loaded subtitle track enables the subtitle toggle"
        );
        assert_id_absent(
            window,
            "player-subtitles-unavailable",
            "missing-subtitle notice disappears after loading",
        );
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
        let note = view
            .player_state()
            .subtitle_note
            .as_deref()
            .expect("invalid subtitle sets an error note");
        assert!(note.contains("Couldn’t load subtitle"), "{note}");
        assert!(
            view.player_state().subtitle_available,
            "failed load keeps the previous working subtitle"
        );
        assert_eq!(
            view.test_tracked_player_subtitle_path(),
            Some(tracked),
            "failed load keeps the previous tracked temp"
        );
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_id_visible(
            window,
            "player-subtitle-note",
            "error note renders in the player card",
        );
        let note = element_label(window, "player-subtitle-note").unwrap_or_default();
        assert!(note.contains("Couldn’t load subtitle"), "{note}");
        assert_id_absent(
            window,
            "player-seek-bar",
            "tracks strip still replaces the seek bar while the error note shows",
        );
        let card = element_bounds(window, "player-control-pill");
        let panel = element_bounds(window, "player-tracks-panel");
        let note_bounds = element_bounds(window, "player-subtitle-note");
        assert!(
            panel.size.height <= px(140.),
            "error note keeps the tracks panel compact; panel={panel:?}"
        );
        assert!(
            note_bounds.left() >= card.left() - px(1.)
                && note_bounds.right() <= card.right() + px(1.)
                && note_bounds.top() >= card.top() - px(1.)
                && note_bounds.bottom() <= card.bottom() + px(1.),
            "subtitle error note stays inside the control card; note={note_bounds:?} card={card:?}"
        );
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
    open_subtitle_picker(cx, handle);
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    cx.update(|cx| {
        let view = view.read(cx);
        let note = view
            .player_state()
            .subtitle_note
            .as_deref()
            .unwrap_or_default();
        assert!(
            note.contains("Couldn’t load subtitle"),
            "cancelled picker keeps the existing note: {note:?}"
        );
        assert_eq!(
            view.test_tracked_player_subtitle_path(),
            Some(tracked),
            "cancelled picker keeps the tracked subtitle"
        );
    });
    open_subtitle_picker(cx, handle);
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
        let state = view.player_state();
        assert_eq!(state.subtitle_note, None, "picked subtitle clears the note");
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
    });
}

fn open_subtitle_picker(cx: &mut TestAppContext, handle: WindowHandle<Root>) {
    cx.update_window(handle.into(), |_, window, cx| {
        window.click("player-load-subtitle", cx);
        window.render_frame(cx);
    })
    .expect("open subtitle picker failed");
    assert!(
        cx.did_prompt_for_paths(),
        "picker command opens the path prompt"
    );
}
