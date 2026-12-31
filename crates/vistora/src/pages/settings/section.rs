use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::{
    App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, ScrollAnchor,
    ScrollHandle, StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div,
    rems,
};

use crate::components::sidebar::SelectHandler;
use crate::navigation::Page;
use crate::services::settings_service::UserSettings;
use crate::state::settings_form_state::{SettingsNavigationState, SettingsTab};

use super::SettingsHandler;

pub(super) const SECTION_TITLES: [&str; 9] = [
    "Profiles",
    "Playback",
    "Subtitles",
    "Library",
    "Discovery",
    "Network",
    "Security",
    "Storage",
    "Diagnostics",
];
fn help_summary(title: &str) -> &'static str {
    match title {
        "Profiles" => "Per-profile history, watchlist, settings, and optional PIN protection.",
        "Playback" => "Default player, transport defaults, autoplay, repeat, and seeking.",
        "Subtitles" => "Language, size, style, delay, and online subtitle search.",
        "Audio" => "Output device, volume ceiling, ReplayGain, channels, and passthrough.",
        "Capture" => "Screenshot format, capture folders, and capture transport buttons.",
        "Accessibility" => "Text size, high contrast, and reduced motion.",
        "Shortcuts" => "Player key bindings, presets, and per-action resets.",
        "Library" => "Library folders and duplicate candidate hashing.",
        "Discovery" => "TMDB metadata and artwork enrichment.",
        "Network" => "yt-dlp, VPN routing, torrent discovery, seeding, and transfer limits.",
        "Security" => "Adult blocking and moderation status.",
        "Storage" => "Cache limits, cleanup, and profile backup or restore.",
        "Diagnostics" => "Detected tools, VPN route checks, and player diagnostics.",
        _ => "",
    }
}

pub(super) fn section_header(
    title: &'static str,
    help: &'static str,
    cx: &mut App,
) -> impl IntoElement {
    let expanded = SettingsNavigationState::help_expanded(cx, title);
    let toggle_label = if expanded { "Hide details" } else { "Details" };
    let mut header = v_flex()
        .gap_1()
        .child(
            h_flex()
                .items_center()
                .justify_between()
                .gap_2()
                .flex_wrap()
                .child(
                    div()
                        .pt_2()
                        .text_lg()
                        .font_semibold()
                        .text_color(cx.theme().foreground)
                        .child(title.to_string()),
                )
                .child(
                    Button::new(format!("settings-help-toggle-{title}"))
                        .ghost()
                        .small()
                        .label(toggle_label)
                        .accessibility_label(format!("{title} details"))
                        .on_click(move |_, _, cx| {
                            SettingsNavigationState::toggle_help(cx, title);
                            cx.refresh_windows();
                        }),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(help_summary(title)),
        );
    if expanded {
        header = header.child(
            div()
                .id(format!("settings-help-body-{title}"))
                .test_support()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(help.to_string()),
        );
    }
    header
}
pub(super) fn row(label: &str, value: &str, cx: &mut App) -> impl IntoElement + use<> {
    h_flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w(rems(10.0))
                .flex_shrink_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(label.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w(rems(12.0))
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(value.to_string()),
        )
}
pub(super) fn edit_row(label: &str, input: &Entity<InputState>, cx: &mut App) -> impl IntoElement {
    edit_row_with_input_id(label, input, None, cx)
}
pub(super) fn edit_row_with_id(
    label: &str,
    id: &'static str,
    input: &Entity<InputState>,
    cx: &mut App,
) -> impl IntoElement {
    edit_row_with_input_id(label, input, Some(id), cx)
}
fn edit_row_with_input_id(
    label: &str,
    input: &Entity<InputState>,
    input_id: Option<&'static str>,
    cx: &mut App,
) -> impl IntoElement {
    let input = input_id.map_or_else(|| Input::new(input), |id| Input::new(input).id(id));
    h_flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w(rems(10.0))
                .flex_shrink_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(label.to_string()),
        )
        .child(div().flex_1().min_w(rems(12.0)).child(input))
}
pub(super) fn cycle_row(
    id: &'static str,
    label: &str,
    value: String,
    on_click: SettingsHandler,
    cx: &mut App,
) -> impl IntoElement {
    h_flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w(rems(10.0))
                .flex_shrink_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(label.to_string()),
        )
        .child(
            Button::new(id)
                .small()
                .label(value.to_uppercase())
                .on_click(move |_, window, cx| on_click(window, cx)),
        )
}
fn frame_panel(title: &str, cx: &mut App) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w(rems(16.0))
        .gap_3()
        .p_4()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_size(rems(0.9375))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(title.to_string()),
        )
}
pub(super) fn retained_panel(cx: &mut App) -> gpui_kit::Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
}
fn frame_row(
    label: &str,
    sublabel: &str,
    pill: gpui_kit::AnyElement,
    cx: &mut App,
) -> impl IntoElement {
    h_flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .child(
            v_flex()
                .flex_1()
                .min_w(rems(8.0))
                .gap_0p5()
                .child(
                    div()
                        .text_sm()
                        .font_medium()
                        .text_color(cx.theme().foreground)
                        .child(label.to_string()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(sublabel.to_string()),
                ),
        )
        .child(pill)
}
fn frame_pill(
    id: &'static str,
    label: String,
    on_click: impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static,
    cx: &mut App,
) -> gpui_kit::AnyElement {
    div()
        .rounded_md()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            Button::new(id)
                .ghost()
                .small()
                .label(label)
                .text_color(cx.theme().primary)
                .on_click(on_click),
        )
        .into_any_element()
}
fn jump_to_input(
    tab: SettingsTab,
    page_scroll: ScrollHandle,
    input: Entity<InputState>,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window: &mut Window, cx: &mut App| {
        super::tabs::activate_tab(cx, tab, Some(&page_scroll));
        let handle = gpui_kit::Focusable::focus_handle(input.read(cx), cx);
        handle.focus(window, cx);
    }
}
pub(super) fn anchored_row(
    id: &'static str,
    anchor: ScrollAnchor,
    row: impl IntoElement,
) -> impl IntoElement {
    div()
        .id(id)
        .test_support()
        .anchor_scroll(Some(anchor))
        .child(row)
}
fn frame_quality_label(settings: &UserSettings) -> String {
    settings.quality_cap.map_or_else(
        || "AUTO".to_string(),
        |cap| format!("{cap}p cap").to_uppercase(),
    )
}

