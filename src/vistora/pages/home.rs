//! Home dashboard. Every section is fed by a real source — watch history
//! (hero + continue watching) and the local library (recently added).
//! Trending/popular rows arrive only with a real catalog API (Phase 3);
//! until then they are omitted rather than faked.

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    div, rems, AnyElement, App, IntoElement, ParentElement as _, Styled as _, StyledImage as _,
};

use super::collection::{collections_row, CollectionActionHandler, CollectionSummary};
use super::history::is_in_progress;
use super::PlayHandler;
use crate::vistora::components::poster_card::{media_from_title, OpenHandler, WatchlistHandler};
use crate::vistora::components::poster_row::{poster_row, poster_row_with_play};
use crate::vistora::components::states::{empty_state, skeleton_row};
use crate::vistora::services::history_service::{format_position, HistoryItem};
use crate::vistora::services::library_service;
use crate::vistora::services::ratings_service::RatingItem;
use crate::vistora::services::recommender::{self, RatingSignal, WatchedSignal, WatchlistSignal};
use crate::vistora::services::watchlist_service::WatchlistItem;
use crate::vistora::services::MediaRef;

/// The hero title: the most recent history row that is not known to be
/// completed (#56), falling back to the newest row when every entry is
/// finished (so the hero still shows *something* the user played).
fn hero_item(history: &[HistoryItem]) -> Option<&HistoryItem> {
    history
        .iter()
        .find(|item| item.completed != Some(true))
        .or_else(|| history.first())
}

/// Exact-match hero enrichment from pools Home already holds (library,
/// trending, popular — all display-filtered upstream). Matching mirrors
/// the remote-poster strictness (#50): normalized-title equality plus
/// kind compatibility. History rows carry no year, so no year check is
/// possible here; a non-unique title simply keeps its monogram rather
/// than borrowing a possibly-wrong poster. No network call happens here.
fn hero_match<'a>(latest: &HistoryItem, pool: &'a [MediaRef]) -> Option<&'a MediaRef> {
    let wanted = crate::util::normalize(&latest.title);
    if wanted.is_empty() {
        return None;
    }
    let wanted_kind = if latest.kind_label == "episode" {
        "series"
    } else {
        "movie"
    };
    pool.iter().find(|media| {
        crate::util::normalize(&media.title) == wanted && media.kind_label == wanted_kind
    })
}

/// Resume fraction for a card overlay, only when both numbers are
/// known (#56). Position beyond a known duration clamps to 1.0.
fn progress_fraction(position_secs: Option<u64>, duration_secs: Option<u64>) -> Option<f32> {
    let position = position_secs?;
    let duration = duration_secs?;
    if duration == 0 {
        return None;
    }
    #[allow(clippy::cast_precision_loss)]
    let fraction = position as f64 / duration as f64;
    #[allow(clippy::cast_possible_truncation)]
    Some(fraction.clamp(0.0, 1.0) as f32)
}

/// Home's Continue Watching cards: only in-progress rows (the same
/// predicate the dedicated page uses), each carrying its honest resume
/// fraction when both position and duration are known (#56).
fn continue_watching_items(history: &[HistoryItem]) -> Vec<MediaRef> {
    history
        .iter()
        .filter(|item| is_in_progress(item))
        .map(|item| {
            let mut media = media_from_title(&item.title, "History");
            media.episode_label.clone_from(&item.episode_label);
            if item.kind_label == "episode" {
                media.kind_label = "series".to_string();
            }
            if item.position_secs.is_some() {
                media.quality = None;
            }
            media.progress = progress_fraction(item.position_secs, item.duration_secs);
            media
        })
        .collect()
}

/// Monogram poster tile anchoring the hero (fallback when neither the
/// history row nor a matched pool ref carries artwork).
fn render_hero_tile_initial(latest: &HistoryItem, cx: &mut App) -> impl IntoElement {
    let initial = latest
        .title
        .chars()
        .find(|c| c.is_alphanumeric())
        .unwrap_or('•')
        .to_uppercase()
        .to_string();
    div()
        .w_40()
        .h_56()
        .flex_shrink_0()
        .rounded_lg()
        .bg(cx.theme().background)
        .border_1()
        .border_color(cx.theme().border)
        .flex()
        .items_center()
        .justify_center()
        .overflow_hidden()
        .child(
            div()
                .text_size(rems(3.))
                .font_bold()
                .text_color(cx.theme().primary)
                .child(initial),
        )
}

