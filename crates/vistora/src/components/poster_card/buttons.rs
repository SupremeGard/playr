use gpui_kit::assets::IconName;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, ThemeStyled as _};
use gpui_kit::{AnyElement, App, IntoElement, ParentElement as _, Styled as _, Window, div, rems};

use super::OVERLAY_BACKDROP_ALPHA;
use super::labels::{PlayHandler, WatchlistHandler, card_title_with_episode};
use crate::services::MediaRef;
use crate::state::ui_copy::{
    PLAY_TOOLTIP, play_aria_label, watchlist_toggle_icon, watchlist_toggle_label,
};
use crate::theme::RADIUS_PILL_REMS;

pub(crate) fn cream_button(id: impl Into<gpui_kit::ElementId>, cx: &mut App) -> Button {
    let cream = cx.theme().button_primary;
    let ink = cx.theme().button_primary_foreground;
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(cream)
                .foreground(ink)
                .hover(cream)
                .hover_foreground(ink)
                .active(cream),
        )
        .bg(cream)
        .text_color(ink)
}

pub(crate) fn watchlist_button(
    id: String,
    in_watchlist: bool,
    handler: WatchlistHandler,
    media: &MediaRef,
    cx: &mut App,
) -> AnyElement {
    let target = media.clone();
    let label = watchlist_toggle_label(in_watchlist);
    let icon = watchlist_toggle_icon(in_watchlist);
    let button = Button::new(id)
        .ghost()
        .small()
        .size(rems(1.75))
        .p_0()
        .rounded_full_style(cx)
        .icon(icon)
        .accessibility_label(label)
        .tooltip(label)
        .text_color(cx.theme().foreground)
        .on_click(move |_, window, cx| {
            cx.stop_propagation();
            handler(target.clone(), window, cx);
        });
    div()
        .absolute()
        .bottom(rems(0.5))
        .right(rems(0.5))
        .rounded(rems(RADIUS_PILL_REMS))
        .bg(cx.theme().background.alpha(OVERLAY_BACKDROP_ALPHA))
        .p(rems(0.1875))
        .child(button)
        .into_any_element()
}

pub(crate) fn quick_play_button(
    media: &MediaRef,
    id: String,
    handler: PlayHandler,
    cx: &mut App,
) -> AnyElement {
    let play_media = media.clone();
    let label = play_aria_label(&card_title_with_episode(media));
    div()
        .absolute()
        .bottom(rems(0.5))
        .left(rems(0.5))
        .rounded(rems(RADIUS_PILL_REMS))
        .bg(cx.theme().background.alpha(OVERLAY_BACKDROP_ALPHA))
        .p(rems(0.1875))
        .child(
            Button::new(id)
                .primary()
                .small()
                .size(rems(1.75))
                .p_0()
                .rounded_full_style(cx)
                .icon(IconName::Play)
                .accessibility_label(label)
                .tooltip(PLAY_TOOLTIP)
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    handler(play_media.clone(), window, cx);
                }),
        )
        .into_any_element()
}

#[must_use]
pub(crate) fn card_focus_handle(
    window: &mut Window,
    cx: &mut App,
    key: &str,
) -> gpui_kit::FocusHandle {
    window
        .use_keyed_state(format!("card-focus-{key}"), cx, |_, cx| {
            cx.focus_handle().tab_stop(true)
        })
        .read(cx)
        .clone()
}
