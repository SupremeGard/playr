//! Watch history: what was played.
//!
//! [`History::record`] dedups by normalized title + kind + season/episode,
//! and [`load`]/[`save`] persist the whole history as one JSON file. Catalog
//! plays record here (see `run`), `--next` continues the latest series
//! at its next *verified* episode (history supplies the last watched
//! episode; the successor must come from the TVMaze episode list —
//! never `episode + 1`, issue #52), and `--continue` resumes the latest
//! title at its `position_secs`.
//!
//! File format (version 1):
//!
//! ```json
//! {
//!   "version": 1,
//!   "entries": [
//!     {
//!       "title": "Sintel",
//!       "kind": "movie",
//!       "played_at": 1700000000,
//!       "position_secs": 3723
//!     },
//!     {
//!       "title": "Dark",
//!       "kind": "episode",
//!       "season": 1,
//!       "episode": 2,
//!       "played_at": 1700000060,
//!       "subtitle_pref": "en"
//!     }
//!   ]
//! }
//! ```
//!
//! `played_at` is Unix seconds. `season`/`episode`/`position_secs`/
//! `subtitle_pref` are omitted when `None` and accepted as missing or
//! `null` when reading, so hand-edited and older files (without a resume
//! position or a subtitle preference) still load.
//! The playback facts `duration_secs`/`completed`/`watched_secs`/
//! `play_count` (issue #53) are additive within version 1 too — see
//! [`HistoryEntry`] for their semantics — and are omitted when at their
//! defaults, so pre-existing entries serialize byte-identically.
//! `position_secs` is the playback position in seconds when the player
//! reported one (mpv IPC; other players record `None`); it is not part of
//! the dedup key. `subtitle_pref` is the remembered explicit subtitle
//! choice (see [`SubtitlePref`]): a language tag such as `"en"`, or the
//! reserved `"none"` for an explicit no-subtitles choice; it likewise is
//! not part of the dedup key, and a malformed value (a non-string or an
//! empty string) makes the whole entry malformed, exactly like a bad
//! `season`. `tmdb_id` (the TMDB id of the played media, as a string) and
//! `genres` (its genre names) are likewise additive within version 1 and
//! not part of the dedup key; a malformed value (a non-string `tmdb_id`,
//! or a non-array / non-string-element `genres`) makes the whole entry
//! malformed. All of these fields are omitted from JSON when absent
//! (`None` / empty), so pre-existing entries serialize byte-identically,
//! and older builds ignore the unknown fields on read.
//! Unknown fields are ignored at every level. A missing, non-integer, or
//! unknown future `version` loads as an empty history (with a `debug!`
//! log) rather than being guessed at; when such a file is loaded from
//! disk via [`load`], it is first quarantined to a sibling
//! `<filename>.corrupt-<unix-secs>.bak` so the next save cannot destroy
//! the only copy.

use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};
use tracing::debug;

use crate::error::{Error, Result};
use crate::util::normalize;

/// Current on-disk format version, written as `"version"` in the JSON.
pub(crate) const FORMAT_VERSION: u64 = 1;

/// Whether a history entry is a film or one episode of a series.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum HistoryKind {
    /// A standalone film; `season`/`episode` are normally `None`.
    #[default]
    Movie,
    /// One episode; its season/episode identify it within the series.
    Episode,
}

impl HistoryKind {
    /// JSON spelling used on disk.
    const fn as_str(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Episode => "episode",
        }
    }

    /// Parse the JSON spelling, case-insensitively.
    const fn from_json(text: &str) -> Option<Self> {
        if text.eq_ignore_ascii_case("movie") {
            Some(Self::Movie)
        } else if text.eq_ignore_ascii_case("episode") {
            Some(Self::Episode)
        } else {
            None
        }
    }
}

/// A remembered explicit subtitle choice for a title.
///
/// `Lang` is the preferred subtitle language tag (e.g. `"en"`, as produced
/// by `embedded::subtitle::subtitle_lang_tag`); applying it re-ranks later
/// plays toward that language. The `None` variant is an explicit
/// "no subtitles" choice, distinct from having no memory at all (which is
/// `HistoryEntry::subtitle_pref` being `None` the `Option`).
///
/// JSON spelling: `Lang("en")` is `"en"` and `None` is the reserved
/// `"none"`; a language tag literally equal to `none` is therefore the
/// no-subtitles preference, never a language. Parsing trims surrounding
/// whitespace and lowercases language tags, so `"EN"` and `"en"` (and
/// `"NoNe"` resp. `"none"`) dedupe to the same preference; `Lang` values
/// constructed programmatically are expected already normalized the same
/// way, or a JSON roundtrip will lowercase them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SubtitlePref {
    /// Prefer subtitles in this language (a language tag such as `"en"`).
    Lang(String),
    /// Play without subtitles (the explicit `"none"` choice).
    None,
}

impl SubtitlePref {
    /// JSON spelling used on disk: the tag for `Lang`, `"none"` otherwise.
    fn as_str(&self) -> &str {
        match self {
            Self::Lang(tag) => tag,
            Self::None => "none",
        }
    }

    /// Parse the JSON spelling: surrounding whitespace is trimmed, the
    /// reserved `"none"` (any case) is the no-subtitles preference, and
    /// any other non-empty text is a language tag lowercased (ASCII), so
    /// `"EN"` and `"en"` are the same preference. Empty (after trimming)
    /// is `None`, i.e. a malformed entry.
    fn from_json(text: &str) -> Option<Self> {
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

/// One playback: a title as played/displayed, what it was, and when.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct HistoryEntry {
    /// Title as played/displayed; matching never uses this verbatim, only
    /// its [`normalize`]d form.
    pub title: String,
    /// Film or episode.
    pub kind: HistoryKind,
    /// Season number for episodes, when known.
    pub season: Option<u32>,
    /// Episode number within the season, when known.
    pub episode: Option<u32>,
    /// When it was played, in Unix seconds.
    pub played_at: u64,
    /// Playback position in seconds when the player reported one, for
    /// `--continue` resume. Omitted from JSON when `None`; not part of
    /// the dedup key.
    pub position_secs: Option<u64>,
    /// Remembered explicit subtitle choice for this title, when the user
    /// made one; `None` the `Option` means no memory. Omitted from JSON
    /// when `None`; not part of the dedup key.
    pub subtitle_pref: Option<SubtitlePref>,
    /// TMDB id of the played media (as a string, e.g. `"1399"`), when the
    /// playing path knew it (a TMDB-sourced `MediaRef`'s
    /// `external_ids.tmdb`); `None` when it did not. Omitted from JSON
    /// when `None`; not part of the dedup key.
    pub tmdb_id: Option<String>,
    /// Genre names of the played media, when the playing path knew them;
    /// empty when it did not. Omitted from JSON when empty; not part of
    /// the dedup key.
    pub genres: Vec<String>,
    /// Full duration in seconds, when the playing path knew it (issue
    /// #53); `None` when it did not — never guessed from position,
    /// filename, or metadata. Omitted from JSON when `None`; not part
    /// of the dedup key.
    pub duration_secs: Option<u64>,
    /// Whether a recorded session is known to have reached the end of
    /// the media (issue #53): `Some(true)` when the player reported
    /// completion (its `ended` latch), `Some(false)` when a playing
    /// path positively knows the latest session did not end, and
    /// `None` when completion is unknown (legacy entries, external
    /// players, paths with no ended signal). Omitted from JSON when
    /// `None`; not part of the dedup key. See [`History::record`] for
    /// the merge rule.
    pub completed: Option<bool>,
    /// Accumulated watched seconds across recorded plays of this
    /// dedup key (issue #53), in whole seconds; `0` when no tracked
    /// watching exists (legacy entries, plays whose session timing was
    /// unavailable) — never measured by guessing. Omitted from JSON
    /// when `0`; not part of the dedup key.
    pub watched_secs: u64,
    /// Number of recorded plays of this dedup key (issue #53).
    /// `0` means "not tracked" (legacy entries predate tracking — it
    /// does NOT claim zero plays, and must not be displayed as a
    /// fabricated count); [`History::record`] increments it on every
    /// accepted record, so the first tracked play of an entry reads
    /// `1`. Omitted from JSON when `0`; not part of the dedup key.
    pub play_count: u32,
}

impl HistoryEntry {
    /// A film entry at an explicit timestamp.
    #[cfg(test)]
    pub(crate) fn movie(title: impl Into<String>, played_at: u64) -> Self {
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

    /// An episode entry at an explicit timestamp.
    #[cfg(test)]
    pub(crate) fn episode(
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

    /// An entry stamped with the current time.
    ///
    /// The clock read is checked: a system time before the Unix epoch (or
    /// any other system-time failure) saturates to `0` instead of panicking.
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

    /// Builder: attach a resume position in seconds.
    #[must_use]
    pub(crate) const fn with_position(mut self, position_secs: Option<u64>) -> Self {
        self.position_secs = position_secs;
        self
    }

    /// Builder: attach a remembered subtitle preference.
    ///
    /// Not `const fn`, unlike [`HistoryEntry::with_position`]: assigning
    /// the `Option<SubtitlePref>` (which owns a `String` in its `Lang`
    /// variant) drops the previous value, and dropping a `String` is not
    /// a const operation.
    #[must_use]
    pub(crate) fn with_subtitle_pref(mut self, subtitle_pref: Option<SubtitlePref>) -> Self {
        self.subtitle_pref = subtitle_pref;
        self
    }

    /// Builder: attach the played media's TMDB id (`None` = unknown).
    ///
    /// Stored verbatim; callers pass a known id (e.g. `MediaRef`'s
    /// `external_ids.tmdb`) or `None`, never a title-derived guess.
    #[must_use]
    pub(crate) fn with_tmdb_id(mut self, tmdb_id: Option<String>) -> Self {
        self.tmdb_id = tmdb_id;
        self
    }

    /// Builder: attach the played media's genre names (empty = unknown).
    ///
    /// Stored verbatim, in the given order.
    #[must_use]
    pub(crate) fn with_genres(mut self, genres: Vec<String>) -> Self {
        self.genres = genres;
        self
    }

    /// Builder: attach the media duration in seconds (`None` = unknown).
    ///
    /// Stored verbatim; callers pass a duration the player reported or
    /// `None`, never a guess.
    #[must_use]
    #[cfg_attr(
        not(feature = "vistora"),
        allow(
            dead_code,
            reason = "only the VISTORA GUI playback-facts path (history_service::play_entry_with_facts) calls this builder; CLI-only builds never call it"
        )
    )]
    pub(crate) const fn with_duration_secs(mut self, duration_secs: Option<u64>) -> Self {
        self.duration_secs = duration_secs;
        self
    }

