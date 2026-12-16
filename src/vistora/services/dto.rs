//! Shared DTOs for Vistora services: the structured media kind and
//! identity signal, the boot-validated profile context, and the
//! primary `MediaRef` every page renders.
//!
//! Sibling persisted DTOs (watchlist, ratings, collections) keep a
//! serialization-only `kind_label` mirror at their storage boundary
//! (producers derive it from [`MediaKind`] via [`kind_label_for`]);
//! runtime code matches on [`MediaKind`] everywhere, and
//! non-persisted DTOs (history, recommender signals) carry no
//! label string at all.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Structured kind of a [`MediaRef`]: the primary kind signal.
/// Persisted sibling DTOs keep only a serialization-mirror
/// `kind_label`, derived from this enum via [`kind_label_for`] by
/// their producers and converters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum MediaKind {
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

/// Legacy bucket a [`MediaKind`] falls into: the grouping
/// [`kind_label_for`] spells out and kind-compatibility checks
/// compare. Internal to the serialization boundary helpers below.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KindBucket {
    Movie,
    Series,
    Audio,
    Unknown,
}

impl MediaKind {
    /// The legacy bucket this kind belongs to (see [`KindBucket`]).
    const fn bucket(self) -> KindBucket {
        match self {
            Self::Movie | Self::LocalVideo | Self::ExternalRef => KindBucket::Movie,
            Self::Series | Self::Season | Self::Episode => KindBucket::Series,
            Self::LocalAudio => KindBucket::Audio,
            Self::Generic => KindBucket::Unknown,
        }
    }

    /// Whether this kind and `other` share a legacy bucket:
    /// movie-ish kinds together, series-ish kinds together, and
    /// `LocalAudio`/`Generic` only with themselves. The structured
    /// replacement for comparing [`kind_label_for`] strings.
    #[must_use]
    pub const fn shares_bucket(self, other: Self) -> bool {
        matches!(
            (self.bucket(), other.bucket()),
            (KindBucket::Movie, KindBucket::Movie)
                | (KindBucket::Series, KindBucket::Series)
                | (KindBucket::Audio, KindBucket::Audio)
                | (KindBucket::Unknown, KindBucket::Unknown)
        )
    }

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
pub(crate) struct ExternalIds {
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

/// Persisted/display `kind_label` string for a [`MediaKind`] on sibling
/// DTOs, exactly as producers labelled the equivalent refs before the
/// enum existed: season/episode refs were `series`, plain and
/// local-video refs `movie`, unstructured external (magnet) refs fell
/// in the `movie` bucket, and unknown kinds carried no recognised
/// label (`""`). This is the canonical kind→bucket/display mapping.
#[must_use]
pub(crate) const fn kind_label_for(kind: MediaKind) -> &'static str {
    match kind.bucket() {
        KindBucket::Movie => "movie",
        KindBucket::Series => "series",
        KindBucket::Audio => "audio",
        KindBucket::Unknown => "",
    }
}

/// The state directory for `profile` under an explicitly carried
/// state home `state_home` (the `resolve_state_home` output captured
/// once at boot): `<state_home>/playr` for the default profile
/// (`None`, empty, or invalid — an invalid slug never reaches a path
/// join) and `<state_home>/playr/profiles/<slug>` for a valid named
/// profile. Pure: reads no environment, so with the same captured
/// root it yields byte-identical paths to
/// `history::state_dir_for_profile` (which resolves the env itself).
#[must_use]
pub(crate) fn state_dir_at(state_home: Option<&Path>, profile: Option<&str>) -> PathBuf {
    crate::history::history_path_for_profile(state_home.map(Path::to_path_buf), profile)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("playr"), Path::to_path_buf)
}

/// The profile-scoped path for a sibling state file `file_name`
/// under an explicitly carried state home `state_home`: the
/// canonical sibling of the default history path for the default
/// profile (`None`, empty, or invalid), and
/// `profiles/<slug>/<file_name>` under the state directory for a
/// valid named profile. Pure: reads no environment. Invalid slugs
/// never reach a path join.
#[must_use]
pub(crate) fn profile_scoped_path_at(
    state_home: Option<&Path>,
    file_name: &str,
    profile: Option<&str>,
) -> PathBuf {
    state_dir_at(state_home, profile).join(file_name)
}

