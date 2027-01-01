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

use super::episode_card::EpisodeCard;
use super::poster_card::{OpenHandler, PlayHandler, PosterCard, WatchlistHandler, poster_card};
use super::states::episode_card_width_rems;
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

pub(crate) struct EpisodeRailInputs<'a> {
    pub(crate) id: &'a str,
    pub(crate) title: &'a str,
    pub(crate) items: &'a [MediaRef],
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    pub(crate) on_open: &'a OpenHandler,
    pub(crate) on_toggle_watchlist: &'a WatchlistHandler,
    pub(crate) on_play: &'a PlayHandler,
    pub(crate) narrow: bool,
    pub(crate) focus_prefix: &'a str,
    pub(crate) see_all: Option<&'a RailAction>,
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

pub(crate) fn rail_note(id: &str, message: &str, cx: &mut App) -> AnyElement {
    div()
        .id(id.to_string())
        .role(Role::Note)
        .aria_label(message.to_string())
        .test_support()
        .max_w(rems(46.))
        .text_size(rems(0.875))
        .line_height(relative(1.5))
        .text_color(cx.theme().muted_foreground)
        .child(message.to_string())
        .into_any_element()
}

pub(crate) fn episode_rail(inputs: &EpisodeRailInputs<'_>, cx: &mut App) -> AnyElement {
    let width_rems = episode_card_width_rems(inputs.narrow);
    let cards: Vec<AnyElement> = inputs
        .items
        .iter()
        .enumerate()
        .map(|(index, media)| {
            EpisodeCard::new(
                media.clone(),
                (inputs.watchlisted)(&media.id),
                inputs.on_open.clone(),
                inputs.on_toggle_watchlist.clone(),
            )
            .with_focus_key(format!("{}-{index}-{}", inputs.focus_prefix, media.id))
            .with_play(inputs.on_play.clone())
            .with_width_rems(width_rems)
            .into_any_element()
        })
        .collect();
    v_flex()
        .w_full()
        .min_w_0()
        .gap(rems(RAIL_SECTION_GAP_REMS))
        .child(rail_heading(inputs.title, inputs.see_all, cx))
        .child(rail_track(inputs.id, cards))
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

#[cfg(all(test, feature = "vistora-tests"))]
mod rail_helper_tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::base::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, Window, div, px, size,
    };

    use super::{
        EpisodeRailInputs, OpenHandler, PlayHandler, RailAction, WatchlistHandler, episode_rail,
        rail_note,
    };
    use crate::services::{MediaKind, MediaRef};

    type Calls = Rc<RefCell<Vec<String>>>;

    struct RailHarness {
        calls: Calls,
        items: Vec<MediaRef>,
    }

    impl Render for RailHarness {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let on_open: OpenHandler = {
                let calls = Rc::clone(&self.calls);
                Rc::new(move |media, _, _| calls.borrow_mut().push(format!("open:{}", media.title)))
            };
            let on_toggle_watchlist: WatchlistHandler = {
                let calls = Rc::clone(&self.calls);
                Rc::new(move |media, _, _| {
                    calls.borrow_mut().push(format!("watch:{}", media.title));
                })
            };
            let on_play: PlayHandler = {
                let calls = Rc::clone(&self.calls);
                Rc::new(move |media, _, _| calls.borrow_mut().push(format!("play:{}", media.title)))
            };
            let see_all = RailAction {
                id: "test-see-all".to_string(),
                label: "See all",
                tooltip: None,
                on_click: {
                    let calls = Rc::clone(&self.calls);
                    Rc::new(move |_, _| calls.borrow_mut().push("see-all".to_string()))
                },
            };
            let watchlisted = |_id: &str| false;
            let inputs = EpisodeRailInputs {
                id: "test-episode-rail",
                title: "Recently added episodes",
                items: &self.items,
                watchlisted: &watchlisted,
                on_open: &on_open,
                on_toggle_watchlist: &on_toggle_watchlist,
                on_play: &on_play,
                narrow: false,
                focus_prefix: "test-episode",
                see_all: Some(&see_all),
            };
            div()
                .size_full()
                .child(rail_note("test-note", "Add a key", cx))
                .child(episode_rail(&inputs, cx))
        }
    }

    #[gpui_kit::test]
    fn rail_helpers_render_expected_regions_and_actions(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::apply(cx);
        });
        let calls = Rc::new(RefCell::new(Vec::new()));
        let items = vec![MediaRef {
            id: "ep-1".to_string(),
            title: "Episode One".to_string(),
            kind: MediaKind::Episode,
            episode_label: Some("S01E01".to_string()),
            play_target: Some("Episode One".to_string()),
            ..MediaRef::default()
        }];
        let handle = cx.open_window(size(px(1200.), px(1400.)), |window, cx| {
            let view = cx.new(|_| RailHarness {
                calls: Rc::clone(&calls),
                items,
            });
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("test-note").visible(), "note is visible");
            assert_eq!(window.find("test-note").label(), Some("Add a key"));
            assert!(
                window.find("test-episode-rail").visible(),
                "episode rail track is visible"
            );
            assert_eq!(
                window.find("rail-recently-added-episodes-heading").label(),
                Some("Recently added episodes")
            );
            assert!(window.find("test-see-all").visible(), "see all is visible");
            assert!(
                window.find("episode-card-ep-1").visible(),
                "episode card is visible"
            );
            assert_eq!(
                window.find("episode-card-ep-1").label(),
                Some("Open Episode One")
            );
            window.click("episode-card-ep-1", cx);
            window.render_frame(cx);
            window.click("test-see-all", cx);
            window.render_frame(cx);
        })
        .expect("update_window failed");
        assert_eq!(calls.borrow().as_slice(), ["open:Episode One", "see-all"]);
    }
}