/// Hero poster tile: real artwork from an exact-matched pool ref when
/// available (#56), otherwise the honest monogram fallback.
fn render_hero_tile(latest: &HistoryItem, enriched: Option<&MediaRef>, cx: &mut App) -> AnyElement {
    let artwork = enriched.and_then(|media| {
        media
            .poster_path
            .as_ref()
            .or(media.backdrop_path.as_ref())
            .cloned()
    });
    let Some(path) = artwork else {
        return render_hero_tile_initial(latest, cx).into_any_element();
    };
    let border = cx.theme().border;
    div()
        .w_40()
        .h_56()
        .flex_shrink_0()
        .rounded_lg()
        .border_1()
        .border_color(border)
        .overflow_hidden()
        .child(
            gpui_kit::img(path)
                .w_full()
                .h_full()
                .object_fit(gpui_kit::ObjectFit::Cover),
        )
        .into_any_element()
}

/// Cinematic hero for the most recently played (unfinished) title: a tall
/// panel with poster artwork when an exact pool match provides it, beside
/// the title block, enrichment metadata, resume chip, and Play / Details
/// actions.
// Page hero composition is one linear block; splitting it would scatter
// the same theme lookups without adding clarity.
#[allow(clippy::too_many_lines)]
fn render_hero(
    latest: &HistoryItem,
    enriched: Option<&MediaRef>,
    on_play: &PlayHandler,
    on_open: &OpenHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut hero_media = enriched.cloned().unwrap_or_else(|| {
        let mut media = media_from_title(&latest.title, "History");
        media.episode_label.clone_from(&latest.episode_label);
        if latest.kind_label == "episode" {
            media.kind_label = "series".to_string();
        }
        media
    });
    // History identity always wins for the actions: play the recorded
    // title/episode, not the matched pool row's own target.
    hero_media.title.clone_from(&latest.title);
    hero_media.source_label = "History".to_string();
    hero_media.episode_label.clone_from(&latest.episode_label);
    if latest.kind_label == "episode" {
        hero_media.kind_label = "series".to_string();
    }
    hero_media.play_target = Some(latest.title.clone());
    hero_media.progress = progress_fraction(latest.position_secs, latest.duration_secs);
    let play_media = hero_media.clone();
    let play = on_play.clone();
    let open_media = hero_media.clone();
    let open = on_open.clone();
    let mut eyebrow = "Continue watching".to_string();
    if let Some(episode) = &latest.episode_label {
        eyebrow = format!("Continue watching · {episode}");
    }
    // Enrichment facts come only from the matched ref (never invented).
    let overview = enriched.map_or_else(String::new, |media| media.overview.clone());
    let genres = enriched.map_or_else(String::new, |media| media.genres.join(" · "));
    let rating = enriched.and_then(|media| media.rating);
    let year = enriched.and_then(|media| media.year);
    div()
        .min_h_72()
        .rounded_lg()
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
        .overflow_hidden()
        .p_8()
        .child(
            h_flex()
                .gap_8()
                .items_center()
                .child(render_hero_tile(latest, enriched, cx))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_3()
                        .justify_center()
                        .child(
                            div()
                                .text_xs()
                                .font_semibold()
                                .text_color(cx.theme().primary)
                                .child(eyebrow),
                        )
                        .child(
                            div()
                                // Display size: this GPUI build stops at
                                // text_3xl, so 4xl (2.25rem) via text_size.
                                .text_size(rems(2.25))
                                .font_bold()
                                .line_clamp(2)
                                .overflow_hidden()
                                .text_color(cx.theme().foreground)
                                .child(latest.title.clone()),
                        )
                        .when(
                            !genres.is_empty() || year.is_some() || rating.is_some(),
                            |this| {
                                let mut meta = Vec::new();
                                if let Some(year) = year {
                                    meta.push(year.to_string());
                                }
                                if !genres.is_empty() {
                                    meta.push(genres.clone());
                                }
                                if let Some(rating) = rating {
                                    meta.push(format!("{rating:.1}/10"));
                                }
                                this.child(
                                    div()
                                        .text_xs()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(meta.join(" · ")),
                                )
                            },
                        )
                        .when(!overview.is_empty(), |this| {
                            this.child(
                                div()
                                    .text_sm()
                                    .line_clamp(3)
                                    .overflow_hidden()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(overview.clone()),
                            )
                        })
                        .when(latest.position_secs.is_some(), |this| {
                            this.child(
                                h_flex().child(
                                    div()
                                        .rounded_full()
                                        .bg(cx.theme().background)
                                        .border_1()
                                        .border_color(cx.theme().border)
                                        .px_3()
                                        .py_1()
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(format!(
                                                    "Resume at {}",
                                                    format_position(latest.position_secs)
                                                )),
                                        ),
                                ),
                            )
                        })
                        .child(
                            div().pt_2().child(
                                h_flex()
                                    .gap_3()
                                    .child(
                                        Button::new("hero-play").primary().label("Play").on_click(
                                            move |_, window, cx| {
                                                play(play_media.clone(), window, cx);
                                            },
                                        ),
                                    )
                                    .child(
                                        Button::new("hero-details")
                                            .outline()
                                            .label("Details")
                                            .on_click(move |_, window, cx| {
                                                open(open_media.clone(), window, cx);
                                            }),
                                    ),
                            ),
                        ),
                ),
        )
}

