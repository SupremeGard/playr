use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::{
    AnyElement, App, Div, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, rems,
};

use crate::components::controls::{panel, skeleton};
use crate::components::episode_card::{
    EPISODE_HEIGHT_FACTOR, EPISODE_WIDTH_NARROW_REMS, EPISODE_WIDTH_REMS,
};
use crate::components::poster_card::{
    POSTER_HEIGHT_FACTOR, POSTER_WIDTH_COMPACT_REMS, POSTER_WIDTH_REMS,
};
use crate::theme::{FONT_DISPLAY, PANEL_PADDING_REMS, RADIUS_CARD_REMS};

pub(crate) fn loading_state(what: &str, cx: &mut App) -> impl IntoElement {
    v_flex()
        .gap_3()
        .p(rems(PANEL_PADDING_REMS))
        .items_center()
        .child(
            v_flex()
                .gap_2()
                .w_full()
                .child(skeleton(cx).h(rems(1.25)).w(rems(18.)))
                .child(skeleton(cx).h(rems(1.25)).w(rems(12.))),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(format!("Loading {what}…")),
        )
}

pub(crate) const EPISODE_CARD_WIDE_REMS: f32 = EPISODE_WIDTH_REMS;
pub(crate) const EPISODE_CARD_NARROW_REMS: f32 = EPISODE_WIDTH_NARROW_REMS;
pub(crate) const SKELETON_POSTER_WIDE_REMS: f32 = POSTER_WIDTH_REMS;
pub(crate) const SKELETON_POSTER_NARROW_REMS: f32 = POSTER_WIDTH_COMPACT_REMS;
pub(crate) const SKELETON_WIDE_COUNT: usize = 4;
pub(crate) const SKELETON_NARROW_COUNT: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SkeletonShape {
    Poster,
    Episode,
}

impl SkeletonShape {
    #[must_use]
    pub(crate) const fn width_rems(self, narrow: bool) -> f32 {
        match self {
            Self::Poster => skeleton_dims(narrow).1,
            Self::Episode => episode_card_width_rems(narrow),
        }
    }

    #[must_use]
    const fn height_factor(self) -> f32 {
        match self {
            Self::Poster => POSTER_HEIGHT_FACTOR,
            Self::Episode => EPISODE_HEIGHT_FACTOR,
        }
    }

    #[must_use]
    pub(crate) fn card_height_rems(self, card_width_rems: f32) -> f32 {
        card_width_rems * self.height_factor()
    }
}

#[must_use]
pub(crate) const fn skeleton_dims(narrow: bool) -> (usize, f32) {
    if narrow {
        (SKELETON_NARROW_COUNT, SKELETON_POSTER_NARROW_REMS)
    } else {
        (SKELETON_WIDE_COUNT, SKELETON_POSTER_WIDE_REMS)
    }
}

#[must_use]
pub(crate) const fn episode_card_width_rems(narrow: bool) -> f32 {
    if narrow {
        EPISODE_CARD_NARROW_REMS
    } else {
        EPISODE_CARD_WIDE_REMS
    }
}

pub(crate) fn skeleton_card(shape: SkeletonShape, narrow: bool, cx: &App) -> Div {
    let card_width_rems = shape.width_rems(narrow);
    skeleton(cx)
        .w(rems(card_width_rems))
        .h(rems(shape.card_height_rems(card_width_rems)))
        .flex_shrink_0()
        .rounded(rems(RADIUS_CARD_REMS))
}

pub(crate) fn skeleton_row(
    title: &str,
    shape: SkeletonShape,
    count: usize,
    narrow: bool,
    cx: &mut App,
) -> impl IntoElement {
    v_flex()
        .gap_3()
        .child(
            div()
                .font_family(FONT_DISPLAY)
                .text_size(rems(1.375))
                .font_bold()
                .text_color(cx.theme().foreground)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Loading…"),
        )
        .child(
            h_flex()
                .gap_3()
                .children((0..count).map(|_| skeleton_card(shape, narrow, cx).into_any_element())),
        )
}

