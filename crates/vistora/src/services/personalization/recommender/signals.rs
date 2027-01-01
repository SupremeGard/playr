use super::super::super::history_service::HistoryItem;
use super::super::super::ratings_service::{RatingItem, RatingValue};
use super::super::super::watchlist_service::WatchlistItem;
use super::super::super::{MediaKind, MediaRef};
use super::ids::{media_tmdb_id, tmdb_id_from_id};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct WatchedSignal {
    pub title: String,
    pub tmdb_id: Option<String>,
    pub genres: Vec<String>,
    pub kind: MediaKind,
    pub play_count: u32,
    pub played_at: u64,
    pub episode_label: Option<String>,
}

impl WatchedSignal {
    #[must_use]
    pub fn from_media(media: &MediaRef) -> Self {
        Self {
            title: media.title.clone(),
            tmdb_id: media_tmdb_id(media),
            genres: media.genres.clone(),
            kind: media.kind,
            play_count: 0,
            played_at: 0,
            episode_label: media.episode_label.clone(),
        }
    }

    #[must_use]
    pub fn from_history_item(item: &HistoryItem) -> Self {
        Self {
            title: item.title.clone(),
            tmdb_id: item.tmdb_id.clone(),
            genres: item.genres.clone(),
            kind: item.kind,
            play_count: item.play_count,
            played_at: item.played_at,
            episode_label: item.episode_label.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct WatchlistSignal {
    pub id: String,
    pub title: String,
    pub tmdb_id: Option<String>,
    pub genres: Vec<String>,
    pub episode_label: Option<String>,
}

impl WatchlistSignal {
    #[must_use]
    pub fn from_watchlist_item(item: &WatchlistItem) -> Self {
        Self {
            tmdb_id: tmdb_id_from_id(&item.id),
            id: item.id.clone(),
            title: item.title.clone(),
            genres: Vec::new(),
            episode_label: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RatingSignal {
    pub id: String,
    pub title: String,
    pub tmdb_id: Option<String>,
    pub genres: Vec<String>,
    pub kind: MediaKind,
    pub episode_label: Option<String>,
    pub value: RatingValue,
}

impl RatingSignal {
    #[must_use]
    pub fn from_rating_item(item: &RatingItem) -> Self {
        Self {
            id: item.id.clone(),
            title: item.title.clone(),
            tmdb_id: item.tmdb_id.clone(),
            genres: item.genres.clone(),
            kind: item.kind,
            episode_label: item.episode_label.clone(),
            value: item.value,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum RecommendationCategory {
    ContinueYourSeries,
    BecauseYouWatched,
    SimilarToYourFavorites,
    RecommendedForYou,
    PopularInYourGenres(String),
}

impl RecommendationCategory {
    #[must_use]
    pub fn heading(&self) -> String {
        match self {
            Self::ContinueYourSeries => "Continue your series".to_string(),
            Self::BecauseYouWatched => "Because you watched".to_string(),
            Self::SimilarToYourFavorites => "Similar to your favorites".to_string(),
            Self::RecommendedForYou => "Recommended for you".to_string(),
            Self::PopularInYourGenres(genre) => format!("Popular in {genre}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Recommendation {
    pub item: MediaRef,
    pub reason: String,
    pub category: RecommendationCategory,
    pub score: i64,
}

#[cfg(test)]
mod tests {
    use super::super::super::super::history_service::HistoryItem;
    use super::super::super::super::watchlist_service::WatchlistItem;
    use super::super::super::super::{MediaKind, MediaRef};
    use super::*;

    fn genre_vec(names: &[&str]) -> Vec<String> {
        names.iter().map(ToString::to_string).collect()
    }

    fn candidate(title: &str, kind: MediaKind, genres: &[&str]) -> MediaRef {
        MediaRef {
            id: format!("cand-{title}"),
            title: title.to_string(),
            kind,
            genres: genre_vec(genres),
            ..MediaRef::default()
        }
    }

    fn episode_candidate(
        series: &str,
        episode_label: &str,
        genres: &[&str],
        id_suffix: &str,
    ) -> MediaRef {
        let mut media = candidate(series, MediaKind::Episode, genres);
        media.id = format!("ep-{id_suffix}");
        media.episode_label = Some(episode_label.to_string());
        media
    }

    #[test]
    fn history_item_signal_carries_tmdb_id_and_genres() {
        let item = HistoryItem {
            title: "Sintel".to_string(),
            kind: MediaKind::Movie,
            episode_label: None,
            position_secs: Some(12),
            played_at: 100,
            tmdb_id: Some("508".to_string()),
            genres: vec!["Animation".to_string(), "Fantasy".to_string()],
            duration_secs: None,
            completed: None,
            watched_secs: 0,
            play_count: 0,
        };
        let signal = WatchedSignal::from_history_item(&item);
        assert_eq!(signal.title, "Sintel");
        assert_eq!(signal.kind, item.kind);
        assert_eq!(signal.tmdb_id.as_deref(), Some("508"));
        assert_eq!(signal.genres, ["Animation", "Fantasy"]);
    }

    #[test]
    fn media_signal_carries_structured_kind() {
        let media = episode_candidate("Dark", "S01E03", &["Drama"], "3");
        let signal = WatchedSignal::from_media(&media);
        assert_eq!(signal.kind, MediaKind::Episode);
        assert_eq!(signal.kind, media.kind);
        assert_eq!(signal.episode_label.as_deref(), Some("S01E03"));
    }

    #[test]
    fn watchlist_item_signal_parses_tmdb_from_its_id() {
        let item = WatchlistItem {
            id: "tmdb-tv-1399".to_string(),
            title: "Dark".to_string(),
            kind_label: "series".to_string(),
            kind: MediaKind::Series,
            year: Some(2017),
            play_target: Some("Dark".to_string()),
            added_at: 0,
        };
        let signal = WatchlistSignal::from_watchlist_item(&item);
        assert_eq!(signal.tmdb_id.as_deref(), Some("1399"));
        assert_eq!(signal.title, "Dark");
    }

    use crate::services::ratings_service::{RatingItem, RatingValue};

    #[test]
    fn rating_item_signal_carries_tmdb_genres_and_value() {
        let item = RatingItem {
            id: "tmdb-movie-42".to_string(),
            title: "Fav".to_string(),
            kind_label: "movie".to_string(),
            kind: MediaKind::Movie,
            year: Some(2001),
            play_target: Some("Fav".to_string()),
            tmdb_id: Some("42".to_string()),
            genres: vec!["Drama".to_string()],
            episode_label: None,
            value: RatingValue::Like,
        };
        let signal = RatingSignal::from_rating_item(&item);
        assert_eq!(signal.kind, MediaKind::Movie);
        assert_eq!(signal.tmdb_id.as_deref(), Some("42"));
        assert_eq!(signal.genres, ["Drama"]);
        assert_eq!(signal.value, RatingValue::Like);
    }

    #[test]
    fn history_item_signal_carries_play_count_recency_and_episode() {
        let item = HistoryItem {
            title: "Dark".to_string(),
            kind: MediaKind::Episode,
            episode_label: Some("S01E02".to_string()),
            position_secs: Some(12),
            played_at: 777,
            tmdb_id: Some("1399".to_string()),
            genres: vec!["Drama".to_string()],
            duration_secs: None,
            completed: Some(true),
            watched_secs: 100,
            play_count: 4,
        };
        let signal = WatchedSignal::from_history_item(&item);
        assert_eq!(signal.kind, item.kind);
        assert_eq!(signal.play_count, 4);
        assert_eq!(signal.played_at, 777);
        assert_eq!(signal.episode_label.as_deref(), Some("S01E02"));
    }
}
