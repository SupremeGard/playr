//! Shared section frame and row helpers for the Settings page:
//! section headings/titles, retained row chrome, and the frame
//! heading/summary panels (issue #80 B7f, `settings.svg`).

use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::{
    App, Entity, InteractiveElement as _, IntoElement, ParentElement as _, ScrollAnchor,
    StatefulInteractiveElement as _, Styled as _, Window, div, rems,
};

use crate::vistora::components::sidebar::SelectHandler;
use crate::vistora::navigation::Page;
use crate::vistora::services::settings_service::UserSettings;

use super::SettingsHandler;

/// §14 section headings, in render order. No General heading: no
/// persisted general preference (theme/appearance/startup/language/
/// notifications) exists in `settings_service` to group under it.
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
/// One §14 section heading with its short help text.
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
/// One read-only settings row: label + current effective value.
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
/// One editable row: label + retained text input.
pub(super) fn edit_row(label: &str, input: &Entity<InputState>, cx: &mut App) -> impl IntoElement {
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
        .child(div().flex_1().min_w_0().child(Input::new(input)))
}
/// One cycle/toggle row: label + small button showing the current
/// value, invoking `on_click` (issue #55 rows reuse the existing
/// quality/playback cycle-button pattern).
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
            // Cycle values are visible button labels: caps at render
            // (the label fns keep their sentence-case strings).
            Button::new(id)
                .small()
                .label(value.to_uppercase())
                .on_click(move |_, window, cx| on_click(window, cx)),
        )
}
/// Frame panel chrome (issue #80 B7f, from `settings.svg`): secondary
/// fill, border, rounded-lg, `p_5` (SVG panel padding measures 18px;
/// `p_5` is the nearest scale step). Callers append rows.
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
/// Retained-section panel wrap (issue #80 B7f): the existing bordered
/// row cards grouped inside one secondary/border/rounded panel, so
/// the code sections keep their rows verbatim under frame chrome.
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
/// One frame summary row: label + sublabel left (flex_1), pill right.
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
/// Frame value pill (issue #80 B7f, `settings.svg` pills: dark fill,
/// border, amber text): a bordered secondary wrapper div carrying a
/// ghost small button with primary text, so the pill colours are
/// exact at rest (wrapper pattern precedent: the player Back scrim).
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
/// Scroll-to + focus handler for a frame pill targeting a retained
/// edit row (issue #80 B7f): the row carries a [`ScrollAnchor`] bound
/// to the page scroll handle; clicking scrolls it to the viewport
/// top on the next frame and focuses its input.
fn scroll_and_focus(
    anchor: ScrollAnchor,
    input: Entity<InputState>,
) -> impl Fn(&gpui_kit::ClickEvent, &mut Window, &mut App) + 'static {
    move |_, window: &mut Window, cx: &mut App| {
        anchor.scroll_to(window, cx);
        // `Focusable::focus_handle` + `FocusHandle::focus` is the
        // shell's input-focus idiom (app.rs pin-gate/search focus).
        let handle = gpui_kit::Focusable::focus_handle(input.read(cx), cx);
        handle.focus(window, cx);
    }
}
/// Wrap a retained row as a scroll target: element id plus the
/// [`ScrollAnchor`] the frame pills scroll to. `anchor_scroll` is a
/// `StatefulInteractiveElement` method (pinned gpui-pre
/// `elements/div.rs`), so it attaches after `.id()`.
pub(super) fn anchored_row(
    id: &'static str,
    anchor: ScrollAnchor,
    row: impl IntoElement,
) -> impl IntoElement {
    div().id(id).anchor_scroll(Some(anchor)).child(row)
}
/// Frame heading block (`settings.svg` 12:798–801): eyebrow, H1,
/// subtitle — byte-exact frame copy.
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
/// Frame quality display (issue #80 B7f): `AUTO` iff the stored
/// cap is the best-available variant (`quality_cap: None`, the
/// old "Best available" label); a cap renders caps-transformed.
fn frame_quality_label(settings: &UserSettings) -> String {
    settings.quality_cap.map_or_else(
        || "AUTO".to_string(),
        |cap| format!("{cap}p cap").to_uppercase(),
    )
}

/// Derived Subtitles pill (B6 A4): the retained subtitle-language
/// field's current value, caps-transformed; blank reads `OFF`.
fn frame_subtitle_pill_label(subtitle_input: &Entity<InputState>, cx: &mut App) -> String {
    let subtitle_value = subtitle_input.read(cx).value().trim().to_string();
    if subtitle_value.is_empty() {
        "OFF".to_string()
    } else {
        subtitle_value.to_uppercase()
    }
}

/// Frame heading block + PLAYBACK/LIBRARY summary panels (issue #80
/// B7f, `settings.svg`): the heading leads the page; the panels are
/// summaries whose pills map 1:1 onto retained code rows (quality
/// cycle), scroll-and-focus retained edit rows (subtitles/library/
/// TMDB), or navigate (history). No Resume row (B6 A1) and no
/// APPEARANCE panel (A2/A3) — no such settings exist.
/// Inputs for the frame heading + PLAYBACK/LIBRARY summary panels,
/// bundled so the helper stays within the argument budget: the
/// stored settings (for the quality pill label), the quality-cycle
/// handler, the subtitle/library/TMDB retained rows each as an
/// anchor + input pair (their pills scroll-and-focus those rows),
/// and the page-select handler for the history pill.
pub(super) struct FrameHeadingInputs<'a> {
    /// Stored settings (quality cap drives the pill label).
    pub(super) settings: &'a UserSettings,
    /// Quality-cycle handler (the pill's 1:1 retained mapping).
    pub(super) on_cycle_quality: SettingsHandler,
    /// Scroll anchor for the retained subtitle-language row.
    pub(super) subtitle_anchor: ScrollAnchor,
    /// Retained subtitle-language input.
    pub(super) subtitle_input: Entity<InputState>,
    /// Scroll anchor for the retained library-folders row.
    pub(super) library_anchor: ScrollAnchor,
    /// Retained library-folders input.
    pub(super) library_input: Entity<InputState>,
    /// Scroll anchor for the retained TMDB-key row.
    pub(super) tmdb_anchor: ScrollAnchor,
    /// Retained TMDB-key input.
    pub(super) tmdb_input: Entity<InputState>,
    /// Page-select handler (history pill navigates to History).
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
    v_flex()
        .gap_4()
        .child(frame_heading_block(cx))
        // (b) Frame summary panels: PLAYBACK + LIBRARY side by side.
        // No Resume row (B6 A1) and no APPEARANCE panel (A2/A3). The
        // quality pill is the 1:1 mapping (same `settings-quality`
        // id and cycle handler; the retained duplicate is removed).
        .child(
            h_flex()
                .items_stretch()
                .gap_3()
                .child(
                    frame_panel("PLAYBACK", cx)
                        .child(frame_row(
                            "Video quality",
                            "Choose an automatic quality",
                            frame_pill(
                                "settings-quality",
                                quality_label,
                                on_cycle_quality_pill,
                                cx,
                            ),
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
