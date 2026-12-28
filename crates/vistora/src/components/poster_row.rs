use std::rc::Rc;

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, ThemeStyled as _};
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, Role, Styled as _, TestSupportExt as _,
    Window, div, relative, rems,
};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _};

use super::poster_card::{OpenHandler, PlayHandler, PosterCard, WatchlistHandler, poster_card};
use crate::services::MediaRef;
use crate::theme::FONT_DISPLAY;

pub(crate) const RAIL_SECTION_GAP_REMS: f32 = 0.875;

const RAIL_CARD_GAP_REMS: f32 = 0.875;

const RANKED_WIDTH_REMS: f32 = 9.375;
const RANKED_WIDTH_NARROW_REMS: f32 = 7.25;
const RANKED_NUMBER_WIDTH_REMS: f32 = 6.5;
const RANKED_NUMBER_NARROW_REMS: f32 = 3.75;
const RANKED_NUMBER_ALPHA: f32 = 0.26;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RailVariant {
    Standard,
    Ranked,
}

pub(crate) type RailActionHandler = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) struct RailAction {
    pub(crate) id: String,
    pub(crate) label: &'static str,
    pub(crate) tooltip: Option<&'static str>,
    pub(crate) on_click: RailActionHandler,
}

pub(crate) struct RailInputs<'a> {
    pub(crate) id: &'a str,
    pub(crate) title: &'a str,
    pub(crate) items: &'a [MediaRef],
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    pub(crate) on_open: &'a OpenHandler,
    pub(crate) on_toggle_watchlist: &'a WatchlistHandler,
    pub(crate) on_play: Option<&'a PlayHandler>,
    pub(crate) variant: RailVariant,
    pub(crate) new_badges: bool,
    pub(crate) narrow: bool,
    pub(crate) see_all: Option<&'a RailAction>,
}

pub(crate) struct PosterRowInputs<'a> {
    pub(crate) title: &'a str,
    pub(crate) items: &'a [MediaRef],
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    pub(crate) on_open: &'a OpenHandler,
    pub(crate) on_toggle_watchlist: &'a WatchlistHandler,
    pub(crate) on_play: Option<&'a PlayHandler>,
}

#[must_use]
pub(crate) fn rail_id_from_title(title: &str) -> String {
    let mut slug = String::from("rail-");
    let mut pending_dash = false;
    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            if pending_dash {
                slug.push('-');
                pending_dash = false;
            }
            slug.push(ch.to_ascii_lowercase());
        } else if slug.len() > 5 {
            pending_dash = true;
        }
    }
    if slug == "rail-" {
        "rail".to_string()
    } else {
        slug
    }
}

pub(crate) fn rail_heading(title: &str, see_all: Option<&RailAction>, cx: &mut App) -> AnyElement {
    let heading_id = format!("{}-heading", rail_id_from_title(title));
    let mut row = h_flex()
        .w_full()
        .items_center()
        .justify_between()
        .gap(rems(0.75))
        .child(
            div()
                .id(heading_id)
                .role(Role::Heading)
                .aria_label(title.to_string())
                .test_support()
                .font_family(FONT_DISPLAY)
                .text_size(rems(1.375))
                .font_bold()
                .line_height(relative(1.1))
                .text_color(cx.theme().foreground)
                .child(title.to_string()),
        );
    if let Some(action) = see_all {
        let handler = Rc::clone(&action.on_click);
        let mut button = Button::new(action.id.clone())
            .ghost()
            .small()
            .px(rems(0.5))
            .rounded_full_style(cx)
            .text_color(cx.theme().primary)
            .label(action.label)
            .on_click(move |_, window, cx| handler(window, cx));
        if let Some(tooltip) = action.tooltip {
            button = button.tooltip(tooltip);
        }
        row = row.child(button);
    }
    row.into_any_element()
}

pub(crate) fn rail_track(id: &str, children: Vec<AnyElement>) -> AnyElement {
    h_flex()
        .id(id.to_string())
        .test_support()
        .w_full()
        .min_w_0()
        .restrict_scroll_to_axis()
        .gap(rems(RAIL_CARD_GAP_REMS))
        .pt(rems(0.25))
        .pb(rems(0.75))
        .overflow_x_scroll()
        .children(children)
        .into_any_element()
}