/// The 16 most recently added local titles for Home's row, by file
/// mtime captured during the background library scan. The shared
/// `library` slice keeps its path-sorted order for Explore/Library.
fn recently_added_take(library: &[MediaRef]) -> Vec<MediaRef> {
    library_service::recently_added(library)
        .into_iter()
        .take(16)
        .cloned()
        .collect()
}

/// Recommendation signals for Home, from the params it already
/// receives: one per history row. `HistoryItem` carries the
/// tmdb_id/genres recorded at play time (#29); rows recorded by the
/// CLI (or before #29) may lack them, so those are enriched from a
/// pool media of the same (normalized) title when one is at hand,
/// and otherwise contribute only watch-exclusion and kind.
fn history_signals(history: &[HistoryItem], pool: &[MediaRef]) -> Vec<WatchedSignal> {
    history
        .iter()
        .map(|item| {
            let mut signal = WatchedSignal::from_history_item(item);
            let needle = crate::util::normalize(&item.title);
            if let Some(media) = pool
                .iter()
                .find(|media| crate::util::normalize(&media.title) == needle)
            {
                let enriched = WatchedSignal::from_media(media);
                if signal.tmdb_id.is_none() {
                    signal.tmdb_id = enriched.tmdb_id;
                }
                if signal.genres.is_empty() {
                    signal.genres = enriched.genres;
                }
                if signal.kind_label.is_empty() {
                    signal.kind_label = enriched.kind_label;
                }
            }
            signal
        })
        .collect()
}

/// First pool ref matching by TMDB id, then exact id, then
/// normalized title (issue #65 enrichment join, mirroring
/// `history_signals`' title join plus the stronger TMDB/id keys).
fn pool_match<'a>(
    pool: &'a [MediaRef],
    tmdb_id: Option<&str>,
    id: &str,
    title: &str,
) -> Option<&'a MediaRef> {
    if let Some(tmdb) = tmdb_id.map(str::trim).filter(|value| !value.is_empty()) {
        if let Some(media) = pool
            .iter()
            .find(|media| recommender::media_tmdb_id(media).as_deref() == Some(tmdb))
        {
            return Some(media);
        }
    }
    if let Some(media) = pool.iter().find(|media| media.id == id) {
        return Some(media);
    }
    let needle = crate::util::normalize(title);
    if needle.is_empty() {
        return None;
    }
    pool.iter()
        .find(|media| crate::util::normalize(&media.title) == needle)
}

