use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::{
    App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, ScrollAnchor,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};

use crate::components::sidebar::SelectHandler;
use crate::navigation::Page;
use crate::services::settings_service::UserSettings;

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
pub(super) fn section_header(title: &str, help: &str, cx: &mut App) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .pt_2()
                .text_lg()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(help.to_string()),
        )
}
pub(super) fn row(label: &str, value: &str, cx: &mut App) -> impl IntoElement + use<> {
    h_flex()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w_56()
                .flex_shrink_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(label.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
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
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w_56()
                .flex_shrink_0()
                .text_sm()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(label.to_string()),
        )
        .child(div().flex_1().min_w_0().child(input))
}
pub(super) fn cycle_row(
    id: &'static str,
    label: &str,
    value: String,
    on_click: SettingsHandler,
    cx: &mut App,
) -> impl IntoElement {
    h_flex()
        .items_center()
        .gap_3()
        .p_3()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .w_56()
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
        .min_w_0()
        .gap_3()
        .p_5()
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
        .p_3()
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
        .items_center()
        .gap_3()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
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
fn scroll_and_focus(
    anchor: ScrollAnchor,
    input: Entity<InputState>,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window: &mut Window, cx: &mut App| {
        anchor.scroll_to(window, cx);
        let handle = gpui_kit::Focusable::focus_handle(input.read(cx), cx);
        handle.focus(window, cx);
    }
}
pub(super) fn anchored_row(
    id: &'static str,
    anchor: ScrollAnchor,
    row: impl IntoElement,
) -> impl IntoElement {
    div().id(id).anchor_scroll(Some(anchor)).child(row)
}
fn frame_heading_block(cx: &mut App) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().primary)
                .child("PREFERENCES"),
        )
        .child(
            div()
                .text_size(rems(1.875))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child("Settings"),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child("Tune playback, library, and appearance for your setup."),
        )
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
    pub(super) subtitle_anchor: ScrollAnchor,
    pub(super) subtitle_input: Entity<InputState>,
    pub(super) library_anchor: ScrollAnchor,
    pub(super) library_input: Entity<InputState>,
    pub(super) tmdb_anchor: ScrollAnchor,
    pub(super) tmdb_input: Entity<InputState>,
    pub(super) on_select_page: SelectHandler,
}

pub(super) fn frame_heading_and_panels(
    inputs: FrameHeadingInputs<'_>,
    cx: &mut App,
) -> impl IntoElement {
    let FrameHeadingInputs {
        settings,
        on_cycle_quality,
        subtitle_anchor,
        subtitle_input,
        library_anchor,
        library_input,
        tmdb_anchor,
        tmdb_input,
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
    v_flex().gap_4().child(frame_heading_block(cx)).child(
        h_flex()
            .items_stretch()
            .gap_3()
            .child(
                frame_panel("PLAYBACK", cx)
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
                            scroll_and_focus(subtitle_anchor, subtitle_input),
                            cx,
                        ),
                        cx,
                    )),
            )
            .child(
                frame_panel("LIBRARY", cx)
                    .child(frame_row(
                        "Local folders",
                        "Manage media sources",
                        frame_pill(
                            "settings-frame-library",
                            "MANAGE".to_string(),
                            scroll_and_focus(library_anchor, library_input),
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
                            scroll_and_focus(tmdb_anchor, tmdb_input),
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
            ),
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
}