    /// Builder: attach known completion state (`None` = unknown).
    #[must_use]
    #[cfg_attr(
        not(feature = "vistora"),
        allow(
            dead_code,
            reason = "only the VISTORA GUI playback-facts path (history_service::play_entry_with_facts) calls this builder; CLI-only builds never call it"
        )
    )]
    pub(crate) const fn with_completed(mut self, completed: Option<bool>) -> Self {
        self.completed = completed;
        self
    }

    /// Builder: attach this session's watched seconds (#53).
    ///
    /// Stored verbatim; [`History::record`] adds it to any accumulated
    /// total for the dedup key.
    #[must_use]
    #[cfg_attr(
        not(feature = "vistora"),
        allow(
            dead_code,
            reason = "only the VISTORA GUI playback-facts path (history_service::play_entry_with_facts) calls this builder; CLI-only builds never call it"
        )
    )]
    pub(crate) const fn with_watched_secs(mut self, watched_secs: u64) -> Self {
        self.watched_secs = watched_secs;
        self
    }

    /// `now` with a resume position; see [`HistoryEntry::now`].
    pub(crate) fn now_with_position(
        title: impl Into<String>,
        kind: HistoryKind,
        season: Option<u32>,
        episode: Option<u32>,
        position_secs: Option<u64>,
    ) -> Self {
        Self::now(title, kind, season, episode).with_position(position_secs)
    }

    /// Unix seconds now, saturating to `0` before the epoch.
    fn now_secs_saturating() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs())
    }

    /// The key that decides whether two entries are the same viewing:
    /// normalized title, kind, and season/episode exactly as stored.
    fn dedup_key(&self) -> HistoryKey {
        HistoryKey {
            title: normalize(&self.title),
            kind: self.kind,
            season: self.season,
            episode: self.episode,
        }
    }

    /// Encode as one JSON object; `None` season/episode are omitted.
    fn to_json_value(&self) -> Value {
        let mut object = Map::new();
        object.insert("title".to_string(), Value::String(self.title.clone()));
        object.insert(
            "kind".to_string(),
            Value::String(self.kind.as_str().to_string()),
        );
        if let Some(season) = self.season {
            object.insert("season".to_string(), Value::from(season));
        }
        if let Some(episode) = self.episode {
            object.insert("episode".to_string(), Value::from(episode));
        }
        object.insert("played_at".to_string(), Value::from(self.played_at));
        if let Some(position_secs) = self.position_secs {
            object.insert("position_secs".to_string(), Value::from(position_secs));
        }
        if let Some(subtitle_pref) = &self.subtitle_pref {
            object.insert(
                "subtitle_pref".to_string(),
                Value::String(subtitle_pref.as_str().to_string()),
            );
        }
        if let Some(tmdb_id) = &self.tmdb_id {
            object.insert("tmdb_id".to_string(), Value::String(tmdb_id.clone()));
        }
        if !self.genres.is_empty() {
            object.insert(
                "genres".to_string(),
                Value::Array(
                    self.genres
                        .iter()
                        .map(|genre| Value::String(genre.clone()))
                        .collect(),
                ),
            );
        }
        if let Some(duration_secs) = self.duration_secs {
            object.insert("duration_secs".to_string(), Value::from(duration_secs));
        }
        if let Some(completed) = self.completed {
            object.insert("completed".to_string(), Value::Bool(completed));
        }
        if self.watched_secs != 0 {
            object.insert("watched_secs".to_string(), Value::from(self.watched_secs));
        }
        if self.play_count != 0 {
            object.insert("play_count".to_string(), Value::from(self.play_count));
        }
        Value::Object(object)
    }

    /// Decode one JSON object, or `None` when a required field is absent or
    /// mistyped. Unknown fields are ignored.
    fn from_json_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let title = object.get("title")?.as_str()?.to_string();
        let kind = HistoryKind::from_json(object.get("kind")?.as_str()?)?;
        let played_at = object.get("played_at")?.as_u64()?;
        // `.ok()?` turns the field's Err (malformed) into this fn's None.
        let season = optional_u32_field(object, "season").ok()?;
        let episode = optional_u32_field(object, "episode").ok()?;
        let position_secs = optional_u64_field(object, "position_secs").ok()?;
        let subtitle_pref = optional_subtitle_pref_field(object, "subtitle_pref").ok()?;
        let tmdb_id = optional_string_field(object, "tmdb_id").ok()?;
        let genres = optional_string_list_field(object, "genres").ok()?;
        let duration_secs = optional_u64_field(object, "duration_secs").ok()?;
        let completed = optional_bool_field(object, "completed").ok()?;
        let watched_secs = optional_u64_field(object, "watched_secs")
            .ok()?
            .unwrap_or(0);
        let play_count = optional_u32_field(object, "play_count").ok()?.unwrap_or(0);
        Some(Self {
            title,
            kind,
            season,
            episode,
            played_at,
            position_secs,
            subtitle_pref,
            tmdb_id,
            genres,
            duration_secs,
            completed,
            watched_secs,
            play_count,
        })
    }
}

/// An optional `u32` field: missing or `null` is `Ok(None)`, a valid
/// non-negative integer within `u32` is `Ok(Some(_))`, anything else is
/// `Err` (the whole entry is malformed).
fn optional_u32_field(object: &Map<String, Value>, key: &str) -> Result<Option<u32>, ()> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .and_then(|number| u32::try_from(number).ok())
            .map(Some)
            .ok_or(()),
    }
}

/// An optional `u64` field: missing or `null` is `Ok(None)`, a valid
/// non-negative integer within `u64` is `Ok(Some(_))`, anything else is
/// `Err` (the whole entry is malformed).
fn optional_u64_field(object: &Map<String, Value>, key: &str) -> Result<Option<u64>, ()> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value.as_u64().map(Some).ok_or(()),
    }
}

/// An optional `bool` field: missing or `null` is `Ok(None)`, a bool is
/// `Ok(Some(_))`, anything else is `Err` (the whole entry is malformed).
fn optional_bool_field(object: &Map<String, Value>, key: &str) -> Result<Option<bool>, ()> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value.as_bool().map(Some).ok_or(()),
    }
}

/// An optional `subtitle_pref` field: missing or `null` is `Ok(None)`
/// (no memory), a string is parsed per [`SubtitlePref::from_json`] and
/// wrapped in `Some`, anything else (a non-string, or an empty string)
/// is `Err` (the whole entry is malformed).
fn optional_subtitle_pref_field(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Option<SubtitlePref>, ()> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_str()
            .and_then(SubtitlePref::from_json)
            .map(Some)
            .ok_or(()),
    }
}

/// An optional string field: missing or `null` is `Ok(None)`, a string is
/// `Ok(Some(_))` (stored verbatim), anything else is `Err` (the whole
/// entry is malformed).
fn optional_string_field(object: &Map<String, Value>, key: &str) -> Result<Option<String>, ()> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value.as_str().map(|text| Some(text.to_string())).ok_or(()),
    }
}

/// An optional string-list field: missing or `null` is `Ok(vec![])`, an
/// array of strings is `Ok` with the strings verbatim (order preserved),
/// anything else (a non-array, or a non-string element) is `Err` (the
/// whole entry is malformed).
fn optional_string_list_field(object: &Map<String, Value>, key: &str) -> Result<Vec<String>, ()> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(value) => value
            .as_array()
            .ok_or(())?
            .iter()
            .map(|item| item.as_str().map(ToString::to_string).ok_or(()))
            .collect(),
    }
}

/// Normalized dedup key for one entry: normalized title, kind, and
/// season/episode exactly as stored.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct HistoryKey {
    title: String,
    kind: HistoryKind,
    season: Option<u32>,
    episode: Option<u32>,
}

/// In-memory lookup accelerators for [`History`]: dedup key → first
/// entry position, normalized title → latest entry position, and the
/// overall latest entry position. Maintained on load and incrementally
/// by [`History::record`]; `indexed_len` lets read paths fall back to a
/// linear scan if `entries` was mutated directly outside the API.
#[derive(Debug, Clone, Default)]
struct HistoryIndex {
    dedup: HashMap<HistoryKey, usize>,
    by_title: HashMap<String, usize>,
    latest: Option<usize>,
    indexed_len: usize,
}

impl HistoryIndex {
    fn rebuild(entries: &[HistoryEntry]) -> Self {
        let mut index = Self::default();
        for (position, entry) in entries.iter().enumerate() {
            let key = entry.dedup_key();
            let title = key.title.clone();
            index.dedup.entry(key).or_insert(position);
            index.note_best(entries, position, &title);
        }
        index.indexed_len = entries.len();
        index
    }

    /// Refresh the latest-by-title and latest-overall positions after
    /// `entries[position]` was inserted or replaced. Ties on `played_at`
    /// go to the later entry position, matching `max_by_key`.
    fn note_best(&mut self, entries: &[HistoryEntry], position: usize, title: &str) {
        let played_at = entries[position].played_at;
        let better_title = self.by_title.get(title).copied().is_none_or(|best| {
            let best_at = entries[best].played_at;
            played_at > best_at || (played_at == best_at && position > best)
        });
        if better_title {
            self.by_title.insert(title.to_string(), position);
        }
        let better_latest = self.latest.is_none_or(|best| {
            let best_at = entries[best].played_at;
            played_at > best_at || (played_at == best_at && position > best)
        });
        if better_latest {
            self.latest = Some(position);
        }
    }
}

/// Every recorded playback, in the order they were first recorded.
#[derive(Debug, Clone, Default)]
pub(crate) struct History {
    /// Recorded entries; see [`History::record`] for the dedup invariant.
    pub entries: Vec<HistoryEntry>,
    /// Lookup indexes derived from `entries`; never serialized.
    index: HistoryIndex,
}

impl PartialEq for History {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
    }
}

impl Eq for History {}

impl History {
    fn from_entries(entries: Vec<HistoryEntry>) -> Self {
        let index = HistoryIndex::rebuild(&entries);
        Self { entries, index }
    }

    const fn index_is_current(&self) -> bool {
        self.index.indexed_len == self.entries.len()
    }

    fn sync_index(&mut self) {
        if !self.index_is_current() {
            self.index = HistoryIndex::rebuild(&self.entries);
        }
    }

    /// Record a playback; returns whether the stored entries changed.
    ///
    /// The dedup key is `(normalize(title), kind, season, episode)`. An
    /// entry whose key matches a prior entry replaces it — but only the
    /// entry with the latest `played_at` survives: a re-recorded entry with
    /// an older timestamp (clock skew, an imported file) leaves the stored
    /// entry untouched (playback facts included) and returns `false`, while
    /// an equal or newer one takes its place and supplies the displayed
    /// title.
    ///
    /// Playback facts (issue #53) merge on an accepted record: the
    /// incoming entry contributes one play (its `play_count` when it
    /// carries an explicit count, otherwise 1 — constructors leave
    /// `0` = untracked, so the first tracked play reads `1`) and its
    /// `watched_secs`, both added (saturating) to the stored totals;
    /// `duration_secs`/`completed` take the incoming value when known
    /// (`Some`) and keep the stored one when unknown (`None`), so a
    /// partial replay lacking ended/duration info never downgrades a
    /// known `completed = Some(true)` or erases a known duration, while
    /// an explicit `Some(false)` is the latest known state and wins.
    /// Position/resume replacement is unchanged.
    pub(crate) fn record(&mut self, entry: HistoryEntry) -> bool {
        self.sync_index();
        let key = entry.dedup_key();
        if let Some(position) = self.index.dedup.get(&key).copied() {
            if entry.played_at < self.entries[position].played_at {
                return false;
            }
            let existing = &mut self.entries[position];
            let play_count = existing.play_count.saturating_add(entry.play_count.max(1));
            let watched_secs = existing.watched_secs.saturating_add(entry.watched_secs);
            let duration_secs = entry.duration_secs.or(existing.duration_secs);
            let completed = entry.completed.or(existing.completed);
            *existing = entry;
            existing.play_count = play_count;
            existing.watched_secs = watched_secs;
            existing.duration_secs = duration_secs;
            existing.completed = completed;
            self.index.note_best(&self.entries, position, &key.title);
            return true;
        }
        let mut entry = entry;
        entry.play_count = entry.play_count.max(1);
        let position = self.entries.len();
        self.entries.push(entry);
        self.index.dedup.insert(key.clone(), position);
        self.index.note_best(&self.entries, position, &key.title);
        self.index.indexed_len = self.entries.len();
        true
    }

    /// The most recent entry whose normalized title equals `title`'s, or
    /// `None` when nothing matches. Ties on `played_at` go to the entry
    /// recorded last.
    pub(crate) fn last_played(&self, title: &str) -> Option<&HistoryEntry> {
        let needle = normalize(title);
        if self.index_is_current() {
            return self
                .index
                .by_title
                .get(&needle)
                .and_then(|&position| self.entries.get(position));
        }
        self.entries
            .iter()
            .filter(|entry| normalize(&entry.title) == needle)
            .max_by_key(|entry| entry.played_at)
    }

    /// The most recent entry overall (max `played_at`; ties go to the
    /// entry recorded last), for `--continue`.
    pub(crate) fn latest(&self) -> Option<&HistoryEntry> {
        if self.index_is_current() {
            return self
                .index
                .latest
                .and_then(|position| self.entries.get(position));
        }
        self.entries.iter().max_by_key(|entry| entry.played_at)
    }

    /// Whether exactly this episode of `title` was recorded.
    #[cfg(test)]
    pub(crate) fn is_watched(&self, title: &str, season: u32, episode: u32) -> bool {
        let needle = normalize(title);
        if self.index_is_current() {
            return self.index.dedup.contains_key(&HistoryKey {
                title: needle,
                kind: HistoryKind::Episode,
                season: Some(season),
                episode: Some(episode),
            });
        }
        self.entries.iter().any(|entry| {
            entry.kind == HistoryKind::Episode
                && normalize(&entry.title) == needle
                && entry.season == Some(season)
                && entry.episode == Some(episode)
        })
    }

