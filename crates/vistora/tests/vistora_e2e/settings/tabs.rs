use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{AppContext as _, ElementId, Role, TestAppContext, Window};

use crate::harness::fixture::Fixture;
use crate::harness::support::select_all_shortcut;
use crate::harness::ui_helpers::{
    input_value, open_settings_from_menu, open_shell_window, scroll_until_visible,
    text_input_with_value,
};

use super::click_settings_tab;

fn assert_visible_id(window: &Window, id: &'static str, message: &str) {
    let snapshot = window
        .try_find(id)
        .unwrap_or_else(|| panic!("{message}: missing {id}"));
    assert!(
        snapshot.bounds().size.width > gpui_kit::px(0.)
            && snapshot.bounds().size.height > gpui_kit::px(0.),
        "{message}: {id} must be laid out"
    );
}

fn assert_absent_id(window: &Window, id: &'static str, message: &str) {
    assert!(
        window.try_find(id).is_none(),
        "{message}: {id} must not render"
    );
}

fn assert_selected_tab(window: &Window, selected: &str, all: &[&str]) {
    for label in all {
        let snapshot = window.find_by_label(label);
        assert_eq!(snapshot.role(), Some(Role::Tab), "{label} has tab role");
        assert_eq!(
            snapshot.selected(),
            Some(*label == selected),
            "{label} selected state with {selected} active"
        );
    }
}

const TAB_LABELS: &[&str] = &[
    "General",
    "Playback",
    "Subtitles",
    "Network & Safety",
    "Profiles",
    "Storage",
    "Shortcuts",
    "Diagnostics",
];

#[gpui_kit::test]
fn settings_tabs_show_one_group_at_a_time(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx);
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_settings_from_menu(window, &view, cx);
        window.render_frame(cx);
        assert_background_heading_and_save_visible(window);
        assert_selected_tab(window, "General", TAB_LABELS);
        assert_visible_id(window, "settings-quality", "General overview");
        assert_visible_id(window, "settings-text-scale", "General accessibility");
        assert_visible_id(window, "settings-row-library-folders", "General library");
        assert_visible_id(window, "settings-row-tmdb-key", "General discovery");
        assert_absent_id(window, "settings-playback", "General hides Playback");
        assert_absent_id(
            window,
            "settings-allow-torrents-without-vpn",
            "General hides Network & Safety",
        );
        assert_absent_id(window, "profile-new-slug", "General hides Profiles");

        click_settings_tab(window, cx, "Playback");
        assert_selected_tab(window, "Playback", TAB_LABELS);
        assert_visible_id(window, "settings-playback", "Playback tab");
        assert_visible_id(window, "settings-audio-output-device", "Playback audio");
        assert_visible_id(window, "settings-capture-format", "Playback capture");
        assert_absent_id(window, "settings-quality", "Playback hides General");

        click_settings_tab(window, cx, "Subtitles");
        assert_selected_tab(window, "Subtitles", TAB_LABELS);
        assert_visible_id(window, "settings-subtitle-size", "Subtitles tab");
        assert_visible_id(window, "settings-subtitle-text-color", "Subtitle style");
        assert_absent_id(window, "settings-playback", "Subtitles hides Playback");

        click_settings_tab(window, cx, "Network & Safety");
        assert_selected_tab(window, "Network & Safety", TAB_LABELS);
        assert_visible_id(
            window,
            "settings-allow-torrents-without-vpn",
            "Network & Safety tab",
        );
        assert_visible_id(window, "settings-torrent-discovery", "Network discovery");
        assert_absent_id(window, "settings-subtitle-size", "Network hides Subtitles");

        click_settings_tab(window, cx, "Profiles");
        assert_selected_tab(window, "Profiles", TAB_LABELS);
        assert_visible_id(window, "profile-new-slug", "Profiles tab");
        assert_visible_id(window, "profile-create", "Profiles creation");
        assert_absent_id(
            window,
            "settings-allow-torrents-without-vpn",
            "Profiles hides Network & Safety",
        );

        click_settings_tab(window, cx, "Storage");
        assert_selected_tab(window, "Storage", TAB_LABELS);
        assert_visible_id(window, "storage-clear-artwork", "Storage tab");
        assert_visible_id(window, "storage-export-backup", "Storage backup");
        assert_absent_id(window, "profile-create", "Storage hides Profiles");

        click_settings_tab(window, cx, "Shortcuts");
        assert_selected_tab(window, "Shortcuts", TAB_LABELS);
        assert_visible_id(window, "settings-shortcut-preset", "Shortcuts tab");
        assert_visible_id(window, "settings-shortcut-row-toggle_play", "Shortcut rows");
        assert_absent_id(window, "storage-clear-artwork", "Shortcuts hides Storage");

        click_settings_tab(window, cx, "Diagnostics");
        assert_selected_tab(window, "Diagnostics", TAB_LABELS);
        assert_visible_id(window, "settings-diagnostics-panel", "Diagnostics panel");
        assert_absent_id(
            window,
            "settings-shortcut-preset",
            "Diagnostics hides Shortcuts",
        );
        assert_visible_id(window, "settings-save", "Save stays available on every tab");
    })
    .expect("settings tab navigation failed");
    cx.run_until_parked();
}

