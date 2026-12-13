//! Watchlist page: persisted saved titles (`watchlist_service`).

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::{div, App, IntoElement, ParentElement as _, Styled as _};

use super::PlayHandler;

/// Remove-from-watchlist callback.
pub type RemoveHandler = std::rc::Rc<dyn Fn(String, &mut gpui_kit::Window, &mut App)>;
use crate::vistora::components::states::empty_state;
use crate::vistora::services::watchlist_service::WatchlistItem;
use crate::vistora::services::MediaRef;

/// Render the watchlist.
pub fn render(
    items: &[WatchlistItem],
    on_remove: &RemoveHandler,
    on_play: PlayHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut page = v_flex().gap_3().p_6();
    page = page.child(
        div()
            .text_xl()
            .font_semibold()
            .text_color(cx.theme().foreground)
            .child("Watchlist"),
    );
    if items.is_empty() {
        return page.child(empty_state(
            "Nothing saved yet",
            "Use “Add to watchlist” on any movie or series and it will be kept here between sessions.",
            cx,
        ));
    }
    for item in items {
        let remove = on_remove.clone();
        let id = item.id.clone();
        let mut meta = vec![item.kind_label.clone()];
        if let Some(year) = item.year {
            meta.push(year.to_string());
        }
        let row = h_flex()
            .items_center()
            .gap_3()
            .p_3()
            .rounded_lg()
            .bg(cx.theme().secondary)
            .border_1()
            .border_color(cx.theme().border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child(item.title.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(meta.join(" · ")),
                    ),
            );
        let row = if let Some(target) = &item.play_target {
            let media = MediaRef {
                id: item.id.clone(),
                title: item.title.clone(),
                year: item.year,
                kind_label: item.kind_label.clone(),
                source_label: "Watchlist".to_string(),
                quality: None,
                seeds: 0,
                episode_label: None,
                play_target: Some(target.clone()),
                poster_path: None,
                backdrop_path: None,
                overview: String::new(),
                rating: None,
                genres: Vec::new(),
                cast: Vec::new(),
                ..Default::default()
            };
            let play = on_play.clone();
            row.child(
                Button::new(format!("watchlist-play-{}", item.id))
                    .primary()
                    .small()
                    .label("Play")
                    .on_click(move |_, window, cx| play(media.clone(), window, cx)),
            )
        } else {
            row
        };
        page = page.child(
            row.child(
                Button::new(format!("watchlist-remove-{}", item.id))
                    .ghost()
                    .small()
                    .label("Remove")
                    .on_click(move |_, window, cx| remove(id.clone(), window, cx)),
            ),
        );
    }
    page
}
