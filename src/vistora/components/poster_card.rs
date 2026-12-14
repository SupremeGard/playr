//! Poster card: artwork slot (placeholder until artwork caching lands),
//! title, and the metadata the source actually knows. Never invents ratings
//! or artwork; a missing poster is an honest, styled placeholder.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::v_flex;
use gpui_kit::base::StyledExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::{div, IntoElement, ParentElement as _, RenderOnce, Styled as _, Window};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _, StyledImage as _};

use crate::vistora::services::{MediaKind, MediaRef};

/// Open-details callback.
pub type OpenHandler = Rc<dyn Fn(MediaRef, &mut Window, &mut gpui_kit::App)>;
/// Toggle-watchlist callback.
pub type WatchlistHandler = Rc<dyn Fn(MediaRef, &mut Window, &mut gpui_kit::App)>;

/// Hover group shared by a card and its artwork: the (stateful) card carries
/// `InteractiveElement::group`, the artwork refines its border via
/// `group_hover`. Group hitboxes are a paint-time push/pop stack, so reusing
/// one name for every card still scopes the feedback to the hovered card.
const POSTER_CARD_GROUP: &str = "poster-card";

/// A single media poster card.
#[derive(IntoElement)]
pub struct PosterCard {
    media: MediaRef,
    in_watchlist: bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
}

impl PosterCard {
    /// Build a card for `media`.
    #[must_use]
    pub fn new(
        media: MediaRef,
        in_watchlist: bool,
        on_open: OpenHandler,
        on_toggle_watchlist: WatchlistHandler,
    ) -> Self {
        Self {
            media,
            in_watchlist,
            on_open,
            on_toggle_watchlist,
        }
    }
}

/// Poster artwork area: cached image when present, otherwise a monogram
/// placeholder (guaranteed visible; an icon glyph did not paint here).
fn render_artwork(media: &MediaRef, cx: &mut gpui_kit::App) -> impl IntoElement {
    // No-poster tiles sit on the lighter `border` surface so an absent poster
    // reads as an intentional slab; real artwork keeps the card surface
    // (mostly hidden behind the full-bleed image either way).
    let artwork_bg = if media.poster_path.is_some() {
        cx.theme().secondary
    } else {
        cx.theme().border
    };
    let hover_border = cx.theme().primary;
    div()
        .h_56()
        .rounded_lg()
        .bg(artwork_bg)
        .border_1()
        .border_color(cx.theme().border)
        // Whole-card hover (see POSTER_CARD_GROUP): refine only the border
        // color, leaving width/radius/background from the base style intact.
        .group_hover(POSTER_CARD_GROUP, |style| style.border_color(hover_border))
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .child(media.poster_path.as_ref().map_or_else(
            || {
                let initial = media
                    .title
                    .chars()
                    .find(|c| c.is_alphanumeric())
                    .unwrap_or('•')
                    .to_uppercase()
                    .to_string();
                div()
                    // 4xl-equivalent: `Styled` stops at text_3xl in this GPUI
                    // build, so size via text_size (2.25rem), as in pages/home.
                    .text_size(gpui_kit::rems(2.25))
                    .font_bold()
                    .text_color(cx.theme().muted_foreground)
                    .child(initial)
                    .into_any_element()
            },
            |path| {
                gpui_kit::img(path.clone())
                    .w_full()
                    .h_56()
                    .object_fit(gpui_kit::ObjectFit::Cover)
                    .into_any_element()
            },
        ))
}

