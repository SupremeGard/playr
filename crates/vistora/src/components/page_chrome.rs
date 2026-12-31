use gpui_kit::base::StyledExt as _;
use gpui_kit::base::v_flex;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, Styled as _, StyledImage as _, div, rems,
};

use crate::components::controls::panel_surface;
use crate::services::MediaRef;
use crate::services::text::plural;

pub(crate) fn eyebrow(label: &str, cx: &App) -> gpui_kit::Div {
    div()
        .text_xs()
        .font_semibold()
        .text_color(cx.theme().primary)
        .child(label.to_string())
}

pub(crate) fn heading_block(
    eyebrow_label: &str,
    title: &str,
    subtitle: &str,
    cx: &mut App,
) -> impl IntoElement {
    heading_with_optional_subtitle(eyebrow_label, title, Some(subtitle), cx)
}

pub(crate) fn heading_with_optional_subtitle(
    eyebrow_label: &str,
    title: &str,
    subtitle: Option<&str>,
    cx: &mut App,
) -> impl IntoElement {
    let mut block = v_flex().gap_2().child(eyebrow(eyebrow_label, cx)).child(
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

pub(crate) fn stat_panel(cx: &App) -> gpui_kit::Div {
    panel_surface(cx).v_flex().p_4()
}

pub(crate) fn stat_card(label: &str, value: String, sub: String, cx: &mut App) -> impl IntoElement {
    stat_panel(cx)
        .gap_1()
        .flex_1()
        .min_w_0()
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

pub(crate) fn tracked_entries_sub(tracked: usize) -> String {
    format!(
        "Across {tracked} tracked entr{}",
        plural(tracked == 1, "y", "ies")
    )
}

pub(crate) fn media_cover_layer(media: &MediaRef, line_clamp: usize, cx: &mut App) -> AnyElement {
    media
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
                            .line_clamp(line_clamp)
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
        )
}

pub(crate) fn portrait_artwork(media: &MediaRef, cx: &mut App) -> AnyElement {
    panel_surface(cx)
        .relative()
        .w(rems(10.))
        .h(rems(15.))
        .flex_shrink_0()
        .overflow_hidden()
        .child(media_cover_layer(media, 3, cx))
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
                let _eyebrow = eyebrow("BROWSE", app);
            }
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

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn eyebrow_matches_inline_reference_geometry(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::base::{Root, h_flex};
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{
            AppContext as _, Context, InteractiveElement as _, Render, TestSupportExt as _, Window,
            px, size,
        };

        struct EyebrowHarness;

        impl Render for EyebrowHarness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                h_flex()
                    .items_start()
                    .child(
                        div()
                            .id("eyebrow-helper")
                            .test_support()
                            .child(eyebrow("BROWSE", cx)),
                    )
                    .child(
                        div().id("eyebrow-inline").test_support().child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().primary)
                                .child("BROWSE"),
                        ),
                    )
            }
        }

        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::apply(cx);
        });
        let handle = cx.open_window(size(px(320.), px(200.)), |window, cx| {
            let view = cx.new(|_| EyebrowHarness);
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let helper_bounds = window.find("eyebrow-helper").bounds();
            let inline_bounds = window.find("eyebrow-inline").bounds();
            assert!(
                helper_bounds.size.width.as_f32() > 0.0
                    && helper_bounds.size.width.as_f32() < 320.0
                    && helper_bounds.size.height.as_f32() > 0.0,
                "eyebrow helper paints an intrinsic non-empty box"
            );
            assert_eq!(
                helper_bounds.size.width.as_f32(),
                inline_bounds.size.width.as_f32(),
                "eyebrow helper keeps inline width"
            );
            assert_eq!(
                helper_bounds.size.height.as_f32(),
                inline_bounds.size.height.as_f32(),
                "eyebrow helper keeps inline height"
            );
        })
        .expect("update_window failed");
    }
}