    /// Encode the whole history; see the module docs for the shape.
    pub(crate) fn to_json_value(&self) -> Value {
        let mut object = Map::new();
        object.insert("version".to_string(), Value::from(FORMAT_VERSION));
        object.insert(
            "entries".to_string(),
            Value::Array(
                self.entries
                    .iter()
                    .map(HistoryEntry::to_json_value)
                    .collect(),
            ),
        );
        Value::Object(object)
    }

    /// Decode a whole history from a JSON value.
    ///
    /// Shape problems never fail: a non-object, a missing/unknown `version`,
    /// or a missing/non-array `entries` loads as an empty history (logged
    /// at `debug!`). Individually malformed entries are skipped (also
    /// logged) so one bad record does not wipe the rest. Unknown fields
    /// are ignored everywhere.
    pub(crate) fn from_json_value(value: &Value) -> Self {
        let Some(object) = value.as_object() else {
            debug!("history: top level is not a JSON object; starting empty");
            return Self::default();
        };
        let version = object.get("version").and_then(Value::as_u64);
        if version != Some(FORMAT_VERSION) {
            debug!(
                version = ?object.get("version"),
                supported = FORMAT_VERSION,
                "history: missing or unsupported version; starting empty"
            );
            return Self::default();
        }
        let Some(raw_entries) = object.get("entries").and_then(Value::as_array) else {
            debug!("history: missing or non-array entries; starting empty");
            return Self::default();
        };
        let mut entries = Vec::with_capacity(raw_entries.len());
        for raw in raw_entries {
            match HistoryEntry::from_json_value(raw) {
                Some(entry) => entries.push(entry),
                None => {
                    debug!(entry = %raw, "history: skipping malformed entry");
                }
            }
        }
        Self::from_entries(entries)
    }

    /// Encode the whole history as a JSON string.
    ///
    /// Serializing a `Value` built from strings and integers cannot fail in
    /// practice; if it somehow did, the empty-object fallback keeps this
    /// total instead of panicking. [`save`] does not use this fallback: it
    /// reports the error.
    #[cfg(test)]
    pub(crate) fn to_json_str(&self) -> String {
        serde_json::to_string(&self.to_json_value()).unwrap_or_else(|error| {
            debug!(%error, "history: serialization failed");
            "{}".to_string()
        })
    }

    /// Decode a whole history from a JSON string.
    ///
    /// Unparseable text loads as an empty history (logged at `debug!`); see
    /// [`History::from_json_value`] for the shape rules. Never panics.
    #[cfg(test)]
    pub(crate) fn from_json_str(text: &str) -> Self {
        match serde_json::from_str::<Value>(text) {
            Ok(value) => Self::from_json_value(&value),
            Err(error) => {
                debug!(%error, "history: unparseable JSON; starting empty");
                Self::default()
            }
        }
    }
}

/// Environment variable selecting a local profile (issue #32): a valid
/// slug (see [`valid_profile_slug`]) selects that profile's state
/// directory; unset/empty/invalid means the default profile. This is the
/// CLI/GUI-shared rule: the CLI reads it in [`default_history_path`];
/// the GUI reads it once at boot in
/// `vistora::services::settings_service::load_for_boot` and threads
/// the resulting profile through an explicit `ProfileContext` for
/// the session (issue #85), so history-path consumers agree without
/// the GUI writing this variable.
pub(crate) const PROFILE_ENV: &str = "PLAYR_PROFILE";

/// Whether `slug` is a usable local-profile name: 1–32 characters of
/// lowercase ASCII alphanumerics and `-`, starting and ending with an
/// alphanumeric. Everything else — path separators, `..`, uppercase,
/// unicode, underscores/dots, leading/trailing dashes — is rejected, so
/// a slug can never traverse out of the `profiles/` root it is joined
/// under. The empty string (the default profile) is *not* a valid slug;
/// callers treat it as "no named profile" before ever validating.
#[must_use]
pub(crate) fn valid_profile_slug(slug: &str) -> bool {
    // Length is in bytes here because every admitted character is ASCII:
    // a multi-byte char fails the character check below regardless.
    if slug.is_empty() || slug.len() > 32 {
        return false;
    }
    let alnum = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    slug.bytes().all(|byte| alnum(byte) || byte == b'-')
        && alnum(slug.as_bytes()[0])
        && alnum(slug.as_bytes()[slug.len() - 1])
}

/// Normalize a candidate profile value: trimmed, and `Some(slug)` only
/// when it is a [`valid_profile_slug`]; `None` (the default profile) for
/// missing/blank/invalid input. Pure — [`env_profile`] is the
/// environment-reading wrapper.
#[must_use]
pub(crate) fn parse_profile_value(value: Option<&str>) -> Option<String> {
    let trimmed = value?.trim();
    valid_profile_slug(trimmed).then(|| trimmed.to_string())
}

/// Strict profile resolution (issue #51, additive): `Ok(None)` for a
/// missing/blank value (the legitimate profile-less default), `Ok(Some(slug))`
/// for a [`valid_profile_slug`], and `Err(value)` for an explicitly-set
/// non-blank value that is not a valid slug. Unlike
/// [`parse_profile_value`], an invalid explicit value is *not* silently
/// folded to the default profile — the Vistora boot path uses this to
/// fail closed (see `vistora::services::settings_service`). The tolerant
/// [`parse_profile_value`]/[`env_profile`] behaviour is deliberately
/// kept for the core/CLI path helpers, whose semantics existing installs
/// rely on; no CLI caller switches to the strict resolver here.
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the VISTORA GUI path uses this; CLI-only builds never call it"
    )
)]
pub(crate) fn resolve_profile_strict(value: Option<&str>) -> Result<Option<String>, String> {
    let Some(raw) = value else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if valid_profile_slug(trimmed) {
        Ok(Some(trimmed.to_string()))
    } else {
        Err(trimmed.to_string())
    }
}

/// The `profiles/<slug>` ancestor of `path`, if any: `(profiles_root, slug)`
/// for the *last* `profiles` component followed by a valid slug component
/// (our state layout is `.../playr/profiles/<slug>/<file>`; taking the last
/// match keeps a state home that itself contains a `profiles` component
/// from shadowing the real one). Pure path arithmetic — no I/O.
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the VISTORA GUI path uses this; CLI-only builds never call it"
    )
)]
fn profiles_ancestor(path: &Path) -> Option<(PathBuf, String)> {
    use std::path::Component;
    let mut found: Option<(PathBuf, String)> = None;
    let mut prefix = PathBuf::new();
    let mut components = path.components().peekable();
    while let Some(component) = components.next() {
        prefix.push(component.as_os_str());
        if component.as_os_str() == "profiles"
            && let Some(Component::Normal(slug)) = components.clone().next()
            && let Some(slug) = slug.to_str().filter(|s| valid_profile_slug(s))
        {
            found = Some((prefix.clone(), slug.to_string()));
        }
    }
    found
}

/// Check the existing components of `<profiles_root>/<slug>`: each that
/// exists must be a real directory (never a symlink, whatever it points
/// to — a symlinked root or slug dir is how state escapes the state
/// home), and when the slug dir exists its canonical path must stay
/// under the canonical `profiles/` root. Missing components are fine
/// (loads of a fresh profile; [`ensure_profile_dir`] creates them).
/// Returns the profile dir path. No creation.
///
/// Residual TOCTOU: this is a check-close-to-use, not a capability.
/// `std` has no `openat2`/`O_NOFOLLOW` dirfd walk, so an attacker who
/// can already write inside the victim's state home could swap a
/// component between this check and the subsequent open/rename.
/// Re-checking after creation (in [`ensure_profile_dir`]) narrows but
/// does not close that window; it is documented rather than claimed away.
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the VISTORA GUI path uses this; CLI-only builds never call it"
    )
)]
pub(crate) fn check_profile_dir(profiles_root: &Path, slug: &str) -> Result<PathBuf, String> {
    if !valid_profile_slug(slug) {
        return Err(format!("invalid profile slug {slug:?}"));
    }
    let profile_dir = profiles_root.join(slug);
    for candidate in [profiles_root, &profile_dir] {
        match fs::symlink_metadata(candidate) {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                return Err(format!(
                    "refusing to use symlinked profile path {}",
                    candidate.display()
                ));
            }
            Ok(metadata) if !metadata.is_dir() => {
                return Err(format!(
                    "profile path {} is not a directory",
                    candidate.display()
                ));
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("cannot inspect {}: {error}", candidate.display())),
        }
    }
    if profile_dir.exists() {
        let canonical_root = fs::canonicalize(profiles_root)
            .map_err(|e| format!("cannot resolve {}: {e}", profiles_root.display()))?;
        let canonical_dir = fs::canonicalize(&profile_dir)
            .map_err(|e| format!("cannot resolve {}: {e}", profile_dir.display()))?;
        if !canonical_dir.starts_with(&canonical_root) || canonical_dir == canonical_root {
            return Err(format!(
                "profile path {} escapes {}",
                profile_dir.display(),
                profiles_root.display()
            ));
        }
    }
    Ok(profile_dir)
}

/// Like [`check_profile_dir`], but creates `<profiles_root>/<slug>` when
/// missing — after checking any existing components, and re-checking
/// after creation so a component swapped in during creation is caught
/// before the caller uses the path. See the TOCTOU note on
/// [`check_profile_dir`].
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the VISTORA GUI path uses this; CLI-only builds never call it"
    )
)]
pub(crate) fn ensure_profile_dir(profiles_root: &Path, slug: &str) -> Result<PathBuf, String> {
    let profile_dir = check_profile_dir(profiles_root, slug)?;
    fs::create_dir_all(&profile_dir)
        .map_err(|e| format!("cannot create {}: {e}", profile_dir.display()))?;
    check_profile_dir(profiles_root, slug)?;
    Ok(profile_dir)
}

/// Validate containment for a profile-scoped state file `path` (no-op for
/// the default profile, whose path has no `profiles/<slug>` ancestor).
/// Used by the Vistora services before reading profile state. The core
/// WRITE paths (`save`, backup import) route through the ensure
/// variant below since issue #74; reads keep the tolerant behaviour
/// the CLI has always had.
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the VISTORA GUI path uses this; CLI-only builds never call it"
    )
)]
pub(crate) fn validate_profile_containment(path: &Path) -> Result<(), String> {
    match profiles_ancestor(path) {
        Some((root, slug)) => check_profile_dir(&root, &slug).map(|_| ()),
        None => Ok(()),
    }
}

/// Ensure-and-validate containment for a profile-scoped state file
/// `path` before writing (creates `profiles/<slug>` when missing, after
/// the symlink checks in [`check_profile_dir`]; no-op for the default
/// profile).
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the VISTORA GUI path uses this; CLI-only builds never call it"
    )
)]
pub(crate) fn ensure_profile_containment(path: &Path) -> Result<(), String> {
    match profiles_ancestor(path) {
        Some((root, slug)) => ensure_profile_dir(&root, &slug).map(|_| ()),
        None => Ok(()),
    }
}

/// The profile selected by `$PLAYR_PROFILE` for this process, or `None`
/// for the default profile when the variable is unset, blank, or not a
/// valid slug (an invalid value is ignored, never used as a path part).
#[must_use]
pub(crate) fn env_profile() -> Option<String> {
    let raw = env::var(PROFILE_ENV).ok();
    let profile = parse_profile_value(raw.as_deref());
    if raw.is_some() && profile.is_none() {
        debug!(
            value = ?raw,
            "history: ignoring invalid {PROFILE_ENV} (using default profile)"
        );
    }
    profile
}

/// The history file under a state directory: `<state_home>/playr/history.json`.
///
/// Pure: it reads no environment. The caller passes `$XDG_STATE_HOME`, or
/// `~/.local/state` when that is unset. When no state home could be
/// resolved (`None`), the relative path `playr/history.json` is returned so
/// the function stays total; see [`default_history_path`] for the
/// environment-reading resolver.
///
/// This is the canonical (default-profile) path: with no named profile,
/// every pre-profile install keeps exactly this location.
#[must_use]
pub(crate) fn history_path(state_home: Option<PathBuf>) -> PathBuf {
    // `None` defaults to the empty path, so the join yields the relative
    // `playr/history.json` documented above.
    state_home
        .unwrap_or_default()
        .join("playr")
        .join("history.json")
}

