use crate::services::MediaKind;
use crate::services::MediaRef;
use crate::services::history_service::HistoryItem;
use crate::services::ratings_service::RatingItem;
use crate::services::recommender::{self, RatingSignal, WatchedSignal, WatchlistSignal};
use crate::services::watchlist_service::WatchlistItem;

pub(crate) fn history_signals<B: std::borrow::Borrow<MediaRef>>(
    history: &[HistoryItem],
    pool: &[B],
) -> Vec<WatchedSignal> {
    let mut by_title: std::collections::HashMap<String, &MediaRef> =
        std::collections::HashMap::new();
    for media in pool {
        let media = media.borrow();
        by_title
            .entry(playr::backend::normalize(&media.title))
            .or_insert(media);
    }
    history
        .iter()
        .map(|item| {
            let mut signal = WatchedSignal::from_history_item(item);
            let needle = playr::backend::normalize(&item.title);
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
                .entry(playr::backend::normalize(&media.title))
                .or_insert(media);
        }
        index
    }

    fn find(&self, tmdb_id: Option<&str>, id: &str, title: &str) -> Option<&'a MediaRef> {
        if let Some(tmdb) = tmdb_id.map(str::trim).filter(|value| !value.is_empty())
            && let Some(media) = self.tmdb.get(tmdb)
        {
            return Some(media);
        }
        if let Some(media) = self.id.get(id) {
            return Some(media);
        }
        let needle = playr::backend::normalize(title);
        if needle.is_empty() {
            return None;
        }
        self.title.get(&needle).copied()
    }
}

pub(crate) fn watchlist_signals<B: std::borrow::Borrow<MediaRef>>(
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

pub(crate) fn rating_signals<B: std::borrow::Borrow<MediaRef>>(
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

pub(crate) fn recommendation_rows(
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

pub(crate) fn flatten_recommendation_rows(rows: &[(String, Vec<MediaRef>)]) -> Vec<MediaRef> {
    let mut seen = std::collections::HashSet::new();
    let mut items = Vec::new();
    for (_, row_items) in rows {
        for media in row_items {
            if seen.insert(media.id.clone()) {
                items.push(media.clone());
            }
        }
    }
    items
}