fn assert_background_heading_and_save_visible(window: &Window) {
    assert_visible_id(window, "settings-tabs", "Settings tab bar");
    assert_eq!(
        window.find_all_by_role(Role::Tab).len(),
        TAB_LABELS.len(),
        "Settings exposes every tab with the Tab role"
    );
    assert_visible_id(window, "settings-save", "Settings header");
    assert_eq!(window.find("settings-save").label(), Some("SAVE SETTINGS"));
}

#[gpui_kit::test]
fn settings_tabs_keyboard_and_accessibility_contract(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx);
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_settings_from_menu(window, &view, cx);
        window.render_frame(cx);
        assert_selected_tab(window, "General", TAB_LABELS);
        let general = window.find_by_label("General");
        assert_eq!(general.role(), Some(Role::Tab));
        assert_eq!(general.selected(), Some(true));
        window.click(general.path().last().cloned().expect("tab id"), cx);
        window.render_frame(cx);

        window.press("right", cx);
        let playback = window.find_by_label("Playback");
        assert_eq!(
            playback.focused(),
            Some(true),
            "Right arrow moves focus to the next tab"
        );
        assert_eq!(
            playback.selected(),
            Some(false),
            "focus movement does not select before activation"
        );
        assert_absent_id(window, "settings-playback", "Tab selection stays General");

        window.press("enter", cx);
        assert_selected_tab(window, "Playback", TAB_LABELS);
        assert_visible_id(window, "settings-playback", "Enter activates focused tab");

        window.press("end", cx);
        let diagnostics = window.find_by_label("Diagnostics");
        assert_eq!(diagnostics.focused(), Some(true), "End reaches last tab");
        window.press("space", cx);
        assert_selected_tab(window, "Diagnostics", TAB_LABELS);
        assert_visible_id(
            window,
            "settings-diagnostics-panel",
            "Space activates focused tab",
        );
    })
    .expect("settings tabs keyboard flow failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn settings_tabs_preserve_unsaved_edits_and_save_across_tabs(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx);
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_settings_from_menu(window, &view, cx);
        window.render_frame(cx);
        click_settings_tab(window, cx, "Playback");
        let player_id = text_input_with_value(window, "vlc");
        scroll_until_visible(window, cx, &player_id);
        window.click(player_id.clone(), cx);
        window.press(select_all_shortcut(), cx);
        window.input("mpv", cx);
        window.render_frame(cx);
        assert_eq!(input_value(window, &player_id).as_deref(), Some("mpv"));

        click_settings_tab(window, cx, "Subtitles");
        assert_visible_id(window, "settings-subtitle-size", "Subtitles tab");
        window.click("settings-subtitle-size", cx);
        window.render_frame(cx);
        assert!(
            window
                .find("settings-subtitle-size")
                .label()
                .is_some_and(|label| label.contains("125%")),
            "subtitle size cycles to 125%"
        );

        click_settings_tab(window, cx, "Playback");
        assert_eq!(
            input_value(window, &player_id).as_deref(),
            Some("mpv"),
            "switching tabs must not discard an unsaved input edit"
        );
        assert!(
            view.read(cx).page_scroll_offset_y().abs() < 0.5,
            "switching tabs resets the settings scroll position"
        );

        window.click("settings-save", cx);
    })
    .expect("settings save across tabs failed");
    cx.run_until_parked();

    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_settings_from_menu(window, &view, cx);
        window.render_frame(cx);
        click_settings_tab(window, cx, "Playback");
        let player_id = text_input_with_value(window, "mpv");
        assert_eq!(
            input_value(window, &player_id).as_deref(),
            Some("mpv"),
            "player edited on Playback persists after save from another tab"
        );
        click_settings_tab(window, cx, "Subtitles");
        assert!(
            window
                .find("settings-subtitle-size")
                .label()
                .is_some_and(|label| label.contains("125%")),
            "subtitle edited on Subtitles persists after save"
        );
    })
    .expect("settings reload across tabs failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn settings_help_details_expand_and_collapse_full_copy(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx);
    let (handle, view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        open_settings_from_menu(window, &view, cx);
        window.render_frame(cx);
        let toggle = "settings-help-toggle-Accessibility";
        let body = "settings-help-body-Accessibility";
        let toggle_id = ElementId::from(toggle);
        scroll_until_visible(window, cx, &toggle_id);
        assert_absent_id(window, body, "full help starts collapsed");
        window.click(toggle, cx);
        window.render_frame(cx);
        assert_visible_id(window, body, "Details reveals the full caveat text");
        window.click(toggle, cx);
        window.render_frame(cx);
        assert_absent_id(window, body, "Hide details collapses the full help again");
    })
    .expect("settings help details toggle failed");
    cx.run_until_parked();
}

