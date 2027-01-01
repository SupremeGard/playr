use std::collections::HashSet;

use super::super::super::super::{MediaKind, MediaRef};
use super::super::ids::media_tmdb_id;
use super::super::signals::{
    RatingSignal, Recommendation, RecommendationCategory, WatchedSignal, WatchlistSignal,
};
use super::MAX_PER_CATEGORY;
use super::evidence::{EffectiveSignal, candidate_episode_coords, title_or_tmdb_matches};

pub(super) struct CategorizeInputs<'a> {
    pub(super) anchor: Option<(usize, &'a str)>,
    pub(super) liked_anchor: Option<(usize, &'a str)>,
    pub(super) watchlist_anchor: Option<(usize, &'a str)>,
    pub(super) unweighted_total: usize,
    pub(super) popular_top_display: Option<String>,
    pub(super) shared_genre: Option<String>,
}

pub(super) fn categorize(inputs: CategorizeInputs<'_>) -> (RecommendationCategory, String) {
    let CategorizeInputs {
        anchor,
        liked_anchor,
        watchlist_anchor,
        unweighted_total,
        popular_top_display,
        shared_genre,
    } = inputs;
    match (anchor, liked_anchor, &popular_top_display, unweighted_total) {
        (Some((overlap, title)), _, _, _) if overlap >= 2 => (
            RecommendationCategory::BecauseYouWatched,
            format!("Because you watched {title}"),
        ),
        (_, Some((_, title)), _, _) => (
            RecommendationCategory::SimilarToYourFavorites,
            format!("Because you liked {title}"),
        ),
        (_, _, Some(display), _) => (
            RecommendationCategory::PopularInYourGenres(display.clone()),
            format!("Popular in {display}"),
        ),
        (Some((1, title)), _, _, 1) => (
            RecommendationCategory::BecauseYouWatched,
            format!("Because you watched {title}"),
        ),
        _ => {
            if anchor.is_none()
                && let Some((_, title)) = watchlist_anchor
            {
                return (
                    RecommendationCategory::RecommendedForYou,
                    format!("Because you saved {title}"),
                );
            }
            (
                RecommendationCategory::RecommendedForYou,
                format!("Because you like {}", shared_genre.unwrap_or_default()),
            )
        }
    }
}

pub(super) fn rank_and_cap(mut scored: Vec<(Recommendation, u64)>) -> Vec<Recommendation> {
    scored.sort_by(|a, b| {
        category_rank(&a.0.category)
            .cmp(&category_rank(&b.0.category))
            .then_with(|| b.0.score.cmp(&a.0.score))
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| a.0.item.title.cmp(&b.0.item.title))
            .then_with(|| a.0.item.id.cmp(&b.0.item.id))
    });
    let mut kept: Vec<Recommendation> = Vec::new();
    let mut per_category: Vec<(RecommendationCategory, usize)> = Vec::new();
    for (rec, _) in scored {
        let slot = per_category
            .iter_mut()
            .find(|(category, _)| *category == rec.category);
        match slot {
            Some((_, count)) if *count >= MAX_PER_CATEGORY => {}
            Some((_, count)) => {
                *count += 1;
                kept.push(rec);
            }
            None => {
                per_category.push((rec.category.clone(), 1));
                kept.push(rec);
            }
        }
    }
    kept
}

pub(super) const fn category_rank(category: &RecommendationCategory) -> u8 {
    match category {
        RecommendationCategory::ContinueYourSeries => 0,
        RecommendationCategory::BecauseYouWatched => 1,
        RecommendationCategory::SimilarToYourFavorites => 2,
        RecommendationCategory::PopularInYourGenres(_) => 3,
        RecommendationCategory::RecommendedForYou => 4,
    }
}

pub(super) fn weighted_genre_counts<'a>(
    signals: impl Iterator<Item = (&'a Vec<String>, usize)>,
    only: Option<&HashSet<String>>,
    exclude: &HashSet<String>,
) -> std::collections::HashMap<String, (String, usize)> {
    let mut counts: std::collections::HashMap<String, (String, usize)> =
        std::collections::HashMap::new();
    for (genres, weight) in signals {
        let mut counted: HashSet<String> = HashSet::new();
        for genre in genres {
            let key = genre.trim().to_lowercase();
            if key.is_empty() || exclude.contains(&key) || !counted.insert(key.clone()) {
                continue;
            }
            if only.is_some_and(|only| !only.contains(&key)) {
                continue;
            }
            let entry = counts
                .entry(key)
                .or_insert_with(|| (genre.trim().to_string(), 0));
            entry.1 += weight;
        }
    }
    counts
}

pub(super) fn winning_genre(
    counts: std::collections::HashMap<String, (String, usize)>,
) -> Option<(String, String)> {
    counts
        .into_iter()
        .min_by(|(key_a, (_, count_a)), (key_b, (_, count_b))| {
            count_b.cmp(count_a).then_with(|| key_a.cmp(key_b))
        })
        .map(|(key, (display, _))| (key, display))
}

pub(super) fn top_genre<'a>(
    signals: impl Iterator<Item = (&'a Vec<String>, usize)>,
    exclude: &HashSet<String>,
) -> Option<(String, String)> {
    winning_genre(weighted_genre_counts(signals, None, exclude))
}

pub(super) fn top_shared_genre(
    effective: &[EffectiveSignal],
    watchlist: &[WatchlistSignal],
    liked: &[&RatingSignal],
    candidate_genres: &HashSet<String>,
) -> Option<String> {
    let mut signals: Vec<(&Vec<String>, usize)> = effective
        .iter()
        .map(|entry| (&entry.genres, entry.weight))
        .collect();
    signals.extend(watchlist.iter().map(|signal| (&signal.genres, 1)));
    signals.extend(liked.iter().map(|signal| (&signal.genres, 1)));
    winning_genre(weighted_genre_counts(
        signals.into_iter(),
        Some(candidate_genres),
        &HashSet::new(),
    ))
    .map(|(_, display)| display)
}

pub(super) const fn kind_family(kind: MediaKind) -> Option<bool> {
    match kind {
        MediaKind::Movie | MediaKind::LocalVideo | MediaKind::ExternalRef => Some(true),
        MediaKind::Series | MediaKind::Season | MediaKind::Episode => Some(false),
        MediaKind::LocalAudio | MediaKind::Generic => None,
    }
}

pub(super) fn genre_keys(genres: &[String]) -> HashSet<String> {
    genres
        .iter()
        .map(|genre| genre.trim().to_lowercase())
        .filter(|genre| !genre.is_empty())
        .collect()
}

pub(super) fn candidate_keys(media: &MediaRef) -> Vec<String> {
    let mut keys = vec![format!("id:{}", media.id)];
    let episode_suffix = candidate_episode_coords(media)
        .map_or_else(String::new, |(season, episode)| {
            format!(":s{season:02}e{episode:02}")
        });
    if let Some(tmdb) = media_tmdb_id(media) {
        keys.push(format!("tmdb:{tmdb}{episode_suffix}"));
    } else {
        keys.push(format!(
            "title:{}:{:?}{episode_suffix}",
            playr::backend::normalize(&media.title),
            kind_family(media.kind)
        ));
    }
    keys
}

pub(super) fn is_excluded(
    media: &MediaRef,
    media_tmdb: Option<&str>,
    history: &[WatchedSignal],
    watchlist: &[WatchlistSignal],
    liked: &[&RatingSignal],
) -> bool {
    let in_history = history.iter().any(|signal| {
        title_or_tmdb_matches(
            &signal.title,
            signal.tmdb_id.as_deref(),
            &media.title,
            media_tmdb,
        )
    });
    if in_history {
        return true;
    }
    let in_watchlist = watchlist.iter().any(|signal| {
        signal.id == media.id
            || title_or_tmdb_matches(
                &signal.title,
                signal.tmdb_id.as_deref(),
                &media.title,
                media_tmdb,
            )
    });
    if in_watchlist {
        return true;
    }
    liked.iter().any(|signal| {
        signal.id == media.id
            || title_or_tmdb_matches(
                &signal.title,
                signal.tmdb_id.as_deref(),
                &media.title,
                media_tmdb,
            )
    })
}
