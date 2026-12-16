//! Poster card (issue #80 B7c, Q8 landscape): 246×132 artwork with
//! on-artwork bookmark/star/progress overlays inside a bordered
//! container, caption below the artwork, and the metadata the source
//! actually knows. Never invents ratings or artwork; a missing poster
//! is the designed typographic fallback (A22), not a bare monogram.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::v_flex;
use gpui_kit::base::{StyledExt as _, h_flex};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonCustomVariant, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{AnyElement, IntoElement, ParentElement as _, RenderOnce, Styled as _, Window, div};
use gpui_kit::{InteractiveElement as _, StatefulInteractiveElement as _, StyledImage as _};

use crate::vistora::services::history_service::format_position;
use crate::vistora::services::{MediaKind, MediaRef};
use crate::vistora::theme::{CREAM_BUTTON, CREAM_BUTTON_FOREGROUND};

/// Open-details callback.
pub(crate) type OpenHandler = Rc<dyn Fn(MediaRef, &mut Window, &mut gpui_kit::App)>;
/// Toggle-watchlist callback.
pub(crate) type WatchlistHandler = Rc<dyn Fn(MediaRef, &mut Window, &mut gpui_kit::App)>;
/// Quick-play callback (resume without opening Details).
pub(crate) type PlayHandler = Rc<dyn Fn(MediaRef, &mut Window, &mut gpui_kit::App)>;

/// Cream play/resume button (issue #80 B7a verified pattern, shared by
/// the Home hero, Continue featured panel, and Details play actions):
/// the custom variant supplies solid cream hover/active, and the
/// instance `.bg`/`.text_color` refinements make the rest state solid
/// cream. Callers chain `.icon(..).label(..).on_click(..)` as usual.
pub(crate) fn cream_button(id: impl Into<gpui_kit::ElementId>, cx: &mut gpui_kit::App) -> Button {
    let cream = gpui_kit::rgb(CREAM_BUTTON);
    let cream_foreground = gpui_kit::rgb(CREAM_BUTTON_FOREGROUND);
    Button::new(id)
        .custom(
            ButtonCustomVariant::new(cx)
                .color(cream.into())
                .foreground(cream_foreground.into())
                .hover(cream.into())
                .hover_foreground(cream_foreground.into())
                .active(cream.into()),
        )
        .bg(cream)
        .text_color(cream_foreground)
}

/// `"Resume at {mm:ss}"` for a resume position over 3 seconds, else empty.
/// Mirrors home.rs's hero chip text (and its `format_position` shape);
/// the near-end case is settled at apply time in the player, so any
/// position the history layer accepted is labelled here.
pub(crate) fn episode_resume_label(position: Option<u64>) -> String {
    position
        .filter(|secs| *secs > 3)
        .map_or_else(String::new, |secs| {
            format!("Resume at {}", format_position(Some(secs)))
        })
}

/// Primary play-button label: resume text when the selected item/episode
/// has a usable resume position, else plain `"Play"`.
pub(crate) fn play_button_label(position: Option<u64>) -> String {
    let label = episode_resume_label(position);
    if label.is_empty() {
        "Play".to_string()
    } else {
        label
    }
}

/// Hover group shared by a card and its artwork: the (stateful) card carries
/// `InteractiveElement::group`, the artwork refines its border via
/// `group_hover`. Group hitboxes are a paint-time push/pop stack, so reusing
/// one name for every card still scopes the feedback to the hovered card.
const POSTER_CARD_GROUP: &str = "poster-card";

/// A single media poster card.
#[derive(IntoElement)]
pub(crate) struct PosterCard {
    media: MediaRef,
    in_watchlist: bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
    on_play: Option<PlayHandler>,
    watched: bool,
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
            on_play: None,
            watched: false,
        }
    }

    /// Mark this card's episode watched (issue #63 local series
    /// grouping): the meta line gains a `Watched` tag. Default cards
    /// (every other surface) are unchanged.
    #[must_use]
    pub const fn with_watched(mut self, watched: bool) -> Self {
        self.watched = watched;
        self
    }

    /// Offer a quick-play (resume) button in addition to the details
    /// click (#56). Used by rows whose items are resumable.
    #[must_use]
    pub fn with_play(mut self, on_play: PlayHandler) -> Self {
        self.on_play = Some(on_play);
        self
    }
}