#[gpui_kit::test]
fn settings_narrow_layout_keeps_controls_inside_the_window(cx: &mut TestAppContext) {
    let _fixture = Fixture::new(cx);
    let (handle, view) = crate::harness::ui_helpers::open_shell_window_sized(cx, 390., 820.);
    cx.update_window(handle.into(), |_, window, cx| {
        open_settings_from_menu(window, &view, cx);
        window.render_frame(cx);
        let viewport = window.viewport_size();
        let tab_bar = window.find("settings-tabs").bounds();
        assert!(
            tab_bar.left() >= gpui_kit::px(0.)
                && tab_bar.right() <= viewport.width + gpui_kit::px(0.5),
            "tab bar fits the narrow viewport: {tab_bar:?} viewport={viewport:?}"
        );
        let general = window.find_by_label("General");
        window.click(general.path().last().cloned().expect("General tab id"), cx);
        window.render_frame(cx);
        for (ix, (tab, id)) in [
            ("General", "settings-text-scale"),
            ("Playback", "settings-capture-format"),
            ("Subtitles", "settings-subtitle-size"),
            ("Network & Safety", "settings-allow-torrents-without-vpn"),
            ("Profiles", "profile-create"),
            ("Storage", "storage-clear-artwork"),
            ("Shortcuts", "settings-shortcut-row-toggle_play"),
            ("Diagnostics", "settings-diagnostics-panel"),
        ]
        .into_iter()
        .enumerate()
        {
            if ix > 0 {
                window.press("right", cx);
                window.press("enter", cx);
                window.render_frame(cx);
            }
            assert_selected_tab(window, tab, TAB_LABELS);
            let selected_tab = window.find_by_label(tab).bounds();
            assert!(
                selected_tab.left() >= gpui_kit::px(-0.5)
                    && selected_tab.right() <= viewport.width + gpui_kit::px(0.5),
                "{tab}: selected tab stays inside narrow viewport: {selected_tab:?} viewport={viewport:?}"
            );
            let element = ElementId::from(id);
            scroll_until_visible(window, cx, &element);
            let bounds = window.find(id).bounds();
            assert!(
                bounds.left() >= gpui_kit::px(0.)
                    && bounds.right() <= viewport.width + gpui_kit::px(0.5),
                "{tab}: {id} stays inside narrow viewport: bounds={bounds:?} viewport={viewport:?}"
            );
        }
    })
    .expect("settings narrow tab layout failed");
    cx.run_until_parked();
}
