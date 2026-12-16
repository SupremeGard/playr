use super::super::history_service::HistoryItem;
use super::super::ratings_service::{RatingItem, RatingValue};
use super::super::watchlist_service::WatchlistItem;
use super::super::{kind_label_for, MediaKind, MediaRef};
use super::ids::{media_tmdb_id, tmdb_id_from_id};

/// One watched title's recommendation signal: what the recommender
/// knows about one history entry. Defined here (not reusing
/// [`HistoryItem`]) because the recommender needs the `tmdb_id` /
/// `genres` that issue #29 stores on raw history entries but the
/// `HistoryItem` DTO does not yet carry across.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WatchedSignal {
    /// Title as played (the clean series title for episodes).
    pub title: String,
    /// TMDB id of the played media, when the playing path knew it.
    pub tmdb_id: Option<String>,
    /// Genre names of the played media (empty when unknown).
    pub genres: Vec<String>,
    /// Structured kind of the played media; `Generic` (the
    /// default) and `LocalAudio` mean unknown, so consumers fall
    /// back to `kind_label` where a label-only distinction is needed.
    pub kind: MediaKind,
    /// `movie` / `episode` / `series`, as recorded. Legacy
    /// fallback shim, consulted only for a `Generic`/`LocalAudio`
    /// kind (see `kind_family`); episode gates key on `kind`, not
    /// this label.
    pub kind_label: String,
    /// Recorded plays of this title (#53); `0` = legacy untracked,
    /// which weighs 1 (see module docs).
    pub play_count: u32,
    /// When it was played, in Unix seconds (recency tie-break only).
    pub played_at: u64,
    /// `SxxExx` for episode signals, when known (series grouping /
    /// watched-episode keys, issue #65).
    pub episode_label: Option<String>,
}

impl WatchedSignal {
    /// Signal from a candidate-shaped media (full genres/tmdb/kind) —
    /// e.g. Home enriching a history title it can match in its pool.
    /// Play count / recency stay at their untracked defaults; callers
    /// enriching a real history signal keep the originals.
    #[must_use]
    pub fn from_media(media: &MediaRef) -> Self {
        Self {
            title: media.title.clone(),
            tmdb_id: media_tmdb_id(media),
            genres: media.genres.clone(),
            kind: media.kind,
            kind_label: kind_label_for(media.kind).to_string(),
            play_count: 0,
            played_at: 0,
            episode_label: media.episode_label.clone(),
        }
    }

    /// Signal from a [`HistoryItem`] DTO, carrying the tmdb_id/genres
    /// recorded at play time (#29, surfaced on the DTO by
    /// `history_service`) plus the playback facts (#53) and the
    /// episode label; older entries contribute title/kind only.
    #[must_use]
    pub fn from_history_item(item: &HistoryItem) -> Self {
        Self {
            title: item.title.clone(),
            tmdb_id: item.tmdb_id.clone(),
            genres: item.genres.clone(),
            kind: item.kind,
            kind_label: item.kind_label.clone(),
            play_count: item.play_count,
            played_at: item.played_at,
            episode_label: item.episode_label.clone(),
        }
    }
}

/// One watchlisted title's recommendation signal.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct WatchlistSignal {
    /// Stable id (path, magnet, `tmdb-{movie|tv}-{id}`, …).
    pub id: String,
    /// Display title.
    pub title: String,
    /// TMDB id, when derivable from the id.
    pub tmdb_id: Option<String>,
    /// Genre names (empty: persisted watchlist rows store none today;
    /// Home enriches from pool refs by tmdb-id/id/title, issue #65).
    pub genres: Vec<String>,
    /// `SxxExx` when the saved ref was a single episode; `None` for a
    /// whole-title save (which blocks its episodes from
    /// Continue-Your-Series, see module docs).
    pub episode_label: Option<String>,
}

impl WatchlistSignal {
    /// Signal from a [`MediaRef`] being watchlisted (full evidence).
    #[must_use]
    pub fn from_media(media: &MediaRef) -> Self {
        Self {
            id: media.id.clone(),
            title: media.title.clone(),
            tmdb_id: media_tmdb_id(media),
            genres: media.genres.clone(),
            episode_label: media.episode_label.clone(),
        }
    }

