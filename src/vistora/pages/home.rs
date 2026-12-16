//! Home dashboard. Every section is fed by a real source — watch history
//! (hero + continue watching) and the local library (recently added).
//! Trending/popular rows arrive only with a real catalog API (Phase 3);
//! until then they are omitted rather than faked.

use gpui_kit::assets::IconName;
use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::Button;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement as _, Styled as _, StyledImage as _, div, px, rems,
    rgb,
};

use crate::vistora::theme::{
    HERO_SCRIM, HERO_SCRIM_BOTTOM_END_ALPHA, HERO_SCRIM_LEFT_END_ALPHA, HERO_SCRIM_LEFT_START_ALPHA,
};

use crate::vistora::components::collections::{
    CollectionActionHandler, CollectionSummary, collections_row,
};
use crate::vistora::components::poster_card::{
    OpenHandler, PlayHandler, WatchlistHandler, cream_button, media_from_title,
};
use crate::vistora::components::sidebar::SelectHandler;
use crate::vistora::services::history_service::{
    HistoryItem, format_position, hero_match, is_in_progress, progress_fraction,
};
use crate::vistora::services::library_service;
use crate::vistora::services::ratings_service::RatingItem;
use crate::vistora::services::recommender::{self, RatingSignal, WatchedSignal, WatchlistSignal};
use crate::vistora::services::stats_service::{StatsSnapshot, format_tracked_duration};
use crate::vistora::services::visibility_service::VisibilityPolicy;
use crate::vistora::services::watchlist_service::WatchlistItem;
use crate::vistora::services::{MediaKind, MediaRef};
use crate::vistora::state::home_state::HomeDerivations;

use super::home_sections::{
    HomeHistoryInputs, HomeLocalInputs, RemoteRowsInputs, history_section, home_local_section,
    recommendation_rows_section, remote_rows_section,
};

/// The hero title: the most recent history row that is not known to be
/// completed (#56), falling back to the newest row when every entry is
/// finished (so the hero still shows *something* the user played).
fn hero_item(history: &[HistoryItem]) -> Option<&HistoryItem> {
    history
        .iter()
        .find(|item| item.completed != Some(true))
        .or_else(|| history.first())
}

/// Caption for the hero progress bar (e.g. `9% watched` for a 0.09
/// fraction): the fraction clamped to `0.0..=1.0`, rounded to the
/// nearest whole percent. Pure, mirroring `format_position`'s role
/// for the resume chip beside it.
fn hero_progress_caption(fraction: f32) -> String {
    format!("{:.0}% watched", fraction.clamp(0.0, 1.0) * 100.0)
}

/// Home's Continue Watching cards: only in-progress rows (the same
/// predicate the dedicated page uses), each carrying its honest resume
/// fraction when both position and duration are known (#56).
///
/// Enrichment (T9b, verdict V5): each row is first matched against
/// `pool` with the same [`hero_match`] the hero uses (normalized-title
/// exact match plus kind compatibility); a matched row clones the pool
/// ref so year/rating/genres/poster/backdrop/quality/runtime/seeds
/// flow through when known, then the history identity overwrites
/// exactly as `render_hero` does — title, `History` source label,
/// episode label, series kind for episode rows, play target, and the
/// history-derived progress. Unmatched rows stay bare
/// `media_from_title` refs (honest: nothing is invented).
fn continue_watching_items<B: std::borrow::Borrow<MediaRef>>(
    history: &[HistoryItem],
    pool: &[B],
) -> Vec<MediaRef> {
    // Pool index by normalized title (issue #125): candidates keep
    // pool order per title, so the first kind-compatible candidate
    // is exactly the ref `hero_match` would scan to, without a
    // per-row pool scan.
    let mut by_title: std::collections::HashMap<String, Vec<&MediaRef>> =
        std::collections::HashMap::new();
    for media in pool {
        let media = media.borrow();
        by_title
            .entry(crate::util::normalize(&media.title))
            .or_default()
            .push(media);
    }
    history
        .iter()
        .filter(|item| is_in_progress(item))
        .map(|item| {
            let wanted = crate::util::normalize(&item.title);
            let matched = if wanted.is_empty() {
                None
            } else {
                by_title.get(&wanted).and_then(|candidates| {
                    candidates
                        .iter()
                        .find(|media| item.kind.shares_bucket(media.kind))
                        .copied()
                })
            };
            let mut media = matched
                .cloned()
                .unwrap_or_else(|| media_from_title(&item.title, "History"));
            // History identity always wins, exactly as in render_hero:
            // play the recorded title/episode, not the pool row's own
            // target, and never a pool row's progress over history's.
            media.title.clone_from(&item.title);
            media.source_label = "History".to_string();
            media.episode_label.clone_from(&item.episode_label);
            if item.kind == MediaKind::Episode {
                media.kind = MediaKind::Episode;
            }
            media.play_target = Some(item.title.clone());
            media.progress = progress_fraction(item.position_secs, item.duration_secs);
            media
        })
        .collect()
}

/// Home's Continue Watching section (issue #80 B7g): the heading row
/// carries the frame's "SEE ALL →" ghost button at its right end
/// (B1 Q5 verdict: an in-app command is a Button, not a link), wired
/// through the sidebar's [`SelectHandler`] to the Continue Watching
/// page. The trailing arrow rides as a custom Button child: the
/// crate's `icon()` is leading-only, but its content row appends
/// `children` after the label (gpui-component `button.rs` render),
/// so `.label("SEE ALL").child(arrow)` puts the arrow last while the
/// accessible name still comes from the label. The scroll row below
/// mirrors `poster_row_with_play`'s internals exactly (same
/// `poster-row` id, axis-locked wheel routing, quick-play cards);
/// `poster_row_with_play` itself is untouched for every other row.
/// The four SESSION METRICS strip texts (issue #80 B7g, frame
/// `home-cinematic.svg` strip row): the caps section label, tracked
/// watch time via [`format_tracked_duration`] uppercased, tracked
/// plays, and the tracked/untracked coverage split — all bound to
/// the snapshot fields, never invented.
fn metrics_strip_texts(stats: &StatsSnapshot) -> [String; 4] {
    [
        "SESSION METRICS".to_string(),
        format!(
            "{} TRACKED WATCH TIME",
            format_tracked_duration(stats.total_watched_secs).to_uppercase()
        ),
        format!("{} TRACKED PLAYS", stats.total_plays_tracked),
        format!(
            "{} TRACKED · {} UNTRACKED",
            stats.tracked_entries, stats.untracked_entries
        ),
    ]
}