/// Watchlist signals for Home (issue #65): persisted rows carry no
/// genres, so each is joined to a pool ref (tmdb-id, then id, then
/// title) to borrow genres/TMDB id/episode label when missing.
/// Unmatched rows contribute title/id evidence (and exclusion) only.
fn watchlist_signals(watchlist: &[WatchlistItem], pool: &[MediaRef]) -> Vec<WatchlistSignal> {
    watchlist
        .iter()
        .map(|item| {
            let mut signal = WatchlistSignal::from_watchlist_item(item);
            if let Some(media) =
                pool_match(pool, signal.tmdb_id.as_deref(), &signal.id, &signal.title)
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
fn rating_signals(ratings: &[RatingItem], pool: &[MediaRef]) -> Vec<RatingSignal> {
    ratings
        .iter()
        .map(|item| {
            let mut signal = RatingSignal::from_rating_item(item);
            if let Some(media) =
                pool_match(pool, signal.tmdb_id.as_deref(), &signal.id, &signal.title)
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

/// Local recommendation rows, computed purely from the params
/// `render` already receives (issue #65): the candidate pool is the
/// same already-display-filtered trending/popular/library vecs this
/// page renders, watchlisted ids are still pre-filtered via the
/// `watchlisted` predicate, and the real watchlist + rating signals
/// are now passed through (enriched from the unfiltered pool, which
/// also serves history enrichment). `allow` is the shell's display
/// predicate, handed to the recommender's self-moderation guard so
/// no raw-pool candidate can slip a blocked title into a row. No
/// rows at all when the signals carry no genre evidence (honest
/// empty).
#[allow(clippy::too_many_arguments)]
fn recommendation_elements(
    history: &[HistoryItem],
    library: &[MediaRef],
    trending_movies: &[MediaRef],
    trending_tv: &[MediaRef],
    popular_movies: &[MediaRef],
    popular_tv: &[MediaRef],
    watchlist: &[WatchlistItem],
    ratings: &[RatingItem],
    allow: &dyn Fn(&MediaRef) -> bool,
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: &OpenHandler,
    on_toggle_watchlist: &WatchlistHandler,
    cx: &mut App,
) -> Vec<AnyElement> {
    let enrichment_pool: Vec<MediaRef> = trending_movies
        .iter()
        .chain(trending_tv)
        .chain(popular_movies)
        .chain(popular_tv)
        .chain(library)
        .cloned()
        .collect();
    let pool: Vec<MediaRef> = enrichment_pool
        .iter()
        .filter(|media| !watchlisted(&media.id))
        .cloned()
        .collect();
    let popular_pool: Vec<MediaRef> = popular_movies.iter().chain(popular_tv).cloned().collect();
    let signals = history_signals(history, &enrichment_pool);
    let watchlist_signals = watchlist_signals(watchlist, &enrichment_pool);
    let rating_signals = rating_signals(ratings, &enrichment_pool);
    let recommendations = recommender::recommend(
        &signals,
        &watchlist_signals,
        &rating_signals,
        &pool,
        &popular_pool,
        allow,
    );
    recommendation_rows(&recommendations)
        .into_iter()
        .map(|(heading, items)| {
            poster_row(
                heading,
                &items,
                watchlisted,
                on_open.clone(),
                on_toggle_watchlist.clone(),
                cx,
            )
            .into_any_element()
        })
        .collect()
}

/// Render Home.
// Page renders take their DTO slices + handlers directly; bundling them
// into a params struct would not add safety at this call-site count.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub fn render(
    history: &[HistoryItem],
    library: &[MediaRef],
    trending_movies: &[MediaRef],
    trending_tv: &[MediaRef],
    popular_movies: &[MediaRef],
    popular_tv: &[MediaRef],
    trending_loading: bool,
    watchlisted: &dyn Fn(&str) -> bool,
    watchlist: &[WatchlistItem],
    ratings: &[RatingItem],
    allow: &dyn Fn(&MediaRef) -> bool,
    collection_summaries: &[CollectionSummary],
    on_collection: &CollectionActionHandler,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
    on_play: PlayHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut page = v_flex().gap_6().p_6();

    // Pools Home already holds, all display-filtered upstream. The hero
    // matches against these only — no extra network calls (#56).
    let hero_pool: Vec<MediaRef> = library
        .iter()
        .chain(trending_movies)
        .chain(trending_tv)
        .chain(popular_movies)
        .chain(popular_tv)
        .cloned()
        .collect();

    if let Some(latest) = hero_item(history) {
        let enriched = hero_match(latest, &hero_pool);
        page = page.child(render_hero(latest, enriched, &on_play, &on_open, cx));
    }

    if history.is_empty() {
        // Issue #65: a watchlist-only (or likes-only) user still gets
        // recommendation rows below, so the nothing-played empty
        // state shows only when there is truly no taste evidence.
        if watchlist.is_empty() && ratings.is_empty() {
            page = page.child(empty_state(
                "Nothing played yet",
                "Play a title from search or the terminal (`playr \"…\"`) and it will show up here with its resume position.",
                cx,
            ));
        }
    } else {
        let continue_items = continue_watching_items(history);
        if continue_items.is_empty() {
            page = page.child(empty_state(
                "Nothing to continue",
                "Finished titles move out of this row. Start something new from search or your library.",
                cx,
            ));
        } else {
            page = page.child(poster_row_with_play(
                "Continue watching",
                &continue_items,
                watchlisted,
                on_open.clone(),
                on_toggle_watchlist.clone(),
                Some(on_play.clone()),
                cx,
            ));
        }
    }

    // Issue #59: the Collections row exists only when the user has at
    // least one collection — never an empty placeholder section.
    if !collection_summaries.is_empty() {
        page = page.child(collections_row(collection_summaries, on_collection, cx));
    }

    for row in recommendation_elements(
        history,
        library,
        trending_movies,
        trending_tv,
        popular_movies,
        popular_tv,
        watchlist,
        ratings,
        allow,
        watchlisted,
        &on_open,
        &on_toggle_watchlist,
        cx,
    ) {
        page = page.child(row);
    }

    for (title, items) in [
        ("Trending movies", trending_movies),
        ("Trending TV series", trending_tv),
        ("Popular movies", popular_movies),
        ("Popular TV series", popular_tv),
    ] {
        if !items.is_empty() {
            page = page.child(poster_row(
                title,
                items,
                watchlisted,
                on_open.clone(),
                on_toggle_watchlist.clone(),
                cx,
            ));
        }
    }
    let remote_rows_empty = trending_movies.is_empty()
        && trending_tv.is_empty()
        && popular_movies.is_empty()
        && popular_tv.is_empty();
    if remote_rows_empty && trending_loading {
        // Genuine loading state (#56): neutral placeholders, replaced by
        // the real rows when the catalog fetch lands.
        page = page
            .child(skeleton_row("Trending movies", 4, cx))
            .child(skeleton_row("Popular movies", 4, cx));
    } else if trending_movies.is_empty() && trending_tv.is_empty() {
        page = page.child(
            div()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child("Tip: add your TMDB API key in Settings to enable trending rows. Metadata by TMDB; this product uses the TMDB API but is not endorsed by TMDB."),
        );
    }

    if library.is_empty() {
        page = page.child(empty_state(
            "No local movies found",
            "Add folders under Local Library (or set PLAYR_LIBRARY) and your films will appear here.",
            cx,
        ));
    } else {
        let recent = recently_added_take(library);
        page = page.child(poster_row(
            "Recently added",
            &recent,
            watchlisted,
            on_open,
            on_toggle_watchlist,
            cx,
        ));
    }

    page
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history_item(title: &str) -> HistoryItem {
        HistoryItem {
            title: title.to_string(),
            kind_label: "movie".to_string(),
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
            kind_label: "movie".to_string(),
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
        use crate::vistora::services::watchlist_service::WatchlistItem;
        // Persisted watchlist rows carry no genres; Home joins them to
        // pool refs by tmdb-id (then id/title) to borrow genres.
        let pool = vec![
            MediaRef {
                id: "tmdb-tv-1399".to_string(),
                title: "Dark".to_string(),
                kind_label: "series".to_string(),
                genres: vec!["Drama".to_string(), "Sci-Fi".to_string()],
                ..MediaRef::default()
            },
            media("Drama Pick", &["Drama"]),
        ];
        let saved = vec![WatchlistItem {
            id: "tmdb-tv-1399".to_string(),
            title: "Dark".to_string(),
            kind_label: "series".to_string(),
            year: Some(2017),
            play_target: Some("Dark".to_string()),
            added_at: 0,
        }];
        let signals = watchlist_signals(&saved, &pool);
        assert_eq!(signals[0].genres, ["Drama", "Sci-Fi"]);
        assert_eq!(signals[0].tmdb_id.as_deref(), Some("1399"));
        // End to end: no history at all, saved title excluded, pick kept.
        let recs = recommender::recommend(&[], &signals, &[], &pool, &[], &|_| true);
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
            year: None,
            play_target: None,
            added_at: 0,
        }];
        let signals = watchlist_signals(&orphan, &pool);
        assert_eq!(signals[0].genres, [] as [String; 0]);
    }

    #[test]
    fn rating_signals_enrich_genres_from_a_pool_match_by_tmdb() {
        use crate::vistora::services::ratings_service::{RatingItem, RatingValue};
        use crate::vistora::services::ExternalIds;
        // A rating recorded without genres (empty snapshot) borrows
        // them from the pool ref with the same TMDB id, then drives
        // the Similar-to-Your-Favorites row end to end.
        let pool = vec![
            MediaRef {
                id: "local-42".to_string(),
                title: "Fav Drama".to_string(),
                kind_label: "movie".to_string(),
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
            year: None,
            play_target: None,
            tmdb_id: Some("42".to_string()),
            genres: Vec::new(),
            episode_label: None,
            value: RatingValue::Like,
        }];
        let signals = rating_signals(&ratings, &pool);
        assert_eq!(signals[0].genres, ["Drama"]);
        let recs = recommender::recommend(&[], &[], &signals, &pool, &[], &|_| true);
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
        let recs = recommender::recommend(&signals, &[], &[], &pool, &[], &|_| true);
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
    fn hero_match_requires_normalized_title_and_kind() {
        let pool = vec![
            media("Wrong Year", &[]),
            MediaRef {
                title: "Anchor Film (2021)".to_string(),
                kind_label: "movie".to_string(),
                ..MediaRef::default()
            },
        ];
        assert!(
            hero_match(&history_item("anchor film 2021"), &pool).is_some(),
            "punctuation-only differences must still match"
        );
        // A series history row never borrows a movie's artwork.
        let mut series_row = history_item("Anchor Film (2021)");
        series_row.kind_label = "episode".to_string();
        assert!(hero_match(&series_row, &pool).is_none());
        // No pool match -> monogram fallback (no borrowed artwork).
        assert!(hero_match(&history_item("Unrelated"), &pool).is_none());
        // A blank title can never match (and normalize("") is empty).
        assert!(hero_match(&history_item("   "), &pool).is_none());
    }

    #[test]
    fn progress_fraction_is_only_known_when_both_numbers_are() {
        assert_eq!(progress_fraction(None, Some(600)), None);
        assert_eq!(progress_fraction(Some(300), None), None);
        assert_eq!(progress_fraction(Some(300), Some(0)), None);
        assert_eq!(progress_fraction(Some(300), Some(600)), Some(0.5));
        assert_eq!(progress_fraction(Some(900), Some(600)), Some(1.0));
        // A position past the end never produces negative/over-fill.
        assert_eq!(progress_fraction(Some(0), Some(600)), Some(0.0));
    }

    #[test]
    fn continue_watching_excludes_completed_and_keeps_episodes() {
        let history = vec![
            in_progress_item("Resumable", Some(60), Some(600)),
            completed_item("Finished"),
            in_progress_item("Untouched", None, Some(600)),
            HistoryItem {
                kind_label: "episode".to_string(),
                ..history_item("Started Episode")
            },
        ];
        let items = continue_watching_items(&history);
        let titles: Vec<&str> = items.iter().map(|m| m.title.as_str()).collect();
        assert_eq!(titles, ["Resumable", "Started Episode"]);
        // Progress rides on the card only when duration is known.
        assert_eq!(items[0].progress, Some(0.1));
        assert_eq!(items[1].progress, None);
    }
}
