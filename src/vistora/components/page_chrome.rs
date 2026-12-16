//! Shared page chrome: the B7d heading block, stat cards, and portrait
//! artwork used by VISTORA pages (deduplicated from the page modules).

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, Styled as _, StyledImage as _, div, rems,
};

use crate::vistora::services::MediaRef;

/// Page heading block (B7d frame): amber eyebrow, 30px title, muted
/// subtitle. `eyebrow`/`subtitle` are the frame strings verbatim.
pub(crate) fn heading_block(
    eyebrow: &str,
    title: &str,
    subtitle: &str,
    cx: &mut App,
) -> impl IntoElement {
    heading_with_optional_subtitle(eyebrow, title, Some(subtitle), cx)
}

/// Heading block with an optional subtitle (the Search page renders its
/// subtitle Idle-only; the Ready header line carries the result counts).
pub(crate) fn heading_with_optional_subtitle(
    eyebrow: &str,
    title: &str,
    subtitle: Option<&str>,
    cx: &mut App,
) -> impl IntoElement {
    let mut block = v_flex()
        .gap_2()
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().primary)
                .child(eyebrow.to_string()),
        )
        .child(
            div()
                .text_size(rems(1.875))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(title.to_string()),
        );
    if let Some(subtitle) = subtitle {
        block = block.child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(subtitle.to_string()),
        );
    }
    block
}

/// One frame stat card (B7d): caps label, large value, muted sublabel.
pub(crate) fn stat_card(label: &str, value: String, sub: String, cx: &mut App) -> impl IntoElement {
    v_flex()
        .gap_1()
        .flex_1()
        .min_w_0()
        .p_4()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().muted_foreground)
                .child(label.to_string()),
        )
        .child(
            div()
                .text_size(rems(1.75))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(value),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(sub),
        )
}

/// "Across N tracked entry/entries" sublabel (1-entry singular).
pub(crate) fn tracked_entries_sub(tracked: usize) -> String {
    format!(
        "Across {tracked} tracked entr{}",
        if tracked == 1 { "y" } else { "ies" }
    )
}

/// Portrait artwork for the featured panel (frame 160×240 at
/// `rems(10)` × `rems(15)`): cached poster (backdrop as fallback)
/// covering the box, else the A22 typographic fallback — gradient
/// with the centred title.
pub(crate) fn portrait_artwork(media: &MediaRef, cx: &mut App) -> AnyElement {
    let layer = media
        .poster_path
        .as_ref()
        .or(media.backdrop_path.as_ref())
        .map_or_else(
            || {
                div()
                    .absolute()
                    .inset_0()
                    .bg(gpui_kit::linear_gradient(
                        180.,
                        gpui_kit::linear_color_stop(cx.theme().sidebar, 0.),
                        gpui_kit::linear_color_stop(cx.theme().secondary, 1.),
                    ))
                    .flex()
                    .items_center()
                    .justify_center()
                    .px_3()
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .text_center()
                            .line_clamp(3)
                            .overflow_hidden()
                            .text_color(cx.theme().foreground)
                            .child(media.title.clone()),
                    )
                    .into_any_element()
            },
            |path| {
                gpui_kit::img(path.clone())
                    .absolute()
                    .inset_0()
                    .w_full()
                    .h_full()
                    .object_fit(gpui_kit::ObjectFit::Cover)
                    .into_any_element()
            },
        );
    div()
        .relative()
        .w(rems(10.))
        .h(rems(15.))
        .flex_shrink_0()
        .rounded_lg()
        .overflow_hidden()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().secondary)
        .child(layer)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracked_entries_sublabel_pluralizes() {
        assert_eq!(tracked_entries_sub(0), "Across 0 tracked entries");
        assert_eq!(tracked_entries_sub(1), "Across 1 tracked entry");
        assert_eq!(tracked_entries_sub(3), "Across 3 tracked entries");
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn page_chrome_helpers_construct_with_theme(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|app| {
            gpui_kit::init(app);
            {
                let _heading = heading_block("EYEBROW", "Title", "Subtitle", app);
            }
            {
                let _heading_without_subtitle =
                    heading_with_optional_subtitle("EYEBROW", "Title", None, app);
            }
            {
                let _stat = stat_card("LABEL", "42".to_string(), "sub".to_string(), app);
            }
            let with_poster = MediaRef {
                title: "Film".to_string(),
                poster_path: Some("/tmp/poster.jpg".into()),
                ..MediaRef::default()
            };
            {
                let _portrait = portrait_artwork(&with_poster, app);
            }
            let fallback = MediaRef {
                title: "Fallback".to_string(),
                ..MediaRef::default()
            };
            {
                let _portrait_fallback = portrait_artwork(&fallback, app);
            }
        });
    }
}