/// Signal-bar heights (px) from the frame strip rects
/// (`home-cinematic.svg`: five 2px-wide primary bars at x171…191,
/// heights 8/14/10/18/12, tops aligned).
const METRICS_BAR_HEIGHTS_PX: [f32; 5] = [8., 14., 10., 18., 12.];

/// The SESSION METRICS strip (issue #80 B7g, Q7 verdict): a static,
/// non-interactive summary bound to [`StatsSnapshot`] — signal bars
/// at left, then the four [`metrics_strip_texts`] spread across the
/// row. Frame geometry: strip fill `#090A0B` rx6 with a `#2B2C2E`
/// stroke, amber (`#E8A347`) bars and first label, muted labels
/// after (token approximations: `secondary` fill, `border` stroke,
/// `rounded_lg`, `px_5 py_3`). Caller gates on
/// `stats.total_entries > 0`.
fn metrics_strip(stats: &StatsSnapshot, cx: &mut App) -> impl IntoElement {
    let texts = metrics_strip_texts(stats);
    let primary = cx.theme().primary;
    let muted = cx.theme().muted_foreground;
    let bars = h_flex().items_start().gap_1().children(
        METRICS_BAR_HEIGHTS_PX
            .into_iter()
            .map(|height| div().w(px(2.)).h(px(height)).bg(primary).into_any_element()),
    );
    div()
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(cx.theme().border)
        .bg(cx.theme().secondary)
        .px_5()
        .py_3()
        .child(h_flex().items_center().gap_4().child(bars).child(
            h_flex().flex_1().items_center().justify_between().children(
                texts.into_iter().enumerate().map(|(index, text)| {
                    let mut label = div().text_xs().whitespace_nowrap();
                    label = if index == 0 {
                        label.font_semibold().text_color(primary)
                    } else {
                        label.font_medium().text_color(muted)
                    };
                    label.child(text).into_any_element()
                }),
            ),
        ))
}

/// Translucent dark pill for one hero metadata fact (B7c): sits on the
/// artwork scrims, so fill and border carry alpha over the theme tokens.
fn hero_chip(content: AnyElement, cx: &mut App) -> AnyElement {
    div()
        .rounded_full()
        .bg(cx.theme().background.alpha(0.55))
        .border_1()
        .border_color(cx.theme().border.alpha(0.35))
        .px_2()
        .py_0p5()
        .child(content)
        .into_any_element()
}

/// Derived hero content shared by the hero sub-builders (issue #126).
struct HeroPrep {
    media: MediaRef,
    eyebrow: String,
    overview: String,
    genres: String,
    rating: Option<f64>,
    year: Option<i64>,
}

fn hero_prep(latest: &HistoryItem, enriched: Option<&MediaRef>) -> HeroPrep {
    let mut hero_media = enriched.cloned().unwrap_or_else(|| {
        let mut media = media_from_title(&latest.title, "History");
        media.episode_label.clone_from(&latest.episode_label);
        if latest.kind == MediaKind::Episode {
            media.kind = MediaKind::Episode;
        }
        media
    });
    // History identity always wins for the actions: play the recorded
    // title/episode, not the matched pool row's own target.
    hero_media.title.clone_from(&latest.title);
    hero_media.source_label = "History".to_string();
    hero_media.episode_label.clone_from(&latest.episode_label);
    if latest.kind == MediaKind::Episode {
        hero_media.kind = MediaKind::Episode;
    }
    hero_media.play_target = Some(latest.title.clone());
    hero_media.progress = progress_fraction(latest.position_secs, latest.duration_secs);
    let mut eyebrow = "Continue watching".to_string();
    if let Some(episode) = &latest.episode_label {
        eyebrow = format!("Continue watching · {episode}");
    }
    // Enrichment facts come only from the matched ref (never invented).
    let overview = enriched.map_or_else(String::new, |media| media.overview.clone());
    let genres = enriched.map_or_else(String::new, |media| media.genres.join(" · "));
    let rating = enriched.and_then(|media| media.rating);
    let year = enriched.and_then(|media| media.year);
    HeroPrep {
        media: hero_media,
        eyebrow,
        overview,
        genres,
        rating,
        year,
    }
}

fn hero_background_layer(
    latest: &HistoryItem,
    enriched: Option<&MediaRef>,
    cx: &mut App,
) -> AnyElement {
    let foreground = cx.theme().foreground;
    let artwork = enriched.and_then(|media| {
        media
            .poster_path
            .as_ref()
            .or(media.backdrop_path.as_ref())
            .cloned()
    });
    artwork.map_or_else(
        || {
            // No-artwork fallback (home-noart.svg): diagonal
            // sidebar→secondary gradient — 135deg runs top-left to
            // bottom-right (angle 0 = top, clockwise, gpui-pre
            // color.rs) — plus a giant watermark initial at the
            // frame's spot (x1020/y496 of the 1132-wide hero, 330px
            // bold at 9% white), clipped by the hero's overflow.
            let initial = latest
                .title
                .chars()
                .find(|c| c.is_alphanumeric())
                .unwrap_or('•')
                .to_uppercase()
                .to_string();
            div()
                .absolute()
                .inset_0()
                .overflow_hidden()
                .bg(gpui_kit::linear_gradient(
                    135.,
                    gpui_kit::linear_color_stop(cx.theme().sidebar, 0.),
                    gpui_kit::linear_color_stop(cx.theme().secondary, 1.),
                ))
                .child(
                    div()
                        .absolute()
                        .right_12()
                        .bottom_6()
                        .text_size(rems(20.625))
                        .font_bold()
                        .text_color(foreground.alpha(0.09))
                        .child(initial),
                )
                .into_any_element()
        },
        |path| {
            gpui_kit::img(path)
                .absolute()
                .inset_0()
                .w_full()
                .h_full()
                .object_fit(gpui_kit::ObjectFit::Cover)
                .into_any_element()
        },
    )
}

fn hero_meta_row(prep: &HeroPrep, cx: &mut App) -> Option<AnyElement> {
    if prep.genres.is_empty() && prep.year.is_none() && prep.rating.is_none() {
        return None;
    }
    let foreground = cx.theme().foreground;
    let mut row = h_flex().gap_2().flex_wrap();
    if let Some(year) = prep.year {
        row = row.child(hero_chip(
            div()
                .text_xs()
                .text_color(foreground)
                .child(year.to_string())
                .into_any_element(),
            cx,
        ));
    }
    if !prep.genres.is_empty() {
        row = row.child(hero_chip(
            div()
                .text_xs()
                .text_color(foreground)
                .child(prep.genres.clone())
                .into_any_element(),
            cx,
        ));
    }
    if let Some(rating) = prep.rating {
        row = row.child(hero_chip(
            h_flex()
                .items_center()
                .gap_1()
                .child(
                    Icon::new(IconName::Star)
                        .size_3()
                        .text_color(cx.theme().primary),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(foreground)
                        .child(format!("{rating:.1}/10")),
                )
                .into_any_element(),
            cx,
        ));
    }
    Some(row.into_any_element())
}