fn empty_panel(
    title: &str,
    body: &str,
    icon: Option<IconName>,
    action: Option<AnyElement>,
    cx: &mut App,
) -> impl IntoElement {
    let mut empty = panel(cx).gap_2().p_8().items_center().text_center();
    if let Some(icon) = icon {
        empty = empty.child(Icon::new(icon).size_8().text_color(cx.theme().primary));
    }
    empty = empty
        .child(
            div()
                .font_family(FONT_DISPLAY)
                .text_size(rems(1.25))
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(title.to_string()),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(body.to_string()),
        );
    if let Some(action) = action {
        empty = empty.child(h_flex().child(action));
    }
    empty
}

pub(crate) fn empty_state(title: &str, body: &str, cx: &mut App) -> impl IntoElement {
    empty_panel(title, body, None, None, cx)
}

pub(crate) fn empty_state_with_icon(
    title: &str,
    body: &str,
    icon: IconName,
    action: Option<AnyElement>,
    cx: &mut App,
) -> impl IntoElement {
    empty_panel(title, body, Some(icon), action, cx)
}

pub(crate) fn error_state(message: &str, cx: &mut App) -> impl IntoElement {
    panel(cx)
        .gap_2()
        .items_center()
        .text_center()
        .child(
            div()
                .font_family(FONT_DISPLAY)
                .text_size(rems(1.125))
                .font_semibold()
                .text_color(cx.theme().danger)
                .child("Something went wrong"),
        )
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().foreground)
                .child(message.to_string()),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Nothing was changed. Try again."),
        )
}

pub(crate) fn state_region(
    id: &str,
    label: &str,
    role: Role,
    child: impl IntoElement,
) -> AnyElement {
    div()
        .id(id.to_string())
        .role(role)
        .aria_label(label.to_string())
        .test_support()
        .w_full()
        .min_w_0()
        .child(child)
        .into_any_element()
}

pub(crate) use crate::state::load_state::LoadState;

#[cfg(test)]
mod tests {
    #[cfg(feature = "vistora-tests")]
    use gpui_kit::ParentElement as _;

    use super::{
        EPISODE_CARD_NARROW_REMS, EPISODE_CARD_WIDE_REMS, SKELETON_POSTER_NARROW_REMS,
        SKELETON_POSTER_WIDE_REMS, SkeletonShape, episode_card_width_rems, skeleton_dims,
    };
    use crate::components::episode_card::{
        EPISODE_HEIGHT_FACTOR, EPISODE_WIDTH_NARROW_REMS, EPISODE_WIDTH_REMS,
    };
    use crate::components::poster_card::{
        POSTER_HEIGHT_FACTOR, POSTER_WIDTH_COMPACT_REMS, POSTER_WIDTH_REMS,
    };

    #[test]
    fn skeleton_and_episode_responsive_dimensions_stay_stable() {
        assert_eq!(skeleton_dims(false), (4, 11.875));
        assert_eq!(skeleton_dims(true), (2, 8.75));
        assert_eq!(episode_card_width_rems(false), 16.875);
        assert_eq!(episode_card_width_rems(true), 13.5);
    }

    #[test]
    fn card_dimensions_share_poster_and_episode_geometry_sources() {
        assert_eq!(POSTER_WIDTH_REMS, 11.875);
        assert_eq!(POSTER_WIDTH_COMPACT_REMS, 8.75);
        assert_eq!(POSTER_HEIGHT_FACTOR, 1.5);
        assert_eq!(EPISODE_WIDTH_REMS, 16.875);
        assert_eq!(EPISODE_HEIGHT_FACTOR, 9.0 / 16.0);
        assert_eq!(SKELETON_POSTER_WIDE_REMS, POSTER_WIDTH_REMS);
        assert_eq!(SKELETON_POSTER_NARROW_REMS, POSTER_WIDTH_COMPACT_REMS);
        assert_eq!(EPISODE_CARD_WIDE_REMS, EPISODE_WIDTH_REMS);
        assert_eq!(EPISODE_CARD_NARROW_REMS, 13.5);
        assert_eq!(skeleton_dims(false), (4, POSTER_WIDTH_REMS));
        assert_eq!(skeleton_dims(true), (2, POSTER_WIDTH_COMPACT_REMS));
        assert_eq!(episode_card_width_rems(false), EPISODE_WIDTH_REMS);
    }