fn ranked_item(
    rank: usize,
    card: PosterCard,
    media_id: &str,
    narrow: bool,
    cx: &mut App,
) -> AnyElement {
    let number_size = if narrow {
        RANKED_NUMBER_NARROW_REMS
    } else {
        RANKED_NUMBER_WIDTH_REMS
    };
    h_flex()
        .items_end()
        .flex_shrink_0()
        .gap(rems(0.125))
        .child(
            div()
                .id(format!("poster-rank-{media_id}"))
                .role(Role::Label)
                .aria_label(rank.to_string())
                .test_support()
                .flex_shrink_0()
                .font_family(FONT_DISPLAY)
                .text_size(rems(number_size))
                .font_bold()
                .line_height(relative(0.8))
                .text_color(cx.theme().foreground.alpha(RANKED_NUMBER_ALPHA))
                .child(rank.to_string()),
        )
        .child(card)
        .into_any_element()
}

fn rail_card(media: &MediaRef, index: usize, inputs: &RailInputs<'_>) -> PosterCard {
    let mut card = poster_card(
        media.clone(),
        (inputs.watchlisted)(&media.id),
        inputs.on_open.clone(),
        inputs.on_toggle_watchlist.clone(),
    )
    .with_focus_key(format!("{}-{index}-{}", inputs.id, media.id));
    if inputs.new_badges {
        card = card.with_new(true);
    }
    if let Some(play) = inputs.on_play {
        card = card.with_play(play.clone());
    }
    if inputs.narrow {
        card = card.compact();
    }
    if inputs.variant == RailVariant::Ranked {
        let width = if inputs.narrow {
            RANKED_WIDTH_NARROW_REMS
        } else {
            RANKED_WIDTH_REMS
        };
        card = card.with_width_rems(width);
    }
    card
}

pub(crate) fn rail(inputs: &RailInputs<'_>, cx: &mut App) -> AnyElement {
    let mut cards = Vec::with_capacity(inputs.items.len());
    for (index, media) in inputs.items.iter().enumerate() {
        let card = rail_card(media, index, inputs);
        let item = match inputs.variant {
            RailVariant::Standard => card.into_any_element(),
            RailVariant::Ranked => ranked_item(index + 1, card, &media.id, inputs.narrow, cx),
        };
        cards.push(item);
    }
    v_flex()
        .w_full()
        .min_w_0()
        .gap(rems(RAIL_SECTION_GAP_REMS))
        .child(rail_heading(inputs.title, inputs.see_all, cx))
        .child(rail_track(inputs.id, cards))
        .into_any_element()
}

fn legacy_rail_inputs<'a>(inputs: &'a PosterRowInputs<'a>, id: &'a str) -> RailInputs<'a> {
    RailInputs {
        id,
        title: inputs.title,
        items: inputs.items,
        watchlisted: inputs.watchlisted,
        on_open: inputs.on_open,
        on_toggle_watchlist: inputs.on_toggle_watchlist,
        on_play: inputs.on_play,
        variant: RailVariant::Standard,
        new_badges: false,
        narrow: false,
        see_all: None,
    }
}

pub(crate) fn poster_row(inputs: &PosterRowInputs<'_>, cx: &mut App) -> impl IntoElement {
    let id = rail_id_from_title(inputs.title);
    let rail_inputs = legacy_rail_inputs(inputs, &id);
    rail(&rail_inputs, cx)
}

pub(crate) fn poster_row_with_play(inputs: &PosterRowInputs<'_>, cx: &mut App) -> impl IntoElement {
    poster_row(inputs, cx)
}

#[cfg(test)]
mod tests {
    use super::rail_id_from_title;

    #[test]
    fn rail_ids_are_stable_domain_slugs() {
        assert_eq!(
            rail_id_from_title("Continue watching"),
            "rail-continue-watching"
        );
        assert_eq!(rail_id_from_title("Trending now"), "rail-trending-now");
        assert_eq!(rail_id_from_title("!!!"), "rail");
        assert_eq!(rail_id_from_title("A  B"), "rail-a-b");
    }
}