fn hero_resume_chip(latest: &HistoryItem, cx: &mut App) -> AnyElement {
    let foreground = cx.theme().foreground;
    let background = cx.theme().background;
    h_flex()
        .child(
            div()
                .rounded_full()
                .bg(background.alpha(0.65))
                .border_1()
                .border_color(foreground.alpha(0.25))
                .px_3()
                .py_1()
                .child(div().text_xs().text_color(foreground).child(format!(
                    "Resume at {}",
                    format_position(latest.position_secs)
                ))),
        )
        .into_any_element()
}

fn hero_progress_row(fraction: f32, cx: &mut App) -> AnyElement {
    let fraction = fraction.clamp(0.0, 1.0);
    let foreground = cx.theme().foreground;
    h_flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .w_56()
                .h_1()
                .rounded_full()
                .bg(foreground.alpha(0.25))
                .child(
                    div()
                        .h_1()
                        .rounded_full()
                        .bg(cx.theme().primary)
                        .w(gpui_kit::relative(fraction)),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(foreground.alpha(0.85))
                .child(hero_progress_caption(fraction)),
        )
        .into_any_element()
}

fn hero_actions(
    prep: &HeroPrep,
    on_play: &PlayHandler,
    on_open: &OpenHandler,
    cx: &mut App,
) -> AnyElement {
    let play_media = prep.media.clone();
    let play = on_play.clone();
    let open_media = prep.media.clone();
    let open = on_open.clone();
    let foreground = cx.theme().foreground;
    let background = cx.theme().background;
    div()
        .pt_2()
        .child(
            h_flex()
                .gap_3()
                .child(
                    cream_button("hero-play", cx)
                        .icon(IconName::Play)
                        .label("PLAY")
                        .on_click(move |_, window, cx| {
                            play(play_media.clone(), window, cx);
                        }),
                )
                .child(
                    // Outline on scrim (B7a verdict): instance
                    // bg/text/border refinements win at rest
                    // over the outline variant.
                    Button::new("hero-details")
                        .outline()
                        .bg(background.alpha(0.45))
                        .text_color(foreground)
                        .border_color(foreground.alpha(0.35))
                        .label("DETAILS")
                        .on_click(move |_, window, cx| {
                            open(open_media.clone(), window, cx);
                        }),
                ),
        )
        .into_any_element()
}

/// Cinematic hero for the most recently played (unfinished) title
/// (issue #80 B1 frame / B7c): a full-bleed layered backdrop — artwork
/// (poster preferred over backdrop, as before) or the designed
/// gradient+watermark no-art fallback — under left/bottom gradient
/// scrims, with the eyebrow/title/meta/overview/resume/progress/actions
/// block anchored bottom-left.
fn render_hero(
    latest: &HistoryItem,
    enriched: Option<&MediaRef>,
    on_play: &PlayHandler,
    on_open: &OpenHandler,
    cx: &mut App,
) -> impl IntoElement {
    let foreground = cx.theme().foreground;
    let prep = hero_prep(latest, enriched);
    let background_layer = hero_background_layer(latest, enriched, cx);
    div()
        // Frame hero height: image rect y70 h450 in the 1280 canvas
        // (home-cinematic.svg) = rems(28.125) at the 16px base.
        // Minimum height, not fixed (issue #80 B7f, same construction
        // as the Details hero): the in-flow content wrapper grows
        // the hero when its natural height exceeds 450px; the flex
        // container's `justify_end` bottom-anchors the wrapper
        // whenever the `min_h` wins. Absolute `inset_0` layers size
        // against the final container box.
        .relative()
        .flex()
        .flex_col()
        .justify_end()
        .min_h(rems(28.125))
        .overflow_hidden()
        .child(background_layer)
        // Left scrim (90deg = left→right): HERO_SCRIM .88→.10. The
        // pinned two-stop gradient omits the frame's .58 mid stop.
        .child(
            div()
                .absolute()
                .inset_0()
                .bg(gpui_kit::linear_gradient(
                    90.,
                    gpui_kit::linear_color_stop(
                        rgb(HERO_SCRIM).alpha(HERO_SCRIM_LEFT_START_ALPHA),
                        0.,
                    ),
                    gpui_kit::linear_color_stop(
                        rgb(HERO_SCRIM).alpha(HERO_SCRIM_LEFT_END_ALPHA),
                        1.,
                    ),
                )),
        )
        // Bottom scrim (180deg = top→bottom): transparent→.52
        // (details.rs precedent shape).
        .child(
            div()
                .absolute()
                .inset_0()
                .bg(gpui_kit::linear_gradient(
                    180.,
                    gpui_kit::linear_color_stop(rgb(HERO_SCRIM).alpha(0.), 0.),
                    gpui_kit::linear_color_stop(
                        rgb(HERO_SCRIM).alpha(HERO_SCRIM_BOTTOM_END_ALPHA),
                        1.,
                    ),
                )),
        )
        .child(
            v_flex()
                .relative()
                .gap_3()
                .p_8()
                .child(
                    div()
                        .text_xs()
                        .font_semibold()
                        .text_color(cx.theme().primary)
                        .child(prep.eyebrow.clone()),
                )
                .child(
                    div()
                        // Frame title size: 48px (home-cinematic.svg
                        // title font-size="48") = rems(3).
                        .text_size(rems(3.))
                        .font_bold()
                        .line_clamp(2)
                        .overflow_hidden()
                        .text_color(foreground)
                        .child(latest.title.clone()),
                )
                .when_some(hero_meta_row(&prep, cx), gpui_kit::ParentElement::child)
                .when(!prep.overview.is_empty(), |this| {
                    this.child(
                        div()
                            .text_sm()
                            .line_clamp(3)
                            .overflow_hidden()
                            .max_w(rems(40.))
                            .text_color(foreground.alpha(0.85))
                            .child(prep.overview.clone()),
                    )
                })
                .when(latest.position_secs.is_some(), |this| {
                    this.child(hero_resume_chip(latest, cx))
                })
                // Hero progress bar (T9b shape, B7c scrim restyle): only
                // when the fraction is known, never fabricated. Track is
                // w_56 (224px) at h_1; on the scrims the track is
                // translucent foreground and the caption foreground at
                // 85% (A10 strength), fill stays primary.
                .when_some(prep.media.progress, |this, fraction| {
                    this.child(hero_progress_row(fraction, cx))
                })
                .child(hero_actions(&prep, on_play, on_open, cx))
        )
}