/// Card width: the B1 frame's 246px landscape card
/// (`figma/bold/home-cinematic.svg` card rects 246×132) as rems at the
/// 16px base.
const CARD_WIDTH_REMS: f32 = 15.375; // 246px

/// Landscape artwork area (`rems(8.25)` = 132px, frame geometry): cached
/// image covering the area when present, otherwise the A22 typographic
/// fallback — a sidebar→secondary gradient with the centred title
/// (line-clamped, so long titles ellipsize instead of overflowing).
/// On-artwork overlays (bookmark, star badge, progress bar) are layered
/// over this by the caller.
fn render_artwork(media: &MediaRef, cx: &mut gpui_kit::App) -> impl IntoElement {
    let layer = media.poster_path.as_ref().map_or_else(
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
                .px_2()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_center()
                        .line_clamp(2)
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
    );
    div()
        .relative()
        .w_full()
        .h(gpui_kit::rems(8.25))
        .overflow_hidden()
        .bg(cx.theme().secondary)
        .child(layer)
}

/// Watchlist bookmark pinned to the artwork's top-right, inside a
/// translucent circle so the ghost icon button reads over any artwork.
/// The button keeps its T9c tooltip/accessible name and `poster-watchlist-*`
/// id; only its placement moved (bottom row → artwork).
fn bookmark_overlay(button: Button, cx: &mut gpui_kit::App) -> AnyElement {
    div()
        .absolute()
        .top_1()
        .right_1()
        .rounded_full()
        .bg(cx.theme().background.alpha(0.6))
        .p_1()
        .child(button)
        .into_any_element()
}

/// Star rating badge pinned to the artwork's bottom-right (Q9: the
/// `IconName::Star` icon, never a ★ glyph): amber star + the plain
/// `{rating:.1}` value on a translucent dark pill.
fn star_badge(rating: f64, cx: &mut gpui_kit::App) -> AnyElement {
    h_flex()
        .absolute()
        .bottom_1()
        .right_1()
        .items_center()
        .gap_1()
        .rounded_full()
        .bg(cx.theme().background.alpha(0.65))
        .px_2()
        .py_0p5()
        .child(
            Icon::new(IconName::Star)
                .size_3()
                .text_color(cx.theme().primary),
        )
        .child(
            div()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().foreground)
                .child(format!("{rating:.1}")),
        )
        .into_any_element()
}

/// Thin resume-progress bar pinned to the artwork's bottom edge when
/// the media carries a known `progress` fraction (#56, #80 B7c). The
/// card never fabricates progress: unknown fractions render nothing
/// (no reserved slot — the bar overlays the artwork now, so caption
/// alignment no longer depends on it).
fn render_progress(media: &MediaRef, cx: &mut gpui_kit::App) -> Option<AnyElement> {
    let fraction = media.progress?.clamp(0.0, 1.0);
    Some(
        div()
            .absolute()
            .bottom_0()
            .left_0()
            .right_0()
            .h_1()
            .bg(cx.theme().foreground.alpha(0.25))
            .child(
                div()
                    .h_1()
                    .bg(cx.theme().primary)
                    .w(gpui_kit::relative(fraction)),
            )
            .into_any_element(),
    )
}

