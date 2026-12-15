//! Application services: the only layer allowed to touch the playr backend.
//!
//! UI components receive the DTOs defined here and never see backend types
//! (`Hit`, `HistoryEntry`, …). Every blocking backend call (network, walks,
//! subprocesses) runs behind these functions so views can dispatch it to a
//! background executor and stay responsive.

pub mod artwork_service;
pub mod catalog_service;
pub mod collections_service;
pub mod command_palette;
pub mod diagnostics_service;
pub mod episode_service;
pub mod error;
pub mod history_service;
pub mod library_index;
pub mod library_service;
pub mod metadata_service;
pub mod playback_decision;
pub mod playback_service;
pub mod profile_service;
pub mod query_translation;
pub mod ratings_service;
pub mod recommender;
pub mod remux_service;
pub mod report_service;
pub mod search_recents;
pub mod search_service;
pub mod settings_service;
pub mod stats_service;
pub mod storage_service;
pub mod stream_format_service;
pub mod subtitle_service;
pub mod visibility_service;
pub mod watchlist_service;

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Structured kind of a [`MediaRef`], replacing the stringly-typed
/// [`MediaRef::kind_label`] as the primary signal. Additive (strangler):
/// `kind_label` stays populated as a legacy shim via [`kind_label_for`]
/// so existing consumers and on-disk records keep working untouched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MediaKind {
    /// A feature film from a structured catalogue (e.g. TMDB `movie`).
    Movie,
    /// A TV series as a whole.
    Series,
    /// A whole season (season known, no episode).
    Season,
    /// A single episode (season + episode known).
    Episode,
    /// A local video file with no season/episode parse.
    LocalVideo,
    /// A local audio file. No current producer in these services emits
    /// this; reserved so audio files need no new variant later.
    LocalAudio,
    /// Kind unknown / not structured by the producer (the default, for
    /// `..Default::default()` spreads in older constructors).
    #[default]
    Generic,
    /// An unstructured external reference (e.g. a direct magnet hit with
    /// no season/episode parse).
    ExternalRef,
}

impl MediaKind {
    /// Map a legacy `kind_label` string back to the canonical structured
    /// kind (issue #90 slice 1). Inverse of [`kind_label_for`] at its
    /// canonical representatives only: `"movie"` -> [`MediaKind::Movie`],
    /// `"series"` -> [`MediaKind::Series`], `"episode"` ->
    /// [`MediaKind::Episode`] (history rows' distinct spelling),
    /// `"audio"` -> [`MediaKind::LocalAudio`]; `""` and anything unknown
    /// -> `None`. Lossy by design: `LocalVideo`/`ExternalRef`/`Season`
    /// collapse into `Movie`/`Series` in the legacy strings and cannot
    /// be recovered from them.
    #[must_use]
    pub fn from_legacy_label(label: &str) -> Option<MediaKind> {
        match label {
            "movie" => Some(Self::Movie),
            "series" => Some(Self::Series),
            "episode" => Some(Self::Episode),
            "audio" => Some(Self::LocalAudio),
            _ => None,
        }
    }
}

/// Structured external identifiers for a [`MediaRef`], when the source
/// knows them. All `None` by default; populated additively per producer.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExternalIds {
    /// Bare TMDB numeric id as a string (e.g. `"1399"` for a TV show);
    /// the `tmdb-{movie|tv}-{id}` string remains in [`MediaRef::id`] for
    /// legacy consumers.
    pub tmdb: Option<String>,
    /// Internet Archive identifier (see `HitSource::Archive`).
    pub archive: Option<String>,
    /// TVMaze id. No current producer in these services supplies one.
    pub tvmaze: Option<String>,
    /// BitTorrent v1 infohash extracted from a magnet URI's `btih` param.
    pub infohash: Option<String>,
}

/// Legacy `kind_label` string for a [`MediaKind`], exactly as producers
/// labelled the equivalent refs before the enum existed: season/episode
/// refs were `series`, plain and local-video refs `movie`, unstructured
/// external (magnet) refs fell in the `movie` bucket, and unknown kinds
/// carried no recognised label (`""`).
#[must_use]
pub const fn kind_label_for(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Movie | MediaKind::LocalVideo | MediaKind::ExternalRef => "movie",
        MediaKind::Series | MediaKind::Season | MediaKind::Episode => "series",
        MediaKind::LocalAudio => "audio",
        MediaKind::Generic => "",
    }
}