/// The 16 most recently added local titles for Home's row, by file
/// mtime captured during the background library scan. The shared
/// `library` slice keeps its path-sorted order for Explore/Library.
fn recently_added_take(library: &[MediaRef]) -> Vec<MediaRef> {
    // Top-16 selection without sorting the rest (issue #125); the
    // result is the full recently-added order's 16-row prefix.
    library_service::recently_added_top(library, 16)
        .into_iter()
        .cloned()
        .collect()
}

/// Recommendation signals for Home, from the params it already
/// receives: one per history row. `HistoryItem` carries the
/// tmdb_id/genres recorded at play time (#29); rows recorded by the
/// CLI (or before #29) may lack them, so those are enriched from a
/// pool media of the same (normalized) title when one is at hand,
/// and otherwise contribute only watch-exclusion and kind.
fn history_signals<B: std::borrow::Borrow<MediaRef>>(
    history: &[HistoryItem],
    pool: &[B],
) -> Vec<WatchedSignal> {
    // First pool ref per normalized title (issue #125), built once
    // instead of a find-scan per history row; first-wins preserves
    // the previous find order exactly (including the empty needle).
    let mut by_title: std::collections::HashMap<String, &MediaRef> =
        std::collections::HashMap::new();
    for media in pool {
        let media = media.borrow();
        by_title
            .entry(crate::util::normalize(&media.title))
            .or_insert(media);
    }
    history
        .iter()
        .map(|item| {
            let mut signal = WatchedSignal::from_history_item(item);
            let needle = crate::util::normalize(&item.title);
            if let Some(media) = by_title.get(&needle).copied() {
                let enriched = WatchedSignal::from_media(media);
                if signal.tmdb_id.is_none() {
                    signal.tmdb_id = enriched.tmdb_id;
                }
                if signal.genres.is_empty() {
                    signal.genres = enriched.genres;
                }
                if signal.kind == MediaKind::Generic {
                    signal.kind = enriched.kind;
                }
            }
            signal
        })
        .collect()
}

/// Pool lookup indexes for the issue #65 enrichment join (issue
/// #125): first pool ref per TMDB id, per exact id, and per
/// normalized title, built once per signals build instead of up to
/// three find-scans per row. First-wins per key preserves the
/// previous sequential-find order exactly.
struct PoolIndex<'a> {
    tmdb: std::collections::HashMap<String, &'a MediaRef>,
    id: std::collections::HashMap<&'a str, &'a MediaRef>,
    title: std::collections::HashMap<String, &'a MediaRef>,
}

impl<'a> PoolIndex<'a> {
    fn new<B: std::borrow::Borrow<MediaRef>>(pool: &'a [B]) -> Self {
        let mut index = Self {
            tmdb: std::collections::HashMap::new(),
            id: std::collections::HashMap::new(),
            title: std::collections::HashMap::new(),
        };
        for media in pool {
            let media = media.borrow();
            if let Some(tmdb) = recommender::media_tmdb_id(media) {
                index.tmdb.entry(tmdb).or_insert(media);
            }
            index.id.entry(media.id.as_str()).or_insert(media);
            index
                .title
                .entry(crate::util::normalize(&media.title))
                .or_insert(media);
        }
        index
    }

    /// First pool ref matching by TMDB id, then exact id, then
    /// normalized title (issue #65), as the previous `pool_match`
    /// find-scans resolved.
    fn find(&self, tmdb_id: Option<&str>, id: &str, title: &str) -> Option<&'a MediaRef> {
        if let Some(tmdb) = tmdb_id.map(str::trim).filter(|value| !value.is_empty())
            && let Some(media) = self.tmdb.get(tmdb)
        {
            return Some(media);
        }
        if let Some(media) = self.id.get(id) {
            return Some(media);
        }
        let needle = crate::util::normalize(title);
        if needle.is_empty() {
            return None;
        }
        self.title.get(&needle).copied()
    }
}

/// Watchlist signals for Home (issue #65): persisted rows carry no
/// genres, so each is joined to a pool ref (tmdb-id, then id, then
/// title) to borrow genres/TMDB id/episode label when missing.
/// Unmatched rows contribute title/id evidence (and exclusion) only.
fn watchlist_signals<B: std::borrow::Borrow<MediaRef>>(
    watchlist: &[WatchlistItem],
    pool: &[B],
) -> Vec<WatchlistSignal> {
    let pool_index = PoolIndex::new(pool);
    watchlist
        .iter()
        .map(|item| {
            let mut signal = WatchlistSignal::from_watchlist_item(item);
            if let Some(media) =
                pool_index.find(signal.tmdb_id.as_deref(), &signal.id, &signal.title)
            {
                if signal.tmdb_id.is_none() {
                    signal.tmdb_id = recommender::media_tmdb_id(media);
                }
                if signal.genres.is_empty() {
                    signal.genres.clone_from(&media.genres);
                }
                if signal.episode_label.is_none() {
                    signal.episode_label.clone_from(&media.episode_label);
                }
            }
            signal
        })
        .collect()
}

/// Rating signals for Home (issue #65): ratings snapshot their
/// genres at rating time; an empty snapshot is enriched from a pool
/// ref by the same tmdb-id/id/title join as the watchlist.
fn rating_signals<B: std::borrow::Borrow<MediaRef>>(
    ratings: &[RatingItem],
    pool: &[B],
) -> Vec<RatingSignal> {
    let pool_index = PoolIndex::new(pool);
    ratings
        .iter()
        .map(|item| {
            let mut signal = RatingSignal::from_rating_item(item);
            if let Some(media) =
                pool_index.find(signal.tmdb_id.as_deref(), &signal.id, &signal.title)
            {
                if signal.tmdb_id.is_none() {
                    signal.tmdb_id = recommender::media_tmdb_id(media);
                }
                if signal.genres.is_empty() {
                    signal.genres.clone_from(&media.genres);
                }
                if signal.episode_label.is_none() {
                    signal.episode_label.clone_from(&media.episode_label);
                }
            }
            signal
        })
        .collect()
}