/// The history path under `state_home` for `profile`: the canonical
/// [`history_path`] for the default profile (`None`, empty, or invalid —
/// an invalid slug never reaches a path join), and
/// `<state_home>/playr/profiles/<slug>/history.json` for a valid named
/// profile. Pure: reads no environment.
#[must_use]
pub(crate) fn history_path_for_profile(
    state_home: Option<PathBuf>,
    profile: Option<&str>,
) -> PathBuf {
    match parse_profile_value(profile) {
        Some(slug) => state_home
            .unwrap_or_default()
            .join("playr")
            .join("profiles")
            .join(slug)
            .join("history.json"),
        None => history_path(state_home),
    }
}

/// The state directory holding this process's profile-scoped state
/// files: the parent of [`history_path_for_profile`] for `profile`
/// (`<state_home>/playr`, or `.../playr/profiles/<slug>/`, falling back
/// to the relative `playr` directory when unresolved). Sibling state
/// files (settings/watchlist/recents) join their names onto this.
#[must_use]
pub(crate) fn state_dir_for_profile(profile: Option<&str>) -> PathBuf {
    history_path_for_profile(resolve_state_home(), profile)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("playr"), Path::to_path_buf)
}

/// The canonical (default-profile) history path for this process,
/// resolving the state home from the environment but ignoring any
/// profile selection. Global state that must stay profile-independent
/// (e.g. the moderation denylist location in `moderation.rs`) belongs
/// here rather than in [`default_history_path`]; older callers that
/// have not migrated keep the default-profile location by construction.
#[must_use]
pub(crate) fn canonical_history_path() -> PathBuf {
    history_path(resolve_state_home())
}

/// The history path for this process, resolving the state home from the
/// environment at the edge: `$XDG_STATE_HOME` when set, absolute, and
/// non-empty; otherwise `$HOME/.local/state`; otherwise unresolved —
/// then applying the `$PLAYR_PROFILE` selection (see [`PROFILE_ENV`]):
/// a valid named profile nests under `profiles/<slug>/`, while
/// unset/empty/invalid yields the exact canonical default-profile path,
/// so existing installs see no path change.
#[must_use]
pub(crate) fn default_history_path() -> PathBuf {
    state_dir_for_profile(env_profile().as_deref()).join("history.json")
}

/// History path for an explicit CLI profile selection (issue #85 S8):
/// `Some(p)` resolves `p` exactly like the env selection
/// (empty/invalid -> default profile, via [`history_path_for_profile`]);
/// `None` is the env-based [`default_history_path`] (real CLI parses).
#[must_use]
pub(crate) fn cli_history_path(cli_profile: Option<&str>) -> PathBuf {
    cli_profile.map_or_else(default_history_path, |p| {
        history_path_for_profile(resolve_state_home(), Some(p))
    })
}

/// Resolve this process's state home from the environment
/// (`$XDG_STATE_HOME`, else `$HOME/.local/state`): the single
/// env-reading helper the Vistora boot boundary calls once to capture
/// the root into its explicit `ProfileContext` (issue #85). The CLI
/// core keeps calling it per-path as before.
pub(crate) fn resolve_state_home() -> Option<PathBuf> {
    if let Some(state_home) = env::var_os("XDG_STATE_HOME") {
        let state_home = PathBuf::from(state_home);
        // Per the XDG spec a relative value is invalid and ignored.
        if state_home.is_absolute() {
            return Some(state_home);
        }
        debug!(
            path = %state_home.display(),
            "history: relative XDG_STATE_HOME ignored"
        );
    }
    let home = env::var_os("HOME")?;
    let home = PathBuf::from(home);
    if home.as_os_str().is_empty() {
        None
    } else {
        Some(home.join(".local").join("state"))
    }
}

/// Move an existing-but-corrupt file at `path` aside beside itself, as
/// `<filename>.corrupt-<unix-secs>.bak`, so the next save cannot silently
/// overwrite the only copy of the data. Best-effort: returns whether a
/// rename happened and ignores every error (logged at `debug!`).
///
/// When the plain seconds-stamped name already exists, pid/nanos-suffixed
/// variants are tried so an earlier backup is never knowingly clobbered.
/// This is still a check-then-rename race in multi-process use: two
/// processes quarantining in the same instant can pick the same candidate,
/// and on Unix the second rename then replaces the first backup (the
/// pid/nanos variants only help processes that observe the collision).
/// After a successful rename the original path is gone, so the next load
/// takes the missing-file path and quarantines nothing more.
pub(crate) fn quarantine_corrupt(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    let Some(file_name) = path.file_name() else {
        return false;
    };
    let file_name = file_name.to_string_lossy();
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = elapsed.as_secs();
    let nanos = elapsed.as_nanos();
    let pid = std::process::id();
    let candidates = [
        format!("{file_name}.corrupt-{secs}.bak"),
        format!("{file_name}.corrupt-{secs}-{pid}-{nanos}.bak"),
        format!("{file_name}.corrupt-{secs}-{pid}-{nanos}-1.bak"),
        format!("{file_name}.corrupt-{secs}-{pid}-{nanos}-2.bak"),
    ];
    for candidate in candidates {
        let target = path.with_file_name(candidate);
        if target.exists() {
            continue;
        }
        match fs::rename(path, &target) {
            Ok(()) => {
                debug!(path = %path.display(), backup = %target.display(), "quarantined corrupt file");
                return true;
            }
            Err(error) => {
                debug!(path = %path.display(), %error, "could not quarantine corrupt file");
            }
        }
    }
    false
}

/// Whether `value` has the top-level shape [`History::from_json_value`]
/// accepts: an object with `version` equal to [`FORMAT_VERSION`] and an
/// array `entries`. Individually malformed entries do not affect this.
fn has_supported_shape(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    object.get("version").and_then(Value::as_u64) == Some(FORMAT_VERSION)
        && object.get("entries").is_some_and(Value::is_array)
}

/// Load the history at `path`.
///
/// A missing file loads as an empty history and quarantines nothing. A
/// file that exists but is unparseable (invalid UTF-8, invalid JSON, a
/// non-object top level, a missing/unsupported `version`, or a
/// missing/non-array `entries`) is quarantined once via
/// [`quarantine_corrupt`] and then loads as empty, so a later [`save`]
/// cannot destroy the only copy. Any other read error (e.g. permissions)
/// also loads as empty but quarantines nothing: the file was not proven
/// corrupt. The failure is logged at `debug!` so a history that
/// mysteriously emptied can be diagnosed with `-v`.
#[must_use]
pub(crate) fn load(path: &Path) -> History {
    match fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(value) if has_supported_shape(&value) => History::from_json_value(&value),
            Ok(_) => {
                debug!(path = %path.display(), "history: unsupported shape; quarantining and starting empty");
                quarantine_corrupt(path);
                History::default()
            }
            Err(error) => {
                debug!(path = %path.display(), %error, "history: unparseable JSON; quarantining and starting empty");
                quarantine_corrupt(path);
                History::default()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            debug!(path = %path.display(), %error, "history: invalid UTF-8; quarantining and starting empty");
            quarantine_corrupt(path);
            History::default()
        }
        Err(error) => {
            debug!(path = %path.display(), %error, "history: not readable; starting empty");
            History::default()
        }
    }
}

/// Save the history to `path` atomically.
///
/// The parent directory is created when needed, the JSON is written to a
/// sibling temporary file, and the temporary file is renamed over `path`,
/// so a crash mid-write cannot leave a half-written history behind. The
/// temporary file is best-effort removed when writing or renaming fails.
pub(crate) fn save(path: &Path, history: &History) -> Result<()> {
    let text = serde_json::to_string_pretty(&history.to_json_value()).map_err(|source| {
        Error::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, source))
    })?;
    let text = format!("{text}\n");

    // Issue #74: the core writer enforces the same profile-dir
    // containment the Vistora services apply (#51) — a symlinked
    // `profiles/<slug>` must never redirect a CLI history write
    // outside the state home. Default-profile paths (no
    // `profiles/<slug>` ancestor) are a no-op here.
    ensure_profile_containment(path).map_err(|message| {
        Error::Io(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            message,
        ))
    })?;

    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| Error::TempDir {
            path: parent.to_path_buf(),
            source,
        })?;
    }

    // Issue #51: unique O_EXCL temp (pid+nanos+seq via
    // `crate::util::atomic_write_unique`) instead of the former
    // predictable `<file>.<pid>.tmp` opened with truncate, which a
    // pre-planted symlink at that name could redirect. The helper
    // renames over `path` and cleans the temp on failure.
    crate::util::atomic_write_unique(path, text.as_bytes(), crate::util::FileMode::User)
        .map_err(Error::Io)
}

#[cfg(test)]
mod tests {
    use std::fs;

    use proptest::prelude::*;

    use super::*;

    fn movie(title: &str, played_at: u64) -> HistoryEntry {
        HistoryEntry::movie(title, played_at)
    }

    fn episode(title: &str, season: u32, episode: u32, played_at: u64) -> HistoryEntry {
        HistoryEntry::episode(title, Some(season), Some(episode), played_at)
    }

    #[test]
    fn record_appends_distinct_entries() {
        let mut history = History::default();
        history.record(movie("Sintel", 10));
        history.record(episode("Dark", 1, 1, 20));
        assert_eq!(history.entries.len(), 2);
    }

    #[test]
    fn record_replaces_same_dedup_key_keeping_latest_played_at() {
        let mut history = History::default();
        history.record(episode("Dark", 1, 2, 100));
        // Same normalized title + kind + S/E, newer stamp: replaces, and the
        // newly played display title wins.
        history.record(episode("DARK!", 1, 2, 200));
        assert_eq!(history.entries.len(), 1);
        assert_eq!(history.entries[0].played_at, 200);
        assert_eq!(history.entries[0].title, "DARK!");

        // Older stamp again: the stored (latest) entry survives untouched.
        history.record(episode("dark", 1, 2, 50));
        assert_eq!(history.entries.len(), 1);
        assert_eq!(history.entries[0].played_at, 200);
        assert_eq!(history.entries[0].title, "DARK!");
    }

    #[test]
    fn dedup_key_distinguishes_kind_and_episode() {
        let mut history = History::default();
        history.record(movie("Dark", 10));
        history.record(episode("Dark", 1, 1, 20));
        history.record(episode("Dark", 1, 2, 30));
        history.record(episode("Dark", 2, 1, 40));
        assert_eq!(history.entries.len(), 4);
    }

    #[test]
    fn last_played_picks_max_stamp_by_normalized_title() {
        let mut history = History::default();
        history.record(movie("Sintel", 10));
        history.record(movie("Other Film", 999));
        history.record(episode("Sintel", 1, 1, 30));
        let found = history.last_played("sintel").expect("sintel was recorded");
        assert_eq!(found.played_at, 30);
        assert_eq!(found.kind, HistoryKind::Episode);
        assert!(history.last_played("not recorded").is_none());
    }

    #[test]
    fn is_watched_matches_exact_episode_by_normalized_title() {
        let mut history = History::default();
        history.record(episode("Dark", 1, 2, 10));
        history.record(movie("Dark", 20));
        assert!(history.is_watched("DARK", 1, 2));
        assert!(!history.is_watched("Dark", 1, 3));
        assert!(!history.is_watched("Dark", 2, 2));
        assert!(!history.is_watched("Other", 1, 2));
    }

    #[test]
    fn lookup_index_tracks_replacement_ties_and_latest() {
        let mut history = History::default();
        assert!(history.latest().is_none());
        assert!(history.last_played("Sintel").is_none());
        history.record(movie("Sintel", 100));
        history.record(movie("Other", 100));
        assert_eq!(
            history.latest().expect("latest").title,
            "Other",
            "played_at ties go to the entry recorded last"
        );

        // Equal-timestamp replacement updates the displayed title in
        // place; it stays behind the later-indexed tied entry.
        assert!(history.record(movie("SINTEL!", 100)));
        assert_eq!(history.entries.len(), 2);
        assert_eq!(
            history.last_played("sintel").expect("sintel").title,
            "SINTEL!"
        );
        assert_eq!(
            history.latest().expect("latest").title,
            "Other",
            "equal-stamp replacement of an earlier entry does not steal latest"
        );

        // A newer replacement becomes latest and last_played.
        assert!(history.record(movie("Sintel", 200)));
        assert_eq!(
            history.last_played("SINTEL?").expect("sintel").played_at,
            200
        );
        assert_eq!(history.latest().expect("latest").title, "Sintel");

        // An older replacement changes nothing and reports no change.
        assert!(!history.record(movie("Sintel", 150)));
        assert_eq!(
            history.last_played("Sintel").expect("sintel").played_at,
            200
        );
        assert_eq!(history.latest().expect("latest").title, "Sintel");
    }