/// The profile-scoped path for a sibling state file `file_name`,
/// resolving the state home from the environment at call time.
///
/// Legacy env-based form retained only for the test-only
/// `*_path_for_profile` helpers in the sibling services; production
/// resolution goes through [`ProfileContext`] (carried root) or
/// [`profile_scoped_path_at`] with an explicit root.
#[must_use]
pub(crate) fn profile_scoped_path(file_name: &str, profile: Option<&str>) -> PathBuf {
    let state_home = ProfileContext::capture_state_root_from_env();
    profile_scoped_path_at(state_home.as_deref(), file_name, profile)
}

/// Explicit profile context for Vistora services (issue #85): the
/// boot-resolved slug (`None` = default profile), validated once at
/// boot/unlock, plus the state root resolved once at boot. Threaded
/// explicitly into service calls so profile and state-home
/// resolution never read the process env mid-session; the CLI core
/// keeps its env-based resolution untouched.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileContext {
    slug: Option<String>,
    state_root: Option<PathBuf>,
}

impl ProfileContext {
    /// The single env-reading helper behind the boot constructors:
    /// resolve `$XDG_STATE_HOME` (else `$HOME/.local/state`) exactly
    /// once, at construction. Production captures it at boot
    /// (`ProfilesState::boot_plan`); nothing re-reads it afterwards.
    #[must_use]
    pub(crate) fn capture_state_root_from_env() -> Option<PathBuf> {
        crate::history::resolve_state_home()
    }

    /// Boot constructor: wrap an already-validated slug (from strict
    /// boot resolution: valid env slug, canonical settings
    /// `profile`, or `None` for the default profile) and capture
    /// the state root from the environment once. This is the
    /// production boot boundary — invalid slugs are refused at boot
    /// (`load_for_boot`, fail-closed), never folded here.
    #[must_use]
    pub fn from_env(slug: Option<String>) -> Self {
        Self {
            slug,
            state_root: Self::capture_state_root_from_env(),
        }
    }

    /// Wrap an already-validated slug, capturing the state root via
    /// the same single helper as [`Self::from_env`]. Kept for the
    /// many existing call sites (tests construct under
    /// `StateHomeGuard`, so the captured root is the test's temp
    /// state home; production boot uses [`Self::from_env`] /
    /// [`Self::with_state_root`] with the boot-captured root).
    #[must_use]
    pub fn from_validated_slug(slug: Option<String>) -> Self {
        Self::from_env(slug)
    }

    /// Wrap an already-validated slug with an explicitly carried
    /// state root (no environment read): the boot-captured root in
    /// production, a tempdir root in tests.
    #[must_use]
    pub const fn with_state_root(slug: Option<String>, state_root: Option<PathBuf>) -> Self {
        Self { slug, state_root }
    }

    /// The selected profile slug (`None` = default profile).
    #[must_use]
    pub fn slug(&self) -> Option<&str> {
        self.slug.as_deref()
    }

    /// The state root captured at construction (`None` when neither
    /// `$XDG_STATE_HOME` nor `$HOME` resolved — paths then fall back
    /// to the relative `playr` directory, exactly as the tolerant
    /// core resolvers do).
    #[must_use]
    pub fn state_root(&self) -> Option<&Path> {
        self.state_root.as_deref()
    }

    /// This profile's state directory under the carried root (see
    /// [`state_dir_at`]).
    #[must_use]
    pub fn state_dir(&self) -> PathBuf {
        state_dir_at(self.state_root(), self.slug())
    }

    /// Profile-scoped path for a sibling state file under the
    /// carried root (see [`profile_scoped_path_at`]).
    #[must_use]
    pub fn path(&self, file_name: &str) -> PathBuf {
        profile_scoped_path_at(self.state_root(), file_name, self.slug())
    }

    /// This profile's history file under the carried root.
    #[must_use]
    pub fn history_path(&self) -> PathBuf {
        crate::history::history_path_for_profile(self.state_root.clone(), self.slug())
    }
}