impl RenderOnce for PosterCard {
    fn render(self, _window: &mut Window, cx: &mut gpui_kit::App) -> impl IntoElement {
        let mut meta = vec![self.media.source_label.clone()];
        if let Some(year) = self.media.year {
            meta.push(year.to_string());
        }
        if let Some(quality) = self.media.quality {
            meta.push(format!("{quality}p"));
        }
        if let Some(runtime_secs) = self.media.runtime_secs {
            meta.push(format_runtime_secs(runtime_secs));
        }
        if self.media.seeds > 0 {
            meta.push(format!("{} seeds", self.media.seeds));
        }
        if !self.media.available {
            // Issue #60: set only by a scan that proved absence or a
            // failed play-time recheck; the card stops presenting the
            // title as playable-looking.
            meta.push("Unavailable".to_string());
        }
        if let Some(episode) = &self.media.episode_label {
            meta.push(episode.clone());
        }
        if self.watched {
            meta.push("Watched".to_string());
        }
        if let Some(rating) = self.media.rating {
            meta.push(format!("{rating:.1}/10"));
        }
        let open_media = self.media.clone();
        let open = Rc::clone(&self.on_open);
        let watch_media = self.media.clone();
        let watch = Rc::clone(&self.on_toggle_watchlist);
        let watch_label = if self.in_watchlist {
            "Remove from watchlist"
        } else {
            "Add to watchlist"
        };
        let watch_icon = if self.in_watchlist {
            IconName::BookmarkCheck
        } else {
            IconName::BookmarkPlus
        };

        div()
            .id(format!("poster-card-{}", self.media.id))
            .group(POSTER_CARD_GROUP)
            .w_48()
            .flex_shrink_0()
            .cursor_pointer()
            .on_click(move |_, window, cx| open(open_media.clone(), window, cx))
            .child(
                v_flex()
                    .gap_2()
                    .child(render_artwork(&self.media, cx))
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .line_clamp(2)
                            .h_10()
                            .overflow_hidden()
                            .text_color(cx.theme().foreground)
                            .child(self.media.title.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .line_clamp(2)
                            .h_8()
                            .overflow_hidden()
                            .text_color(cx.theme().muted_foreground)
                            .child(meta.join(" · ")),
                    )
                    .child(
                        h_flex().gap_2().children(play).child(
                            Button::new(format!("poster-watchlist-{}", watch_media.id))
                                .ghost()
                                .small()
                                .icon(watch_icon)
                                .label(watch_label)
                                .on_click(move |_, window, cx| {
                                    watch(watch_media.clone(), window, cx);
                                }),
                        ),
                    ),
            )
    }
}

/// Short runtime for the card meta line (issue #63): `45 min` under
/// an hour, `2h 1m` at/over it. Pure.
fn format_runtime_secs(runtime_secs: u64) -> String {
    let minutes = runtime_secs / 60;
    if minutes >= 60 {
        format!("{}h {}m", minutes / 60, minutes % 60)
    } else {
        format!("{minutes} min")
    }
}

/// Convenience constructor used by rows/pages.
#[must_use]
pub fn poster_card(
    media: MediaRef,
    in_watchlist: bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
) -> PosterCard {
    PosterCard::new(media, in_watchlist, on_open, on_toggle_watchlist)
}

/// Convert a history/watchlist row into a card reference (title playback).
#[must_use]
pub fn media_from_title(title: &str, source_label: &str) -> MediaRef {
    MediaRef {
        id: title.to_string(),
        title: title.to_string(),
        year: None,
        kind_label: "movie".to_string(),
        source_label: source_label.to_string(),
        quality: None,
        seeds: 0,
        episode_label: None,
        play_target: Some(title.to_string()),
        poster_path: None,
        backdrop_path: None,
        overview: String::new(),
        rating: None,
        genres: Vec::new(),
        cast: Vec::new(),
        kind: MediaKind::Movie,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::format_runtime_secs;

    #[test]
    fn issue63_format_runtime_secs_under_and_over_an_hour() {
        assert_eq!(format_runtime_secs(45 * 60), "45 min");
        assert_eq!(format_runtime_secs(59 * 60 + 59), "59 min");
        assert_eq!(format_runtime_secs(60 * 60), "1h 0m");
        assert_eq!(format_runtime_secs(121 * 60), "2h 1m");
        assert_eq!(format_runtime_secs(0), "0 min");
    }
}