    #[test]
    fn lookup_index_separates_movie_and_episode_keys_and_matches_watched() {
        let mut history = History::default();
        history.record(movie("Dark", 100));
        history.record(episode("Dark", 1, 2, 300));
        assert_eq!(history.last_played("DARK").expect("dark").played_at, 300);
        assert!(history.is_watched("dark", 1, 2));
        assert!(!history.is_watched("dark", 1, 3));

        // Replaying the movie never replaces the episode entry.
        assert!(history.record(movie("Dark", 400)));
        assert_eq!(history.entries.len(), 2);
        let latest = history.last_played("Dark").expect("dark");
        assert_eq!(latest.kind, HistoryKind::Movie);
        assert_eq!(latest.played_at, 400);
        assert!(history.is_watched("Dark", 1, 2));

        // Older episode replay leaves the stored episode untouched.
        assert!(!history.record(episode("DARK!", 1, 2, 50)));
        assert!(history.record(episode("Dark", 1, 2, 500)));
        assert_eq!(history.entries.len(), 2);
        assert_eq!(history.last_played("Dark").expect("dark").played_at, 500);
    }

    #[test]
    fn lookup_index_handles_duplicate_loaded_entries_like_before() {
        let mut history = History::from_json_str(
            r#"{"version":1,"entries":[
                {"title":"Sintel","kind":"movie","played_at":100},
                {"title":"SINTEL!","kind":"movie","played_at":100},
                {"title":"Other","kind":"movie","played_at":90}
            ]}"#,
        );
        assert_eq!(history.entries.len(), 3);
        assert_eq!(
            history.last_played("sintel").expect("sintel").title,
            "SINTEL!",
            "duplicate normalized titles tie-break to the later entry"
        );
        assert_eq!(history.latest().expect("latest").title, "SINTEL!");

        // Stale replay is a no-op; equal-stamp replay replaces only the
        // first duplicate, exactly like the former full-Vec find.
        assert!(!history.record(movie("sintel", 50)));
        assert!(history.record(movie("Sintel", 100)));
        assert_eq!(history.entries.len(), 3);
        assert_eq!(history.entries[0].title, "Sintel");
        assert_eq!(history.entries[0].play_count, 1);
        assert_eq!(
            history.last_played("sintel").expect("sintel").title,
            "SINTEL!"
        );
        assert_eq!(history.latest().expect("latest").title, "SINTEL!");

        // A newer replacement of the first duplicate becomes best.
        assert!(history.record(movie("Sintel", 150)));
        assert_eq!(
            history.last_played("sintel").expect("sintel").played_at,
            150
        );
        assert_eq!(history.latest().expect("latest").title, "Sintel");
    }

    #[test]
    fn lookups_fall_back_safely_when_entries_mutated_directly() {
        let mut history = History::default();
        history.entries.push(movie("B", 20));
        history.entries.push(movie("A", 10));
        assert_eq!(history.latest().expect("latest").title, "B");
        assert_eq!(history.last_played("a").expect("a").played_at, 10);

        // Recording after a direct push rebuilds the index first and
        // still merges with the pushed entry.
        assert!(history.record(movie("A!", 30)));
        assert_eq!(history.entries.len(), 2);
        assert_eq!(history.last_played("A").expect("a").played_at, 30);
        assert_eq!(history.latest().expect("latest").title, "A!");
    }

    #[test]
    fn lookups_normalize_mixed_raw_stem_and_clean_titles() {
        let mut history = History::default();
        history.record(movie("Sintel.2010.1080p", 10));
        assert!(history.last_played("SINTEL!!").is_none());
        assert_eq!(
            history
                .last_played("sintel-2010-1080p")
                .expect("raw-stem normalized match")
                .played_at,
            10
        );

        history.record(movie("Sintel", 20));
        assert_eq!(
            history
                .last_played("sintel!")
                .expect("clean match")
                .played_at,
            20
        );
        // Mixed raw/clean entries stay distinct normalized keys.
        assert_eq!(
            history
                .last_played("sintel 2010 1080p")
                .expect("raw-stem match")
                .played_at,
            10
        );
        // An older same-key replay leaves the stored raw title intact.
        assert!(!history.record(movie("SINTEL 2010 1080p", 5)));
        assert_eq!(
            history
                .last_played("sintel 2010 1080p")
                .expect("raw-stem match")
                .title,
            "Sintel.2010.1080p"
        );
    }

    #[test]
    fn json_shape_carries_version_and_entries() {
        let mut history = History::default();
        history.record(movie("Sintel", 1_700_000_000));
        history.record(episode("Dark", 1, 2, 1_700_000_060));
        let value = history.to_json_value();
        let text = serde_json::to_string_pretty(&value).expect("value serializes");
        // Key order depends on serde_json's feature unification
        // (BTreeMap alphabetical vs preserve_order insertion), which
        // callers do not control; compare parsed shapes instead.
        let expected: Value = serde_json::from_str(
            "{\n  \"entries\": [\n    {\n      \"kind\": \"movie\",\n      \"play_count\": 1,\n      \"played_at\": 1700000000,\n      \"title\": \"Sintel\"\n    },\n    {\n      \"episode\": 2,\n      \"kind\": \"episode\",\n      \"play_count\": 1,\n      \"played_at\": 1700000060,\n      \"season\": 1,\n      \"title\": \"Dark\"\n    }\n  ],\n  \"version\": 1\n}",
        )
        .expect("expected shape parses");
        assert_eq!(
            serde_json::from_str::<Value>(&text).expect("output parses"),
            expected
        );
        assert_eq!(History::from_json_value(&value), history);
        assert_eq!(History::from_json_str(&text), history);
    }

    #[test]
    fn position_roundtrips_and_old_files_without_it_load() {
        // With position: present in JSON and preserved.
        let mut with_pos = History::default();
        with_pos.record(movie("Sintel", 100).with_position(Some(3723)));
        let text = with_pos.to_json_str();
        assert!(text.contains("\"position_secs\":3723"), "{text}");
        assert_eq!(History::from_json_str(&text), with_pos);
        assert_eq!(
            History::from_json_str(&text).entries[0].position_secs,
            Some(3723)
        );

        // Without position: omitted from JSON.
        let mut without = History::default();
        without.record(movie("Sintel", 100));
        let text = without.to_json_str();
        assert!(!text.contains("position_secs"), "{text}");
        assert_eq!(History::from_json_str(&text), without);

        // Old hand-written file without the field, and with null.
        let old = History::from_json_str(
            r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":10},{"title":"Dark","kind":"movie","played_at":20,"position_secs":null}]}"#,
        );
        assert_eq!(old.entries.len(), 2);
        assert_eq!(old.entries[0].position_secs, None);
        assert_eq!(old.entries[1].position_secs, None);
    }

    #[test]
    fn position_is_not_part_of_the_dedup_key() {
        let mut history = History::default();
        history.record(movie("Sintel", 100).with_position(Some(10)));
        history.record(movie("Sintel", 200).with_position(Some(3723)));
        assert_eq!(history.entries.len(), 1);
        assert_eq!(history.entries[0].position_secs, Some(3723));
        // `now_with_position` agrees with the builder.
        let entry =
            HistoryEntry::now_with_position("Sintel", HistoryKind::Movie, None, None, Some(5));
        assert_eq!(entry.position_secs, Some(5));
    }

    #[test]
    fn subtitle_pref_roundtrips_each_variant_and_omits_when_absent() {
        // Constructors default to no memory.
        assert_eq!(movie("Sintel", 100).subtitle_pref, None);
        assert_eq!(episode("Dark", 1, 1, 100).subtitle_pref, None);
        assert_eq!(
            HistoryEntry::now("Sintel", HistoryKind::Movie, None, None).subtitle_pref,
            None
        );

        // Language preference: present in JSON and preserved.
        let mut lang = History::default();
        lang.record(
            movie("Sintel", 100).with_subtitle_pref(Some(SubtitlePref::Lang("en".to_string()))),
        );
        let text = lang.to_json_str();
        assert!(text.contains("\"subtitle_pref\":\"en\""), "{text}");
        assert_eq!(History::from_json_str(&text), lang);

        // Explicit no-subtitles preference: the reserved "none" spelling.
        let mut none_pref = History::default();
        none_pref.record(movie("Sintel", 100).with_subtitle_pref(Some(SubtitlePref::None)));
        let text = none_pref.to_json_str();
        assert!(text.contains("\"subtitle_pref\":\"none\""), "{text}");
        let loaded = History::from_json_str(&text);
        assert_eq!(loaded, none_pref);
        assert_eq!(loaded.entries[0].subtitle_pref, Some(SubtitlePref::None));

        // No memory: omitted from JSON entirely.
        let mut without = History::default();
        without.record(movie("Sintel", 100));
        let text = without.to_json_str();
        assert!(!text.contains("subtitle_pref"), "{text}");
        assert_eq!(History::from_json_str(&text), without);

        // Old hand-written file without the field, and with null: both load
        // as no memory (format stays version 1).
        let old = History::from_json_str(
            r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":10},{"title":"Dark","kind":"movie","played_at":20,"subtitle_pref":null}]}"#,
        );
        assert_eq!(old.entries.len(), 2);
        assert_eq!(old.entries[0].subtitle_pref, None);
        assert_eq!(old.entries[1].subtitle_pref, None);
    }

    #[test]
    fn subtitle_pref_none_spelling_is_the_no_subtitles_pref_not_a_language() {
        // "none" in any case (and padded) is the explicit no-subtitles
        // preference, never Lang("none"); other tags are lowercased so
        // "EN" and "en" dedupe to the same preference.
        let history = History::from_json_str(
            r#"{"version":1,"entries":[
                {"title":"A","kind":"movie","played_at":10,"subtitle_pref":"NoNe"},
                {"title":"B","kind":"movie","played_at":20,"subtitle_pref":" none "},
                {"title":"C","kind":"movie","played_at":30,"subtitle_pref":"EN"},
                {"title":"D","kind":"movie","played_at":40,"subtitle_pref":" Pt-Br "}
            ]}"#,
        );
        assert_eq!(history.entries.len(), 4);
        assert_eq!(history.entries[0].subtitle_pref, Some(SubtitlePref::None));
        assert_eq!(history.entries[1].subtitle_pref, Some(SubtitlePref::None));
        assert_eq!(
            history.entries[2].subtitle_pref,
            Some(SubtitlePref::Lang("en".to_string()))
        );
        assert_eq!(
            history.entries[3].subtitle_pref,
            Some(SubtitlePref::Lang("pt-br".to_string()))
        );
        for entry in &history.entries[..2] {
            assert_ne!(
                entry.subtitle_pref,
                Some(SubtitlePref::Lang("none".to_string()))
            );
        }
    }

    #[test]
    fn malformed_subtitle_pref_skips_the_entry_but_siblings_survive() {
        let text = r#"{"version":1,"entries":[
            {"title":"Good Before","kind":"movie","played_at":10,"subtitle_pref":"en"},
            {"title":"Number","kind":"movie","played_at":20,"subtitle_pref":42},
            {"title":"Empty","kind":"movie","played_at":30,"subtitle_pref":""},
            {"title":"Blank","kind":"movie","played_at":35,"subtitle_pref":"  "},
            {"title":"Object","kind":"movie","played_at":40,"subtitle_pref":{"lang":"en"}},
            {"title":"Array","kind":"movie","played_at":45,"subtitle_pref":["en"]},
            {"title":"Bool","kind":"movie","played_at":50,"subtitle_pref":true},
            {"title":"Good After","kind":"movie","played_at":60,"subtitle_pref":"none"}
        ]}"#;
        let history = History::from_json_str(text);
        assert_eq!(
            history.entries,
            vec![
                movie("Good Before", 10)
                    .with_subtitle_pref(Some(SubtitlePref::Lang("en".to_string()))),
                movie("Good After", 60).with_subtitle_pref(Some(SubtitlePref::None)),
            ]
        );
    }

    #[test]
    fn subtitle_pref_is_not_part_of_the_dedup_key_and_latest_replacement_carries_it() {
        let mut history = History::default();
        history.record(
            movie("Sintel", 100).with_subtitle_pref(Some(SubtitlePref::Lang("en".to_string()))),
        );
        // Same dedup key (pref is not part of it), newer stamp: the latest
        // entry replaces the stored one, carrying its pref ("none" now
        // overwrites the language).
        history.record(movie("Sintel", 200).with_subtitle_pref(Some(SubtitlePref::None)));
        assert_eq!(history.entries.len(), 1);
        assert_eq!(history.entries[0].subtitle_pref, Some(SubtitlePref::None));

        // Older stamp again: the stored (latest) entry survives untouched,
        // pref included.
        history.record(
            movie("Sintel", 50).with_subtitle_pref(Some(SubtitlePref::Lang("fr".to_string()))),
        );
        assert_eq!(history.entries.len(), 1);
        assert_eq!(history.entries[0].played_at, 200);
        assert_eq!(history.entries[0].subtitle_pref, Some(SubtitlePref::None));
    }

    #[test]
    fn tmdb_id_and_genres_roundtrip_and_omit_when_absent() {
        // Constructors default to no tmdb id and no genres.
        assert_eq!(movie("Sintel", 100).tmdb_id, None);
        assert_eq!(movie("Sintel", 100).genres, [] as [String; 0]);
        assert_eq!(episode("Dark", 1, 1, 100).tmdb_id, None);
        assert_eq!(episode("Dark", 1, 1, 100).genres, [] as [String; 0]);
        assert_eq!(
            HistoryEntry::now("Sintel", HistoryKind::Movie, None, None).tmdb_id,
            None
        );

        // Present: serialized and preserved through a roundtrip.
        let mut with_meta = History::default();
        with_meta.record(
            movie("Sintel", 100)
                .with_tmdb_id(Some("550".to_string()))
                .with_genres(vec!["Drama".to_string(), "Comedy".to_string()]),
        );
        let text = with_meta.to_json_str();
        assert!(text.contains("\"tmdb_id\":\"550\""), "{text}");
        assert!(text.contains("\"genres\":[\"Drama\",\"Comedy\"]"), "{text}");
        assert_eq!(History::from_json_str(&text), with_meta);

        // Absent: omitted from JSON entirely, so entries recorded before
        // this field existed stay byte-stable.
        let mut without = History::default();
        without.record(movie("Sintel", 100));
        let text = without.to_json_str();
        assert!(!text.contains("tmdb_id"), "{text}");
        assert!(!text.contains("genres"), "{text}");
        assert_eq!(History::from_json_str(&text), without);
    }

    #[test]
    fn pre_change_v1_fixture_loads_with_none_tmdb_and_empty_genres() {
        // A file written before tmdb_id/genres existed (and one carrying
        // explicit nulls) still loads under version 1.
        let old = History::from_json_str(
            r#"{"version":1,"entries":[
                {"title":"Sintel","kind":"movie","played_at":10},
                {"title":"Dark","kind":"episode","season":1,"episode":2,"played_at":20,"tmdb_id":null,"genres":null}
            ]}"#,
        );
        assert_eq!(old.entries.len(), 2);
        assert_eq!(old.entries[0].tmdb_id, None);
        assert_eq!(old.entries[0].genres, [] as [String; 0]);
        assert_eq!(old.entries[1].tmdb_id, None);
        assert_eq!(old.entries[1].genres, [] as [String; 0]);
        // Re-serializing a pre-change entry reproduces the old shape.
        let mut expected = serde_json::Map::new();
        expected.insert("kind".to_string(), Value::String("movie".to_string()));
        expected.insert("played_at".to_string(), Value::from(10));
        expected.insert("title".to_string(), Value::String("Sintel".to_string()));
        assert_eq!(old.entries[0].to_json_value(), Value::Object(expected));
    }

    #[test]
    fn new_fields_keep_v1_top_level_shape_for_old_readers() {
        // Forward compatibility: a reader that only shape-checks
        // version + entries (the pre-change shape check) accepts new
        // output unchanged — version stays 1 and no new top-level keys
        // appear; the new data lives only inside entries, where the old
        // reader ignores unknown fields.
        let mut history = History::default();
        history.record(
            movie("Sintel", 100)
                .with_tmdb_id(Some("550".to_string()))
                .with_genres(vec!["Drama".to_string()]),
        );
        let value = history.to_json_value();
        assert!(has_supported_shape(&value));
        let object = value.as_object().expect("history is an object");
        let mut top_keys: Vec<&str> = object.keys().map(String::as_str).collect();
        top_keys.sort_unstable();
        assert_eq!(top_keys, ["entries", "version"]);
        assert_eq!(object.get("version"), Some(&Value::from(FORMAT_VERSION)));
        assert_eq!(FORMAT_VERSION, 1);
        // Simulated old reader: drop the unknown entry fields and the
        // remaining entry still has every field the old format knew.
        let entries = object
            .get("entries")
            .and_then(Value::as_array)
            .expect("entries");
        let old_entry = entries[0].as_object().expect("entry object");
        assert_eq!(
            old_entry.get("title"),
            Some(&Value::String("Sintel".to_string()))
        );
        assert_eq!(
            old_entry.get("kind"),
            Some(&Value::String("movie".to_string()))
        );
        assert_eq!(old_entry.get("played_at"), Some(&Value::from(100)));
    }

    #[test]
    fn malformed_tmdb_id_or_genres_skips_the_entry_but_siblings_survive() {
        let text = r#"{"version":1,"entries":[
            {"title":"Good Before","kind":"movie","played_at":10,"tmdb_id":"550","genres":["Drama"]},
            {"title":"Numeric Id","kind":"movie","played_at":20,"tmdb_id":550},
            {"title":"String Genres","kind":"movie","played_at":30,"genres":"Drama"},
            {"title":"Numeric Genre","kind":"movie","played_at":40,"genres":["Drama",7]},
            {"title":"Object Genres","kind":"movie","played_at":50,"genres":{"name":"Drama"}},
            {"title":"Good After","kind":"movie","played_at":60}
        ]}"#;
        let history = History::from_json_str(text);
        assert_eq!(
            history.entries,
            vec![
                movie("Good Before", 10)
                    .with_tmdb_id(Some("550".to_string()))
                    .with_genres(vec!["Drama".to_string()]),
                movie("Good After", 60),
            ]
        );
    }

    #[test]
    fn tmdb_id_and_genres_are_not_part_of_the_dedup_key() {
        let mut history = History::default();
        history.record(
            movie("Sintel", 100)
                .with_tmdb_id(Some("550".to_string()))
                .with_genres(vec!["Drama".to_string()]),
        );
        // Same dedup key, different metadata, newer stamp: one entry,
        // carrying the latest metadata.
        history.record(
            movie("Sintel", 200)
                .with_tmdb_id(Some("999".to_string()))
                .with_genres(vec!["Comedy".to_string()]),
        );
        assert_eq!(history.entries.len(), 1);
        assert_eq!(history.entries[0].tmdb_id.as_deref(), Some("999"));
        assert_eq!(history.entries[0].genres, ["Comedy"]);

        // A metadata-only difference never creates a second entry, and
        // an older stamp leaves the stored entry untouched.
        history.record(
            movie("Sintel", 50)
                .with_tmdb_id(Some("111".to_string()))
                .with_genres(vec!["Horror".to_string()]),
        );
        assert_eq!(history.entries.len(), 1);
        assert_eq!(history.entries[0].played_at, 200);
        assert_eq!(history.entries[0].tmdb_id.as_deref(), Some("999"));
    }

    #[test]
    fn legacy_fixture_loads_with_unknown_play_facts_and_omits_them_on_save() {
        // Pre-#53 file (and one carrying explicit nulls): the facts are
        // unknown, never guessed — duration/completed stay None, watched
        // stays 0, and play_count stays 0 ("not tracked"), NOT a
        // fabricated 1 for plays that predate tracking.
        let old = History::from_json_str(
            r#"{"version":1,"entries":[
                {"title":"Sintel","kind":"movie","played_at":10},
                {"title":"Dark","kind":"episode","season":1,"episode":2,"played_at":20,
                 "duration_secs":null,"completed":null,"watched_secs":null,"play_count":null}
            ]}"#,
        );
        assert_eq!(old.entries.len(), 2);
        for entry in &old.entries {
            assert_eq!(entry.duration_secs, None);
            assert_eq!(entry.completed, None);
            assert_eq!(entry.watched_secs, 0);
            assert_eq!(entry.play_count, 0);
        }
        // Re-serializing a legacy entry reproduces the old shape exactly:
        // every new field is at its default and therefore omitted.
        let text = old.to_json_str();
        for key in ["duration_secs", "completed", "watched_secs", "play_count"] {
            assert!(!text.contains(key), "{key} in {text}");
        }
        assert_eq!(History::from_json_str(&text), old);
    }

    #[test]
    fn play_facts_roundtrip_and_preserve_known_values() {
        let mut entry = movie("Sintel", 100)
            .with_duration_secs(Some(5400))
            .with_completed(Some(true))
            .with_watched_secs(5400);
        entry.play_count = 3;
        let mut history = History::default();
        history.entries.push(entry);
        let text = history.to_json_str();
        assert!(text.contains("\"duration_secs\":5400"), "{text}");
        assert!(text.contains("\"completed\":true"), "{text}");
        assert!(text.contains("\"watched_secs\":5400"), "{text}");
        assert!(text.contains("\"play_count\":3"), "{text}");
        assert_eq!(History::from_json_str(&text), history);
        // Format version is unchanged: additive fields only.
        assert_eq!(FORMAT_VERSION, 1);
    }

    #[test]
    fn replay_increments_play_count_and_accumulates_watched_without_duplicating() {
        let mut history = History::default();
        history.record(
            movie("Sintel", 100)
                .with_duration_secs(Some(1000))
                .with_completed(Some(false))
                .with_watched_secs(100)
                .with_position(Some(100)),
        );
        // First tracked play: count becomes 1 (constructor default 0 =
        // untracked, one recorded play contributes one).
        assert_eq!(history.entries.len(), 1);
        assert_eq!(history.entries[0].play_count, 1);
        assert_eq!(history.entries[0].watched_secs, 100);

        // Replay (same dedup key, newer): no duplicate entry, count and
        // watched time accumulate, latest position/duration win.
        history.record(
            movie("Sintel", 200)
                .with_duration_secs(Some(1000))
                .with_watched_secs(50)
                .with_position(Some(900)),
        );
        assert_eq!(history.entries.len(), 1);
        let entry = &history.entries[0];
        assert_eq!(entry.played_at, 200);
        assert_eq!(entry.position_secs, Some(900));
        assert_eq!(entry.play_count, 2);
        assert_eq!(entry.watched_secs, 150);
        assert_eq!(entry.duration_secs, Some(1000));
    }

    #[test]
    fn legacy_entry_first_tracked_replay_counts_from_untracked_zero() {
        // A legacy entry (play_count 0 = not tracked) replayed once is a
        // single tracked play, not legacy-guess + replay.
        let mut history = History::from_json_str(
            r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":10}]}"#,
        );
        assert_eq!(history.entries[0].play_count, 0);
        history.record(movie("Sintel", 20).with_watched_secs(30));
        assert_eq!(history.entries.len(), 1);
        assert_eq!(history.entries[0].play_count, 1);
        assert_eq!(history.entries[0].watched_secs, 30);
    }

    #[test]
    fn unknown_duration_and_completion_stay_absent_and_are_never_lost() {
        let mut history = History::default();
        // A play with no duration/completion known records neither.
        history.record(movie("Sintel", 100).with_watched_secs(10));
        assert_eq!(history.entries[0].duration_secs, None);
        assert_eq!(history.entries[0].completed, None);

        // Learn both facts on a later play.
        history.record(
            movie("Sintel", 200)
                .with_duration_secs(Some(3600))
                .with_completed(Some(true)),
        );
        assert_eq!(history.entries[0].duration_secs, Some(3600));
        assert_eq!(history.entries[0].completed, Some(true));

        // A later play lacking both facts does not erase the known ones.
        history.record(movie("Sintel", 300));
        assert_eq!(history.entries[0].duration_secs, Some(3600));
        assert_eq!(history.entries[0].completed, Some(true));
        assert_eq!(history.entries[0].play_count, 3);
    }

    #[test]
    fn completed_true_survives_partial_replay_but_explicit_false_is_latest_known() {
        // Rule: incoming Some(v) is the latest known state and wins;
        // incoming None (ended unknown) keeps the stored value, so a
        // partial replay lacking ended info never downgrades a known
        // completed=true to unknown.
        let mut history = History::default();
        history.record(movie("Sintel", 100).with_completed(Some(true)));
        history.record(movie("Sintel", 200).with_position(Some(42)));
        assert_eq!(history.entries[0].completed, Some(true));

        // An explicit known not-ended latest session IS the latest
        // known state.
        history.record(movie("Sintel", 300).with_completed(Some(false)));
        assert_eq!(history.entries[0].completed, Some(false));
    }

    #[test]
    fn older_timestamp_replay_leaves_facts_and_entry_untouched() {
        let mut history = History::default();
        history.record(
            movie("Sintel", 200)
                .with_duration_secs(Some(3600))
                .with_watched_secs(90),
        );
        history.record(
            movie("Sintel", 50)
                .with_duration_secs(Some(9999))
                .with_watched_secs(5000),
        );
        assert_eq!(history.entries.len(), 1);
        assert_eq!(history.entries[0].played_at, 200);
        assert_eq!(history.entries[0].duration_secs, Some(3600));
        assert_eq!(history.entries[0].watched_secs, 90);
        assert_eq!(history.entries[0].play_count, 1);
    }

    #[test]
    fn malformed_play_facts_skip_the_entry_but_siblings_survive() {
        let text = r#"{"version":1,"entries":[
            {"title":"Good Before","kind":"movie","played_at":10,"duration_secs":5400,"completed":true,"watched_secs":12,"play_count":2},
            {"title":"String Duration","kind":"movie","played_at":20,"duration_secs":"5400"},
            {"title":"String Completed","kind":"movie","played_at":30,"completed":"yes"},
            {"title":"Negative Watched","kind":"movie","played_at":40,"watched_secs":-1},
            {"title":"Float Watched","kind":"movie","played_at":50,"watched_secs":1.5},
            {"title":"Negative Count","kind":"movie","played_at":60,"play_count":-1},
            {"title":"Overflow Count","kind":"movie","played_at":70,"play_count":4294967296},
            {"title":"Good After","kind":"movie","played_at":80}
        ]}"#;
        let history = History::from_json_str(text);
        assert_eq!(history.entries.len(), 2);
        let good = &history.entries[0];
        assert_eq!(good.title, "Good Before");
        assert_eq!(good.duration_secs, Some(5400));
        assert_eq!(good.completed, Some(true));
        assert_eq!(good.watched_secs, 12);
        assert_eq!(good.play_count, 2);
        assert_eq!(history.entries[1].title, "Good After");
        assert_eq!(history.entries[1].play_count, 0);
    }

    #[test]
    fn latest_picks_max_stamp() {
        let mut history = History::default();
        assert!(history.latest().is_none());
        history.record(movie("Sintel", 100));
        history.record(episode("Dark", 1, 1, 300));
        history.record(movie("Other", 200));
        assert_eq!(history.latest().expect("latest").title, "Dark");
    }

    #[test]
    fn malformed_inputs_load_as_empty_history() {
        let cases = [
            "",
            "not json",
            "{",
            "[]",
            "{}",
            "null",
            "42",
            "\"text\"",
            "{\"entries\": []}",
            "{\"version\": 1}",
            "{\"version\": 1, \"entries\": {}}",
            "{\"version\": \"1\", \"entries\": []}",
            "{\"version\": 1.0, \"entries\": []}",
        ];
        for text in cases {
            assert_eq!(
                History::from_json_str(text),
                History::default(),
                "input: {text}"
            );
        }
    }

    #[test]
    fn unknown_future_version_loads_as_empty() {
        let text = "{\"version\": 99, \"entries\": [{\"title\": \"Sintel\", \
                    \"kind\": \"movie\", \"played_at\": 1}]}";
        assert_eq!(History::from_json_str(text), History::default());
    }

    #[test]
    fn unknown_fields_are_ignored_and_bad_entries_skipped() {
        let text = r#"{
            "version": 1,
            "future_field": {"anything": true},
            "entries": [
                {"title": "Sintel", "kind": "movie", "played_at": 10, "rating": 5},
                {"title": "Broken", "kind": "special", "played_at": 20},
                {"kind": "movie", "played_at": 30},
                {"title": "Dark", "kind": "EPISODE", "season": null,
                 "episode": 2, "played_at": 40},
                {"title": "Negative", "kind": "movie", "played_at": -1},
                {"title": "Overflow", "kind": "episode", "season": 4294967296,
                 "episode": 1, "played_at": 50}
            ]
        }"#;
        let history = History::from_json_str(text);
        assert_eq!(
            history.entries,
            vec![
                movie("Sintel", 10),
                HistoryEntry::episode("Dark", None, Some(2), 40),
            ]
        );
    }

    #[test]
    fn history_path_joins_state_home() {
        assert_eq!(
            history_path(Some(PathBuf::from("/state"))),
            PathBuf::from("/state/playr/history.json")
        );
        assert_eq!(
            history_path(None),
            PathBuf::from("playr").join("history.json")
        );
    }

    #[test]
    fn profile_slug_validation_table() {
        // Valid: lowercase alnum + dash, 1..=32 chars, alnum at both ends.
        for slug in ["a", "alice", "a1", "1a", "a-b", "a--b", "kid-zone-2"] {
            assert!(valid_profile_slug(slug), "valid: {slug:?}");
        }
        assert!(valid_profile_slug(&"a".repeat(32)), "32 chars ok");
        // Invalid: empty, traversal/separators, uppercase, unicode,
        // underscores/dots, leading/trailing dash, over-long, whitespace.
        for slug in [
            "",
            "../x",
            "..",
            ".",
            "a/b",
            "a\\b",
            "/abs",
            "Alice",
            "ALICE",
            "aB",
            "caf\u{e9}",
            "\u{65e5}\u{672c}",
            "a_b",
            "a.b",
            ".hidden",
            "-alice",
            "alice-",
            "-",
            "a b",
            " alice",
            "alice ",
        ] {
            assert!(!valid_profile_slug(slug), "invalid: {slug:?}");
        }
        assert!(!valid_profile_slug(&"a".repeat(33)), "33 chars rejected");
    }

    #[test]
    fn default_profile_resolves_to_exact_legacy_history_path() {
        // THE compat test: None / empty / invalid profile -> canonical path.
        let legacy = PathBuf::from("/state/playr/history.json");
        for profile in [None, Some(""), Some("../x"), Some("Alice")] {
            assert_eq!(
                history_path_for_profile(Some(PathBuf::from("/state")), profile),
                legacy,
                "profile {profile:?} must keep the legacy path"
            );
        }
        assert_eq!(
            history_path_for_profile(None, None),
            PathBuf::from("playr").join("history.json")
        );
    }

    #[test]
    fn named_profile_resolves_under_profiles_slug_dir() {
        assert_eq!(
            history_path_for_profile(Some(PathBuf::from("/state")), Some("alice")),
            PathBuf::from("/state/playr/profiles/alice/history.json")
        );
        assert_eq!(
            history_path_for_profile(None, Some("kid-zone")),
            PathBuf::from("playr/profiles/kid-zone/history.json")
        );
    }

    #[test]
    fn cli_history_path_none_matches_default_and_some_resolves() {
        // `None` is the env-based default (same env, deterministic).
        assert_eq!(cli_history_path(None), default_history_path());
        assert!(
            cli_history_path(Some("alice"))
                .ends_with(PathBuf::from("profiles").join("alice").join("history.json")),
            "named profile must nest under profiles/alice: {:?}",
            cli_history_path(Some("alice"))
        );
        // Empty folds to the default profile (no `profiles` segment).
        let default_path = cli_history_path(Some(""));
        assert!(
            default_path.ends_with("history.json"),
            "empty profile must end in history.json: {default_path:?}"
        );
        assert!(
            !default_path
                .components()
                .any(|c| c.as_os_str() == "profiles"),
            "empty profile must not nest under profiles: {default_path:?}"
        );
    }

    #[test]
    fn parse_profile_value_trims_validates_and_defaults() {
        assert_eq!(parse_profile_value(None), None);
        assert_eq!(parse_profile_value(Some("")), None);
        assert_eq!(parse_profile_value(Some("   ")), None);
        assert_eq!(
            parse_profile_value(Some("alice")),
            Some("alice".to_string())
        );
        assert_eq!(
            parse_profile_value(Some(" alice ")),
            Some("alice".to_string())
        );
        for bad in ["../x", "a/b", "Alice", "-x", "x-", "a_b"] {
            assert_eq!(parse_profile_value(Some(bad)), None, "input {bad:?}");
        }
    }

    #[test]
    fn resolve_profile_strict_distinguishes_blank_valid_and_invalid() {
        // Issue #51 additive strict resolver: blank is the legitimate
        // profile-less default; explicit-but-invalid is an error, never
        // silently the default. (Tolerant `parse_profile_value` above
        // is unchanged for the CLI/core path helpers.)
        assert_eq!(resolve_profile_strict(None), Ok(None));
        assert_eq!(resolve_profile_strict(Some("")), Ok(None));
        assert_eq!(resolve_profile_strict(Some("   ")), Ok(None));
        assert_eq!(
            resolve_profile_strict(Some(" alice ")),
            Ok(Some("alice".to_string()))
        );
        for bad in ["../x", "a/b", "Alice", "-x", "x-", "a_b", "a.b"] {
            assert_eq!(
                resolve_profile_strict(Some(bad)),
                Err(bad.to_string()),
                "input {bad:?}"
            );
        }
    }

    #[test]
    fn profile_dir_containment_allows_real_dirs_and_creates_missing() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = dir.path().join("profiles");
        // Missing components are fine for a load; ensure creates them.
        assert_eq!(
            check_profile_dir(&root, "alice").expect("check"),
            root.join("alice")
        );
        let created = ensure_profile_dir(&root, "alice").expect("ensure");
        assert!(created.is_dir());
        // Default-profile paths (no profiles/<slug> ancestor) are no-ops.
        validate_profile_containment(&dir.path().join("playr/history.json"))
            .expect("default path is a no-op");
        ensure_profile_containment(&dir.path().join("playr/profiles/alice/history.json"))
            .expect("real profile dir validates");
        // An invalid slug never reaches the filesystem checks.
        assert!(check_profile_dir(&root, "../x").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn profile_dir_containment_rejects_symlinked_root_and_slug() {
        let dir = tempfile::tempdir().expect("tempdir");
        let outside = tempfile::tempdir().expect("outside tempdir");
        // Symlinked slug dir.
        let root = dir.path().join("profiles");
        fs::create_dir_all(&root).expect("mkdir");
        std::os::unix::fs::symlink(outside.path(), root.join("alice")).expect("symlink slug");
        let error = check_profile_dir(&root, "alice").expect_err("symlink slug rejected");
        assert!(error.contains("symlink"), "{error}");
        assert!(validate_profile_containment(&root.join("alice").join("history.json")).is_err());
        assert!(ensure_profile_containment(&root.join("alice").join("history.json")).is_err());

        // Symlinked profiles/ root itself.
        let dir2 = tempfile::tempdir().expect("tempdir");
        std::os::unix::fs::symlink(outside.path(), dir2.path().join("profiles"))
            .expect("symlink root");
        let root2 = dir2.path().join("profiles");
        assert!(check_profile_dir(&root2, "alice").is_err());
        assert!(ensure_profile_dir(&root2, "alice").is_err());
        assert!(
            !outside.path().join("alice").exists(),
            "ensure must not create through a symlinked root"
        );
    }

    #[test]
    fn save_then_load_roundtrips_through_a_tempdir() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("nested").join("playr").join("history.json");
        let mut history = History::default();
        history.record(movie("Sintel", 10));
        history.record(episode("Dark", 1, 2, 20));

        save(&path, &history).expect("save succeeds");
        assert_eq!(load(&path), history);

        // The atomic rename leaves no sibling temp file behind.
        let leftovers: Vec<_> = fs::read_dir(path.parent().expect("parent"))
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name())
            .collect();
        assert_eq!(leftovers, vec![std::ffi::OsString::from("history.json")]);
    }

    #[test]
    fn load_of_missing_or_corrupt_file_is_empty() {
        let dir = tempfile::tempdir().expect("tempdir");
        let missing = dir.path().join("history.json");
        assert_eq!(load(&missing), History::default());

        let corrupt = dir.path().join("corrupt.json");
        fs::write(&corrupt, "{not json").expect("write corrupt file");
        assert_eq!(load(&corrupt), History::default());
    }

    /// Sibling `.corrupt-*.bak` files for `file_name` inside `dir`, sorted.
    fn corrupt_backups(dir: &Path, file_name: &str) -> Vec<PathBuf> {
        let prefix = format!("{file_name}.corrupt-");
        let mut backups: Vec<PathBuf> = fs::read_dir(dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        name.starts_with(&prefix)
                            && std::path::Path::new(name)
                                .extension()
                                .is_some_and(|ext| ext == "bak")
                    })
            })
            .collect();
        backups.sort();
        backups
    }

    #[test]
    fn load_quarantines_garbage_file_once_and_returns_empty() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("history.json");
        let garbage: &[u8] = b"\xff\xfe\x00 not json {";
        fs::write(&path, garbage).expect("write garbage file");

        assert_eq!(load(&path), History::default());
        assert!(!path.exists(), "corrupt original must be moved aside");

        let backups = corrupt_backups(dir.path(), "history.json");
        assert_eq!(backups.len(), 1, "exactly one quarantine backup");
        assert_eq!(fs::read(&backups[0]).expect("read backup"), garbage);

        // Second load sees a missing file: no further quarantine.
        assert_eq!(load(&path), History::default());
        assert_eq!(corrupt_backups(dir.path(), "history.json").len(), 1);
    }

    #[test]
    fn quarantine_corrupt_never_clobbers_an_existing_backup() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("history.json");
        let garbage: &[u8] = b"corrupt history bytes";
        fs::write(&path, garbage).expect("write corrupt file");

        // A backup already holding this second's plain name (if the clock
        // ticks over before the call, the pre-created file is simply a
        // second, older backup; either way it must survive untouched).
        let secs = HistoryEntry::now_secs_saturating();
        let preexisting = dir.path().join(format!("history.json.corrupt-{secs}.bak"));
        fs::write(&preexisting, b"earlier backup").expect("write earlier backup");

        assert!(quarantine_corrupt(&path));
        assert!(!path.exists());
        assert_eq!(
            fs::read(&preexisting).expect("read earlier backup"),
            b"earlier backup"
        );
        let mut contents: Vec<Vec<u8>> = corrupt_backups(dir.path(), "history.json")
            .iter()
            .map(|backup| fs::read(backup).expect("read backup"))
            .collect();
        contents.sort();
        assert_eq!(
            contents,
            vec![
                b"corrupt history bytes".to_vec(),
                b"earlier backup".to_vec()
            ]
        );

        // Original is gone now: nothing left to quarantine.
        assert!(!quarantine_corrupt(&path));
    }

    #[test]
    fn load_quarantines_unsupported_version_and_bad_shapes() {
        let cases = [
            "{\"version\": 99, \"entries\": [{\"title\": \"Sintel\", \"kind\": \"movie\", \"played_at\": 1}]}",
            "[]",
            "{\"version\": 1}",
            "{\"version\": 1, \"entries\": {}}",
        ];
        for text in cases {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("history.json");
            fs::write(&path, text).expect("write bad-shape file");

            assert_eq!(load(&path), History::default(), "input: {text}");
            assert!(!path.exists(), "bad-shape original quarantined: {text}");
            let backups = corrupt_backups(dir.path(), "history.json");
            assert_eq!(backups.len(), 1, "input: {text}");
            assert_eq!(
                fs::read_to_string(&backups[0]).expect("read backup"),
                text,
                "input: {text}"
            );
        }
    }

    #[test]
    fn load_of_missing_file_does_not_quarantine_anything() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("history.json");
        assert_eq!(load(&path), History::default());
        assert_eq!(
            corrupt_backups(dir.path(), "history.json"),
            [] as [std::path::PathBuf; 0]
        );
        assert_eq!(
            fs::read_dir(dir.path()).expect("read dir").count(),
            0,
            "missing-file load must not create files"
        );
    }

    #[test]
    fn load_of_valid_file_with_one_bad_entry_does_not_quarantine() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("history.json");
        let text = r#"{"version":1,"entries":[
            {"title":"Sintel","kind":"movie","played_at":10},
            {"title":"Broken","kind":"special","played_at":20}
        ]}"#;
        fs::write(&path, text).expect("write history file");

        let loaded = load(&path);
        assert_eq!(loaded.entries, vec![movie("Sintel", 10)]);
        assert!(path.exists(), "partially valid file stays in place");
        assert_eq!(
            corrupt_backups(dir.path(), "history.json"),
            [] as [std::path::PathBuf; 0]
        );
    }

    #[test]
    fn save_replaces_an_existing_file() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("history.json");
        let mut history = History::default();
        history.record(movie("Sintel", 10));
        save(&path, &history).expect("first save");

        history.record(movie("Sintel", 20));
        save(&path, &history).expect("second save");
        assert_eq!(load(&path), history);
    }

    #[cfg(unix)]
    #[test]
    fn save_does_not_follow_symlink_at_old_predictable_temp_name() {
        // Issue #51: the old sibling temp name `history.json.<pid>.tmp`
        // was predictable and opened with truncate, so a pre-planted
        // symlink there redirected the write outside the state dir.
        let dir = tempfile::tempdir().expect("tempdir");
        let victim = dir.path().join("victim.txt");
        fs::write(&victim, "victim").expect("write victim");
        let path = dir.path().join("history.json");
        let old_temp = path.with_file_name(format!("history.json.{}.tmp", std::process::id()));
        std::os::unix::fs::symlink(&victim, &old_temp).expect("plant temp symlink");

        let mut history = History::default();
        history.record(movie("Sintel", 10));
        save(&path, &history).expect("save succeeds");

        assert_eq!(
            fs::read_to_string(&victim).expect("read victim"),
            "victim",
            "pre-planted temp symlink must not be followed"
        );
        assert_eq!(load(&path), history);
    }

    #[cfg(unix)]
    #[test]
    fn save_refuses_a_symlinked_profile_dir() {
        // Issue #74: the core writer applies the same containment
        // the Vistora services do (#51) — a symlinked
        // `profiles/<slug>` must not redirect a CLI history write
        // outside the state home.
        let dir = tempfile::tempdir().expect("tempdir");
        let outside = tempfile::tempdir().expect("tempdir");
        let profiles = dir.path().join("profiles");
        fs::create_dir_all(&profiles).expect("mkdir profiles");
        std::os::unix::fs::symlink(outside.path(), profiles.join("alice"))
            .expect("plant profile symlink");
        let path = profiles.join("alice").join("history.json");

        let mut history = History::default();
        history.record(movie("Sintel", 10));
        let error = save(&path, &history).expect_err("symlinked profile dir must be refused");
        assert!(
            matches!(error, Error::Io(ref e) if e.kind() == std::io::ErrorKind::PermissionDenied),
            "unexpected error: {error:?}"
        );
        assert!(
            !outside.path().join("history.json").exists(),
            "nothing may be written through the symlink"
        );
    }

    #[test]
    fn now_stamps_real_time() {
        let before = HistoryEntry::now_secs_saturating();
        let entry = HistoryEntry::now("Sintel", HistoryKind::Movie, None, None);
        let after = HistoryEntry::now_secs_saturating();
        assert_eq!(entry.kind, HistoryKind::Movie);
        assert!((before..=after).contains(&entry.played_at));
    }

    /// Arbitrary subtitle prefs: no memory, the "none" preference, a small
    /// set of realistic tags, and arbitrary lowercase tags.
    ///
    /// Tags are generated lowercase-only (and never the reserved `"none"`,
    /// nor empty) because parsing lowercases and treats `"none"` as the
    /// no-subtitles preference; generating anything else would make the
    /// JSON roundtrip change the value rather than break the strategy.
    fn subtitle_pref_strategy() -> impl Strategy<Value = Option<SubtitlePref>> {
        prop_oneof![
            Just(None),
            Just(Some(SubtitlePref::None)),
            prop::sample::select(vec!["en", "fr", "de", "pt-br", "en-us", "eng"])
                .prop_map(|tag| Some(SubtitlePref::Lang(tag.to_string()))),
            "[a-z]{1,8}"
                .prop_filter("tag is not the reserved none sentinel", |tag| tag != "none")
                .prop_map(|tag| Some(SubtitlePref::Lang(tag))),
        ]
    }

    /// Arbitrary history entries, including the odd shapes the constructors
    /// would never emit (a movie carrying season numbers), which the JSON
    /// roundtrip must still preserve.
    fn entry_strategy() -> impl Strategy<Value = HistoryEntry> {
        (
            ".*",
            any::<bool>(),
            prop::option::of(any::<u32>()),
            prop::option::of(any::<u32>()),
            any::<u64>(),
            prop::option::of(any::<u64>()),
            subtitle_pref_strategy(),
            prop::option::of(".*"),
            prop::collection::vec(".*", 0..4),
            // Nested so the tuple stays within proptest's arity limit.
            (
                prop::option::of(any::<u64>()),
                prop::option::of(any::<bool>()),
                any::<u64>(),
                any::<u32>(),
            ),
        )
            .prop_map(
                |(
                    title,
                    is_episode,
                    season,
                    episode,
                    played_at,
                    position_secs,
                    subtitle_pref,
                    tmdb_id,
                    genres,
                    (duration_secs, completed, watched_secs, play_count),
                )| HistoryEntry {
                    title,
                    kind: if is_episode {
                        HistoryKind::Episode
                    } else {
                        HistoryKind::Movie
                    },
                    season,
                    episode,
                    played_at,
                    position_secs,
                    subtitle_pref,
                    tmdb_id,
                    genres,
                    duration_secs,
                    completed,
                    watched_secs,
                    play_count,
                },
            )
    }

    proptest::proptest! {
        #[test]
        fn arbitrary_text_never_panics_from_json_str(text in ".*") {
            let _ = History::from_json_str(&text);
        }

        #[test]
        fn arbitrary_value_never_panics_from_json_value(
            text in ".*",
        ) {
            if let Ok(value) = serde_json::from_str::<Value>(&text) {
                let _ = History::from_json_value(&value);
            }
        }

        #[test]
        fn json_roundtrip_preserves_entries(entries in prop::collection::vec(entry_strategy(), 0..16)) {
            let history = History::from_entries(entries);
            prop_assert_eq!(History::from_json_value(&history.to_json_value()), history.clone());
            prop_assert_eq!(History::from_json_str(&history.to_json_str()), history);
        }

        #[test]
        fn recording_the_same_entry_twice_keeps_one(
            entry in entry_strategy(),
        ) {
            // One entry survives, but the replay counts (issue #53):
            // play_count gains the incoming contribution (its explicit
            // play_count, or 1 when untracked) again, watched_secs
            // doubles (saturating); every other field is the entry's.
            let mut history = History::default();
            history.record(entry.clone());
            history.record(entry.clone());
            let contribution = entry.play_count.max(1);
            let mut expected = entry.clone();
            expected.play_count = contribution.saturating_add(contribution);
            expected.watched_secs = entry.watched_secs.saturating_add(entry.watched_secs);
            prop_assert_eq!(history.entries, vec![expected]);
        }

        #[test]
        fn is_watched_agrees_with_recorded_episodes(
            title in ".{1,20}",
            season in any::<u32>(),
            episode in any::<u32>(),
            played_at in any::<u64>(),
        ) {
            let mut history = History::default();
            history.record(HistoryEntry::episode(title.clone(), Some(season), Some(episode), played_at));
            prop_assert!(history.is_watched(&title, season, episode));
        }
    }
}