/// One playable-or-discoverable title as the UI sees it.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MediaRef {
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
        title: &super::metadata_service::TmdbTitle,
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
                .filter_map(|id| super::metadata_service::genre_name(*id, &title.media_type))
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

    use super::{ExternalIds, MediaKind, MediaRef, ProfileContext, kind_label_for};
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
        assert_eq!(media.id, "tmdb-tv-1399");
    }

    #[test]
    fn tmdb_movie_becomes_movie_with_structured_tmdb_id() {
        let media = MediaRef::from_tmdb(&tmdb("movie", 42), None, None);
        assert_eq!(media.kind, MediaKind::Movie);
        assert_eq!(media.external_ids.tmdb.as_deref(), Some("42"));
        assert_eq!(media.id, "tmdb-movie-42");
    }

    #[test]
    fn shares_bucket_groups_kinds_by_their_legacy_bucket() {
        // Movie bucket: Movie/LocalVideo/ExternalRef together, and
        // never with a series-ish kind.
        assert!(MediaKind::Movie.shares_bucket(MediaKind::LocalVideo));
        assert!(MediaKind::Movie.shares_bucket(MediaKind::ExternalRef));
        assert!(!MediaKind::Movie.shares_bucket(MediaKind::Series));
        assert!(!MediaKind::LocalVideo.shares_bucket(MediaKind::Episode));
        // Series bucket: Series/Season/Episode together.
        assert!(MediaKind::Series.shares_bucket(MediaKind::Season));
        assert!(MediaKind::Series.shares_bucket(MediaKind::Episode));
        assert!(MediaKind::Season.shares_bucket(MediaKind::Episode));
        // Audio and unknown kinds share only with themselves.
        assert!(MediaKind::LocalAudio.shares_bucket(MediaKind::LocalAudio));
        assert!(!MediaKind::LocalAudio.shares_bucket(MediaKind::Generic));
        assert!(!MediaKind::LocalAudio.shares_bucket(MediaKind::Movie));
        assert!(MediaKind::Generic.shares_bucket(MediaKind::Generic));
        assert!(!MediaKind::Generic.shares_bucket(MediaKind::Movie));
    }

    #[test]
    fn kind_label_for_matches_legacy_labels_per_kind() {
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
    fn carried_state_roots_resolve_disjoint_exact_paths() {
        // Issue #85: the carried root, not the env, drives resolution.
        // Two contexts with different explicit roots resolve exact,
        // disjoint paths (pure path arithmetic — no directories are
        // created and no env is read or mutated).
        let root_a = std::env::temp_dir().join("playr-carried-root-a");
        let root_b = std::env::temp_dir().join("playr-carried-root-b");
        let named_a =
            ProfileContext::with_state_root(Some("alice".to_string()), Some(root_a.clone()));
        let default_b = ProfileContext::with_state_root(None, Some(root_b.clone()));

        assert_eq!(named_a.state_root(), Some(root_a.as_path()));
        assert_eq!(
            named_a.path("settings.json"),
            root_a
                .join("playr")
                .join("profiles")
                .join("alice")
                .join("settings.json")
        );
        assert_eq!(
            named_a.history_path(),
            root_a
                .join("playr")
                .join("profiles")
                .join("alice")
                .join("history.json")
        );
        assert_eq!(
            named_a.state_dir(),
            root_a.join("playr").join("profiles").join("alice")
        );
        // Default profile: the exact legacy sibling location.
        assert_eq!(
            default_b.path("settings.json"),
            root_b.join("playr").join("settings.json")
        );
        assert_eq!(
            default_b.history_path(),
            root_b.join("playr").join("history.json")
        );
        assert_eq!(default_b.state_dir(), root_b.join("playr"));
        // Disjoint: no path under one root is under the other.
        assert!(!named_a.path("settings.json").starts_with(&root_b));
        assert!(!default_b.path("settings.json").starts_with(&root_a));
        assert_ne!(named_a, default_b);

        // Unresolved root (`None`) keeps the relative `playr` fallback
        // byte-identical to the tolerant core resolvers.
        let unresolved = ProfileContext::with_state_root(Some("alice".to_string()), None);
        assert_eq!(
            unresolved.path("settings.json"),
            PathBuf::from("playr")
                .join("profiles")
                .join("alice")
                .join("settings.json")
        );
        assert_eq!(
            unresolved.history_path(),
            PathBuf::from("playr")
                .join("profiles")
                .join("alice")
                .join("history.json")
        );
    }

    #[test]
    fn carried_state_root_ignores_ambient_env_state_home() {
        // Even with `$XDG_STATE_HOME` pointed elsewhere (under the
        // shared guard), a context carrying an explicit root still
        // resolves under that root — proof the carried root, not a
        // per-call env read, drives `path`/`history_path`.
        use crate::vistora::services::StateHomeGuard;

        let dir = tempfile::tempdir().expect("tempdir");
        let _state_home = StateHomeGuard::set(dir.path());
        let carried = std::env::temp_dir().join("playr-carried-root-fixed");
        let ctx = ProfileContext::with_state_root(None, Some(carried.clone()));
        assert_eq!(
            ctx.path("settings.json"),
            carried.join("playr").join("settings.json"),
            "carried root wins over the ambient $XDG_STATE_HOME"
        );
        assert_eq!(
            ctx.history_path(),
            carried.join("playr").join("history.json")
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
