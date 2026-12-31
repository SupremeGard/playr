use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, div, rems,
};

use crate::components::controls::{panel, skeleton};
use crate::components::episode_card::{EPISODE_WIDTH_NARROW_REMS, EPISODE_WIDTH_REMS};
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

pub(crate) fn skeleton_row(
    title: &str,
    count: usize,
    card_width_rems: f32,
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
        .child(h_flex().gap_3().children((0..count).map(|_| {
            skeleton(cx)
                .w(gpui_kit::rems(card_width_rems))
                .h(rems(card_width_rems * POSTER_HEIGHT_FACTOR))
                .flex_shrink_0()
                .rounded(rems(RADIUS_CARD_REMS))
                .into_any_element()
        })))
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
    use gpui_kit::ParentElement as _;

    use super::{
        EPISODE_CARD_NARROW_REMS, EPISODE_CARD_WIDE_REMS, SKELETON_POSTER_NARROW_REMS,
        SKELETON_POSTER_WIDE_REMS, episode_card_width_rems, skeleton_dims,
    };
    use crate::components::episode_card::{EPISODE_HEIGHT_FACTOR, EPISODE_WIDTH_REMS};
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

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn state_helpers_construct_with_theme(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|app| {
            gpui_kit::init(app);
            crate::theme::apply(app);
            {
                let _skeleton = super::skeleton_row("Trending now", 4, 11.875, app);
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