    /// Signal from a persisted [`WatchlistItem`]: id/title verbatim,
    /// TMDB id parsed from a `tmdb-{kind}-{id}` id when present,
    /// genres empty (the persisted row stores none).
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

/// One liked/disliked title's recommendation signal (issue #65).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RatingSignal {
    /// Stable id (path, magnet, `tmdb-{movie|tv}-{id}`, …).
    pub id: String,
    /// Display title.
    pub title: String,
    /// TMDB id, when the rated media knew one.
    pub tmdb_id: Option<String>,
    /// Genre names captured at rating time (like/dislike evidence).
    pub genres: Vec<String>,
    /// `movie` / `episode` / `series`, as recorded.
    pub kind_label: String,
    /// `SxxExx` when the rated ref was a single episode.
    pub episode_label: Option<String>,
    /// Like or dislike.
    pub value: RatingValue,
}

impl RatingSignal {
    /// Signal from a [`MediaRef`] being rated (full evidence).
    #[must_use]
    pub fn from_media(media: &MediaRef, value: RatingValue) -> Self {
        Self {
            id: media.id.clone(),
            title: media.title.clone(),
            tmdb_id: media_tmdb_id(media),
            genres: media.genres.clone(),
            kind_label: kind_label_for(media.kind).to_string(),
            episode_label: media.episode_label.clone(),
            value,
        }
    }

    /// Signal from a persisted [`RatingItem`] (evidence captured at
    /// rating time; Home may enrich an empty genre list from a pool
    /// ref, issue #65).
    #[must_use]
    pub fn from_rating_item(item: &RatingItem) -> Self {
        Self {
            id: item.id.clone(),
            title: item.title.clone(),
            tmdb_id: item.tmdb_id.clone(),
            genres: item.genres.clone(),
            kind_label: item.kind_label.clone(),
            episode_label: item.episode_label.clone(),
            value: item.value,
        }
    }
}

/// Which honest category a recommendation belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecommendationCategory {
    /// Unwatched pool episode of a series with episode history (#65).
    ContinueYourSeries,
    /// A specific watched title explains this pick.
    BecauseYouWatched,
    /// An explicitly liked title explains this pick (#65).
    SimilarToYourFavorites,
    /// Broad genre-profile match (history and/or watchlist).
    RecommendedForYou,
    /// Shares the profile's top genre and sits in the popular pool.
    /// Carries that genre's display name.
    PopularInYourGenres(String),
}

impl RecommendationCategory {
    /// Row heading for Home. Anchor-carrying rows
    /// (BecauseYouWatched / SimilarToYourFavorites) get their anchor
    /// from the first pick's reason at render time; this is the
    /// honest generic fallback when no reason is present.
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

/// One ranked, explained recommendation.
#[derive(Debug, Clone, PartialEq)]
pub struct Recommendation {
    /// The candidate media (cloned from the input pool).
    pub item: MediaRef,
    /// Plain-English explanation generated from the contributing
    /// genres/anchor (see module docs).
    pub reason: String,
    /// Category this pick was assigned to.
    pub category: RecommendationCategory,
    /// Deterministic score (see module docs); higher is better.
    pub score: i64,
}

#[cfg(test)]
mod tests {
    use super::super::super::history_service::HistoryItem;
    use super::super::super::watchlist_service::WatchlistItem;
    use super::super::super::{MediaKind, MediaRef};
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
            kind_label: "movie".to_string(),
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
        assert_eq!(signal.kind_label, "movie");
        assert_eq!(signal.tmdb_id.as_deref(), Some("508"));
        assert_eq!(signal.genres, ["Animation", "Fantasy"]);
    }

    #[test]
    fn media_signal_carries_structured_kind() {
        let media = episode_candidate("Dark", "S01E03", &["Drama"], "3");
        let signal = WatchedSignal::from_media(&media);
        assert_eq!(signal.kind, MediaKind::Episode);
        assert_eq!(signal.kind, media.kind);
        assert_eq!(signal.kind_label, "series");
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

    // ---- Issue #65: ratings, weighting, series, moderation guard ----

    use crate::vistora::services::ratings_service::{RatingItem, RatingValue};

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
        assert_eq!(signal.tmdb_id.as_deref(), Some("42"));
        assert_eq!(signal.genres, ["Drama"]);
        assert_eq!(signal.value, RatingValue::Like);
    }

    #[test]
    fn history_item_signal_carries_play_count_recency_and_episode() {
        let item = HistoryItem {
            title: "Dark".to_string(),
            kind_label: "episode".to_string(),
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