/// Row heading for one recommendation category (issue #65): the
/// anchor-carrying rows (BecauseYouWatched, SimilarToYourFavorites,
/// and watchlist-anchored RecommendedForYou picks whose reason
/// starts "Because you saved ") show their first (top-ranked)
/// pick's reason so the anchor title is visible; every other row
/// keeps its honest generic category heading.
fn row_heading(category: &recommender::RecommendationCategory, first_reason: &str) -> String {
    let anchored = matches!(
        category,
        recommender::RecommendationCategory::BecauseYouWatched
            | recommender::RecommendationCategory::SimilarToYourFavorites
    ) || first_reason.starts_with("Because you saved ");
    if anchored && !first_reason.is_empty() {
        first_reason.to_string()
    } else {
        category.heading()
    }
}

/// Group recommendations into `(heading, items)` rows, preserving the
/// recommender's category grouping order; anchor rows take their
/// heading from the first pick's reason (see [`row_heading`]).
/// Empty input yields no rows.
fn recommendation_rows(
    recommendations: &[recommender::Recommendation],
) -> Vec<(String, Vec<MediaRef>)> {
    let mut rows: Vec<(recommender::RecommendationCategory, String, Vec<MediaRef>)> = Vec::new();
    for rec in recommendations {
        match rows.last_mut() {
            Some((last_category, _, items)) if *last_category == rec.category => {
                items.push(rec.item.clone());
            }
            _ => rows.push((
                rec.category.clone(),
                row_heading(&rec.category, &rec.reason),
                vec![rec.item.clone()],
            )),
        }
    }
    rows.into_iter()
        .map(|(_, heading, items)| (heading, items))
        .collect()
}

/// Inputs to [`derive_home`]: the DTO slices `render` already
/// receives, bundled so the derivation stays a one-argument pure
/// function the shell's Home cache (#125) can memoize by revision.
pub(crate) struct HomeDerivationInputs<'a> {
    pub(crate) history: &'a [HistoryItem],
    pub(crate) library: &'a [MediaRef],
    pub(crate) trending_movies: &'a [MediaRef],
    pub(crate) trending_tv: &'a [MediaRef],
    pub(crate) popular_movies: &'a [MediaRef],
    pub(crate) popular_tv: &'a [MediaRef],
    pub(crate) watchlist: &'a [WatchlistItem],
    pub(crate) ratings: &'a [RatingItem],
    pub(crate) allow: VisibilityPolicy,
}

/// Home's derived data (issue #125): hero enrichment, Continue
/// Watching items, recommendation rows, and the recently-added
/// top 16, computed purely from [`HomeDerivationInputs`] — the
/// same pools, orders, and signals the old per-render path used
/// (issue #65: candidate pool is the already-display-filtered
/// trending/popular/library vecs, watchlisted ids pre-filtered,
/// `allow` handed to the recommender's self-moderation guard).
/// No rows at all when the signals carry no genre evidence
/// (honest empty). The shell memoizes the result by revision, so
/// this runs only when an input revision changes.
pub(crate) fn derive_home(inputs: &HomeDerivationInputs<'_>) -> HomeDerivations {
    // Hero/Continue pool order, as the old render built it:
    // library first, then the catalog rows. Refs only — no
    // full-pool deep clone on the miss either.
    let hero_pool: Vec<&MediaRef> = inputs
        .library
        .iter()
        .chain(inputs.trending_movies)
        .chain(inputs.trending_tv)
        .chain(inputs.popular_movies)
        .chain(inputs.popular_tv)
        .collect();
    let hero_enriched = hero_item(inputs.history)
        .and_then(|latest| hero_match(latest, &hero_pool))
        .cloned();
    let continue_items = continue_watching_items(inputs.history, &hero_pool);
    // Enrichment order, as the old render path used: catalog rows
    // first, library last. Refs only; the watchlisted-id set is
    // the old `watchlisted` predicate over the watchlist slice.
    let enrichment_pool: Vec<&MediaRef> = inputs
        .trending_movies
        .iter()
        .chain(inputs.trending_tv)
        .chain(inputs.popular_movies)
        .chain(inputs.popular_tv)
        .chain(inputs.library)
        .collect();
    let watchlisted_ids: std::collections::HashSet<&str> = inputs
        .watchlist
        .iter()
        .map(|item| item.id.as_str())
        .collect();
    let pool: Vec<MediaRef> = enrichment_pool
        .iter()
        .filter(|media| !watchlisted_ids.contains(media.id.as_str()))
        .map(|media| (*media).clone())
        .collect();
    let popular_pool: Vec<MediaRef> = inputs
        .popular_movies
        .iter()
        .chain(inputs.popular_tv)
        .cloned()
        .collect();
    let signals = history_signals(inputs.history, &enrichment_pool);
    let watchlist_sigs = watchlist_signals(inputs.watchlist, &enrichment_pool);
    let rating_sigs = rating_signals(inputs.ratings, &enrichment_pool);
    let recommendations = recommender::recommend(recommender::RecommendationInputs {
        history: &signals,
        watchlist: &watchlist_sigs,
        ratings: &rating_sigs,
        candidates: &pool,
        popular: &popular_pool,
        policy: inputs.allow,
    });
    HomeDerivations {
        hero_enriched,
        continue_items,
        recommendation_rows: recommendation_rows(&recommendations),
        recently_added: recently_added_take(inputs.library),
        watchlist_empty: inputs.watchlist.is_empty(),
        ratings_empty: inputs.ratings.is_empty(),
    }
}

/// Inputs for [`render`], bundled so the Home page entry point stays
/// within the argument budget: the source DTO slices and loading state,
/// the shell-cached derivations, the watchlisted predicate, collection
/// summaries, shell stats, and the shell-owned handlers.
pub(crate) struct HomeRenderInputs<'a> {
    /// Watch history rows.
    pub(crate) history: &'a [HistoryItem],
    /// Local library refs.
    pub(crate) library: &'a [MediaRef],
    /// Trending movie rows.
    pub(crate) trending_movies: &'a [MediaRef],
    /// Trending TV rows.
    pub(crate) trending_tv: &'a [MediaRef],
    /// Popular movie rows.
    pub(crate) popular_movies: &'a [MediaRef],
    /// Popular TV rows.
    pub(crate) popular_tv: &'a [MediaRef],
    /// Whether the remote rows are loading.
    pub(crate) trending_loading: bool,
    /// Watchlisted predicate for poster cards.
    pub(crate) watchlisted: &'a dyn Fn(&str) -> bool,
    /// Shell-cached derived Home data.
    pub(crate) derivations: &'a HomeDerivations,
    /// Collection cards for the Collections row.
    pub(crate) collection_summaries: &'a [CollectionSummary],
    /// Collection-action handler.
    pub(crate) on_collection: &'a CollectionActionHandler,
    /// Open-details handler.
    pub(crate) on_open: OpenHandler,
    /// Watchlist-toggle handler.
    pub(crate) on_toggle_watchlist: WatchlistHandler,
    /// Play handler.
    pub(crate) on_play: PlayHandler,
    /// Shell-computed stats for the session metrics strip.
    pub(crate) stats: &'a StatsSnapshot,
    /// Sidebar page-selection handler.
    pub(crate) on_navigate: SelectHandler,
}