/// The profile-scoped path for a sibling state file `file_name`.
///
/// The canonical sibling of the default history path for the default
/// profile (`None`, empty, or invalid), and
/// `profiles/<slug>/<file_name>` under the state directory for a valid
/// named profile. Invalid slugs never reach a path join.
#[must_use]
pub(crate) fn profile_scoped_path(file_name: &str, profile: Option<&str>) -> PathBuf {
    crate::history::parse_profile_value(profile).map_or_else(
        || {
            crate::history::canonical_history_path()
                .parent()
                .map_or_else(|| PathBuf::from(file_name), |dir| dir.join(file_name))
        },
        |slug| crate::history::state_dir_for_profile(Some(&slug)).join(file_name),
    )
}

/// Explicit profile context for Vistora services (issue #85): the
/// boot-resolved slug (`None` = default profile), validated once at
/// boot/unlock. Threaded explicitly into service calls so profile
/// resolution never reads the process env mid-session; the CLI core
/// keeps its env-based resolution untouched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileContext {
    slug: Option<String>,
}

impl ProfileContext {
    /// Wrap an already-validated slug (from strict boot resolution:
    /// valid env slug, canonical settings `profile`, or `None` for
    /// the default profile). The only constructor — invalid slugs
    /// are refused at boot (`load_for_boot`), never folded here.
    #[must_use]
    pub const fn from_validated_slug(slug: Option<String>) -> Self {
        Self { slug }
    }

    /// The selected profile slug (`None` = default profile).
    #[must_use]
    pub fn slug(&self) -> Option<&str> {
        self.slug.as_deref()
    }

    /// Profile-scoped path for a sibling state file (see
    /// [`profile_scoped_path`]).
    #[must_use]
    pub fn path(&self, file_name: &str) -> PathBuf {
        profile_scoped_path(file_name, self.slug())
    }

    /// This profile's history file.
    #[must_use]
    pub fn history_path(&self) -> PathBuf {
        crate::history::state_dir_for_profile(self.slug()).join("history.json")
    }
}

/// Write `value` to `path` atomically as pretty JSON plus a trailing
/// newline: profile containment first, then parent creation, then a
/// unique sibling temp file renamed over `path`. `owner_only` creates
/// the file `0600` on unix (settings); profile stores pass `false`.
///
/// # Errors
/// `ServiceError::Containment` when profile containment refuses the
/// path, `ServiceError::Io` when the directory or file cannot be
/// written, or `ServiceError::Json` when serialization fails.
pub(crate) fn save_json_to(
    path: &Path,
    value: &serde_json::Value,
    owner_only: bool,
) -> error::Result<()> {
    crate::history::ensure_profile_containment(path).map_err(error::ServiceError::Containment)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    let text = serde_json::to_string_pretty(value)?;
    crate::util::atomic_write_unique(path, format!("{text}\n").as_bytes(), owner_only)?;
    Ok(())
}

/// Serializes tests that temporarily point `$XDG_STATE_HOME` at a
/// tempdir (the state home is process-global env; concurrent tests
/// must not flip it under each other).
#[cfg(test)]
pub(crate) static STATE_HOME_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Sets `$XDG_STATE_HOME` to `dir` under [`STATE_HOME_ENV_LOCK`] and
/// restores the previous value on drop (shared test helper).
#[cfg(test)]
pub(crate) struct StateHomeGuard {
    _lock: std::sync::MutexGuard<'static, ()>,
    previous: Option<std::ffi::OsString>,
}

#[cfg(test)]
impl StateHomeGuard {
    pub(crate) fn set(dir: &Path) -> Self {
        let lock = STATE_HOME_ENV_LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let previous = std::env::var_os("XDG_STATE_HOME");
        std::env::set_var("XDG_STATE_HOME", dir);
        Self {
            _lock: lock,
            previous,
        }
    }
}

#[cfg(test)]
impl Drop for StateHomeGuard {
    fn drop(&mut self) {
        match &self.previous {
            Some(value) => std::env::set_var("XDG_STATE_HOME", value),
            None => std::env::remove_var("XDG_STATE_HOME"),
        }
    }
}

/// Sibling `.corrupt-*.bak` files for `file_name` inside `dir`, sorted
/// (shared quarantine-test helper).
#[cfg(test)]
pub(crate) fn corrupt_backups(dir: &Path, file_name: &str) -> Vec<PathBuf> {
    let prefix = format!("{file_name}.corrupt-");
    let mut backups: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("read dir")
        .filter_map(std::result::Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with(&prefix)
                        && Path::new(name).extension().is_some_and(|ext| ext == "bak")
                })
        })
        .collect();
    backups.sort();
    backups
}

