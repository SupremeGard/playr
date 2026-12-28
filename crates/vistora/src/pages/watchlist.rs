use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{App, IntoElement, ParentElement as _, Styled as _, Window, div};

use crate::components::page_chrome::heading_block;
use crate::components::poster_card::{OpenHandler, PlayHandler, WatchlistHandler, poster_card};
use crate::components::states::empty_state_with_icon;
use crate::services::MediaRef;
use crate::state::watchlist_state::WatchlistTab;

pub(crate) type SetTabHandler = Rc<dyn Fn(WatchlistTab, &mut Window, &mut App)>;

struct TabButtonInputs<'a> {
    id: &'static str,
    label: &'a str,
    tab: WatchlistTab,
    current: WatchlistTab,
    on_set_tab: &'a SetTabHandler,
}

fn tab_button(inputs: &TabButtonInputs<'_>, cx: &mut App) -> impl IntoElement {
    let TabButtonInputs {
        id,
        label,
        tab,
        current,
        on_set_tab,
    } = inputs;
    let tab = *tab;
    let selected = tab == *current;
    let handler = (*on_set_tab).clone();
    let mut button = Button::new(*id)
        .ghost()
        .small()
        .label((*label).to_string())
        .text_color(if selected {
            cx.theme().primary
        } else {
            cx.theme().muted_foreground
        })
        .on_click(move |_, window, cx| handler(tab, window, cx));
    if selected {
        button = button.font_semibold();
    }
    div()
        .rounded_lg()
        .border_1()
        .border_color(cx.theme().border)
        .when(selected, |this| this.bg(cx.theme().primary.alpha(0.15)))
        .child(button)
}

fn tabs_row(tab: WatchlistTab, on_set_tab: &SetTabHandler, cx: &mut App) -> impl IntoElement {
    h_flex().gap_2().children([
        tab_button(
            &TabButtonInputs {
                id: "watchlist-tab-all",
                label: "All titles",
                tab: WatchlistTab::All,
                current: tab,
                on_set_tab,
            },
            cx,
        )
        .into_any_element(),
        tab_button(
            &TabButtonInputs {
                id: "watchlist-tab-movies",
                label: "Movies",
                tab: WatchlistTab::Movies,
                current: tab,
                on_set_tab,
            },
            cx,
        )
        .into_any_element(),
        tab_button(
            &TabButtonInputs {
                id: "watchlist-tab-recent",
                label: "Recently added",
                tab: WatchlistTab::Recent,
                current: tab,
                on_set_tab,
            },
            cx,
        )
        .into_any_element(),
    ])
}

fn saved_header(count: usize, cx: &mut App) -> impl IntoElement {
    h_flex()
        .items_center()
        .justify_between()
        .gap_3()
        .child(
            div()
                .text_base()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child("SAVED FOR LATER"),
        )
        .child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(format!(
                    "{} title{}",
                    count,
                    if count == 1 { "" } else { "s" }
                )),
        )
}

fn hint_panel(cx: &mut App) -> impl IntoElement {
    div()
        .p_4()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child("Keep your next pick close. Add more titles from Explore whenever you find one worth saving.")
}

pub(crate) struct WatchlistRenderInputs<'a> {
    pub(crate) items: &'a [MediaRef],
    pub(crate) tab: WatchlistTab,
    pub(crate) on_set_tab: &'a SetTabHandler,
    pub(crate) columns: usize,
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    pub(crate) on_open: OpenHandler,
    pub(crate) on_toggle_watchlist: WatchlistHandler,
    pub(crate) on_play: PlayHandler,
}

pub(crate) fn render(inputs: &WatchlistRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let items = inputs.items;
    let tab = inputs.tab;
    let on_set_tab = inputs.on_set_tab;
    let columns = inputs.columns;
    let watchlisted = inputs.watchlisted;
    let on_open = inputs.on_open.clone();
    let on_toggle_watchlist = inputs.on_toggle_watchlist.clone();
    let on_play = inputs.on_play.clone();
    let mut page = v_flex().gap_4().p_6();
    page = page.child(heading_block(
        "YOUR COLLECTION",
        "Watchlist",
        "A focused queue for your next movie night.",
        cx,
    ));
    page = page.child(tabs_row(tab, on_set_tab, cx));
    if items.is_empty() {
        return page.child(empty_state_with_icon(
            "Nothing saved yet",
            "Use “Add to watchlist” on any movie or series and it will be kept here between sessions.",
            IconName::Bookmark,
            None,
            cx,
        ));
    }
    page = page.child(saved_header(items.len(), cx));
    for chunk in items.chunks(columns.max(1)) {
        page = page.child(
            h_flex()
                .items_start()
                .gap_3()
                .children(chunk.iter().map(|media| {
                    let mut card = poster_card(
                        media.clone(),
                        watchlisted(&media.id),
                        on_open.clone(),
                        on_toggle_watchlist.clone(),
                    );
                    if media.play_target.is_some() {
                        card = card.with_play(on_play.clone());
                    }
                    card.into_any_element()
                })),
        );
    }
    page = page.child(hint_panel(cx));
    page
}
