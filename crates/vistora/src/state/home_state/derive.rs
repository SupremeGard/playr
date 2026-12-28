use super::signals::{
    flatten_recommendation_rows, history_signals, rating_signals, recommendation_rows,
    watchlist_signals,
};
use super::{HeroSlide, HomeDerivations};
use crate::services::display_title::{clean_stored_display_title, media_from_title};
use crate::services::episode_label::episode_coords;
use crate::services::history_service::{
    HistoryItem, hero_match, history_item_is_completed, is_in_progress, progress_fraction,
    resumable_position_secs,
};
use crate::services::library_service;
use crate::services::ratings_service::RatingItem;
use crate::services::recommender;
use crate::services::visibility_service::VisibilityPolicy;
use crate::services::watchlist_service::WatchlistItem;
use crate::services::{MediaKind, MediaRef};
use crate::state::ui_copy::CONTINUE_WATCHING_LABEL;

pub(crate) const MAX_HERO_SLIDES: usize = 5;
const RECENT_LIBRARY_LIMIT: usize = 16;

pub(crate) fn hero_item(history: &[HistoryItem]) -> Option<&HistoryItem> {
    history
        .iter()
        .find(|item| !history_item_is_completed(item))
        .or_else(|| history.first())
}

fn hero_eyebrow(latest: &HistoryItem) -> &'static str {
    if is_in_progress(latest) {
        CONTINUE_WATCHING_LABEL
    } else if matches!(
        latest.kind,
        MediaKind::Series | MediaKind::Season | MediaKind::Episode
    ) {
        "Series"
    } else {
        "Featured"
    }
}

pub(crate) fn hero_slide(latest: &HistoryItem, enriched: Option<&MediaRef>) -> HeroSlide {
    let mut media = enriched.cloned().unwrap_or_else(|| {
        let mut media = media_from_title(&latest.title, "History");
        media.episode_label.clone_from(&latest.episode_label);
        if latest.kind == MediaKind::Episode {
            media.kind = MediaKind::Episode;
        }
        media
    });
    media.title = clean_stored_display_title(&latest.title);
    media.source_label = "History".to_string();
    media.episode_label.clone_from(&latest.episode_label);
    if latest.kind == MediaKind::Episode {
        media.kind = MediaKind::Episode;
    }
    if media.genres.is_empty() && !latest.genres.is_empty() {
        media.genres.clone_from(&latest.genres);
    }
    media.play_target = Some(latest.title.clone());
    let in_progress = is_in_progress(latest);
    let resume_position = resumable_position_secs(latest);
    media.progress = if in_progress {
        resume_position.and_then(|position| progress_fraction(Some(position), latest.duration_secs))
    } else {
        None
    };
    media.resume_position_secs = if in_progress { resume_position } else { None };
    HeroSlide {
        media,
        eyebrow: hero_eyebrow(latest).to_string(),
    }
}

pub(crate) fn hero_slides<B: std::borrow::Borrow<MediaRef>>(
    history: &[HistoryItem],
    pool: &[B],
) -> Vec<HeroSlide> {
    let first = hero_item(history);
    let mut ordered: Vec<&HistoryItem> = Vec::new();
    if let Some(first) = first {
        ordered.push(first);
    }
    for item in history {
        if first.is_some_and(|first| std::ptr::eq(first, item)) {
            continue;
        }
        ordered.push(item);
    }
    let mut seen_titles = std::collections::HashSet::new();
    let mut slides = Vec::new();
    for item in ordered {
        if slides.len() >= MAX_HERO_SLIDES {
            break;
        }
        let key = playr::backend::normalize(&item.title);
        if !key.is_empty() && !seen_titles.insert(key) {
            continue;
        }
        let enriched = hero_match(item, pool);
        slides.push(hero_slide(item, enriched));
    }
    slides
}

pub(crate) fn continue_watching_items<B: std::borrow::Borrow<MediaRef>>(
    history: &[HistoryItem],
    pool: &[B],
) -> Vec<MediaRef> {
    let mut by_title: std::collections::HashMap<String, Vec<&MediaRef>> =
        std::collections::HashMap::new();
    for media in pool {
        let media = media.borrow();
        by_title
            .entry(playr::backend::normalize(&media.title))
            .or_default()
            .push(media);
    }
    history
        .iter()
        .filter(|item| is_in_progress(item))
        .map(|item| {
            let wanted = playr::backend::normalize(&item.title);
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
            media.title = clean_stored_display_title(&item.title);
            media.source_label = "History".to_string();
            media.episode_label.clone_from(&item.episode_label);
            if item.kind == MediaKind::Episode {
                media.kind = MediaKind::Episode;
            }
            media.play_target = Some(item.title.clone());
            let resume_position = resumable_position_secs(item);
            media.progress = resume_position
                .and_then(|position| progress_fraction(Some(position), item.duration_secs));
            media.resume_position_secs = resume_position;
            media
        })
        .collect()
}

fn recent_library_items(
    library: &[MediaRef],
    include: impl Fn(&MediaRef) -> bool,
) -> Vec<MediaRef> {
    let filtered: Vec<MediaRef> = library
        .iter()
        .filter(|media| include(media))
        .cloned()
        .collect();
    library_service::recently_added_top(&filtered, RECENT_LIBRARY_LIMIT)
        .into_iter()
        .cloned()
        .collect()
}

const fn is_movie_ish(media: &MediaRef) -> bool {
    matches!(
        media.kind,
        MediaKind::Movie | MediaKind::LocalVideo | MediaKind::ExternalRef
    )
}

fn has_episode_metadata(media: &MediaRef) -> bool {
    media
        .episode_label
        .as_deref()
        .is_some_and(|label| episode_coords(label).is_some())
}

pub(crate) fn recently_added_movies(library: &[MediaRef]) -> Vec<MediaRef> {
    recent_library_items(library, is_movie_ish)
}

pub(crate) fn recently_added_episodes(library: &[MediaRef]) -> Vec<MediaRef> {
    recent_library_items(library, has_episode_metadata)
}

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

pub(crate) fn derive_home(inputs: &HomeDerivationInputs<'_>) -> HomeDerivations {
    let hero_pool: Vec<&MediaRef> = inputs
        .library
        .iter()
        .chain(inputs.trending_movies)
        .chain(inputs.trending_tv)
        .chain(inputs.popular_movies)
        .chain(inputs.popular_tv)
        .collect();
    let hero_slides = hero_slides(inputs.history, &hero_pool);
    let continue_items = continue_watching_items(inputs.history, &hero_pool);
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
    let rows = recommendation_rows(&recommendations);
    HomeDerivations {
        hero_slides,
        continue_items,
        recommended_items: flatten_recommendation_rows(&rows),
        recently_added_movies: recently_added_movies(inputs.library),
        recently_added_episodes: recently_added_episodes(inputs.library),
        watchlist_empty: inputs.watchlist.is_empty(),
        ratings_empty: inputs.ratings.is_empty(),
    }
}