fn frame_subtitle_pill_label(subtitle_input: &Entity<InputState>, cx: &mut App) -> String {
    let subtitle_value = subtitle_input.read(cx).value().trim().to_string();
    if subtitle_value.is_empty() {
        "OFF".to_string()
    } else {
        subtitle_value.to_uppercase()
    }
}

pub(super) struct FrameHeadingInputs<'a> {
    pub(super) settings: &'a UserSettings,
    pub(super) on_cycle_quality: SettingsHandler,
    pub(super) subtitle_input: Entity<InputState>,
    pub(super) library_input: Entity<InputState>,
    pub(super) tmdb_input: Entity<InputState>,
    pub(super) page_scroll: ScrollHandle,
    pub(super) on_select_page: SelectHandler,
}

pub(super) fn overview_panels(inputs: FrameHeadingInputs<'_>, cx: &mut App) -> impl IntoElement {
    let FrameHeadingInputs {
        settings,
        on_cycle_quality,
        subtitle_input,
        library_input,
        tmdb_input,
        page_scroll,
        on_select_page,
    } = inputs;
    let quality_label = frame_quality_label(settings);
    let subtitle_pill_label = frame_subtitle_pill_label(&subtitle_input, cx);
    let quality_on_click = on_cycle_quality.clone();
    let on_cycle_quality_pill =
        move |_event: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
            quality_on_click(window, cx);
        };
    let review_select = on_select_page.clone();
    let on_review = move |_event: &gpui_kit::ClickEvent, window: &mut Window, cx: &mut App| {
        review_select(Page::History, window, cx);
    };
    h_flex()
        .items_stretch()
        .gap_3()
        .flex_wrap()
        .child(
            frame_panel("PLAYBACK", cx)
                .flex_basis(rems(18.0))
                .child(frame_row(
                    "Video quality",
                    "Choose an automatic quality",
                    frame_pill("settings-quality", quality_label, on_cycle_quality_pill, cx),
                    cx,
                ))
                .child(frame_row(
                    "Subtitles",
                    "Default subtitle preference",
                    frame_pill(
                        "settings-frame-subtitles",
                        subtitle_pill_label,
                        jump_to_input(SettingsTab::Subtitles, page_scroll.clone(), subtitle_input),
                        cx,
                    ),
                    cx,
                )),
        )
        .child(
            frame_panel("LIBRARY", cx)
                .flex_basis(rems(18.0))
                .child(frame_row(
                    "Local folders",
                    "Manage media sources",
                    frame_pill(
                        "settings-frame-library",
                        "MANAGE".to_string(),
                        jump_to_input(SettingsTab::General, page_scroll.clone(), library_input),
                        cx,
                    ),
                    cx,
                ))
                .child(frame_row(
                    "Search providers",
                    "Catalog and link sources",
                    frame_pill(
                        "settings-frame-discovery",
                        "CONFIGURE".to_string(),
                        jump_to_input(SettingsTab::General, page_scroll.clone(), tmdb_input),
                        cx,
                    ),
                    cx,
                ))
                .child(frame_row(
                    "Playback history",
                    "Tracking preferences",
                    frame_pill(
                        "settings-frame-history",
                        "REVIEW".to_string(),
                        on_review,
                        cx,
                    ),
                    cx,
                )),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_titles_are_in_s14_order_without_general() {
        assert_eq!(
            SECTION_TITLES,
            [
                "Profiles",
                "Playback",
                "Subtitles",
                "Library",
                "Discovery",
                "Network",
                "Security",
                "Storage",
                "Diagnostics",
            ]
        );
    }

    #[test]
    fn every_settings_section_has_a_concise_summary() {
        for title in
            SECTION_TITLES
                .into_iter()
                .chain(["Accessibility", "Shortcuts", "Audio", "Capture"])
        {
            let summary = help_summary(title);
            assert!(
                !summary.is_empty() && summary.len() < 100,
                "{title} summary must stay concise; got {summary:?}"
            );
        }
    }
}