    #[test]
    fn skeleton_shapes_pin_card_widths_and_aspects() {
        for narrow in [false, true] {
            let poster_width = SkeletonShape::Poster.width_rems(narrow);
            let episode_width = SkeletonShape::Episode.width_rems(narrow);
            assert_eq!(poster_width, skeleton_dims(narrow).1);
            assert_eq!(
                poster_width,
                if narrow {
                    POSTER_WIDTH_COMPACT_REMS
                } else {
                    POSTER_WIDTH_REMS
                }
            );
            assert_eq!(episode_width, episode_card_width_rems(narrow));
            assert_eq!(
                episode_width,
                if narrow {
                    EPISODE_WIDTH_NARROW_REMS
                } else {
                    EPISODE_WIDTH_REMS
                }
            );
            assert_eq!(
                SkeletonShape::Poster.card_height_rems(poster_width),
                poster_width * POSTER_HEIGHT_FACTOR,
                "poster skeleton at {poster_width}rem keeps portrait height"
            );
            assert_eq!(
                SkeletonShape::Poster.card_height_rems(poster_width) / poster_width,
                1.5,
                "poster skeleton at {poster_width}rem is 2:3"
            );
            assert_eq!(
                SkeletonShape::Episode.card_height_rems(episode_width),
                episode_width * EPISODE_HEIGHT_FACTOR,
                "episode skeleton at {episode_width}rem uses landscape height"
            );
            assert_eq!(
                SkeletonShape::Episode.card_height_rems(episode_width) / episode_width,
                9.0 / 16.0,
                "episode skeleton at {episode_width}rem is 16:9"
            );
            assert_ne!(
                poster_width, episode_width,
                "episode skeleton uses loaded EpisodeCard width"
            );
        }
        assert_eq!(SkeletonShape::Poster.card_height_rems(11.875), 17.8125);
        assert_eq!(SkeletonShape::Episode.card_height_rems(16.875), 9.492_187_5);
        assert_eq!(SkeletonShape::Episode.card_height_rems(13.5), 7.593_75);
    }

    #[cfg(feature = "vistora-tests")]
    mod rendered_geometry {
        use std::rc::Rc;

        use gpui_kit::base::{Root, h_flex};
        use gpui_kit::test::TestWindowExt as _;
        use gpui_kit::{
            AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _,
            Render, Styled as _, TestAppContext, TestSupportExt as _, Window, px, size,
        };

        use super::super::{SkeletonShape, skeleton_card};
        use crate::components::episode_card::{
            EPISODE_HEIGHT_FACTOR, EPISODE_WIDTH_NARROW_REMS, EPISODE_WIDTH_REMS, EpisodeCard,
        };
        use crate::components::poster_card::{
            OpenHandler, POSTER_HEIGHT_FACTOR, POSTER_WIDTH_COMPACT_REMS, POSTER_WIDTH_REMS,
            WatchlistHandler,
        };
        use crate::services::MediaRef;

        fn loaded_episode(id: &str, title: &str, width_rems: f32) -> EpisodeCard {
            let media = MediaRef {
                id: id.to_string(),
                title: title.to_string(),
                ..MediaRef::default()
            };
            let open: OpenHandler = Rc::new(|_, _, _| {});
            let watchlist: WatchlistHandler = Rc::new(|_, _, _| {});
            EpisodeCard::new(media, false, open, watchlist).with_width_rems(width_rems)
        }

        struct SkeletonShapeHarness;