/// One playable-or-discoverable title as the UI sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaRef {
    /// Stable identity for element ids and watchlist keys (never a row index).
    pub id: String,
    /// Display title.
    pub title: String,
    /// Release year, when the source knows it.
    pub year: Option<i64>,
    /// Structured kind; see [`MediaKind`].
    pub kind: MediaKind,
    /// Structured external identifiers, when the source knows them.
    pub external_ids: ExternalIds,
    /// Legacy shim: `movie`/`series` as historically labelled, derived
    /// from [`MediaRef::kind`] via [`kind_label_for`] by current
    /// producers. Kept populated exactly as before this enum existed so
    /// string-based consumers (e.g. app.rs) keep working untouched.
    pub kind_label: String,
    /// Where this came from: `Local Library`, `Stream` or `Catalog`.
    pub source_label: String,
    /// Advertised height in pixels (`1080p` → `1080`), when known.
    pub quality: Option<u32>,
    /// Seed count for torrent-backed hits, when known.
    pub seeds: i64,
    /// Season/episode parsed from the release name, when present.
    pub episode_label: Option<String>,
    /// A target the playback service can hand to `run()` verbatim: a local
    /// path, a URL, a magnet, or a plain title. `None` means metadata only —
    /// the UI must not offer Play for it until playback confirms a source.
    pub play_target: Option<String>,
    /// Cached poster artwork on disk, resolved by artwork services.
    pub poster_path: Option<PathBuf>,
    /// Cached backdrop artwork on disk, when known.
    pub backdrop_path: Option<PathBuf>,
    /// Synopsis from metadata services (empty when unknown).
    pub overview: String,
    /// Community rating (TMDB `vote_average`), when known.
    pub rating: Option<f64>,
    /// Genre names from metadata services, when known.
    pub genres: Vec<String>,
    /// Top-billed cast names from metadata services, when known.
    pub cast: Vec<String>,
    /// Director names, when known (issue #63). Only local NFO metadata
    /// supplies these today: TMDB titles carry cast only, so catalog
    /// refs honestly carry an empty list.
    pub director: Vec<String>,
    /// Runtime in seconds, when known (issue #63: local NFO
    /// `<runtime>` minutes × 60). `None` means unknown; display code
    /// never fabricates a duration from it.
    pub runtime_secs: Option<u64>,
    /// Sidecar subtitle files next to a local video (issue #63):
    /// same-stem `.srt`/`.vtt`/`.ass`/`.ssa` files found at scan time,
    /// sorted by path. Stored only — the player slice is a later
    /// consumer; non-local refs carry an empty list.
    pub subtitle_sidecars: Vec<PathBuf>,
    /// When this item's source was last modified, when known. For local
    /// library files this is the file's modified time captured at scan
    /// time (a background read — see `library_service`), *not* when the
    /// file was added to this library's index: a copy that preserves
    /// mtimes keeps its original date. `None` for non-local refs and
    /// for files whose metadata could not be read.
    pub added_at: Option<SystemTime>,
    /// Resume fraction in `0.0..=1.0` for card progress overlays, when
    /// both the resume position and the duration are known (#56).
    /// `None` means unknown — the card must not draw a bar rather than
    /// fabricate progress.
    pub progress: Option<f32>,
    /// Resume position in seconds for the caption meta line
    /// (`Resume at 09:06`, issue #80 B7d), when a history row for this
    /// title carries one. Distinct from `progress`: the caption needs
    /// the position itself, which a fraction cannot reconstruct.
    /// `None` means no known resume point — the segment is omitted.
    pub resume_position_secs: Option<u64>,
    /// Whether the local file behind this ref was present when last
    /// checked (issue #60). `true` for every non-local ref
    /// (catalog/stream/history rows have no local file to lose) and
    /// for local refs a scan just saw on disk; only a scan or a failed
    /// play-time existence recheck (see
    /// `library_service::missing_local_file_reason`) marks a ref
    /// `false`, which cards render as "Unavailable". The manual
    /// `Default` impl below sets it `true` so older constructors and
    /// `..Default::default()` spreads keep their previous meaning.
    pub available: bool,
}

