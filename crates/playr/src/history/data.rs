use std::time::{SystemTime, UNIX_EPOCH};

use super::index::HistoryKey;
use crate::util::normalize;

pub(crate) const FORMAT_VERSION: u64 = 1;

/// Kind of media recorded in watch history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum HistoryKind {
    /// A movie.
    #[default]
    Movie,
    /// A series episode.
    Episode,
}

impl HistoryKind {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Episode => "episode",
        }
    }

    pub(super) const fn from_json(text: &str) -> Option<Self> {
        if text.eq_ignore_ascii_case("movie") {
            Some(Self::Movie)
        } else if text.eq_ignore_ascii_case("episode") {
            Some(Self::Episode)
        } else {
            None
        }
    }
}

/// Preferred subtitle state recorded for a watch history entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SubtitlePref {
    /// Preferred language tag.
    Lang(String),
    /// Subtitles explicitly disabled.
    None,
}

impl SubtitlePref {
    pub(super) fn as_str(&self) -> &str {
        match self {
            Self::Lang(tag) => tag,
            Self::None => "none",
        }
    }

    pub(super) fn from_json(text: &str) -> Option<Self> {
        let text = text.trim();
        if text.is_empty() {
            None
        } else if text.eq_ignore_ascii_case("none") {
            Some(Self::None)
        } else {
            Some(Self::Lang(text.to_ascii_lowercase()))
        }
    }
}

/// One playback record in watch history.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HistoryEntry {
    /// Title of the played media.
    pub title: String,
    /// Movie or episode kind.
    pub kind: HistoryKind,
    /// Season number, for episodes.
    pub season: Option<u32>,
    /// Episode number, for episodes.
    pub episode: Option<u32>,
    /// Unix timestamp of the most recent play.
    pub played_at: u64,
    /// Saved playback position in seconds.
    pub position_secs: Option<u64>,
    /// Preferred subtitle state.
    pub subtitle_pref: Option<SubtitlePref>,
    /// TMDB identifier, when known.
    pub tmdb_id: Option<String>,
    /// Genre names.
    pub genres: Vec<String>,
    /// Known media duration in seconds.
    pub duration_secs: Option<u64>,
    /// Whether playback reached the end.
    pub completed: Option<bool>,
    /// Total watched seconds accumulated across plays.
    pub watched_secs: u64,
    /// Number of recorded plays.
    pub play_count: u32,
}

impl HistoryEntry {
    /// Movie history entry played at the given Unix timestamp.
    #[cfg(any(feature = "frontend-api", test))]
    pub fn movie(title: impl Into<String>, played_at: u64) -> Self {
        Self {
            title: title.into(),
            kind: HistoryKind::Movie,
            season: None,
            episode: None,
            played_at,
            position_secs: None,
            subtitle_pref: None,
            tmdb_id: None,
            genres: Vec::new(),
            duration_secs: None,
            completed: None,
            watched_secs: 0,
            play_count: 0,
        }
    }

    /// Episode history entry played at the given Unix timestamp.
    #[cfg(any(feature = "frontend-api", test))]
    pub fn episode(
        title: impl Into<String>,
        season: Option<u32>,
        episode: Option<u32>,
        played_at: u64,
    ) -> Self {
        Self {
            title: title.into(),
            kind: HistoryKind::Episode,
            season,
            episode,
            played_at,
            position_secs: None,
            subtitle_pref: None,
            tmdb_id: None,
            genres: Vec::new(),
            duration_secs: None,
            completed: None,
            watched_secs: 0,
            play_count: 0,
        }
    }

    pub(crate) fn now(
        title: impl Into<String>,
        kind: HistoryKind,
        season: Option<u32>,
        episode: Option<u32>,
    ) -> Self {
        Self {
            title: title.into(),
            kind,
            season,
            episode,
            played_at: Self::now_secs_saturating(),
            position_secs: None,
            subtitle_pref: None,
            tmdb_id: None,
            genres: Vec::new(),
            duration_secs: None,
            completed: None,
            watched_secs: 0,
            play_count: 0,
        }
    }

    /// Set the saved playback position.
    #[must_use]
    pub const fn with_position(mut self, position_secs: Option<u64>) -> Self {
        self.position_secs = position_secs;
        self
    }

    /// Set the preferred subtitle state.
    #[must_use]
    pub fn with_subtitle_pref(mut self, subtitle_pref: Option<SubtitlePref>) -> Self {
        self.subtitle_pref = subtitle_pref;
        self
    }

    /// Set the TMDB identifier.
    #[must_use]
    pub fn with_tmdb_id(mut self, tmdb_id: Option<String>) -> Self {
        self.tmdb_id = tmdb_id;
        self
    }

    /// Set the genre names.
    #[must_use]
    pub fn with_genres(mut self, genres: Vec<String>) -> Self {
        self.genres = genres;
        self
    }

    /// Set the known media duration.
    #[must_use]
    pub const fn with_duration_secs(mut self, duration_secs: Option<u64>) -> Self {
        self.duration_secs = duration_secs;
        self
    }

    /// Set whether playback reached the end.
    #[must_use]
    pub const fn with_completed(mut self, completed: Option<bool>) -> Self {
        self.completed = completed;
        self
    }

    /// Set total watched seconds.
    #[must_use]
    pub const fn with_watched_secs(mut self, watched_secs: u64) -> Self {
        self.watched_secs = watched_secs;
        self
    }

    /// Entry for the current time with a saved playback position.
    pub fn now_with_position(
        title: impl Into<String>,
        kind: HistoryKind,
        season: Option<u32>,
        episode: Option<u32>,
        position_secs: Option<u64>,
    ) -> Self {
        Self::now(title, kind, season, episode).with_position(position_secs)
    }

    pub(super) fn now_secs_saturating() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs())
    }

    pub(super) fn dedup_key(&self) -> HistoryKey {
        HistoryKey {
            title: normalize(&self.title),
            kind: self.kind,
            season: self.season,
            episode: self.episode,
        }
    }
}