/// Render Home.
pub(crate) fn render(inputs: &HomeRenderInputs<'_>, cx: &mut App) -> impl IntoElement {
    let history = inputs.history;
    let library = inputs.library;
    let trending_movies = inputs.trending_movies;
    let trending_tv = inputs.trending_tv;
    let popular_movies = inputs.popular_movies;
    let popular_tv = inputs.popular_tv;
    let trending_loading = inputs.trending_loading;
    let watchlisted = inputs.watchlisted;
    let derivations = inputs.derivations;
    let collection_summaries = inputs.collection_summaries;
    let on_collection = inputs.on_collection;
    let on_open = &inputs.on_open;
    let on_toggle_watchlist = &inputs.on_toggle_watchlist;
    let on_play = &inputs.on_play;
    let stats = inputs.stats;
    let on_navigate = &inputs.on_navigate;
    // Flush cinematic hero (B7c): the outer column carries no page
    // padding so the hero spans the full content width; every other
    // section sits in one padded inner column below it. With no
    // history there is no hero, so the inner column takes the top
    // padding itself (the outer gap_6 covers the hero-present case).
    let latest = hero_item(history);
    let mut page = v_flex().gap_6();
    let mut body = v_flex().gap_6().px_6().pb_6();
    if latest.is_none() {
        body = body.pt_6();
    }

    // Hero enrichment and every other derived row come from the
    // shell's revision-keyed cache (issue #125, `home_state`):
    // unchanged inputs reuse them with no pool clone, scoring, or
    // sort. The pools are display-filtered upstream — no extra
    // network calls (#56), no filesystem I/O here (#82).
    if let Some(latest) = latest {
        page = page.child(render_hero(
            latest,
            derivations.hero_enriched.as_ref(),
            on_play,
            on_open,
            cx,
        ));
    }

    if let Some(section) = history_section(
        &HomeHistoryInputs {
            history_empty: history.is_empty(),
            derivations,
            watchlisted,
            on_open,
            on_toggle_watchlist,
            on_play,
            on_navigate,
        },
        cx,
    ) {
        body = body.child(section);
    }

    // Session metrics strip (issue #80 B7g): between Continue
    // Watching and Collections, matching the frame's first-screen
    // order. Bound to the shell's stats snapshot; hidden until the
    // user has at least one history entry.
    if stats.total_entries > 0 {
        body = body.child(metrics_strip(stats, cx));
    }

    // Issue #59: the Collections row exists only when the user has at
    // least one collection — never an empty placeholder section.
    if !collection_summaries.is_empty() {
        body = body.child(collections_row(collection_summaries, on_collection, cx));
    }

    body = body.children(recommendation_rows_section(
        derivations,
        watchlisted,
        on_open,
        on_toggle_watchlist,
        cx,
    ));
    body = body.children(remote_rows_section(
        &RemoteRowsInputs {
            trending_movies,
            trending_tv,
            popular_movies,
            popular_tv,
            trending_loading,
            watchlisted,
            on_open,
            on_toggle_watchlist,
        },
        cx,
    ));
    body = body.child(home_local_section(
        &HomeLocalInputs {
            library_empty: library.is_empty(),
            recently_added: &derivations.recently_added,
            watchlisted,
            on_open,
            on_toggle_watchlist,
            on_collection,
        },
        cx,
    ));

    page.child(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vistora::services::visibility_service::Visibility;

    fn history_item(title: &str) -> HistoryItem {
        HistoryItem {
            title: title.to_string(),
            kind: MediaKind::Movie,
            episode_label: None,
            position_secs: None,
            played_at: 100,
            tmdb_id: None,
            genres: Vec::new(),
            duration_secs: None,
            completed: None,
            watched_secs: 0,
            play_count: 0,
        }
    }

    fn media(title: &str, genres: &[&str]) -> MediaRef {
        MediaRef {
            id: format!("cand-{title}"),
            title: title.to_string(),
            kind: MediaKind::Movie,
            genres: genres.iter().map(ToString::to_string).collect(),
            ..MediaRef::default()
        }
    }

    #[test]
    fn history_signals_enrich_genres_from_a_pool_match() {
        let pool = vec![
            media("Anchor Film", &["Drama", "Thriller"]),
            media("Other", &["Comedy"]),
        ];
        let signals = history_signals(&[history_item("anchor film!")], &pool);
        assert_eq!(signals.len(), 1);
        assert_eq!(signals[0].genres, ["Drama", "Thriller"]);
        // No pool match: title/kind only, no invented evidence.
        let signals = history_signals(&[history_item("Unmatched")], &pool);
        assert_eq!(signals[0].genres.len(), 0);
        assert_eq!(signals[0].tmdb_id, None);

        // A Generic-kind history signal adopts the pool ref's
        // structured kind.
        let mut generic = history_item("Series Anchor");
        generic.kind = MediaKind::Generic;
        let pool = vec![MediaRef {
            id: "cand-Series Anchor".to_string(),
            title: "Series Anchor".to_string(),
            kind: MediaKind::Series,
            genres: vec!["Drama".to_string()],
            ..MediaRef::default()
        }];
        let signals = history_signals(&[generic], &pool);
        assert_eq!(signals[0].kind, MediaKind::Series);
        // A structured kind already on the signal is not overwritten.
        let signals = history_signals(&[history_item("Series Anchor")], &pool);
        assert_eq!(signals[0].kind, MediaKind::Movie);
    }

    #[test]
    fn recommendation_rows_group_by_category_heading_in_order() {
        use crate::vistora::services::recommender::{Recommendation, RecommendationCategory};
        let rec = |title: &str, category: RecommendationCategory| Recommendation {
            item: media(title, &[]),
            reason: String::new(),
            category,
            score: 10,
        };
        let recs = vec![
            rec("A", RecommendationCategory::BecauseYouWatched),
            rec("B", RecommendationCategory::BecauseYouWatched),
            rec(
                "C",
                RecommendationCategory::PopularInYourGenres("Drama".to_string()),
            ),
            rec("D", RecommendationCategory::RecommendedForYou),
        ];
        let rows = recommendation_rows(&recs);
        let headings: Vec<&str> = rows.iter().map(|(heading, _)| heading.as_str()).collect();
        assert_eq!(
            headings,
            [
                "Because you watched",
                "Popular in Drama",
                "Recommended for you"
            ]
        );
        assert_eq!(rows[0].1.len(), 2);
        assert_eq!(recommendation_rows(&[]).len(), 0);
    }

    #[test]
    fn recommendation_rows_heading_names_anchor_from_first_reason() {
        use crate::vistora::services::recommender::{Recommendation, RecommendationCategory};
        let mut first = Recommendation {
            item: media("A", &[]),
            reason: "Because you watched Anchor Film".to_string(),
            category: RecommendationCategory::BecauseYouWatched,
            score: 10,
        };
        let mut second = Recommendation {
            item: media("B", &[]),
            reason: "Because you watched Other Film".to_string(),
            category: RecommendationCategory::BecauseYouWatched,
            score: 9,
        };
        first.score = 10;
        second.score = 9;
        let rows = recommendation_rows(&[first, second]);
        assert_eq!(
            rows.len(),
            1,
            "one BecauseYouWatched row, not one per anchor"
        );
        assert_eq!(rows[0].0, "Because you watched Anchor Film");
        assert_eq!(rows[0].1.len(), 2);
    }

    #[test]
    fn watchlist_only_user_gets_recommendations_via_enriched_signals() {
        use crate::vistora::services::MediaKind;
        use crate::vistora::services::watchlist_service::WatchlistItem;
        // Persisted watchlist rows carry no genres; Home joins them to
        // pool refs by tmdb-id (then id/title) to borrow genres.
        let pool = vec![
            MediaRef {
                id: "tmdb-tv-1399".to_string(),
                title: "Dark".to_string(),
                kind: MediaKind::Series,
                genres: vec!["Drama".to_string(), "Sci-Fi".to_string()],
                ..MediaRef::default()
            },
            media("Drama Pick", &["Drama"]),
        ];
        let saved = vec![WatchlistItem {
            id: "tmdb-tv-1399".to_string(),
            title: "Dark".to_string(),
            kind_label: "series".to_string(),
            kind: MediaKind::Series,
            year: Some(2017),
            play_target: Some("Dark".to_string()),
            added_at: 0,
        }];
        let signals = watchlist_signals(&saved, &pool);
        assert_eq!(signals[0].genres, ["Drama", "Sci-Fi"]);
        assert_eq!(signals[0].tmdb_id.as_deref(), Some("1399"));
        // End to end: no history at all, saved title excluded, pick kept.
        let recs = recommender::recommend(recommender::RecommendationInputs {
            history: &[],
            watchlist: &signals,
            ratings: &[],
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
        assert_eq!(
            recs.iter()
                .map(|r| r.item.title.as_str())
                .collect::<Vec<_>>(),
            ["Drama Pick"]
        );
        assert_eq!(recs[0].reason, "Because you saved Dark");
        // A watchlist row with no pool match contributes exclusion only.
        let orphan = vec![WatchlistItem {
            id: "gone".to_string(),
            title: "Gone".to_string(),
            kind_label: "movie".to_string(),
            kind: MediaKind::Movie,
            year: None,
            play_target: None,
            added_at: 0,
        }];
        let signals = watchlist_signals(&orphan, &pool);
        assert_eq!(signals[0].genres, [] as [String; 0]);
    }

    #[test]
    fn rating_signals_enrich_genres_from_a_pool_match_by_tmdb() {
        use crate::vistora::services::ExternalIds;
        use crate::vistora::services::ratings_service::{RatingItem, RatingValue};
        // A rating recorded without genres (empty snapshot) borrows
        // them from the pool ref with the same TMDB id, then drives
        // the Similar-to-Your-Favorites row end to end.
        let pool = vec![
            MediaRef {
                id: "local-42".to_string(),
                title: "Fav Drama".to_string(),
                kind: MediaKind::Movie,
                external_ids: ExternalIds {
                    tmdb: Some("42".to_string()),
                    ..ExternalIds::default()
                },
                genres: vec!["Drama".to_string()],
                ..MediaRef::default()
            },
            media("Drama Pick", &["Drama"]),
        ];
        let ratings = vec![RatingItem {
            id: "rate-1".to_string(),
            title: "Renamed Fav".to_string(),
            kind_label: "movie".to_string(),
            kind: MediaKind::Movie,
            year: None,
            play_target: None,
            tmdb_id: Some("42".to_string()),
            genres: Vec::new(),
            episode_label: None,
            value: RatingValue::Like,
        }];
        let signals = rating_signals(&ratings, &pool);
        assert_eq!(signals[0].genres, ["Drama"]);
        let recs = recommender::recommend(recommender::RecommendationInputs {
            history: &[],
            watchlist: &[],
            ratings: &signals,
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
        assert_eq!(
            recs.iter()
                .map(|r| r.item.title.as_str())
                .collect::<Vec<_>>(),
            ["Drama Pick"]
        );
        assert_eq!(recs[0].reason, "Because you liked Renamed Fav");
    }

    #[test]
    fn favorites_and_saved_rows_take_their_heading_from_the_first_reason() {
        use crate::vistora::services::recommender::{Recommendation, RecommendationCategory};
        let rec = |title: &str, reason: &str, category: RecommendationCategory| Recommendation {
            item: media(title, &[]),
            reason: reason.to_string(),
            category,
            score: 10,
        };
        let rows = recommendation_rows(&[
            rec(
                "A",
                "Because you liked Fav",
                RecommendationCategory::SimilarToYourFavorites,
            ),
            rec(
                "B",
                "Because you saved Saved One",
                RecommendationCategory::RecommendedForYou,
            ),
            rec(
                "C",
                "Because you like Drama",
                RecommendationCategory::RecommendedForYou,
            ),
        ]);
        assert_eq!(rows[0].0, "Because you liked Fav");
        // Saved-anchored row: heading is the first pick's saved reason.
        assert_eq!(rows[1].0, "Because you saved Saved One");
        assert_eq!(rows[1].1.len(), 2);
    }

    #[test]
    fn enriched_signals_drive_an_end_to_end_recommendation() {
        // The exact path render() takes, minus GPUI: history title
        // matched in the pool lends its genres, and an unseen
        // same-genre candidate is recommended because of it.
        let pool = vec![
            media("Anchor Film", &["Drama", "Thriller"]),
            media("Similar Pick", &["Drama", "Thriller"]),
        ];
        let signals = history_signals(&[history_item("Anchor Film")], &pool);
        let recs = recommender::recommend(recommender::RecommendationInputs {
            history: &signals,
            watchlist: &[],
            ratings: &[],
            candidates: &pool,
            popular: &[],
            policy: VisibilityPolicy::new(Visibility::Allow),
        });
        let titles: Vec<&str> = recs.iter().map(|r| r.item.title.as_str()).collect();
        assert_eq!(titles, ["Similar Pick"]);
        assert_eq!(recs[0].reason, "Because you watched Anchor Film");
    }

    // ---- #56: premium Home -------------------------------------------------

    fn in_progress_item(title: &str, position: Option<u64>, duration: Option<u64>) -> HistoryItem {
        HistoryItem {
            position_secs: position,
            duration_secs: duration,
            ..history_item(title)
        }
    }

    fn completed_item(title: &str) -> HistoryItem {
        HistoryItem {
            completed: Some(true),
            ..history_item(title)
        }
    }

    #[test]
    fn hero_prefers_the_newest_unfinished_title() {
        let history = vec![
            completed_item("Finished Film"),
            in_progress_item("Watching Now", Some(120), Some(600)),
        ];
        assert_eq!(hero_item(&history).unwrap().title, "Watching Now");
        // Everything finished: still show the newest played title rather
        // than an empty hero.
        let all_done = vec![completed_item("A"), completed_item("B")];
        assert_eq!(hero_item(&all_done).unwrap().title, "A");
        assert!(hero_item(&[]).is_none());
    }

    #[test]
    fn continue_watching_excludes_completed_and_keeps_episodes() {
        let history = vec![
            in_progress_item("Resumable", Some(60), Some(600)),
            completed_item("Finished"),
            in_progress_item("Untouched", None, Some(600)),
            HistoryItem {
                kind: MediaKind::Episode,
                ..history_item("Started Episode")
            },
        ];
        let items = continue_watching_items(&history, &[] as &[MediaRef]);
        let titles: Vec<&str> = items.iter().map(|m| m.title.as_str()).collect();
        assert_eq!(titles, ["Resumable", "Started Episode"]);
        // Progress rides on the card only when duration is known.
        assert_eq!(items[0].progress, Some(0.1));
        assert_eq!(items[1].progress, None);
    }

    #[test]
    fn hero_progress_caption_rounds_and_clamps_the_fraction() {
        assert_eq!(hero_progress_caption(0.09), "9% watched");
        assert_eq!(hero_progress_caption(0.0), "0% watched");
        assert_eq!(hero_progress_caption(0.5), "50% watched");
        assert_eq!(hero_progress_caption(1.0), "100% watched");
        // Out-of-range fractions clamp instead of printing nonsense.
        assert_eq!(hero_progress_caption(1.2), "100% watched");
        assert_eq!(hero_progress_caption(-0.1), "0% watched");
    }

    #[test]
    fn continue_watching_enriches_a_matched_item_from_the_pool() {
        // Pool ref carries the facts history cannot know; history
        // carries the identity/progress that must win (V5/T9b).
        let pool = vec![MediaRef {
            id: "tmdb-movie-1".to_string(),
            title: "Pool Title".to_string(),
            year: Some(2014),
            rating: Some(4.5),
            poster_path: Some(std::path::PathBuf::from("/posters/pool.jpg")),
            play_target: Some("pool target".to_string()),
            progress: Some(0.99),
            quality: Some(1080),
            ..media("pool title", &["Comedy"])
        }];
        let mut history_row = in_progress_item("Pool Title", Some(54), Some(600));
        history_row.episode_label = None;
        let items = continue_watching_items(&[history_row], &pool);
        assert_eq!(items.len(), 1);
        let matched = &items[0];
        // Facts flow from the pool…
        assert_eq!(matched.year, Some(2014));
        assert_eq!(matched.rating, Some(4.5));
        assert_eq!(matched.genres, ["Comedy"]);
        assert_eq!(
            matched.poster_path,
            Some(std::path::PathBuf::from("/posters/pool.jpg"))
        );
        assert_eq!(matched.quality, Some(1080));
        // …but history identity wins over the pool row's own.
        assert_eq!(matched.title, "Pool Title");
        assert_eq!(matched.source_label, "History");
        assert_eq!(matched.play_target.as_deref(), Some("Pool Title"));
        assert_eq!(matched.progress, Some(0.09));
    }

    #[test]
    fn continue_watching_unmatched_items_stay_bare() {
        let pool = vec![media("Some Other Film", &[])];
        let items = continue_watching_items(
            &[in_progress_item("Lonely Film", Some(60), Some(600))],
            &pool,
        );
        assert_eq!(items.len(), 1);
        let bare = &items[0];
        assert_eq!(bare.year, None);
        assert_eq!(bare.rating, None);
        assert_eq!(bare.poster_path, None);
        assert_eq!(bare.source_label, "History");
        assert_eq!(bare.play_target.as_deref(), Some("Lonely Film"));
        // History-only progress still rides on the card.
        assert_eq!(bare.progress, Some(0.1));
    }

    #[test]
    fn metrics_strip_texts_are_caps_and_bound_to_the_snapshot() {
        // Issue #80 B7g: every strip text derives from the snapshot —
        // the duration goes through format_tracked_duration (3723s →
        // "1 h 2 m") and is uppercased into the frame's caps label.
        let stats = StatsSnapshot {
            total_watched_secs: 3723,
            total_plays_tracked: 299,
            tracked_entries: 3,
            untracked_entries: 3,
            ..StatsSnapshot::default()
        };
        let texts = metrics_strip_texts(&stats);
        assert_eq!(texts[0], "SESSION METRICS");
        assert_eq!(texts[1], "1 H 2 M TRACKED WATCH TIME");
        assert_eq!(texts[2], "299 TRACKED PLAYS");
        assert_eq!(texts[3], "3 TRACKED · 3 UNTRACKED");
        // Sub-hour durations uppercase the same way ("2 m" → "2 M").
        let stats = StatsSnapshot {
            total_watched_secs: 125,
            ..StatsSnapshot::default()
        };
        assert_eq!(metrics_strip_texts(&stats)[1], "2 M TRACKED WATCH TIME");
    }
}
