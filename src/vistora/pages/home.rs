//! Home dashboard. Every section is fed by a real source — watch history
//! (hero + continue watching) and the local library (recently added).
//! Trending/popular rows arrive only with a real catalog API (Phase 3);
//! until then they are omitted rather than faked.

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::{h_flex, v_flex};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{div, rems, AnyElement, App, IntoElement, ParentElement as _, Styled as _};

use super::PlayHandler;
use crate::vistora::components::poster_card::{media_from_title, OpenHandler, WatchlistHandler};
use crate::vistora::components::poster_row::poster_row;
use crate::vistora::components::states::empty_state;
use crate::vistora::services::history_service::{format_position, HistoryItem};
use crate::vistora::services::library_service;
use crate::vistora::services::recommender::{self, WatchedSignal};
use crate::vistora::services::MediaRef;

/// Monogram poster tile anchoring the hero (history media carries no
/// artwork; same fallback as the poster card, sized up).
fn render_hero_tile(latest: &HistoryItem, cx: &mut App) -> impl IntoElement {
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

/// Cinematic hero for the most recently played title: a tall panel with a
/// monogram poster tile (history media carries no artwork) beside the
/// title block, resume chip, and Play / Details actions.
fn render_hero(
    latest: &HistoryItem,
    on_play: &PlayHandler,
    on_open: &OpenHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut hero_media = media_from_title(&latest.title, "History");
    hero_media.episode_label.clone_from(&latest.episode_label);
    if latest.kind_label == "episode" {
        hero_media.kind_label = "series".to_string();
    }
    let play_media = hero_media.clone();
    let play = on_play.clone();
    let open_media = hero_media.clone();
    let open = on_open.clone();
    let mut eyebrow = "Continue watching".to_string();
    if let Some(episode) = &latest.episode_label {
        eyebrow = format!("Continue watching · {episode}");
    }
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
                .child(render_hero_tile(latest, cx))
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

/// Group recommendations into `(heading, items)` rows, preserving the
/// recommender's category grouping order. Empty input yields no rows.
fn recommendation_rows(
    recommendations: &[recommender::Recommendation],
) -> Vec<(String, Vec<MediaRef>)> {
    let mut rows: Vec<(String, Vec<MediaRef>)> = Vec::new();
    for rec in recommendations {
        let heading = rec.category.heading();
        match rows.last_mut() {
            Some((last_heading, items)) if *last_heading == heading => {
                items.push(rec.item.clone());
            }
            _ => rows.push((heading, vec![rec.item.clone()])),
        }
    }
    rows
}

/// Local recommendation rows, computed purely from the params
/// `render` already receives: the candidate pool is the same
/// already-display-filtered trending/popular/library vecs this page
/// renders (the recommender's documented moderation contract), with
/// watchlisted ids pre-filtered via the `watchlisted` predicate —
/// Home holds no watchlist list to pass as signals. No rows at all
/// when the signals carry no genre evidence (honest empty).
#[allow(clippy::too_many_arguments)]
fn recommendation_elements(
    history: &[HistoryItem],
    library: &[MediaRef],
    trending_movies: &[MediaRef],
    trending_tv: &[MediaRef],
    popular_movies: &[MediaRef],
    popular_tv: &[MediaRef],
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: &OpenHandler,
    on_toggle_watchlist: &WatchlistHandler,
    cx: &mut App,
) -> Vec<AnyElement> {
    let mut pool: Vec<MediaRef> = trending_movies
        .iter()
        .chain(trending_tv)
        .chain(popular_movies)
        .chain(popular_tv)
        .chain(library)
        .cloned()
        .collect();
    pool.retain(|media| !watchlisted(&media.id));
    let popular_pool: Vec<MediaRef> = popular_movies.iter().chain(popular_tv).cloned().collect();
    let signals = history_signals(history, &pool);
    let recommendations = recommender::recommend(&signals, &[], &pool, &popular_pool);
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
    watchlisted: &dyn Fn(&str) -> bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
    on_play: PlayHandler,
    cx: &mut App,
) -> impl IntoElement {
    let mut page = v_flex().gap_6().p_6();

    if let Some(latest) = history.first() {
        page = page.child(render_hero(latest, &on_play, &on_open, cx));
    }

    if history.is_empty() {
        page = page.child(empty_state(
            "Nothing played yet",
            "Play a title from search or the terminal (`playr \"…\"`) and it will show up here with its resume position.",
            cx,
        ));
    } else {
        let continue_items: Vec<MediaRef> = history
            .iter()
            .map(|item| {
                let mut media = media_from_title(&item.title, "History");
                media.episode_label.clone_from(&item.episode_label);
                if item.kind_label == "episode" {
                    media.kind_label = "series".to_string();
                }
                if item.position_secs.is_some() {
                    media.quality = None;
                }
                media
            })
            .collect();
        page = page.child(poster_row(
            "Continue watching",
            &continue_items,
            watchlisted,
            on_open.clone(),
            on_toggle_watchlist.clone(),
            cx,
        ));
    }

    for row in recommendation_elements(
        history,
        library,
        trending_movies,
        trending_tv,
        popular_movies,
        popular_tv,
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
    if trending_movies.is_empty() && trending_tv.is_empty() {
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
    fn enriched_signals_drive_an_end_to_end_recommendation() {
        // The exact path render() takes, minus GPUI: history title
        // matched in the pool lends its genres, and an unseen
        // same-genre candidate is recommended because of it.
        let pool = vec![
            media("Anchor Film", &["Drama", "Thriller"]),
            media("Similar Pick", &["Drama", "Thriller"]),
        ];
        let signals = history_signals(&[history_item("Anchor Film")], &pool);
        let recs = recommender::recommend(&signals, &[], &pool, &[]);
        let titles: Vec<&str> = recs.iter().map(|r| r.item.title.as_str()).collect();
        assert_eq!(titles, ["Similar Pick"]);
        assert_eq!(recs[0].reason, "Because you watched Anchor Film");
    }
}
