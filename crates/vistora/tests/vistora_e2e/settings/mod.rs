mod pin;
mod preferences;
mod profiles;
mod shell_settings;
mod shortcuts;
mod tabs;

const SETTINGS_TAB_ORDER: [&str; 8] = [
    "General",
    "Playback",
    "Subtitles",
    "Network & Safety",
    "Profiles",
    "Storage",
    "Shortcuts",
    "Diagnostics",
];

pub(crate) fn click_settings_tab(
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
    label: &str,
) {
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};

    window.render_frame(cx);
    crate::harness::support::scroll_until_visible_loose(
        window,
        cx,
        &gpui_kit::ElementId::from("settings-tabs"),
    );
    window.render_frame(cx);
    let snapshot = window.find_by_label(label);
    assert_eq!(
        snapshot.role(),
        Some(gpui_kit::Role::Tab),
        "{label} must be a tab"
    );
    if snapshot.visible() {
        let id = snapshot
            .path()
            .last()
            .cloned()
            .expect("tab snapshot path is nonempty");
        window.click(id, cx);
        window.render_frame(cx);
        return;
    }
    let target = SETTINGS_TAB_ORDER
        .iter()
        .position(|item| *item == label)
        .expect("known settings tab label");
    let current_label = SETTINGS_TAB_ORDER
        .iter()
        .copied()
        .find(|item| window.find_by_label(item).selected() == Some(true))
        .expect("one selected settings tab");
    let current = SETTINGS_TAB_ORDER
        .iter()
        .position(|item| *item == current_label)
        .expect("known current tab label");
    let current_snapshot = window.find_by_label(current_label);
    if current_snapshot.visible() {
        window.click(
            current_snapshot
                .path()
                .last()
                .cloned()
                .expect("tab snapshot path is nonempty"),
            cx,
        );
        window.render_frame(cx);
    }
    for _ in 0..(target + SETTINGS_TAB_ORDER.len() - current) % SETTINGS_TAB_ORDER.len() {
        window.press("right", cx);
    }
    window.press("enter", cx);
    window.render_frame(cx);
}
