//! Watchlist page: persisted saved titles (`watchlist_service`),
//! rendered as landscape poster cards (issue #80 B7d, B6 A20). The
//! shell enriches each saved item into a `MediaRef` (pool artwork/
//! rating/genres + history resume facts) before handing it here;
//! removal rides the card's bookmark toggle, and Play rides the
//! card's quick-play button, so no per-row action buttons remain.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{App, IntoElement, ParentElement as _, Styled as _, Window, div};

use crate::vistora::components::page_chrome::heading_block;
use crate::vistora::components::poster_card::{
    OpenHandler, PlayHandler, WatchlistHandler, poster_card,
};
use crate::vistora::components::states::empty_state_with_icon;
use crate::vistora::services::watchlist_service::WatchlistItem;
use crate::vistora::services::{MediaKind, MediaRef};

/// Watchlist tab filter (B6 A20): the shell owns the session-only
/// value; this page renders it and reports changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum WatchlistTab {
    /// Stored insertion order.
    #[default]
    All,
    /// Structured [`MediaKind::Movie`] rows only.
    Movies,
    /// `added_at` descending (pre-B7d `0` rows last).
    Recent,
}

/// Tab-change callback (shell owns the [`WatchlistTab`] state).
pub(crate) type SetTabHandler = Rc<dyn Fn(WatchlistTab, &mut Window, &mut App)>;

/// The saved items one tab shows. Pure (A20 rules): All keeps stored
/// order; Movies keeps the structured [`MediaKind::Movie`] kind
/// (legacy-loaded `LocalVideo`/`ExternalRef` rows read back as
/// `Movie` — the lossy legacy caveat in
/// [`MediaKind::from_legacy_label`]); Recent sorts by `added_at`
/// descending, stable for ties and for the `0` defaults of pre-B7d
/// entries.
#[must_use]
pub(crate) fn visible_items(items: &[WatchlistItem], tab: WatchlistTab) -> Vec<WatchlistItem> {
    match tab {
        WatchlistTab::All => items.to_vec(),
        WatchlistTab::Movies => items
            .iter()
            .filter(|item| item.kind == MediaKind::Movie)
            .cloned()
            .collect(),
        WatchlistTab::Recent => {
            let mut sorted = items.to_vec();
            sorted.sort_by_key(|item| std::cmp::Reverse(item.added_at));
            sorted
        }
    }
}

/// Inputs for one tab pill, bundled so the helper stays within the
/// argument budget: the pill's identity/label, the tab it selects,
/// the currently selected tab, and the shell-owned change handler.
struct TabButtonInputs<'a> {
    /// Element id of the ghost button.
    id: &'static str,
    /// Visible pill label.
    label: &'a str,
    /// Tab this pill selects.
    tab: WatchlistTab,
    /// Currently selected tab (drives the selected surface).
    current: WatchlistTab,
    /// Shell-owned tab-change callback.
    on_set_tab: &'a SetTabHandler,
}

/// One tab pill (B7d frame mechanism): the selected state is a
/// primary-tinted wrapper surface around a ghost button with
/// primary text (instance overrides win at rest; the wrapper keeps
/// the tint exact instead of flashing the button's hover variant).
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

/// Tab row: All / Movies / Recently added pills for the selected tab.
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

/// "SAVED FOR LATER" section header with the saved-title count.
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

/// Trailing hint panel under the saved cards.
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

/// Inputs for [`render`], bundled so the page entry point stays
/// within the argument budget: the shell-enriched items for the
/// selected tab, the tab state/handler, grid columns, the watchlisted
/// predicate, and the shell-owned card handlers.
pub(crate) struct WatchlistRenderInputs<'a> {
    /// Shell-enriched refs in `visible_items` order for `tab`.
    pub(crate) items: &'a [MediaRef],
    /// Selected watchlist tab.
    pub(crate) tab: WatchlistTab,
    /// Tab-change handler.
    pub(crate) on_set_tab: &'a SetTabHandler,
    /// Poster-grid column count.
    pub(crate) columns: usize,
    /// Watchlisted predicate for poster cards.
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    /// Open-details handler.
    pub(crate) on_open: OpenHandler,
    /// Watchlist-toggle handler.
    pub(crate) on_toggle_watchlist: WatchlistHandler,
    /// Play handler.
    pub(crate) on_play: PlayHandler,
}

/// Render the watchlist from shell-enriched refs, already in
/// `visible_items` order for `tab` (the shell applies the pure
/// filter/sort before enriching, so this page only lays out).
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
                    poster_card(
                        media.clone(),
                        watchlisted(&media.id),
                        on_open.clone(),
                        on_toggle_watchlist.clone(),
                    )
                    .with_play(on_play.clone())
                    .into_any_element()
                })),
        );
    }
    page = page.child(hint_panel(cx));
    page
}

#[cfg(test)]
mod tests {
    use super::{MediaKind, WatchlistItem, WatchlistTab, visible_items};

    fn item(id: &str, kind_label: &str, added_at: u64) -> WatchlistItem {
        WatchlistItem {
            id: id.to_string(),
            title: id.to_string(),
            kind_label: kind_label.to_string(),
            kind: MediaKind::from_legacy_label(kind_label).unwrap_or(MediaKind::Generic),
            year: None,
            play_target: None,
            added_at,
        }
    }

    #[test]
    fn tabs_filter_and_sort_by_the_a20_rules() {
        let items = vec![
            item("old-movie", "movie", 0),
            item("new-series", "series", 300),
            item("mid-movie", "movie", 200),
        ];
        // All: stored order untouched.
        let ids: Vec<String> = visible_items(&items, WatchlistTab::All)
            .into_iter()
            .map(|item| item.id)
            .collect();
        assert_eq!(ids, ["old-movie", "new-series", "mid-movie"]);
        // Movies: structured Movie kind only, stored order kept.
        let ids: Vec<String> = visible_items(&items, WatchlistTab::Movies)
            .into_iter()
            .map(|item| item.id)
            .collect();
        assert_eq!(ids, ["old-movie", "mid-movie"]);
        // Recent: added_at descending; the pre-B7d 0 row sorts last.
        let ids: Vec<String> = visible_items(&items, WatchlistTab::Recent)
            .into_iter()
            .map(|item| item.id)
            .collect();
        assert_eq!(ids, ["new-series", "mid-movie", "old-movie"]);
    }
}