        impl Render for SkeletonShapeHarness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                h_flex()
                    .items_start()
                    .gap_3()
                    .child(
                        skeleton_card(SkeletonShape::Poster, false, cx)
                            .id("skeleton-poster-wide")
                            .test_support(),
                    )
                    .child(
                        skeleton_card(SkeletonShape::Episode, false, cx)
                            .id("skeleton-episode-wide")
                            .test_support(),
                    )
                    .child(loaded_episode(
                        "loaded-wide",
                        "Loaded Wide",
                        EPISODE_WIDTH_REMS,
                    ))
                    .child(
                        skeleton_card(SkeletonShape::Poster, true, cx)
                            .id("skeleton-poster-narrow")
                            .test_support(),
                    )
                    .child(
                        skeleton_card(SkeletonShape::Episode, true, cx)
                            .id("skeleton-episode-narrow")
                            .test_support(),
                    )
                    .child(loaded_episode(
                        "loaded-narrow",
                        "Loaded Narrow",
                        EPISODE_WIDTH_NARROW_REMS,
                    ))
            }
        }

        #[gpui_kit::test]
        fn skeleton_cards_match_poster_and_loaded_episode_dimensions(cx: &mut TestAppContext) {
            cx.update(|cx| {
                gpui_kit::init(cx);
                crate::theme::apply(cx);
            });
            let handle = cx.open_window(size(px(1500.), px(700.)), |window, cx| {
                let view = cx.new(|_| SkeletonShapeHarness);
                Root::new(view, window, cx)
            });
            cx.run_until_parked();
            cx.update_window(handle.into(), |_, window, cx| {
                window.render_frame(cx);
                let rem = window.rem_size().as_f32();
                for (id, width_rems, factor) in [
                    (
                        "skeleton-poster-wide",
                        POSTER_WIDTH_REMS,
                        POSTER_HEIGHT_FACTOR,
                    ),
                    (
                        "skeleton-poster-narrow",
                        POSTER_WIDTH_COMPACT_REMS,
                        POSTER_HEIGHT_FACTOR,
                    ),
                ] {
                    let bounds = window.find(id).bounds();
                    let width = bounds.size.width.as_f32();
                    let height = bounds.size.height.as_f32();
                    assert!(
                        (width - width_rems * rem).abs() < 0.5,
                        "{id} width {width} matches {width_rems}rem"
                    );
                    assert!(
                        (height - width * factor).abs() < 0.5,
                        "{id} height {height} matches width * {factor}"
                    );
                }
                for (skeleton_id, card_id, width_rems) in [
                    (
                        "skeleton-episode-wide",
                        "episode-card-loaded-wide",
                        EPISODE_WIDTH_REMS,
                    ),
                    (
                        "skeleton-episode-narrow",
                        "episode-card-loaded-narrow",
                        EPISODE_WIDTH_NARROW_REMS,
                    ),
                ] {
                    let skeleton = window.find(skeleton_id).bounds();
                    let loaded = window.find(card_id).bounds();
                    let skeleton_width = skeleton.size.width.as_f32();
                    let skeleton_height = skeleton.size.height.as_f32();
                    let loaded_width = loaded.size.width.as_f32();
                    assert!(
                        (loaded_width - width_rems * rem).abs() < 0.5,
                        "{card_id} width {loaded_width} matches loaded EpisodeCard width {width_rems}rem"
                    );
                    assert!(
                        (skeleton_width - loaded_width).abs() < 0.5,
                        "{skeleton_id} width {skeleton_width} matches loaded EpisodeCard width {loaded_width}"
                    );
                    assert!(
                        (skeleton_height - loaded_width * EPISODE_HEIGHT_FACTOR).abs() < 0.5,
                        "{skeleton_id} height {skeleton_height} matches loaded EpisodeCard artwork height {}",
                        loaded_width * EPISODE_HEIGHT_FACTOR
                    );
                }
            })
            .expect("render skeleton shapes");
        }
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn state_helpers_construct_with_theme(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|app| {
            gpui_kit::init(app);
            crate::theme::apply(app);
            {
                let _skeleton =
                    super::skeleton_row("Trending now", SkeletonShape::Poster, 4, false, app);
            }
            {
                let _loading = super::loading_state("titles", app);
            }
            {
                let _empty = super::empty_state("Nothing here", "Body copy", app);
            }
            {
                let _error = super::error_state("Could not load", app);
            }
            {
                let _region = super::state_region(
                    "test-state",
                    "Test state",
                    gpui_kit::Role::Status,
                    gpui_kit::div().child("Body"),
                );
            }
        });
    }
}