impl Default for MediaRef {
    fn default() -> Self {
        Self {
            id: String::new(),
            title: String::new(),
            year: None,
            kind: MediaKind::default(),
            external_ids: ExternalIds::default(),
            kind_label: String::new(),
            source_label: String::new(),
            quality: None,
            seeds: 0,
            episode_label: None,
            play_target: None,
            poster_path: None,
            backdrop_path: None,
            overview: String::new(),
            rating: None,
            genres: Vec::new(),
            cast: Vec::new(),
            director: Vec::new(),
            runtime_secs: None,
            subtitle_sidecars: Vec::new(),
            added_at: None,
            progress: None,
            resume_position_secs: None,
            available: true,
        }
    }
}

impl MediaRef {
    /// Convert a TMDB title into a UI reference. `play_target` is the
    /// plain title: metadata hits resolve through the same title path at
    /// play time (local library / `serve_title`, else external `run`
    /// title search), so the details page can offer Play immediately.
    #[must_use]
    pub fn from_tmdb(
        title: &metadata_service::TmdbTitle,
        poster_path: Option<PathBuf>,
        backdrop_path: Option<PathBuf>,
    ) -> Self {
        let kind = if title.media_type == "tv" {
            MediaKind::Series
        } else {
            MediaKind::Movie
        };
        Self {
            id: format!("tmdb-{}-{}", title.media_type, title.id),
            title: title.title.clone(),
            year: title.year,
            kind,
            external_ids: ExternalIds {
                tmdb: Some(title.id.to_string()),
                ..ExternalIds::default()
            },
            kind_label: kind_label_for(kind).to_string(),
            source_label: "Catalog".to_string(),
            quality: None,
            seeds: 0,
            episode_label: None,
            play_target: Some(title.title.clone()),
            poster_path,
            backdrop_path,
            overview: title.overview.clone(),
            rating: if title.rating > 0.0 {
                Some(title.rating)
            } else {
                None
            },
            genres: title
                .genre_ids
                .iter()
                .filter_map(|id| metadata_service::genre_name(*id, &title.media_type))
                .map(ToString::to_string)
                .collect(),
            cast: title.cast.clone(),
            director: Vec::new(),
            runtime_secs: None,
            subtitle_sidecars: Vec::new(),
            added_at: None,
            progress: None,
            resume_position_secs: None,
            available: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{kind_label_for, ExternalIds, MediaKind, MediaRef, ProfileContext};
    use crate::vistora::services::metadata_service::TmdbTitle;

    fn tmdb(media_type: &str, id: i64) -> TmdbTitle {
        TmdbTitle {
            id,
            media_type: media_type.to_string(),
            title: "Example".to_string(),
            year: Some(2020),
            overview: String::new(),
            poster_url: None,
            backdrop_url: None,
            rating: 0.0,
            genre_ids: Vec::new(),
            cast: Vec::new(),
        }
    }

    #[test]
    fn tmdb_tv_becomes_series_with_structured_tmdb_id() {
        let media = MediaRef::from_tmdb(&tmdb("tv", 1399), None, None);
        assert_eq!(media.kind, MediaKind::Series);
        assert_eq!(media.external_ids.tmdb.as_deref(), Some("1399"));
        assert_eq!(media.external_ids.archive, None);
        assert_eq!(media.external_ids.tvmaze, None);
        assert_eq!(media.external_ids.infohash, None);
        // Legacy shim + stable id unchanged for app.rs consumers.
        assert_eq!(media.kind_label, "series");
        assert_eq!(media.id, "tmdb-tv-1399");
    }

    #[test]
    fn tmdb_movie_becomes_movie_with_structured_tmdb_id() {
        let media = MediaRef::from_tmdb(&tmdb("movie", 42), None, None);
        assert_eq!(media.kind, MediaKind::Movie);
        assert_eq!(media.external_ids.tmdb.as_deref(), Some("42"));
        assert_eq!(media.kind_label, "movie");
        assert_eq!(media.id, "tmdb-movie-42");
    }

    #[test]
    fn kind_label_shim_matches_legacy_labels_per_kind() {
        assert_eq!(kind_label_for(MediaKind::Movie), "movie");
        assert_eq!(kind_label_for(MediaKind::Series), "series");
        assert_eq!(kind_label_for(MediaKind::Season), "series");
        assert_eq!(kind_label_for(MediaKind::Episode), "series");
        assert_eq!(kind_label_for(MediaKind::LocalVideo), "movie");
        assert_eq!(kind_label_for(MediaKind::ExternalRef), "movie");
        assert_eq!(kind_label_for(MediaKind::Generic), "");
        assert_eq!(kind_label_for(MediaKind::LocalAudio), "audio");
    }

    #[test]
    fn media_kind_from_legacy_label_table() {
        assert_eq!(
            MediaKind::from_legacy_label("movie"),
            Some(MediaKind::Movie)
        );
        assert_eq!(
            MediaKind::from_legacy_label("series"),
            Some(MediaKind::Series)
        );
        assert_eq!(
            MediaKind::from_legacy_label("episode"),
            Some(MediaKind::Episode)
        );
        assert_eq!(
            MediaKind::from_legacy_label("audio"),
            Some(MediaKind::LocalAudio)
        );
        assert_eq!(MediaKind::from_legacy_label(""), None);
        assert_eq!(MediaKind::from_legacy_label("podcast"), None);
    }

    #[test]
    fn profile_context_slug_roundtrips_some_and_none() {
        let named = ProfileContext::from_validated_slug(Some("alice".to_string()));
        assert_eq!(named.slug(), Some("alice"));
        let default = ProfileContext::from_validated_slug(None);
        assert_eq!(default.slug(), None);
    }

    #[test]
    fn profile_context_path_suffixes_by_profile() {
        // Suffix/segment asserts only: the state dir depends on the
        // ambient state home, which tests must not mutate.
        let named = ProfileContext::from_validated_slug(Some("alice".to_string()));
        let named_path = named.path("settings.json");
        assert!(
            named_path.ends_with(
                std::path::Path::new("profiles")
                    .join("alice")
                    .join("settings.json")
            ),
            "named path {named_path:?} ends with profiles/alice/settings.json"
        );

        let default = ProfileContext::from_validated_slug(None);
        let default_path = default.path("settings.json");
        assert!(
            default_path.ends_with("settings.json"),
            "default path {default_path:?} ends with settings.json"
        );
        // The default profile's sibling dir is the `playr` state dir
        // itself, never a `profiles/<slug>` suffix.
        assert_eq!(
            default_path.parent().and_then(|dir| dir.file_name()),
            Some(std::ffi::OsStr::new("playr")),
            "default path {default_path:?} sits directly in the playr dir"
        );
        assert!(
            !default_path.ends_with(
                std::path::Path::new("profiles")
                    .join("alice")
                    .join("settings.json")
            ),
            "default path {default_path:?} has no profiles/<slug> suffix"
        );
    }

    #[test]
    fn profile_context_history_path_suffixes_by_profile() {
        let named = ProfileContext::from_validated_slug(Some("alice".to_string()));
        let named_path = named.history_path();
        assert_eq!(
            named_path.file_name().and_then(|name| name.to_str()),
            Some("history.json"),
            "named history path {named_path:?} ends with history.json"
        );
        assert!(
            named_path.ends_with(
                std::path::Path::new("profiles")
                    .join("alice")
                    .join("history.json")
            ),
            "named history path {named_path:?} carries the alice segment"
        );

        let default = ProfileContext::from_validated_slug(None);
        let default_path = default.history_path();
        assert_eq!(
            default_path.file_name().and_then(|name| name.to_str()),
            Some("history.json"),
            "default history path {default_path:?} ends with history.json"
        );
        assert_eq!(
            default_path.parent().and_then(|dir| dir.file_name()),
            Some(std::ffi::OsStr::new("playr")),
            "default history path {default_path:?} sits directly in the playr dir"
        );
    }

    #[test]
    fn defaults_are_available_so_non_local_refs_are_never_stale_rows() {
        // `available` defaults true: catalog/stream/history refs have no
        // local file to lose, so only a scan (or a failed play-time
        // recheck) may mark a ref unavailable.
        assert!(MediaRef::default().available);
        let media = MediaRef::from_tmdb(&tmdb("movie", 42), None, None);
        assert!(media.available);
    }

    #[test]
    fn defaults_are_generic_and_id_less() {
        assert_eq!(MediaKind::default(), MediaKind::Generic);
        assert_eq!(
            ExternalIds::default(),
            ExternalIds {
                tmdb: None,
                archive: None,
                tvmaze: None,
                infohash: None,
            }
        );
        let media = MediaRef {
            poster_path: Some(PathBuf::from("p.jpg")),
            ..MediaRef::default()
        };
        // Issue #63 additive fields default empty (TMDB stays
        // cast-only: no director/runtime/sidecars invented).
        assert_eq!(media.director, Vec::<String>::new());
        assert_eq!(media.runtime_secs, None);
        assert_eq!(media.subtitle_sidecars, Vec::<PathBuf>::new());
        assert_eq!(media.kind, MediaKind::Generic);
        assert_eq!(media.external_ids, ExternalIds::default());
    }
}