/// Caption zone inside the bordered container, below the artwork:
/// title, meta line (rating excluded — the star badge shows it), and
/// the optional PLAY button (with-play cards only, B7c/A16 caps).
fn caption_zone(
    title: &str,
    meta: Vec<String>,
    play: Option<Button>,
    cx: &mut gpui_kit::App,
) -> impl IntoElement {
    v_flex()
        .gap_1()
        .px_3()
        .py_2()
        .child(
            div()
                .text_sm()
                .font_semibold()
                .line_clamp(2)
                .h_10()
                .overflow_hidden()
                .text_color(cx.theme().foreground)
                .child(title.to_string()),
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
        .when_some(play, |this, play_button| {
            this.child(h_flex().child(play_button))
        })
}

/// Caption meta segments for `media` (issue #80 B7d frame order):
/// source (skipped when empty — Watchlist cards clear it so the frame
/// caption `year · Resume at …` leads), year, resume position and
/// watched percent (only when history knows them), then
/// quality/runtime/seeds/unavailable/episode/watched. The rating is
/// deliberately absent: the on-artwork star badge shows it (B7c).
/// Pure so the segment order is unit-testable without rendering.
fn meta_segments(media: &MediaRef, watched: bool) -> Vec<String> {
    let mut meta = Vec::new();
    if !media.source_label.is_empty() {
        meta.push(media.source_label.clone());
    }
    if let Some(year) = media.year {
        meta.push(year.to_string());
    }
    if let Some(position) = media.resume_position_secs {
        meta.push(format!("Resume at {}", format_position(Some(position))));
    }
    if let Some(progress) = media.progress {
        meta.push(format!("{:.0}% watched", progress.clamp(0.0, 1.0) * 100.0));
    }
    if let Some(quality) = media.quality {
        meta.push(format!("{quality}p"));
    }
    if let Some(runtime_secs) = media.runtime_secs {
        meta.push(format_runtime_secs(runtime_secs));
    }
    if media.seeds > 0 {
        meta.push(format!("{} seeds", media.seeds));
    }
    if !media.available {
        // Issue #60: set only by a scan that proved absence or a
        // failed play-time recheck; the card stops presenting the
        // title as playable-looking.
        meta.push("Unavailable".to_string());
    }
    if let Some(episode) = &media.episode_label {
        meta.push(episode.clone());
    }
    if watched {
        meta.push("Watched".to_string());
    }
    meta
}

impl RenderOnce for PosterCard {
    fn render(self, _window: &mut Window, cx: &mut gpui_kit::App) -> impl IntoElement {
        let meta = meta_segments(&self.media, self.watched);
        let open_media = self.media.clone();
        let open = Rc::clone(&self.on_open);
        let watch_media = self.media.clone();
        let watch = Rc::clone(&self.on_toggle_watchlist);
        let play = self.on_play.as_ref().map(|handler| {
            let media = self.media.clone();
            let handler = Rc::clone(handler);
            Button::new(format!("poster-play-{}", media.id))
                .primary()
                .small()
                .icon(IconName::Play)
                .label("PLAY")
                .on_click(move |_, window, cx| handler(media.clone(), window, cx))
        });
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
        let watch_button = Button::new(format!("poster-watchlist-{}", watch_media.id))
            .ghost()
            .small()
            .icon(watch_icon)
            .accessibility_label(watch_label)
            .tooltip(watch_label)
            .text_color(cx.theme().foreground)
            .on_click(move |_, window, cx| {
                watch(watch_media.clone(), window, cx);
            });
        let hover_border = cx.theme().primary;
        let progress = render_progress(&self.media, cx);

        div()
            .id(format!("poster-card-{}", self.media.id))
            .group(POSTER_CARD_GROUP)
            .w(gpui_kit::rems(CARD_WIDTH_REMS))
            .flex_shrink_0()
            .cursor_pointer()
            .on_click(move |_, window, cx| open(open_media.clone(), window, cx))
            .child(
                v_flex()
                    .rounded_lg()
                    .bg(cx.theme().background)
                    .border_1()
                    .border_color(cx.theme().border)
                    // Whole-card hover (see POSTER_CARD_GROUP): refine only
                    // the border color, leaving the rest of the style intact.
                    // The container's own overflow clips the artwork's top
                    // corners to this radius (details hero precedent).
                    .group_hover(POSTER_CARD_GROUP, |style| {
                        style.border_color(hover_border)
                    })
                    .overflow_hidden()
                    .child(
                        div()
                            .relative()
                            .child(render_artwork(&self.media, cx))
                            .child(bookmark_overlay(watch_button, cx))
                            .when_some(self.media.rating, |this, rating| {
                                this.child(star_badge(rating, cx))
                            })
                            .when_some(progress, gpui_kit::ParentElement::child),
                    )
                    .child(caption_zone(&self.media.title, meta, play, cx)),
            )
    }
}

/// Short runtime for the card meta line (issue #63): `45 min` under
/// an hour, `2h 1m` at/over it. Pure.
pub(crate) fn format_runtime_secs(runtime_secs: u64) -> String {
    let minutes = runtime_secs / 60;
    if minutes >= 60 {
        format!("{}h {}m", minutes / 60, minutes % 60)
    } else {
        format!("{minutes} min")
    }
}

/// Convenience constructor used by rows/pages.
#[must_use]
pub(crate) fn poster_card(
    media: MediaRef,
    in_watchlist: bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
) -> PosterCard {
    PosterCard::new(media, in_watchlist, on_open, on_toggle_watchlist)
}

/// Convert a history/watchlist row into a card reference (title playback).
#[must_use]
pub(crate) fn media_from_title(title: &str, source_label: &str) -> MediaRef {
    MediaRef {
        id: title.to_string(),
        title: title.to_string(),
        year: None,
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
    use super::{episode_resume_label, format_runtime_secs, meta_segments, play_button_label};
    use crate::vistora::services::MediaRef;

    #[test]
    fn meta_segments_skip_empty_source_and_place_resume_after_year() {
        // Watchlist frame caption: `2014 · Resume at 09:06 · 9% watched`
        // (empty source skipped, resume + percent right after the year).
        let media = MediaRef {
            source_label: String::new(),
            year: Some(2014),
            resume_position_secs: Some(546),
            progress: Some(0.09),
            rating: Some(4.5),
            ..MediaRef::default()
        };
        assert_eq!(
            meta_segments(&media, false),
            ["2014", "Resume at 09:06", "9% watched"]
        );
        // A known source still leads, and the rating never re-enters
        // the caption (the star badge carries it, B7c).
        let sourced = MediaRef {
            source_label: "History".to_string(),
            ..media.clone()
        };
        assert_eq!(
            meta_segments(&sourced, false),
            ["History", "2014", "Resume at 09:06", "9% watched"]
        );
        // No resume facts: no resume segments, nothing fabricated.
        let bare = MediaRef {
            year: Some(2024),
            ..MediaRef::default()
        };
        assert_eq!(meta_segments(&bare, false), ["2024"]);
    }

    #[test]
    fn play_button_label_resumes_only_above_three_seconds() {
        assert_eq!(play_button_label(None), "Play");
        assert_eq!(play_button_label(Some(0)), "Play");
        assert_eq!(play_button_label(Some(3)), "Play");
        assert_eq!(play_button_label(Some(4)), "Resume at 00:04");
        assert_eq!(play_button_label(Some(65)), "Resume at 01:05");
        assert_eq!(play_button_label(Some(3661)), "Resume at 1:01:01");
    }

    #[test]
    fn episode_resume_label_is_empty_at_or_below_three_seconds() {
        assert_eq!(episode_resume_label(None), "");
        assert_eq!(episode_resume_label(Some(3)), "");
        assert_eq!(episode_resume_label(Some(83)), "Resume at 01:23");
    }

    #[test]
    fn issue63_format_runtime_secs_under_and_over_an_hour() {
        assert_eq!(format_runtime_secs(45 * 60), "45 min");
        assert_eq!(format_runtime_secs(59 * 60 + 59), "59 min");
        assert_eq!(format_runtime_secs(60 * 60), "1h 0m");
        assert_eq!(format_runtime_secs(121 * 60), "2h 1m");
        assert_eq!(format_runtime_secs(0), "0 min");
    }
}
