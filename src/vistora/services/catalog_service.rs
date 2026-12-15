//! Pure catalog filtering and sorting over [`MediaRef`] lists.
//!
//! No I/O and no GPUI: given the items a page already holds and a
//! [`CatalogFilters`] value describing the user's current controls,
//! [`CatalogFilters::apply`] returns the filtered, sorted view. Pages own
//! the controls and the resulting ids; this module owns the semantics.
//!
//! Semantics worth knowing before wiring controls to it:
//!
//! - Kind comes from the structured [`MediaRef::kind`] ([`MediaKind`])
//!   only; the legacy [`MediaRef::kind_label`] is not consulted, even
//!   when it contradicts the structured kind. Movies accepts
//!   movie/local-video/external refs; Series accepts
//!   series/season/episode refs; anything else (including `Generic`
//!   and `LocalAudio`) is "unknown" for kind filtering and passes only
//!   [`KindFilter::All`].
//! - A year bound excludes items whose year is unknown (`None`): once the
//!   user asks for e.g. "2000+", an item with no year cannot be shown to
//!   satisfy it. With no bounds set, unknown years pass.
//! - A quality floor likewise excludes items with unknown quality
//!   (`None`) when set; with no floor set they pass.
//! - Seeds are torrent-only data: `seeds` is non-optional, and unknown
//!   (archive `Catalog` and local-library hits) sits at `0`, so any
//!   `min_seeds > 0` excludes them — including the UI's `>=10`/`>=100`
//!   presets. That is intended (a seed floor is a torrent-swarm filter),
//!   but the UI should not offer it as a general "popularity" filter over
//!   mixed sources without saying so. With the floor at `0` they pass.
//! - The search-within `query` is a trimmed, case-insensitive substring
//!   matched against the title only (not overview/id); an empty or
//!   whitespace-only query restricts nothing.
//! - Every sort is stable: items comparing equal keep their input
//!   (relevance/discovery) order. `Relevance` is the input order itself.
//! - Genre selection (issue #61) is any-of: an item passes when one of
//!   its genres equals (trimmed, case-insensitively) any selected genre.
//!   An empty/blank-only selection restricts nothing; with a selection
//!   set, items carrying no genres are excluded (unknown = cannot be
//!   shown to satisfy the selection, like unknown years above).
//! - A `min_rating` floor likewise excludes items with unknown rating
//!   (`None`, or a non-finite value) when set; `None`/`0.0` (after
//!   sanitizing) restricts nothing. Floors clamp to `0.0..=10.0`.
//! - Watched status (issue #61) is title-level and caller-supplied: the
//!   predicate does no I/O. Callers pass a watched-key set built from
//!   completed history (see `history_service::completed_watched_keys`);
//!   an item is watched when the set holds any key from
//!   [`media_watched_keys`] — `title:<normalized title>` (via
//!   `util::normalize`, mirroring the history resume/watched helpers)
//!   and, when known, `tmdb:<movie|series|audio>:<id>`. An item with no
//!   key in the set is unwatched, so [`CatalogFilters::apply`] (empty
//!   set) treats every item as unwatched — callers that offer a Watched
//!   control must use [`CatalogFilters::apply_with_watched`].
//! - `missing_metadata_only` keeps only items that are missing metadata
//!   under the exact predicate in [`media_is_missing_metadata`]: the
//!   title is present (non-blank) but the overview is blank, no genre
//!   is known, and both rating and year are unknown. With the flag off
//!   nothing is excluded for metadata completeness.
//! - `missing_artwork_only` keeps only items with neither a poster nor
//!   a backdrop path ([`media_is_missing_artwork`]).
//! - `local_only` keeps only refs whose `source_label` is (trimmed)
//!   `"Local Library"`; `available_only` keeps only refs whose
//!   `available` flag is set (non-local refs carry `true` by default,
//!   see `MediaRef::available`).

use std::collections::HashSet;

use serde_json::{json, Value};

use super::{kind_label_for, MediaKind, MediaRef};

/// Which kinds a page shows (matched on the structured
/// [`MediaRef::kind`] only; see [`KindFilter::allows`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KindFilter {
    /// Every structured kind, including `Generic` and `LocalAudio`.
    #[default]
    All,
    /// Only movie-family structured kinds.
    Movies,
    /// Only series-family structured kinds.
    Series,
}

impl KindFilter {
    /// Whether `media` passes this filter.
    ///
    /// Matched on the structured [`MediaRef::kind`] only; the legacy
    /// [`MediaRef::kind_label`] is never consulted, so a contradictory
    /// label cannot widen or narrow the result. Movies =
    /// [`MediaKind::Movie`] / [`MediaKind::LocalVideo`] /
    /// [`MediaKind::ExternalRef`]; Series = [`MediaKind::Series`] /
    /// [`MediaKind::Season`] / [`MediaKind::Episode`] (episode/season
    /// refs were labelled `series` before the enum). Other kinds
    /// (`Generic`, `LocalAudio`) pass only [`KindFilter::All`].
    #[must_use]
    #[allow(
        clippy::missing_const_for_fn,
        reason = "non-const predicate: const would cascade to delegating callers in other modules"
    )]
    pub fn allows(&self, media: &MediaRef) -> bool {
        match self {
            KindFilter::All => true,
            KindFilter::Movies => matches!(
                media.kind,
                MediaKind::Movie | MediaKind::LocalVideo | MediaKind::ExternalRef
            ),
            KindFilter::Series => matches!(
                media.kind,
                MediaKind::Series | MediaKind::Season | MediaKind::Episode
            ),
        }
    }
}

/// Order applied to the items that survive filtering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    /// Keep the input order (discovery/search relevance) untouched.
    #[default]
    Relevance,
    /// Newest release year first; unknown years last.
    YearNewest,
    /// Highest advertised quality first; unknown quality last.
    QualityHighest,
    /// Most seeds first.
    SeedsHighest,
    /// Title A–Z, case-insensitive.
    TitleAsc,
}

/// Year-range presets offered by the filter-bar cycle control. Each
/// preset is just a [`CatalogFilters::year_from`]/`year_to` pairing, so
/// the existing bound semantics apply unchanged: any set bound excludes
/// unknown-year items (see module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum YearPreset {
    /// No bounds: unknown years pass.
    #[default]
    Any,
    /// 2020–2029 inclusive.
    Decade2020s,
    /// 2010–2019 inclusive.
    Decade2010s,
    /// Up to and including 2009.
    Pre2010,
}

impl YearPreset {
    /// The `(year_from, year_to)` bounds this preset encodes.
    #[must_use]
    pub const fn bounds(self) -> (Option<i64>, Option<i64>) {
        match self {
            YearPreset::Any => (None, None),
            YearPreset::Decade2020s => (Some(2020), Some(2029)),
            YearPreset::Decade2010s => (Some(2010), Some(2019)),
            YearPreset::Pre2010 => (None, Some(2009)),
        }
    }

    /// Short control label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            YearPreset::Any => "Any",
            YearPreset::Decade2020s => "2020s",
            YearPreset::Decade2010s => "2010s",
            YearPreset::Pre2010 => "pre-2010",
        }
    }

    /// Next preset in the cycle: Any → 2020s → 2010s → pre-2010 → Any.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            YearPreset::Any => YearPreset::Decade2020s,
            YearPreset::Decade2020s => YearPreset::Decade2010s,
            YearPreset::Decade2010s => YearPreset::Pre2010,
            YearPreset::Pre2010 => YearPreset::Any,
        }
    }

    /// The preset whose bounds exactly match `filters`, or `None` for
    /// custom bounds no preset owns (the cycle then restarts at Any).
    #[must_use]
    pub fn from_filters(filters: &CatalogFilters) -> Option<Self> {
        [
            Self::Any,
            Self::Decade2020s,
            Self::Decade2010s,
            Self::Pre2010,
        ]
        .into_iter()
        .find(|preset| preset.bounds() == (filters.year_from, filters.year_to))
    }

    /// Write this preset's bounds into `filters`.
    pub const fn apply_to(self, filters: &mut CatalogFilters) {
        let (from, to) = self.bounds();
        filters.year_from = from;
        filters.year_to = to;
    }
}

/// Seed-floor presets offered by the filter-bar cycle control. Each is a
/// [`CatalogFilters::min_seeds`] value; unknown seeds are encoded as `0`
/// on [`MediaRef`] (see module docs), so any positive preset excludes
/// items with unknown seed counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SeedPreset {
    /// No floor (`min_seeds == 0`): everything passes.
    #[default]
    Any,
    /// At least 10 seeds.
    AtLeast10,
    /// At least 100 seeds.
    AtLeast100,
}

impl SeedPreset {
    /// The `min_seeds` value this preset encodes.
    #[must_use]
    pub const fn min_seeds(self) -> i64 {
        match self {
            SeedPreset::Any => 0,
            SeedPreset::AtLeast10 => 10,
            SeedPreset::AtLeast100 => 100,
        }
    }

    /// Short control label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            SeedPreset::Any => "Any",
            SeedPreset::AtLeast10 => "10+",
            SeedPreset::AtLeast100 => "100+",
        }
    }

    /// Next preset in the cycle: Any → 10+ → 100+ → Any.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            SeedPreset::Any => SeedPreset::AtLeast10,
            SeedPreset::AtLeast10 => SeedPreset::AtLeast100,
            SeedPreset::AtLeast100 => SeedPreset::Any,
        }
    }

    /// The preset matching `filters.min_seeds`, or `None` for a custom
    /// floor no preset owns (the cycle then restarts at Any).
    #[must_use]
    pub fn from_filters(filters: &CatalogFilters) -> Option<Self> {
        [Self::Any, Self::AtLeast10, Self::AtLeast100]
            .into_iter()
            .find(|preset| preset.min_seeds() == filters.min_seeds)
    }

    /// Write this preset's floor into `filters`.
    pub const fn apply_to(self, filters: &mut CatalogFilters) {
        filters.min_seeds = self.min_seeds();
    }
}

/// Watched-status restriction (issue #61), driven by the caller's
/// watched-key set (see the module docs for the key definition).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WatchedStatus {
    /// Watched and unwatched both pass.
    #[default]
    Any,
    /// Only items with a key in the watched set pass.
    Watched,
    /// Only items with no key in the watched set pass.
    Unwatched,
}

impl WatchedStatus {
    /// Short control label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Any => "Any",
            Self::Watched => "Watched",
            Self::Unwatched => "Unwatched",
        }
    }

    /// Next status in the cycle: Any → Watched → Unwatched → Any.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Any => Self::Watched,
            Self::Watched => Self::Unwatched,
            Self::Unwatched => Self::Any,
        }
    }

    /// JSON spelling used in persisted filter sets.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Watched => "watched",
            Self::Unwatched => "unwatched",
        }
    }

    /// Parse the JSON spelling (trimmed, case-insensitive).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim().to_ascii_lowercase();
        match text.as_str() {
            "any" => Some(Self::Any),
            "watched" => Some(Self::Watched),
            "unwatched" => Some(Self::Unwatched),
            _ => None,
        }
    }
}

/// Minimum-rating presets offered by the filter-bar cycle control
/// (issue #61), mirroring [`YearPreset`]/[`SeedPreset`]: each preset is
/// just a [`CatalogFilters::min_rating`] value, so the unknown-rating
/// exclusion applies unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RatingPreset {
    /// No floor (`min_rating == None`): everything passes.
    #[default]
    Any,
    /// At least 7.0.
    AtLeast7,
    /// At least 8.0.
    AtLeast8,
}

impl RatingPreset {
    /// The `min_rating` value this preset encodes.
    #[must_use]
    pub const fn min_rating(self) -> Option<f64> {
        match self {
            Self::Any => None,
            Self::AtLeast7 => Some(7.0),
            Self::AtLeast8 => Some(8.0),
        }
    }

    /// Short control label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Any => "Any",
            Self::AtLeast7 => "7+",
            Self::AtLeast8 => "8+",
        }
    }

    /// Next preset in the cycle: Any → 7+ → 8+ → Any.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Any => Self::AtLeast7,
            Self::AtLeast7 => Self::AtLeast8,
            Self::AtLeast8 => Self::Any,
        }
    }

    /// The preset matching `filters.min_rating` (after sanitizing, so a
    /// stored `0.0` reads as Any), or `None` for a custom floor no
    /// preset owns (the cycle then restarts at Any).
    #[must_use]
    #[allow(
        clippy::float_cmp,
        reason = "preset floors are exact literals and sanitizing preserves loaded values"
    )]
    pub fn from_filters(filters: &CatalogFilters) -> Option<Self> {
        let floor = sanitize_min_rating(filters.min_rating);
        [Self::Any, Self::AtLeast7, Self::AtLeast8]
            .into_iter()
            .find(|preset| preset.min_rating() == floor)
    }

    /// Write this preset's floor into `filters`.
    pub const fn apply_to(self, filters: &mut CatalogFilters) {
        filters.min_rating = self.min_rating();
    }
}

/// The filter and sort state behind the Explore (and search-result)
/// controls. All fields are plain values so a page can hold one of these,
/// mutate a field per control event, and re-`apply` on every render.
/// Not `Copy`: the search-within `query` owns a `String`.
// `PartialEq` only (no `Eq`): `min_rating` is an `f64` (issue #61).
#[derive(Debug, Clone, PartialEq, Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent filter toggles (missing-metadata/artwork, local-only, available-only)"
)]
pub struct CatalogFilters {
    /// Kind restriction; [`KindFilter::All`] by default.
    pub kind: KindFilter,
    /// Inclusive lower year bound. Excludes items with unknown year.
    pub year_from: Option<i64>,
    /// Inclusive upper year bound. Excludes items with unknown year.
    pub year_to: Option<i64>,
    /// Minimum advertised height in pixels. Excludes unknown quality.
    pub min_quality: Option<u32>,
    /// Seed floor (`media.seeds >= min_seeds`). `0` (the default) keeps
    /// everything, including archive and local hits, which carry no seed
    /// count and therefore sit at `0`; any positive value excludes them.
    pub min_seeds: i64,
    /// Search-within text: trimmed, case-insensitive substring matched
    /// against the title only. Empty/whitespace-only restricts nothing.
    /// The Search page leaves this empty (its query lives in the top
    /// bar); Explore wires it to the filter-bar text input.
    pub query: String,
    /// Ordering of the surviving items.
    pub sort: SortOrder,
    /// Selected genres (issue #61): any-of, trimmed case-insensitive
    /// equality against [`MediaRef::genres`]. Empty/blank-only selects
    /// nothing and restricts nothing; genre-less items are excluded
    /// when a selection is set. Kept verbatim here; the predicate and
    /// [`normalized`](Self::normalized) sanitize on use.
    pub genres: Vec<String>,
    /// Minimum community rating, inclusive (issue #61). `None` (and a
    /// sanitized `0.0`) restricts nothing; when set, items with unknown
    /// rating are excluded. Sanitized form clamps to `0.0..=10.0`.
    pub min_rating: Option<f64>,
    /// Watched/unwatched restriction (issue #61), evaluated against the
    /// caller-supplied watched-key set (see
    /// [`apply_with_watched`](Self::apply_with_watched)).
    pub watched: WatchedStatus,
    /// When true, only items missing metadata (see
    /// [`media_is_missing_metadata`]) pass (issue #61).
    pub missing_metadata_only: bool,
    /// When true, only items with neither poster nor backdrop pass
    /// (issue #61).
    pub missing_artwork_only: bool,
    /// When true, only `"Local Library"` refs pass (issue #61).
    pub local_only: bool,
    /// When true, only available refs pass (issue #61).
    pub available_only: bool,
}

/// The sanitized `min_rating` floor (issue #61): finite values clamp
/// to `0.0..=10.0`, with `0.0` (and any non-finite input) reading as no
/// floor (`None`).
#[must_use]
pub fn sanitize_min_rating(min_rating: Option<f64>) -> Option<f64> {
    let rating = min_rating?;
    if !rating.is_finite() || rating <= 0.0 {
        None
    } else {
        Some(rating.min(10.0))
    }
}

/// Maximum selected genres retained by [`sanitize_genres`] (issue #61):
/// a selection is a handful of names; the bound keeps a hand-edited
/// settings file from bloating the persisted set without limit.
pub const MAX_FILTER_GENRES: usize = 20;

/// Trimmed, blank-dropped, case-insensitively deduplicated genres
/// (first casing wins), bounded to [`MAX_FILTER_GENRES`] (issue #61).
/// Pure.
#[must_use]
pub fn sanitize_genres(genres: &[String]) -> Vec<String> {
    let mut sanitized = dedup_trimmed(genres);
    sanitized.truncate(MAX_FILTER_GENRES);
    sanitized
}

/// [`sanitize_genres`] without the count bound (for computing the
/// genres actually present, and for cycle lists over them).
fn dedup_trimmed(genres: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for genre in genres {
        let trimmed = genre.trim();
        if trimmed.is_empty() {
            continue;
        }
        if out
            .iter()
            .any(|kept| kept.to_lowercase() == trimmed.to_lowercase())
        {
            continue;
        }
        out.push(trimmed.to_string());
    }
    out
}

/// The distinct genres present in `items` (issue #61): trimmed,
/// non-blank, case-insensitively distinct (first casing wins), sorted
/// case-insensitively so UI cycles/chips are deterministic. This is
/// the only genre list the filter bar offers — a genre no loaded item
/// carries is never presented as a working control.
#[must_use]
pub fn available_genres(items: &[MediaRef]) -> Vec<String> {
    let mut present: Vec<String> = Vec::new();
    for media in items {
        present.extend(media.genres.iter().cloned());
    }
    let mut genres = dedup_trimmed(&present);
    genres.sort_by_cached_key(|genre| genre.to_lowercase());
    genres
}

/// The next single-genre selection in a cycle over `available`
/// (issue #61): empty → first available → … → last → empty. A custom
/// selection (multiple genres, or one not in `available`) restarts at
/// empty, mirroring the Year/Seed preset cycles. Matching is trimmed
/// and case-insensitive; the returned name uses `available`'s casing.
#[must_use]
pub fn cycle_genre_selection(current: &[String], available: &[String]) -> Vec<String> {
    let available = dedup_trimmed(available);
    let Some(first) = available.first() else {
        return Vec::new();
    };
    let current = dedup_trimmed(current);
    if current.is_empty() {
        return vec![first.clone()];
    }
    if current.len() != 1 {
        return Vec::new();
    }
    let wanted = current[0].to_lowercase();
    match available
        .iter()
        .position(|genre| genre.to_lowercase() == wanted)
    {
        Some(index) if index + 1 < available.len() => vec![available[index + 1].clone()],
        _ => Vec::new(),
    }
}

/// Watched-set key for a title (issues #61/#78): `title:` + the
/// normalized RELEASE-CLEAN title, so a pre-#63 history row recorded
/// under a raw stem (`Sintel.2010.1080p`) keys identically to the
/// clean ref title (`Sintel`). Year is deliberately not part of this
/// key (the needle side usually carries none); remakes sharing a
/// clean title therefore share title keys — the TMDB-id key, when
/// present, stays precise and dominates. A title whose clean form
/// normalizes to empty (e.g. a bare year) falls back to the plain
/// normalized title. Yields the bare prefix `title:` only when both
/// forms are empty; builders never insert that.
#[must_use]
pub fn watched_key_title(title: &str) -> String {
    let clean = crate::util::normalize(&crate::release::parse(title).clean_title);
    if clean.is_empty() {
        return format!("title:{}", crate::util::normalize(title));
    }
    format!("title:{clean}")
}

/// Watched-set key for a TMDB id (issue #61):
/// `tmdb:<bucket>:<id>` with the bucket trimmed/lowercased (`movie`,
/// `series`, …) and the id trimmed. The bucket matters: TMDB movie and
/// TV ids are separate namespaces.
#[must_use]
pub fn watched_key_tmdb(bucket: &str, tmdb_id: &str) -> String {
    format!(
        "tmdb:{}:{}",
        bucket.trim().to_ascii_lowercase(),
        tmdb_id.trim()
    )
}

/// TMDB bucket for a ref's watched key, from the structured kind
/// only: the movie family buckets as `movie`, the series family as
/// `series`, and `LocalAudio` as `audio`. `Generic` has no bucket
/// (`None`), whatever legacy label it carries.
const fn tmdb_bucket(media: &MediaRef) -> Option<&'static str> {
    match media.kind {
        MediaKind::Movie | MediaKind::LocalVideo | MediaKind::ExternalRef => Some("movie"),
        MediaKind::Series | MediaKind::Season | MediaKind::Episode => Some("series"),
        MediaKind::LocalAudio => Some("audio"),
        MediaKind::Generic => None,
    }
}

/// Every watched-set key under which `media` can be found watched
/// (issue #61): its normalized-title key (when the title normalizes
/// non-empty) and its TMDB key (when a bucket and a non-blank TMDB id
/// are known). An item is watched when the caller's set holds *any* of
/// these keys (see [`media_is_watched`]).
#[must_use]
pub fn media_watched_keys(media: &MediaRef) -> Vec<String> {
    let mut keys = Vec::new();
    let title_key = watched_key_title(&media.title);
    if title_key != "title:" {
        keys.push(title_key);
    }
    if let Some(tmdb) = media
        .external_ids
        .tmdb
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        if let Some(bucket) = tmdb_bucket(media) {
            keys.push(watched_key_tmdb(bucket, tmdb));
        }
    }
    keys
}

/// Whether `media` is watched under `watched_keys` (issue #61): any of
/// [`media_watched_keys`] is present. Unknown/absent keys = unwatched.
#[must_use]
#[allow(
    clippy::implicit_hasher,
    reason = "callers pass the standard HashSet built by completed_watched_keys"
)]
pub fn media_is_watched(media: &MediaRef, watched_keys: &HashSet<String>) -> bool {
    media_watched_keys(media)
        .iter()
        .any(|key| watched_keys.contains(key))
}

/// Whether `media` is missing metadata (issue #61), under the exact
/// predicate the `missing_metadata_only` filter uses: the title is
/// present (non-blank) but the overview is blank, no (non-blank) genre
/// is known, and both rating and year are unknown. Kind, artwork,
/// seeds, and cast are not part of the predicate.
#[must_use]
pub fn media_is_missing_metadata(media: &MediaRef) -> bool {
    !media.title.trim().is_empty()
        && media.overview.trim().is_empty()
        && media.genres.iter().all(|genre| genre.trim().is_empty())
        && media.rating.is_none()
        && media.year.is_none()
}

/// Whether `media` has no artwork at all (issue #61): neither a poster
/// nor a backdrop path is known.
#[must_use]
pub const fn media_is_missing_artwork(media: &MediaRef) -> bool {
    media.poster_path.is_none() && media.backdrop_path.is_none()
}

impl CatalogFilters {
    /// This filter set with the issue-#61 fields sanitized for
    /// persistence/use: genres trimmed/deduped/bounded (see
    /// [`sanitize_genres`]), `min_rating` via [`sanitize_min_rating`],
    /// and a negative `min_seeds` floor raised to `0`. Every other
    /// field is preserved verbatim (including `query`).
    #[must_use]
    pub fn normalized(&self) -> Self {
        Self {
            genres: sanitize_genres(&self.genres),
            min_rating: sanitize_min_rating(self.min_rating),
            min_seeds: self.min_seeds.max(0),
            kind: self.kind,
            year_from: self.year_from,
            year_to: self.year_to,
            min_quality: self.min_quality,
            query: self.query.clone(),
            sort: self.sort,
            watched: self.watched,
            missing_metadata_only: self.missing_metadata_only,
            missing_artwork_only: self.missing_artwork_only,
            local_only: self.local_only,
            available_only: self.available_only,
        }
    }

    /// `self` as a JSON object for persistence (the normalized form;
    /// see [`from_json_value`](Self::from_json_value) for the shape and
    /// the per-field fallbacks).
    #[must_use]
    pub fn to_json_value(&self) -> Value {
        let this = self.normalized();
        json!({
            "kind": match this.kind {
                KindFilter::All => "all",
                KindFilter::Movies => "movies",
                KindFilter::Series => "series",
            },
            "year_from": this.year_from,
            "year_to": this.year_to,
            "min_quality": this.min_quality,
            "min_seeds": this.min_seeds,
            "min_rating": this.min_rating,
            "genres": this.genres,
            "watched": this.watched.as_str(),
            "missing_metadata_only": this.missing_metadata_only,
            "missing_artwork_only": this.missing_artwork_only,
            "local_only": this.local_only,
            "available_only": this.available_only,
            "query": this.query,
            "sort": match this.sort {
                SortOrder::Relevance => "relevance",
                SortOrder::YearNewest => "year_newest",
                SortOrder::QualityHighest => "quality_highest",
                SortOrder::SeedsHighest => "seeds_highest",
                SortOrder::TitleAsc => "title_asc",
            },
        })
    }

    /// A filter set from a persisted JSON value; never panics. A
    /// non-object value yields the default. Per field, a missing or
    /// wrong-typed value falls back to that field's default (unknown
    /// `kind`/`sort`/`watched` spellings included) and the result is
    /// [`normalized`](Self::normalized), so legacy files without the
    /// issue-#61 keys load as the unconstrained default for them.
    #[must_use]
    pub fn from_json_value(value: &Value) -> Self {
        let Some(object) = value.as_object() else {
            return Self::default();
        };
        let string = |key: &str| object.get(key).and_then(Value::as_str);
        let kind = match string("kind")
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("movies") => KindFilter::Movies,
            Some("series") => KindFilter::Series,
            _ => KindFilter::All,
        };
        let sort = match string("sort")
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .as_deref()
        {
            Some("year_newest") => SortOrder::YearNewest,
            Some("quality_highest") => SortOrder::QualityHighest,
            Some("seeds_highest") => SortOrder::SeedsHighest,
            Some("title_asc") => SortOrder::TitleAsc,
            _ => SortOrder::Relevance,
        };
        let genres: Vec<String> = object
            .get("genres")
            .and_then(Value::as_array)
            .map_or_default(|rows| {
                rows.iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect()
            });
        Self {
            kind,
            year_from: object.get("year_from").and_then(Value::as_i64),
            year_to: object.get("year_to").and_then(Value::as_i64),
            min_quality: object
                .get("min_quality")
                .and_then(Value::as_u64)
                .and_then(|quality| u32::try_from(quality).ok()),
            min_seeds: object.get("min_seeds").and_then(Value::as_i64).unwrap_or(0),
            min_rating: object.get("min_rating").and_then(Value::as_f64),
            genres,
            watched: string("watched")
                .and_then(WatchedStatus::parse)
                .unwrap_or_default(),
            missing_metadata_only: object
                .get("missing_metadata_only")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            missing_artwork_only: object
                .get("missing_artwork_only")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            local_only: object
                .get("local_only")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            available_only: object
                .get("available_only")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            query: string("query").map_or_default(ToString::to_string),
            sort,
        }
        .normalized()
    }

    /// The items passing every filter, in `sort` order, against an
    /// empty watched set (every item reads as unwatched for
    /// [`WatchedStatus`]). Pages offering watched controls must use
    /// [`apply_with_watched`](Self::apply_with_watched) instead.
    ///
    /// Pure: `items` is never mutated. All sorts are stable, so ties keep
    /// their input order (`Vec::sort_by` / `sort_by_cached_key` are stable
    /// sorts); [`SortOrder::Relevance`] therefore preserves the input
    /// order exactly, filtered or not.
    #[must_use]
    pub fn apply(&self, items: &[MediaRef]) -> Vec<MediaRef> {
        self.apply_with_watched(items, &HashSet::new())
    }

    /// The items passing every filter, in `sort` order, with watched
    /// status (issue #61) evaluated against `watched_keys` (keys as
    /// defined by [`watched_key_title`]/[`watched_key_tmdb`]; build the
    /// set from completed history via
    /// `history_service::completed_watched_keys`).
    ///
    /// Pure: `items` is never mutated. All sorts are stable, so ties keep
    /// their input order; [`SortOrder::Relevance`] preserves the input
    /// order exactly, filtered or not.
    #[must_use]
    pub fn apply_with_watched(
        &self,
        items: &[MediaRef],
        watched_keys: &HashSet<String>,
    ) -> Vec<MediaRef> {
        // Lowercased once per apply (not per item); the per-title
        // lowercase in `includes` only happens for a non-empty query,
        // on top of the clone-every-survivor cost `apply` already pays.
        let needle = self.query.trim().to_lowercase();
        let selected_genres: Vec<String> = sanitize_genres(&self.genres)
            .iter()
            .map(|genre| genre.to_lowercase())
            .collect();
        let min_rating = sanitize_min_rating(self.min_rating);
        let mut filtered: Vec<MediaRef> = items
            .iter()
            .filter(|media| {
                self.includes(media, &needle, &selected_genres, min_rating, watched_keys)
            })
            .cloned()
            .collect();
        match self.sort {
            SortOrder::Relevance => {}
            // `Option` orders `None` below every `Some`, so the reversed
            // comparison puts unknown years/qualities last for free.
            SortOrder::YearNewest => {
                filtered.sort_by_key(|media| std::cmp::Reverse(media.year));
            }
            SortOrder::QualityHighest => {
                filtered.sort_by_key(|media| std::cmp::Reverse(media.quality));
            }
            SortOrder::SeedsHighest => {
                filtered.sort_by_key(|media| std::cmp::Reverse(media.seeds));
            }
            SortOrder::TitleAsc => {
                filtered.sort_by_cached_key(|media| media.title.to_lowercase());
            }
        }
        filtered
    }

    /// How many filters are currently restricting the list, for a UI
    /// badge: a non-`All` kind, each set year bound, a set quality floor,
    /// a positive seed floor, a non-blank search-within query, a
    /// non-empty genre selection, a set rating floor, a non-`Any`
    /// watched status, and each set missing/local/available flag each
    /// count one. The sort order is a presentation choice, not a
    /// restriction, and never counts.
    #[must_use]
    pub fn active_filter_count(&self) -> usize {
        let mut count = 0;
        if !matches!(self.kind, KindFilter::All) {
            count += 1;
        }
        if self.year_from.is_some() {
            count += 1;
        }
        if self.year_to.is_some() {
            count += 1;
        }
        if self.min_quality.is_some() {
            count += 1;
        }
        if self.min_seeds > 0 {
            count += 1;
        }
        if !self.query.trim().is_empty() {
            count += 1;
        }
        if !sanitize_genres(&self.genres).is_empty() {
            count += 1;
        }
        if sanitize_min_rating(self.min_rating).is_some() {
            count += 1;
        }
        if !matches!(self.watched, WatchedStatus::Any) {
            count += 1;
        }
        if self.missing_metadata_only {
            count += 1;
        }
        if self.missing_artwork_only {
            count += 1;
        }
        if self.local_only {
            count += 1;
        }
        if self.available_only {
            count += 1;
        }
        count
    }

    /// Whether `media` survives every filter (sort order not consulted).
    /// `needle` is the trimmed, lowercased query (`apply_with_watched`
    /// computes it once); empty means no title restriction.
    /// `selected_genres` are the sanitized, lowercased selected genres.
    fn includes(
        &self,
        media: &MediaRef,
        needle: &str,
        selected_genres: &[String],
        min_rating: Option<f64>,
        watched_keys: &HashSet<String>,
    ) -> bool {
        if !needle.is_empty() && !media.title.to_lowercase().contains(needle) {
            return false;
        }
        if !self.kind.allows(media) {
            return false;
        }
        if self.year_from.is_some() || self.year_to.is_some() {
            let Some(year) = media.year else {
                return false;
            };
            if self.year_from.is_some_and(|from| year < from) {
                return false;
            }
            if self.year_to.is_some_and(|to| year > to) {
                return false;
            }
        }
        if let Some(min_quality) = self.min_quality {
            if media.quality.is_none_or(|quality| quality < min_quality) {
                return false;
            }
        }
        if media.seeds < self.min_seeds {
            return false;
        }
        if !selected_genres.is_empty()
            && !media.genres.iter().any(|genre| {
                selected_genres
                    .iter()
                    .any(|w| w == &genre.trim().to_lowercase())
            })
        {
            return false;
        }
        if let Some(floor) = min_rating {
            if media
                .rating
                .is_none_or(|rating| !rating.is_finite() || rating < floor)
            {
                return false;
            }
        }
        match self.watched {
            WatchedStatus::Any => {}
            WatchedStatus::Watched => {
                if !media_is_watched(media, watched_keys) {
                    return false;
                }
            }
            WatchedStatus::Unwatched => {
                if media_is_watched(media, watched_keys) {
                    return false;
                }
            }
        }
        if self.missing_metadata_only && !media_is_missing_metadata(media) {
            return false;
        }
        if self.missing_artwork_only && !media_is_missing_artwork(media) {
            return false;
        }
        if self.local_only && media.source_label.trim() != "Local Library" {
            return false;
        }
        if self.available_only && !media.available {
            return false;
        }
        true
    }
}

/// Maximum named filter presets kept (issue #61), most recently saved
/// surviving — mirroring the search-recents bound.
pub const MAX_FILTER_PRESETS: usize = 10;

/// Maximum preset-name length in chars (issue #61).
pub const MAX_FILTER_PRESET_NAME_CHARS: usize = 40;

/// A named snapshot of a [`CatalogFilters`] set (issue #61), persisted
/// per-profile in settings alongside the active filter set.
#[derive(Debug, Clone, PartialEq)]
pub struct FilterPreset {
    /// Sanitized display name (see [`sanitize_filter_preset_name`]).
    pub name: String,
    /// The saved filter set (normalized on save/load).
    pub filters: CatalogFilters,
}

impl FilterPreset {
    /// `self` as a JSON object (`{"name": …, "filters": …}`) for
    /// persistence; see [`filter_presets_from_json_value`].
    #[must_use]
    pub fn to_json_value(&self) -> Value {
        json!({
            "name": sanitize_filter_preset_name(&self.name).unwrap_or_default(),
            "filters": self.filters.to_json_value(),
        })
    }

    /// A preset from a persisted JSON value, or `None` when it carries
    /// no usable name (see [`sanitize_filter_preset_name`]). A missing
    /// or non-object `filters` value loads as the default filter set.
    #[must_use]
    pub fn from_json_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let name = sanitize_filter_preset_name(object.get("name").and_then(Value::as_str)?)?;
        let filters = object
            .get("filters")
            .map_or_else(CatalogFilters::default, CatalogFilters::from_json_value);
        Some(Self { name, filters })
    }
}

/// The sanitized preset name (issue #61): trimmed, truncated to
/// [`MAX_FILTER_PRESET_NAME_CHARS`] chars, or `None` when blank after
/// trimming. Pure.
#[must_use]
pub fn sanitize_filter_preset_name(name: &str) -> Option<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(
        trimmed
            .chars()
            .take(MAX_FILTER_PRESET_NAME_CHARS)
            .collect::<String>(),
    )
}

/// Sanitized presets (issue #61): names sanitized (blank dropped),
/// case-insensitive duplicates dropped (first occurrence — the most
/// recent, by [`upsert_filter_preset`] ordering — wins), filters
/// normalized, bounded to [`MAX_FILTER_PRESETS`]. Pure.
#[must_use]
pub fn sanitize_filter_presets(presets: &[FilterPreset]) -> Vec<FilterPreset> {
    let mut out: Vec<FilterPreset> = Vec::new();
    for preset in presets {
        let Some(name) = sanitize_filter_preset_name(&preset.name) else {
            continue;
        };
        if out
            .iter()
            .any(|kept| kept.name.to_lowercase() == name.to_lowercase())
        {
            continue;
        }
        out.push(FilterPreset {
            name,
            filters: preset.filters.normalized(),
        });
        if out.len() >= MAX_FILTER_PRESETS {
            break;
        }
    }
    out
}

/// Save `filters` under `name` (issue #61, pure): the name is
/// sanitized (a blank name changes nothing and returns `false`); an
/// existing preset with the same name (case-insensitive) is replaced —
/// latest casing wins — and the saved preset moves to the front,
/// mirroring `search_recents::record`. The list is bounded to
/// [`MAX_FILTER_PRESETS`]. Returns whether the list changed.
pub fn upsert_filter_preset(
    presets: &mut Vec<FilterPreset>,
    name: &str,
    filters: CatalogFilters,
) -> bool {
    let Some(name) = sanitize_filter_preset_name(name) else {
        return false;
    };
    let before = presets.clone();
    *presets = sanitize_filter_presets(presets);
    let lowered = name.to_lowercase();
    presets.retain(|preset| preset.name.to_lowercase() != lowered);
    presets.insert(
        0,
        FilterPreset {
            name,
            filters: filters.normalized(),
        },
    );
    presets.truncate(MAX_FILTER_PRESETS);
    *presets != before
}

/// Remove the preset named `name` (case-insensitive, issue #61, pure).
/// Returns whether the list changed.
pub fn remove_filter_preset(presets: &mut Vec<FilterPreset>, name: &str) -> bool {
    let Some(name) = sanitize_filter_preset_name(name) else {
        return false;
    };
    let before = presets.clone();
    let lowered = name.to_lowercase();
    presets.retain(|preset| preset.name.to_lowercase() != lowered);
    *presets != before
}

/// Presets as a JSON array for persistence (sanitized form; see
/// [`filter_presets_from_json_value`]).
#[must_use]
pub fn filter_presets_to_json_value(presets: &[FilterPreset]) -> Value {
    Value::Array(
        sanitize_filter_presets(presets)
            .iter()
            .map(FilterPreset::to_json_value)
            .collect(),
    )
}

/// Presets from a persisted JSON value (issue #61): a non-array yields
/// none; entries without a usable name are skipped individually and
/// the rest are sanitized (see [`sanitize_filter_presets`]).
#[must_use]
pub fn filter_presets_from_json_value(value: &Value) -> Vec<FilterPreset> {
    let Some(rows) = value.as_array() else {
        return Vec::new();
    };
    let raw: Vec<FilterPreset> = rows
        .iter()
        .filter_map(FilterPreset::from_json_value)
        .collect();
    sanitize_filter_presets(&raw)
}

/// Which source the Explore page is browsing (issue #37).
///
/// `Library` is the historical behaviour: the already-loaded local
/// library vec, filtered client-side, no paging. `Trending`/`Popular`
/// browse real TMDB lists one page at a time (see
/// [`PagedCatalog`]); the title-query search engines are *not* involved
/// in browsing — they are title-driven only, with no browse/pagination
/// API. Moderation contract: TMDB rows are adult-filtered at parse time
/// in `metadata_service` (`adult == true` rejected), and local-library
/// rows were already filtered upstream at load (app.rs `#2`
/// `is_visible` retention), so everything accumulated here is
/// display-visible by construction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExploreSource {
    /// Local library (default; existing behaviour, byte-identical).
    #[default]
    Library,
    /// TMDB trending (today), paged.
    Trending,
    /// TMDB popular, paged.
    Popular,
}

impl ExploreSource {
    /// Tab label.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Library => "Library",
            Self::Trending => "Trending",
            Self::Popular => "Popular",
        }
    }

    /// Whether this source is a remote (TMDB) list rather than the
    /// local library.
    #[must_use]
    pub const fn is_remote(self) -> bool {
        matches!(self, Self::Trending | Self::Popular)
    }

    /// TMDB `media_type` values to fetch for the given kind filter:
    /// Movies → `["movie"]`, Series → `["tv"]`, All → both. The Library
    /// fetches nothing (empty), so callers can dispatch uniformly.
    #[must_use]
    pub fn tmdb_media_types(self, kind: KindFilter) -> Vec<&'static str> {
        if !self.is_remote() {
            return Vec::new();
        }
        match kind {
            KindFilter::All => vec!["movie", "tv"],
            KindFilter::Movies => vec!["movie"],
            KindFilter::Series => vec!["tv"],
        }
    }
}

/// Effective identity used for paging dedup: the structured TMDB id
/// (kind + numeric id, so movie 42 and tv 42 stay distinct) when the
/// ref carries one, else the stable `MediaRef::id`. TMDB list pages can
/// overlap as rankings shift between fetches, so "load more" must not
/// show the same title twice just under a regenerated `id`.
pub(crate) fn effective_id(media: &MediaRef) -> String {
    if let Some(tmdb) = media
        .external_ids
        .tmdb
        .as_deref()
        .filter(|id| !id.is_empty())
    {
        // `kind_label_for` on the structured kind unconditionally
        // ("movie"/"series"/"audio", and "" for Generic — so a Generic
        // TMDB 42 keys as `tmdb::42`, distinct from `tmdb:movie:42`).
        return format!("tmdb:{}:{tmdb}", kind_label_for(media.kind));
    }
    if !media.id.is_empty() {
        return format!("id:{}", media.id);
    }
    format!("title:{}:{:?}", media.title.to_lowercase(), media.year)
}

/// Accumulator for one remote Explore source's loaded pages (issue
/// #37): items appended page by page, deduplicated by effective id
/// (`effective_id`), with last-page detection from the server's
/// `total_pages`.
///
/// Pure: no I/O. Callers fetch a page (TMDB `page=N`, 1-based), then
/// [`PagedCatalog::append_page`]; [`CatalogFilters::apply`] runs over
/// [`PagedCatalog::items`] exactly as it runs over the library slice.
/// An empty fetched page exhausts the list even if `total_pages`
/// claimed more pages exist, so a shifting tail cannot page forever.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PagedCatalog {
    items: Vec<MediaRef>,
    page: u32,
    total_pages: Option<u32>,
}

impl PagedCatalog {
    /// An empty accumulator (no page loaded yet).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            items: Vec::new(),
            page: 0,
            total_pages: None,
        }
    }

    /// Loaded titles, in fetch order (first occurrence wins on dedup).
    #[must_use]
    pub fn items(&self) -> &[MediaRef] {
        &self.items
    }

    /// Whether nothing has been loaded.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Highest loaded page number (0 before any page).
    #[must_use]
    pub const fn page(&self) -> u32 {
        self.page
    }

    /// Server-reported total pages from the latest append, if any.
    #[must_use]
    pub const fn total_pages(&self) -> Option<u32> {
        self.total_pages
    }

    /// Whether another page may exist: a page was loaded, its number is
    /// below the last known `total_pages`, and no empty page ended the
    /// list early.
    #[must_use]
    pub fn has_next(&self) -> bool {
        self.total_pages
            .is_some_and(|total| self.page > 0 && self.page < total)
    }

    /// The next 1-based page to fetch, or `None` at/past the last page.
    #[must_use]
    pub fn next_page(&self) -> Option<u32> {
        self.has_next().then_some(self.page + 1)
    }

    /// Append one fetched page, dropping items whose effective id was
    /// already loaded. Returns how many items were actually added.
    /// `page` is clamped to 1-based; the stored page advances to it (a
    /// re-appended earlier page does not rewind). An empty page marks
    /// the list exhausted (see type docs).
    pub fn append_page(&mut self, page: u32, total_pages: u32, page_items: Vec<MediaRef>) -> usize {
        let page = page.max(1);
        let raw_empty = page_items.is_empty();
        let mut seen: std::collections::HashSet<String> =
            self.items.iter().map(effective_id).collect();
        let mut added = 0;
        for item in page_items {
            if seen.insert(effective_id(&item)) {
                self.items.push(item);
                added += 1;
            }
        }
        self.page = self.page.max(page);
        // An empty fetched page exhausts the list (see type docs); a
        // server total below the fetched page can only mean "last".
        self.total_pages = Some(if raw_empty {
            page
        } else {
            total_pages.max(page)
        });
        added
    }

    /// Drop every loaded page (source or kind-filter switch).
    pub fn reset(&mut self) {
        self.items.clear();
        self.page = 0;
        self.total_pages = None;
    }
}

#[cfg(test)]
mod tests {
    use super::{CatalogFilters, KindFilter, SortOrder};
    use crate::vistora::services::MediaRef;

    /// One item with the given identity-bearing fields; the rest is filler
    /// the filters never look at.
    fn media(
        id: &str,
        title: &str,
        year: Option<i64>,
        kind: &str,
        quality: Option<u32>,
        seeds: i64,
    ) -> MediaRef {
        use crate::vistora::services::MediaKind;

        MediaRef {
            id: id.to_string(),
            title: title.to_string(),
            year,
            // Derive the structured kind from the legacy label (mirroring
            // producers that migrated in slice 1) and keep setting
            // `kind_label`, so fixtures stay meaningful under the
            // structured-only `allows` — a label alone no longer passes
            // any kind filter.
            kind: MediaKind::from_legacy_label(kind).unwrap_or(MediaKind::Generic),
            kind_label: kind.to_string(),
            source_label: "Catalog".to_string(),
            quality,
            seeds,
            episode_label: None,
            play_target: None,
            poster_path: None,
            backdrop_path: None,
            overview: String::new(),
            rating: None,
            genres: Vec::new(),
            cast: Vec::new(),
            // `external_ids` = default via the spread.
            ..MediaRef::default()
        }
    }

    fn ids(items: &[MediaRef]) -> Vec<&str> {
        items.iter().map(|item| item.id.as_str()).collect()
    }

    /// A small mixed shelf, in a deliberate (non-sorted) input order.
    fn shelf() -> Vec<MediaRef> {
        vec![
            media("a", "Bravo", Some(2001), "movie", Some(720), 10),
            media("b", "alpha", Some(2020), "series", Some(1080), 50),
            media("c", "Charlie", None, "movie", None, 0),
            media("d", "delta", Some(1999), "series", Some(480), 5),
            media("e", "Echo", Some(2020), "podcast", Some(1080), 50),
        ]
    }

    #[test]
    fn default_filters_are_all_none_zero_relevance() {
        let filters = CatalogFilters::default();
        assert_eq!(filters.kind, KindFilter::All);
        assert_eq!(filters.year_from, None);
        assert_eq!(filters.year_to, None);
        assert_eq!(filters.min_quality, None);
        assert_eq!(filters.min_seeds, 0);
        assert_eq!(filters.sort, SortOrder::Relevance);
    }

    #[test]
    fn default_apply_is_a_noop_preserving_order_and_items() {
        let items = shelf();
        assert_eq!(CatalogFilters::default().apply(&items), items);
    }

    #[test]
    fn apply_on_empty_input_is_empty() {
        let filters = CatalogFilters {
            sort: SortOrder::TitleAsc,
            ..CatalogFilters::default()
        };
        assert_eq!(filters.apply(&[]).len(), 0);
    }

    #[test]
    fn kind_all_allows_every_structured_kind_including_unknown() {
        use crate::vistora::services::MediaKind;

        for kind in [
            MediaKind::Movie,
            MediaKind::Series,
            MediaKind::Season,
            MediaKind::Episode,
            MediaKind::LocalVideo,
            MediaKind::LocalAudio,
            MediaKind::Generic,
            MediaKind::ExternalRef,
        ] {
            let item = MediaRef {
                kind,
                ..media("x", "X", None, "", None, 0)
            };
            assert!(KindFilter::All.allows(&item), "All must allow {kind:?}");
        }
    }

    #[test]
    fn kind_movies_allows_only_movies() {
        use crate::vistora::services::MediaKind;

        let movie = MediaRef {
            kind: MediaKind::Movie,
            ..media("m", "M", None, "", None, 0)
        };
        let series = MediaRef {
            kind: MediaKind::Series,
            ..media("s", "S", None, "", None, 0)
        };
        let unknown = MediaRef {
            kind: MediaKind::Generic,
            ..media("u", "U", None, "", None, 0)
        };
        assert!(KindFilter::Movies.allows(&movie));
        assert!(!KindFilter::Movies.allows(&series));
        assert!(!KindFilter::Movies.allows(&unknown));
    }

    #[test]
    fn kind_series_allows_only_series() {
        use crate::vistora::services::MediaKind;

        let movie = MediaRef {
            kind: MediaKind::Movie,
            ..media("m", "M", None, "", None, 0)
        };
        let series = MediaRef {
            kind: MediaKind::Series,
            ..media("s", "S", None, "", None, 0)
        };
        let unknown = MediaRef {
            kind: MediaKind::Generic,
            ..media("u", "U", None, "", None, 0)
        };
        assert!(KindFilter::Series.allows(&series));
        assert!(!KindFilter::Series.allows(&movie));
        assert!(!KindFilter::Series.allows(&unknown));
    }

    #[test]
    fn kind_filter_decides_by_structured_kind_not_contradictory_label() {
        use crate::vistora::services::MediaKind;

        fn with_kind_label(kind: MediaKind, label: &str) -> MediaRef {
            MediaRef {
                kind,
                kind_label: label.to_string(),
                ..media("x", "X", None, "", None, 0)
            }
        }

        // The legacy label is not consulted: a contradictory label
        // never widens (or narrows) the structured-kind decision.
        let movie_labelled_series = with_kind_label(MediaKind::Movie, "series");
        assert!(KindFilter::Movies.allows(&movie_labelled_series));
        assert!(!KindFilter::Series.allows(&movie_labelled_series));

        let series_labelled_movie = with_kind_label(MediaKind::Series, "movie");
        assert!(KindFilter::Series.allows(&series_labelled_movie));
        assert!(!KindFilter::Movies.allows(&series_labelled_movie));

        let generic_labelled_movie = with_kind_label(MediaKind::Generic, "movie");
        assert!(!KindFilter::Movies.allows(&generic_labelled_movie));
        assert!(!KindFilter::Series.allows(&generic_labelled_movie));

        let audio_labelled_movie = with_kind_label(MediaKind::LocalAudio, "movie");
        assert!(!KindFilter::Movies.allows(&audio_labelled_movie));
        assert!(!KindFilter::Series.allows(&audio_labelled_movie));
    }

    #[test]
    fn kind_filter_matches_on_media_kind_preserving_current_semantics() {
        use crate::vistora::services::MediaKind;

        fn with_kind(kind: MediaKind) -> MediaRef {
            MediaRef {
                kind,
                ..media("k", "K", None, "", None, 0)
            }
        }

        // Empty legacy label: the decision is purely the enum's.
        assert!(KindFilter::Movies.allows(&with_kind(MediaKind::Movie)));
        assert!(KindFilter::Movies.allows(&with_kind(MediaKind::LocalVideo)));
        assert!(KindFilter::Movies.allows(&with_kind(MediaKind::ExternalRef)));
        assert!(!KindFilter::Movies.allows(&with_kind(MediaKind::Series)));
        assert!(!KindFilter::Movies.allows(&with_kind(MediaKind::Season)));
        assert!(!KindFilter::Movies.allows(&with_kind(MediaKind::Episode)));
        assert!(!KindFilter::Movies.allows(&with_kind(MediaKind::LocalAudio)));
        assert!(!KindFilter::Movies.allows(&with_kind(MediaKind::Generic)));

        // Episode/season hits were labelled `series` before this change,
        // so the Series filter must keep accepting them.
        assert!(KindFilter::Series.allows(&with_kind(MediaKind::Series)));
        assert!(KindFilter::Series.allows(&with_kind(MediaKind::Season)));
        assert!(KindFilter::Series.allows(&with_kind(MediaKind::Episode)));
        assert!(!KindFilter::Series.allows(&with_kind(MediaKind::Movie)));
        assert!(!KindFilter::Series.allows(&with_kind(MediaKind::LocalVideo)));
        assert!(!KindFilter::Series.allows(&with_kind(MediaKind::LocalAudio)));
        assert!(!KindFilter::Series.allows(&with_kind(MediaKind::Generic)));

        assert!(KindFilter::All.allows(&with_kind(MediaKind::LocalAudio)));
    }

    #[test]
    fn kind_filter_generic_passes_neither_regardless_of_label() {
        use crate::vistora::services::MediaKind;

        // Structured-only filtering: a Generic ref passes neither
        // Movies nor Series, whatever legacy label it happens to
        // carry (including trimmed/upper-case spellings and labels
        // that named a bucket before this change).
        for label in [
            "movie", " MOVIE ", "series", "Series", "episode", "audio", "podcast", "",
        ] {
            let item = MediaRef {
                kind: MediaKind::Generic,
                ..media("x", "X", None, label, None, 0)
            };
            assert!(
                !KindFilter::Movies.allows(&item),
                "Generic + {label:?} must not pass Movies"
            );
            assert!(
                !KindFilter::Series.allows(&item),
                "Generic + {label:?} must not pass Series"
            );
            assert!(KindFilter::All.allows(&item), "{label:?}");
        }
    }

    #[test]
    fn kind_filter_applied_through_apply() {
        let items = shelf();
        let movies = CatalogFilters {
            kind: KindFilter::Movies,
            ..CatalogFilters::default()
        };
        let series = CatalogFilters {
            kind: KindFilter::Series,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&movies.apply(&items)), ["a", "c"]);
        assert_eq!(ids(&series.apply(&items)), ["b", "d"]);
    }

    #[test]
    fn year_from_is_inclusive_and_excludes_unknown_years() {
        let items = shelf();
        let filters = CatalogFilters {
            year_from: Some(2020),
            ..CatalogFilters::default()
        };
        // Both 2020 items survive (bound is inclusive); the year-less
        // "c" is excluded even though no upper bound is set.
        assert_eq!(ids(&filters.apply(&items)), ["b", "e"]);
    }

    #[test]
    fn year_to_is_inclusive_and_excludes_unknown_years() {
        let items = shelf();
        let filters = CatalogFilters {
            year_to: Some(2001),
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["a", "d"]);
    }

    #[test]
    fn year_range_combines_both_bounds() {
        let items = shelf();
        let filters = CatalogFilters {
            year_from: Some(2000),
            year_to: Some(2010),
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["a"]);
    }

    #[test]
    fn unknown_year_passes_when_no_bound_is_set() {
        let items = shelf();
        let applied = CatalogFilters::default().apply(&items);
        assert_eq!(ids(&applied), ["a", "b", "c", "d", "e"]);
    }

    #[test]
    fn min_quality_is_inclusive_and_excludes_unknown_quality() {
        let items = shelf();
        let filters = CatalogFilters {
            min_quality: Some(1080),
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["b", "e"]);
    }

    #[test]
    fn no_quality_floor_keeps_unknown_quality() {
        let items = shelf();
        let applied = CatalogFilters::default().apply(&items);
        assert!(ids(&applied).contains(&"c"));
    }

    #[test]
    fn min_seeds_zero_keeps_zero_seed_items() {
        let items = shelf();
        let applied = CatalogFilters::default().apply(&items);
        assert!(ids(&applied).contains(&"c"));
    }

    #[test]
    fn min_seeds_is_inclusive_and_drops_zero_seed_archive_hits() {
        let items = shelf();
        let filters = CatalogFilters {
            min_seeds: 10,
            ..CatalogFilters::default()
        };
        // "a" sits exactly on the floor and stays; "c" (0 seeds, as an
        // archive/local hit would carry) and "d" (5) drop.
        assert_eq!(ids(&filters.apply(&items)), ["a", "b", "e"]);
    }

    #[test]
    fn filters_combine() {
        let items = shelf();
        let filters = CatalogFilters {
            kind: KindFilter::Series,
            year_from: Some(2000),
            min_quality: Some(720),
            min_seeds: 10,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["b"]);
    }

    #[test]
    fn relevance_sort_preserves_input_order_after_filtering() {
        let items = shelf();
        let filters = CatalogFilters {
            min_seeds: 5,
            sort: SortOrder::Relevance,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["a", "b", "d", "e"]);
    }

    #[test]
    fn year_newest_sorts_descending_with_unknown_years_last() {
        let items = shelf();
        let filters = CatalogFilters {
            sort: SortOrder::YearNewest,
            ..CatalogFilters::default()
        };
        // The 2020 tie keeps input order (b before e); year-less "c" last.
        assert_eq!(ids(&filters.apply(&items)), ["b", "e", "a", "d", "c"]);
    }

    #[test]
    fn quality_highest_sorts_descending_with_unknown_quality_last() {
        let items = shelf();
        let filters = CatalogFilters {
            sort: SortOrder::QualityHighest,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["b", "e", "a", "d", "c"]);
    }

    #[test]
    fn seeds_highest_sorts_descending() {
        let items = shelf();
        let filters = CatalogFilters {
            sort: SortOrder::SeedsHighest,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["b", "e", "a", "d", "c"]);
    }

    #[test]
    fn title_asc_is_case_insensitive() {
        let items = shelf();
        let filters = CatalogFilters {
            sort: SortOrder::TitleAsc,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["b", "a", "c", "d", "e"]);
    }

    /// Every sort must leave equal keys in input order; feed all-equal
    /// keys and expect the input sequence back from each ordering.
    #[test]
    fn all_sorts_are_stable_on_ties() {
        let tied = vec![
            media("first", "Same", Some(2000), "movie", Some(720), 7),
            media("second", "same", Some(2000), "movie", Some(720), 7),
            media("third", "SAME", Some(2000), "movie", Some(720), 7),
        ];
        for sort in [
            SortOrder::Relevance,
            SortOrder::YearNewest,
            SortOrder::QualityHighest,
            SortOrder::SeedsHighest,
            SortOrder::TitleAsc,
        ] {
            let filters = CatalogFilters {
                sort,
                ..CatalogFilters::default()
            };
            assert_eq!(
                ids(&filters.apply(&tied)),
                ["first", "second", "third"],
                "{sort:?} must be stable"
            );
        }
    }

    #[test]
    fn stable_sort_keeps_tied_items_in_input_order_when_interleaved() {
        let items = vec![
            media("a", "A", None, "movie", None, 5),
            media("b", "B", None, "movie", None, 9),
            media("c", "C", None, "movie", None, 9),
            media("d", "D", None, "movie", None, 5),
        ];
        let filters = CatalogFilters {
            sort: SortOrder::SeedsHighest,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["b", "c", "a", "d"]);
    }

    #[test]
    fn active_filter_count_is_zero_by_default() {
        assert_eq!(CatalogFilters::default().active_filter_count(), 0);
    }

    #[test]
    fn active_filter_count_counts_each_restriction_once() {
        let base = CatalogFilters::default();
        let kind_only = CatalogFilters {
            kind: KindFilter::Movies,
            ..base.clone()
        };
        assert_eq!(kind_only.active_filter_count(), 1);
        let year_from_only = CatalogFilters {
            year_from: Some(2000),
            ..base.clone()
        };
        assert_eq!(year_from_only.active_filter_count(), 1);
        let year_to_only = CatalogFilters {
            year_to: Some(2010),
            ..base.clone()
        };
        assert_eq!(year_to_only.active_filter_count(), 1);
        let quality_only = CatalogFilters {
            min_quality: Some(720),
            ..base.clone()
        };
        assert_eq!(quality_only.active_filter_count(), 1);
        let seeds_only = CatalogFilters {
            min_seeds: 1,
            ..base.clone()
        };
        assert_eq!(seeds_only.active_filter_count(), 1);
        assert_eq!(
            CatalogFilters {
                kind: KindFilter::Series,
                year_from: Some(2000),
                year_to: Some(2010),
                min_quality: Some(720),
                min_seeds: 10,
                ..base.clone()
            }
            .active_filter_count(),
            5
        );
    }

    #[test]
    fn active_filter_count_ignores_sort_and_zero_seed_floor() {
        let filters = CatalogFilters {
            sort: SortOrder::TitleAsc,
            min_seeds: 0,
            ..CatalogFilters::default()
        };
        assert_eq!(filters.active_filter_count(), 0);
    }

    // ---- Issue #20: search-within query, year/seed presets ----

    use super::{SeedPreset, YearPreset};

    fn with_query(query: &str) -> CatalogFilters {
        CatalogFilters {
            query: query.to_string(),
            ..CatalogFilters::default()
        }
    }

    #[test]
    fn default_query_is_empty() {
        assert_eq!(CatalogFilters::default().query, "");
    }

    #[test]
    fn query_matches_title_case_insensitive_substring() {
        let items = shelf();
        // "Bravo" (b item is "alpha"; a is "Bravo"), case + substring.
        assert_eq!(ids(&with_query("BRAV").apply(&items)), ["a"]);
        assert_eq!(ids(&with_query("alp").apply(&items)), ["b"]);
        assert_eq!(ids(&with_query("Alpha").apply(&items)), ["b"]);
        assert_eq!(
            ids(&with_query("zzz-no-match").apply(&items)),
            [] as [&str; 0]
        );
    }

    #[test]
    fn query_is_trimmed_and_empty_or_whitespace_passes_all() {
        let items = shelf();
        assert_eq!(
            ids(&with_query("").apply(&items)),
            ["a", "b", "c", "d", "e"]
        );
        assert_eq!(
            ids(&with_query("   ").apply(&items)),
            ["a", "b", "c", "d", "e"]
        );
        assert_eq!(ids(&with_query("  bravo  ").apply(&items)), ["a"]);
    }

    #[test]
    fn query_matches_title_only_not_overview() {
        let mut item = media("x", "Plain Title", None, "movie", None, 0);
        item.overview = "contains needleword".to_string();
        let items = vec![item];
        assert_eq!(
            ids(&with_query("needleword").apply(&items)),
            [] as [&str; 0]
        );
        assert_eq!(ids(&with_query("plain").apply(&items)), ["x"]);
    }

    #[test]
    fn query_combines_with_other_filters() {
        let items = shelf();
        let filters = CatalogFilters {
            kind: KindFilter::Movies,
            query: "char".to_string(),
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&filters.apply(&items)), ["c"]);
    }

    #[test]
    fn query_counts_in_active_filter_count_only_when_nonblank() {
        assert_eq!(with_query("bravo").active_filter_count(), 1);
        assert_eq!(with_query("   ").active_filter_count(), 0);
        assert_eq!(with_query("").active_filter_count(), 0);
    }

    #[test]
    fn year_preset_bounds_and_cycle() {
        assert_eq!(YearPreset::Any.bounds(), (None, None));
        assert_eq!(YearPreset::Decade2020s.bounds(), (Some(2020), Some(2029)));
        assert_eq!(YearPreset::Decade2010s.bounds(), (Some(2010), Some(2019)));
        assert_eq!(YearPreset::Pre2010.bounds(), (None, Some(2009)));
        assert_eq!(YearPreset::Any.next(), YearPreset::Decade2020s);
        assert_eq!(YearPreset::Decade2020s.next(), YearPreset::Decade2010s);
        assert_eq!(YearPreset::Decade2010s.next(), YearPreset::Pre2010);
        assert_eq!(YearPreset::Pre2010.next(), YearPreset::Any);
        assert_eq!(YearPreset::Any.label(), "Any");
        assert_eq!(YearPreset::Decade2020s.label(), "2020s");
        assert_eq!(YearPreset::Decade2010s.label(), "2010s");
        assert_eq!(YearPreset::Pre2010.label(), "pre-2010");
    }

    #[test]
    fn year_preset_apply_and_from_filters_roundtrip() {
        for preset in [
            YearPreset::Any,
            YearPreset::Decade2020s,
            YearPreset::Decade2010s,
            YearPreset::Pre2010,
        ] {
            let mut filters = CatalogFilters::default();
            preset.apply_to(&mut filters);
            assert_eq!(filters.year_from, preset.bounds().0, "{preset:?}");
            assert_eq!(filters.year_to, preset.bounds().1, "{preset:?}");
            assert_eq!(YearPreset::from_filters(&filters), Some(preset));
        }
        // Bounds no preset owns are "custom": from_filters is None.
        assert_eq!(
            YearPreset::from_filters(&CatalogFilters {
                year_from: Some(2000),
                ..CatalogFilters::default()
            }),
            None
        );
    }

    #[test]
    fn year_preset_filters_boundaries_and_excludes_unknown_years() {
        let items = vec![
            media("y2019", "T", Some(2019), "movie", None, 0),
            media("y2020", "T", Some(2020), "movie", None, 0),
            media("y2029", "T", Some(2029), "movie", None, 0),
            media("y2030", "T", Some(2030), "movie", None, 0),
            media("y2009", "T", Some(2009), "movie", None, 0),
            media("y2010", "T", Some(2010), "movie", None, 0),
            media("y2019b", "T", Some(2019), "movie", None, 0),
            media("yunk", "T", None, "movie", None, 0),
        ];
        let apply_preset = |preset: YearPreset| {
            let mut filters = CatalogFilters::default();
            preset.apply_to(&mut filters);
            filters
                .apply(&items)
                .iter()
                .map(|item| item.id.clone())
                .collect::<Vec<String>>()
        };
        assert_eq!(apply_preset(YearPreset::Decade2020s), ["y2020", "y2029"]);
        assert_eq!(
            apply_preset(YearPreset::Decade2010s),
            ["y2019", "y2010", "y2019b"]
        );
        // pre-2010 sets an upper bound, so unknown years still excluded.
        assert_eq!(apply_preset(YearPreset::Pre2010), ["y2009"]);
        assert_eq!(apply_preset(YearPreset::Any).len(), items.len());
    }

    #[test]
    fn seed_preset_values_cycle_and_roundtrip() {
        assert_eq!(SeedPreset::Any.min_seeds(), 0);
        assert_eq!(SeedPreset::AtLeast10.min_seeds(), 10);
        assert_eq!(SeedPreset::AtLeast100.min_seeds(), 100);
        assert_eq!(SeedPreset::Any.next(), SeedPreset::AtLeast10);
        assert_eq!(SeedPreset::AtLeast10.next(), SeedPreset::AtLeast100);
        assert_eq!(SeedPreset::AtLeast100.next(), SeedPreset::Any);
        assert_eq!(SeedPreset::Any.label(), "Any");
        assert_eq!(SeedPreset::AtLeast10.label(), "10+");
        assert_eq!(SeedPreset::AtLeast100.label(), "100+");
        for preset in [
            SeedPreset::Any,
            SeedPreset::AtLeast10,
            SeedPreset::AtLeast100,
        ] {
            let mut filters = CatalogFilters::default();
            preset.apply_to(&mut filters);
            assert_eq!(filters.min_seeds, preset.min_seeds(), "{preset:?}");
            assert_eq!(SeedPreset::from_filters(&filters), Some(preset));
        }
        assert_eq!(
            SeedPreset::from_filters(&CatalogFilters {
                min_seeds: 5,
                ..CatalogFilters::default()
            }),
            None
        );
    }

    // ---- Issue #37: source tabs + paged accumulation ----

    use super::{ExploreSource, PagedCatalog};
    use crate::vistora::services::{ExternalIds, MediaKind};

    fn tmdb_media(kind: MediaKind, tmdb_id: &str, title: &str) -> MediaRef {
        MediaRef {
            kind,
            external_ids: ExternalIds {
                tmdb: Some(tmdb_id.to_string()),
                ..ExternalIds::default()
            },
            ..media(&format!("tmdb-x-{tmdb_id}"), title, Some(2020), "", None, 0)
        }
    }

    #[test]
    fn explore_source_defaults_to_library_and_maps_kind_to_tmdb_types() {
        assert_eq!(ExploreSource::default(), ExploreSource::Library);
        assert_eq!(ExploreSource::Library.label(), "Library");
        assert_eq!(ExploreSource::Trending.label(), "Trending");
        assert_eq!(ExploreSource::Popular.label(), "Popular");
        assert!(!ExploreSource::Library.is_remote());
        assert!(ExploreSource::Trending.is_remote());
        assert!(ExploreSource::Popular.is_remote());
        // Kind filter maps to TMDB media_type(s); Library fetches nothing.
        assert_eq!(
            ExploreSource::Library
                .tmdb_media_types(KindFilter::All)
                .len(),
            0
        );
        assert_eq!(
            ExploreSource::Trending.tmdb_media_types(KindFilter::All),
            ["movie", "tv"]
        );
        assert_eq!(
            ExploreSource::Popular.tmdb_media_types(KindFilter::Movies),
            ["movie"]
        );
        assert_eq!(
            ExploreSource::Trending.tmdb_media_types(KindFilter::Series),
            ["tv"]
        );
    }

    #[test]
    fn paged_catalog_appends_and_dedups_by_tmdb_id() {
        let mut catalog = PagedCatalog::new();
        let added = catalog.append_page(
            1,
            3,
            vec![
                tmdb_media(MediaKind::Movie, "42", "Film"),
                tmdb_media(MediaKind::Series, "42", "Show"),
            ],
        );
        assert_eq!(added, 2);
        // Same TMDB id+kind in a later page is a dup even with a
        // different MediaRef.id; same numeric id as the other kind is not.
        let added = catalog.append_page(
            2,
            3,
            vec![
                tmdb_media(MediaKind::Movie, "42", "Film (dup)"),
                tmdb_media(MediaKind::Movie, "43", "Sequel"),
            ],
        );
        assert_eq!(added, 1);
        assert_eq!(catalog.items().len(), 3);
        assert_eq!(catalog.page(), 2);
        assert_eq!(catalog.total_pages(), Some(3));
        assert!(catalog.has_next());
        assert_eq!(catalog.next_page(), Some(3));
    }

    #[test]
    fn paged_catalog_generic_tmdb_dedups_across_labels_and_differs_from_movie() {
        // Generic refs key on the structured kind alone: `kind_label_for`
        // yields "" for Generic, so the legacy label never enters the
        // effective id.
        let mut generic_movie_label = tmdb_media(MediaKind::Generic, "42", "Film");
        generic_movie_label.kind_label = "movie".to_string();
        let mut generic_series_label = tmdb_media(MediaKind::Generic, "42", "Film (dup)");
        generic_series_label.kind_label = "series".to_string();
        let movie = tmdb_media(MediaKind::Movie, "42", "Film");

        assert_eq!(super::effective_id(&generic_movie_label), "tmdb::42");
        assert_eq!(super::effective_id(&generic_series_label), "tmdb::42");
        assert_eq!(super::effective_id(&movie), "tmdb:movie:42");

        let mut catalog = PagedCatalog::new();
        assert_eq!(catalog.append_page(1, 2, vec![generic_movie_label]), 1);
        // Same Generic TMDB id under a different label is a dup...
        assert_eq!(catalog.append_page(2, 2, vec![generic_series_label]), 0);
        // ...but Movie TMDB 42 is a distinct effective id.
        let added = catalog.append_page(2, 2, vec![tmdb_media(MediaKind::Movie, "42", "Film")]);
        assert_eq!(added, 1);
        assert_eq!(catalog.items().len(), 2);
    }

    #[test]
    fn paged_catalog_dedups_by_id_without_tmdb() {
        let mut catalog = PagedCatalog::new();
        catalog.append_page(1, 1, vec![media("a", "A", None, "movie", None, 0)]);
        let added = catalog.append_page(
            1,
            1,
            vec![
                media("a", "A dup", None, "movie", None, 0),
                media("b", "B", None, "movie", None, 0),
            ],
        );
        assert_eq!(added, 1);
        assert_eq!(ids(catalog.items()), ["a", "b"]);
    }

    #[test]
    fn paged_catalog_last_page_detection_and_empty_page_stops() {
        let mut catalog = PagedCatalog::new();
        assert!(!catalog.has_next());
        assert_eq!(catalog.next_page(), None);
        catalog.append_page(2, 2, vec![media("a", "A", None, "movie", None, 0)]);
        assert!(!catalog.has_next(), "page == total_pages is the last page");
        assert_eq!(catalog.next_page(), None);

        // An empty page exhausts the list even if total_pages says more
        // (guards against fetching forever past the real end).
        let mut catalog = PagedCatalog::new();
        catalog.append_page(1, 5, vec![media("a", "A", None, "movie", None, 0)]);
        assert!(catalog.has_next());
        catalog.append_page(2, 5, Vec::new());
        assert!(!catalog.has_next(), "empty page must stop pagination");
    }

    #[test]
    fn paged_catalog_reset_clears_items_and_page() {
        let mut catalog = PagedCatalog::new();
        catalog.append_page(1, 2, vec![media("a", "A", None, "movie", None, 0)]);
        catalog.reset();
        assert!(catalog.is_empty());
        assert_eq!(catalog.page(), 0);
        assert_eq!(catalog.total_pages(), None);
        assert!(!catalog.has_next());
    }

    #[test]
    fn seed_floor_semantics_unknown_zero_seeds_excluded_by_positive_floor() {
        // `seeds` is non-optional: unknown (local/archive hits) sits at 0.
        // Preserved semantics: any positive floor excludes 0-seed items;
        // floor 0 keeps everything. >=100 keeps exactly-100, drops 99 and 0.
        let items = vec![
            media("zero", "T", None, "movie", None, 0),
            media("n99", "T", None, "movie", None, 99),
            media("n100", "T", None, "movie", None, 100),
            media("n250", "T", None, "movie", None, 250),
        ];
        let mut filters = CatalogFilters::default();
        SeedPreset::AtLeast100.apply_to(&mut filters);
        assert_eq!(ids(&filters.apply(&items)), ["n100", "n250"]);
        SeedPreset::AtLeast10.apply_to(&mut filters);
        assert_eq!(ids(&filters.apply(&items)), ["n99", "n100", "n250"]);
        SeedPreset::Any.apply_to(&mut filters);
        assert_eq!(ids(&filters.apply(&items)), ["zero", "n99", "n100", "n250"]);
    }

    // ---- Issue #61: genre/rating/watched/missing/local/available ----

    use super::{
        available_genres, cycle_genre_selection, media_is_missing_artwork,
        media_is_missing_metadata, media_is_watched, media_watched_keys, remove_filter_preset,
        sanitize_filter_preset_name, sanitize_filter_presets, upsert_filter_preset, FilterPreset,
        RatingPreset, WatchedStatus, MAX_FILTER_PRESETS, MAX_FILTER_PRESET_NAME_CHARS,
    };
    use std::collections::HashSet;

    fn rich(id: &str, title: &str) -> MediaRef {
        let mut item = media(id, title, Some(2020), "movie", None, 0);
        item.overview = "A synopsis.".to_string();
        item.rating = Some(8.0);
        item.genres = vec!["Drama".to_string()];
        item
    }

    #[test]
    fn issue61_new_filter_fields_default_unconstrained() {
        let filters = CatalogFilters::default();
        assert_eq!(filters.genres, [] as [String; 0]);
        assert_eq!(filters.min_rating, None);
        assert_eq!(filters.watched, WatchedStatus::Any);
        assert!(!filters.missing_metadata_only);
        assert!(!filters.missing_artwork_only);
        assert!(!filters.local_only);
        assert!(!filters.available_only);
        assert_eq!(WatchedStatus::default(), WatchedStatus::Any);
        assert_eq!(RatingPreset::default(), RatingPreset::Any);
    }

    #[test]
    fn issue61_genre_any_of_and_unknown_genre_excluded_when_selected() {
        let mut comedy = rich("c", "Funny");
        comedy.genres = vec!["Comedy".to_string()];
        let mut none = rich("n", "Genreless");
        none.genres = Vec::new();
        let items = vec![rich("d", "Serious"), comedy, none];
        let drama = CatalogFilters {
            genres: vec!["drama".to_string()],
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&drama.apply(&items)), ["d"]);
        let either = CatalogFilters {
            genres: vec![" Comedy ".to_string(), "Horror".to_string()],
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&either.apply(&items)), ["c"]);
        // Empty selection = no constraint (genre-less items pass again).
        assert_eq!(
            ids(&CatalogFilters::default().apply(&items)),
            ["d", "c", "n"]
        );
        // Blank-only selections restrict nothing.
        let blank = CatalogFilters {
            genres: vec!["  ".to_string()],
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&blank.apply(&items)), ["d", "c", "n"]);
    }

    #[test]
    fn issue61_min_rating_inclusive_and_excludes_unknown_rating() {
        let mut low = rich("low", "Low");
        low.rating = Some(6.99);
        let mut edge = rich("edge", "Edge");
        edge.rating = Some(7.0);
        let mut unknown = rich("unk", "Unknown");
        unknown.rating = None;
        let items = vec![low, edge, unknown, rich("high", "High")];
        for floor in [None, Some(0.0)] {
            let filters = CatalogFilters {
                min_rating: floor,
                ..CatalogFilters::default()
            };
            assert_eq!(
                ids(&filters.apply(&items)),
                ["low", "edge", "unk", "high"],
                "floor {floor:?} must not constrain"
            );
        }
        let bounded = CatalogFilters {
            min_rating: Some(7.0),
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&bounded.apply(&items)), ["edge", "high"]);
    }

    #[test]
    fn issue61_rating_preset_cycle_and_roundtrip() {
        assert_eq!(RatingPreset::Any.min_rating(), None);
        assert_eq!(RatingPreset::AtLeast7.min_rating(), Some(7.0));
        assert_eq!(RatingPreset::AtLeast8.min_rating(), Some(8.0));
        assert_eq!(RatingPreset::Any.next(), RatingPreset::AtLeast7);
        assert_eq!(RatingPreset::AtLeast7.next(), RatingPreset::AtLeast8);
        assert_eq!(RatingPreset::AtLeast8.next(), RatingPreset::Any);
        assert_eq!(RatingPreset::Any.label(), "Any");
        assert_eq!(RatingPreset::AtLeast7.label(), "7+");
        assert_eq!(RatingPreset::AtLeast8.label(), "8+");
        for preset in [
            RatingPreset::Any,
            RatingPreset::AtLeast7,
            RatingPreset::AtLeast8,
        ] {
            let mut filters = CatalogFilters::default();
            preset.apply_to(&mut filters);
            assert_eq!(filters.min_rating, preset.min_rating(), "{preset:?}");
            assert_eq!(RatingPreset::from_filters(&filters), Some(preset));
        }
        assert_eq!(
            RatingPreset::from_filters(&CatalogFilters {
                min_rating: Some(5.0),
                ..CatalogFilters::default()
            }),
            None
        );
    }

    #[test]
    fn issue78_watched_title_key_ignores_release_junk_but_keeps_bare_years() {
        // Raw-stem and clean spellings key identically (#78).
        assert_eq!(
            super::watched_key_title("Sintel.2010.1080p.BluRay.x264"),
            super::watched_key_title("Sintel")
        );
        assert_eq!(super::watched_key_title("Sintel"), "title:sintel");
        // Bare-year titles fall back to plain normalization.
        assert_eq!(super::watched_key_title("1917"), "title:1917");
    }

    #[test]
    fn issue61_watched_status_uses_caller_supplied_keys() {
        let items = vec![rich("a", "Sintel!"), rich("b", "Other Film")];
        let watched: HashSet<String> = [super::watched_key_title("sintel")].into_iter().collect();
        let only_watched = CatalogFilters {
            watched: WatchedStatus::Watched,
            ..CatalogFilters::default()
        };
        assert_eq!(
            ids(&only_watched.apply_with_watched(&items, &watched)),
            ["a"]
        );
        let unwatched = CatalogFilters {
            watched: WatchedStatus::Unwatched,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&unwatched.apply_with_watched(&items, &watched)), ["b"]);
        // Unknown watched-key = unwatched: an empty set makes Watched
        // match nothing and Unwatched match everything.
        let empty: HashSet<String> = HashSet::new();
        assert_eq!(
            only_watched.apply_with_watched(&items, &empty),
            [] as [MediaRef; 0]
        );
        assert_eq!(
            ids(&unwatched.apply_with_watched(&items, &empty)),
            ["a", "b"]
        );
        assert_eq!(WatchedStatus::Any.next(), WatchedStatus::Watched);
        assert_eq!(WatchedStatus::Watched.next(), WatchedStatus::Unwatched);
        assert_eq!(WatchedStatus::Unwatched.next(), WatchedStatus::Any);
        assert_eq!(WatchedStatus::Watched.label(), "Watched");
        assert_eq!(WatchedStatus::Unwatched.label(), "Unwatched");
        assert_eq!(WatchedStatus::Any.label(), "Any");
    }

    #[test]
    fn issue61_watched_keys_cover_tmdb_bucket_and_normalized_title() {
        use crate::vistora::services::{ExternalIds, MediaKind};
        let mut tmdb_item = rich("x", "Completely Different Title");
        tmdb_item.kind = MediaKind::Series;
        tmdb_item.external_ids = ExternalIds {
            tmdb: Some("1399".to_string()),
            ..ExternalIds::default()
        };
        let keys = media_watched_keys(&tmdb_item);
        assert!(keys.contains(&super::watched_key_tmdb("series", "1399")));
        assert!(keys.contains(&super::watched_key_title("Completely Different Title")));
        // Same numeric tmdb id under the movie bucket is a different key.
        let movie_bucket: HashSet<String> = [super::watched_key_tmdb("movie", "1399")]
            .into_iter()
            .collect();
        assert!(!media_is_watched(&tmdb_item, &movie_bucket));
        let series_bucket: HashSet<String> = [super::watched_key_tmdb("series", " 1399 ")]
            .into_iter()
            .collect();
        assert!(media_is_watched(&tmdb_item, &series_bucket));
        // Blank normalized titles contribute no title key.
        let blank = rich("blank", "!!!");
        assert!(media_watched_keys(&blank)
            .iter()
            .all(|key| key != &super::watched_key_title("!!!")));
    }

    #[test]
    fn issue61_generic_kind_with_series_label_has_no_tmdb_watched_key() {
        use crate::vistora::services::{ExternalIds, MediaKind};

        // Structured-only bucketing: Generic has no TMDB bucket, even
        // when its legacy label names one (here `series`).
        let mut generic = rich("g", "Some Title");
        generic.kind = MediaKind::Generic;
        generic.kind_label = "series".to_string();
        generic.external_ids = ExternalIds {
            tmdb: Some("1399".to_string()),
            ..ExternalIds::default()
        };
        let keys = media_watched_keys(&generic);
        assert_eq!(
            keys,
            [super::watched_key_title("Some Title")],
            "Generic refs key on title only, never on a TMDB bucket"
        );
        let series_bucket: HashSet<String> = [super::watched_key_tmdb("series", "1399")]
            .into_iter()
            .collect();
        assert!(!media_is_watched(&generic, &series_bucket));
    }

    #[test]
    fn issue61_missing_metadata_predicate_is_exact() {
        // Title present, everything else unknown -> missing.
        let bare = media("bare", "Bare Title", None, "movie", None, 0);
        assert!(media_is_missing_metadata(&bare));
        // Any one known facet makes it not missing.
        let mut with_overview = bare.clone();
        with_overview.overview = "Words.".to_string();
        assert!(!media_is_missing_metadata(&with_overview));
        let mut with_genre = bare.clone();
        with_genre.genres = vec!["Drama".to_string()];
        assert!(!media_is_missing_metadata(&with_genre));
        let mut blank_genre = bare.clone();
        blank_genre.genres = vec!["  ".to_string()];
        assert!(media_is_missing_metadata(&blank_genre));
        let mut with_rating = bare.clone();
        with_rating.rating = Some(5.0);
        assert!(!media_is_missing_metadata(&with_rating));
        let mut with_year = bare.clone();
        with_year.year = Some(2001);
        assert!(!media_is_missing_metadata(&with_year));
        // No title at all: not "title present but missing metadata".
        let titleless = media("t", "   ", None, "movie", None, 0);
        assert!(!media_is_missing_metadata(&titleless));

        let items = vec![bare, rich("full", "Full")];
        let only_missing = CatalogFilters {
            missing_metadata_only: true,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&only_missing.apply(&items)), ["bare"]);
        assert_eq!(
            ids(&CatalogFilters::default().apply(&items)),
            ["bare", "full"]
        );
    }

    #[test]
    fn issue61_missing_artwork_predicate_and_filter() {
        use std::path::PathBuf;
        let neither = rich("neither", "No Art");
        let mut poster_only = rich("poster", "Poster");
        poster_only.poster_path = Some(PathBuf::from("p.jpg"));
        let mut backdrop_only = rich("backdrop", "Backdrop");
        backdrop_only.backdrop_path = Some(PathBuf::from("b.jpg"));
        assert!(media_is_missing_artwork(&neither));
        assert!(!media_is_missing_artwork(&poster_only));
        assert!(!media_is_missing_artwork(&backdrop_only));
        let items = vec![neither, poster_only, backdrop_only];
        let only_missing = CatalogFilters {
            missing_artwork_only: true,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&only_missing.apply(&items)), ["neither"]);
    }

    #[test]
    fn issue61_local_only_and_available_only() {
        let mut local = rich("local", "Local");
        local.source_label = "Local Library".to_string();
        let mut local_gone = local.clone();
        local_gone.id = "gone".to_string();
        local_gone.available = false;
        let mut catalog = rich("cat", "Catalog");
        catalog.source_label = "Catalog".to_string();
        let items = vec![local.clone(), local_gone, catalog];
        let local_only = CatalogFilters {
            local_only: true,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&local_only.apply(&items)), ["local", "gone"]);
        let available_only = CatalogFilters {
            available_only: true,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&available_only.apply(&items)), ["local", "cat"]);
        let both = CatalogFilters {
            local_only: true,
            available_only: true,
            ..CatalogFilters::default()
        };
        assert_eq!(ids(&both.apply(&items)), ["local"]);
        // Padded source label still counts as local (trimmed compare).
        let mut padded = rich("padded", "Padded");
        padded.source_label = " Local Library ".to_string();
        assert_eq!(
            CatalogFilters {
                local_only: true,
                ..CatalogFilters::default()
            }
            .apply(&[padded])
            .len(),
            1
        );
    }

    #[test]
    fn issue61_active_filter_count_counts_each_new_criterion_once() {
        let base = CatalogFilters::default();
        for filters in [
            CatalogFilters {
                genres: vec!["Drama".to_string()],
                ..base.clone()
            },
            CatalogFilters {
                min_rating: Some(7.0),
                ..base.clone()
            },
            CatalogFilters {
                watched: WatchedStatus::Watched,
                ..base.clone()
            },
            CatalogFilters {
                missing_metadata_only: true,
                ..base.clone()
            },
            CatalogFilters {
                missing_artwork_only: true,
                ..base.clone()
            },
            CatalogFilters {
                local_only: true,
                ..base.clone()
            },
            CatalogFilters {
                available_only: true,
                ..base.clone()
            },
        ] {
            assert_eq!(filters.active_filter_count(), 1, "{filters:?}");
        }
        // Blank genres / zero rating / Any watched count nothing.
        assert_eq!(
            CatalogFilters {
                genres: vec![" ".to_string()],
                min_rating: Some(0.0),
                ..base
            }
            .active_filter_count(),
            0
        );
    }

    #[test]
    fn issue61_available_genres_and_cycle_selection() {
        let mut a = rich("a", "A");
        a.genres = vec![" Drama ".to_string(), "comedy".to_string()];
        let mut b = rich("b", "B");
        b.genres = vec!["drama".to_string(), String::new(), "Horror".to_string()];
        let items = vec![a, b, rich("c", "C")];
        // Deterministic: trimmed, case-insensitively distinct (first
        // casing wins), sorted case-insensitively.
        assert_eq!(available_genres(&items), ["comedy", "Drama", "Horror"]);
        let available = available_genres(&items);
        assert_eq!(cycle_genre_selection(&[], &available), ["comedy"]);
        assert_eq!(
            cycle_genre_selection(&["comedy".to_string()], &available),
            ["Drama"]
        );
        assert_eq!(
            cycle_genre_selection(&["Horror".to_string()], &available),
            [] as [String; 0]
        );
        // Custom/multi or unavailable selections restart at Any (empty).
        assert_eq!(
            cycle_genre_selection(&["Nope".to_string()], &available),
            [] as [String; 0]
        );
        assert_eq!(
            cycle_genre_selection(&["Comedy".to_string(), "Drama".to_string()], &available),
            [] as [String; 0]
        );
        assert_eq!(cycle_genre_selection(&[], &[]), [] as [String; 0]);
    }

    #[test]
    fn issue61_preset_name_sanitizer_trims_truncates_and_rejects_blank() {
        assert_eq!(
            sanitize_filter_preset_name("  Cozy Nights  ").as_deref(),
            Some("Cozy Nights")
        );
        assert_eq!(sanitize_filter_preset_name("   "), None);
        assert_eq!(sanitize_filter_preset_name(""), None);
        let long = "é".repeat(50);
        let sanitized = sanitize_filter_preset_name(&long).expect("name");
        assert_eq!(sanitized.chars().count(), MAX_FILTER_PRESET_NAME_CHARS);
    }

    #[test]
    fn issue61_preset_upsert_remove_bounds_and_dedup() {
        let drama = CatalogFilters {
            genres: vec!["Drama".to_string()],
            ..CatalogFilters::default()
        };
        let mut presets: Vec<FilterPreset> = Vec::new();
        assert!(upsert_filter_preset(&mut presets, "Weekend", drama.clone()));
        assert_eq!(presets.len(), 1);
        assert_eq!(presets[0].name, "Weekend");
        // Re-saving the identical front preset changes nothing.
        assert!(!upsert_filter_preset(
            &mut presets,
            "Weekend",
            drama.clone()
        ));
        // Case-insensitive replace: latest casing wins, moves to front.
        let rated = CatalogFilters {
            min_rating: Some(8.0),
            ..CatalogFilters::default()
        };
        assert!(upsert_filter_preset(&mut presets, "weekend", rated.clone()));
        assert_eq!(presets.len(), 1);
        assert_eq!(presets[0].name, "weekend");
        assert_eq!(presets[0].filters.min_rating, Some(8.0));
        // Blank names are rejected without touching the list.
        assert!(!upsert_filter_preset(&mut presets, "  ", drama.clone()));
        assert_eq!(presets.len(), 1);
        // Bounded to MAX_FILTER_PRESETS most recent.
        for i in 0..15 {
            assert!(upsert_filter_preset(
                &mut presets,
                &format!("p{i}"),
                CatalogFilters::default()
            ));
        }
        assert_eq!(presets.len(), MAX_FILTER_PRESETS);
        assert_eq!(presets[0].name, "p14");
        // Remove is case-insensitive; absent names change nothing.
        assert!(remove_filter_preset(&mut presets, "P14"));
        assert!(!remove_filter_preset(&mut presets, "no-such"));
        assert_eq!(presets.len(), MAX_FILTER_PRESETS - 1);
    }

    #[test]
    fn issue61_sanitize_presets_dedups_bounds_and_normalizes() {
        let mut raw: Vec<FilterPreset> = vec![
            FilterPreset {
                name: "  First ".to_string(),
                filters: CatalogFilters {
                    min_rating: Some(99.0),
                    ..CatalogFilters::default()
                },
            },
            FilterPreset {
                name: "first".to_string(),
                filters: CatalogFilters::default(),
            },
            FilterPreset {
                name: "  ".to_string(),
                filters: CatalogFilters::default(),
            },
        ];
        for i in 0..15 {
            raw.push(FilterPreset {
                name: format!("p{i}"),
                filters: CatalogFilters::default(),
            });
        }
        let sanitized = sanitize_filter_presets(&raw);
        assert_eq!(sanitized.len(), MAX_FILTER_PRESETS);
        assert_eq!(sanitized[0].name, "First");
        assert_eq!(sanitized[0].filters.min_rating, Some(10.0));
        assert!(!sanitized
            .iter()
            .any(|preset| preset.name.contains("first") && preset.name != "First"));
    }

    #[test]
    fn issue61_filters_json_roundtrip_and_legacy_defaults() {
        let populated = CatalogFilters {
            kind: KindFilter::Series,
            year_from: Some(2010),
            year_to: Some(2019),
            min_quality: Some(720),
            min_seeds: 10,
            min_rating: Some(7.5),
            genres: vec!["Drama".to_string(), "Sci-Fi".to_string()],
            watched: WatchedStatus::Unwatched,
            missing_metadata_only: true,
            missing_artwork_only: true,
            local_only: true,
            available_only: true,
            query: "dark".to_string(),
            sort: SortOrder::TitleAsc,
        };
        let loaded = CatalogFilters::from_json_value(&populated.to_json_value());
        assert_eq!(loaded, populated.normalized());
        // Legacy object without the keys (and non-objects) -> default.
        assert_eq!(
            CatalogFilters::from_json_value(&serde_json::json!({})),
            CatalogFilters::default()
        );
        for value in [
            serde_json::json!([]),
            serde_json::json!("x"),
            serde_json::json!(null),
        ] {
            assert_eq!(
                CatalogFilters::from_json_value(&value),
                CatalogFilters::default(),
                "{value}"
            );
        }
    }

    #[test]
    fn issue61_filters_json_garbage_falls_back_per_field() {
        let loaded = CatalogFilters::from_json_value(&serde_json::json!({
            "kind": "banana",
            "year_from": "2010",
            "year_to": 2019,
            "min_quality": "720",
            "min_seeds": -5,
            "min_rating": "high",
            "genres": [" Drama ", 42, "", "drama", null],
            "watched": "banana",
            "missing_metadata_only": "yes",
            "sort": "banana",
            "query": 42,
        }));
        assert_eq!(loaded.kind, KindFilter::All);
        assert_eq!(loaded.year_from, None);
        assert_eq!(loaded.year_to, Some(2019));
        assert_eq!(loaded.min_quality, None);
        assert_eq!(loaded.min_seeds, 0);
        assert_eq!(loaded.min_rating, None);
        assert_eq!(loaded.genres, ["Drama"]);
        assert_eq!(loaded.watched, WatchedStatus::Any);
        assert!(!loaded.missing_metadata_only);
        assert_eq!(loaded.sort, SortOrder::Relevance);
        assert_eq!(loaded.query, "");
        // Out-of-range rating clamps to the 10.0 ceiling; <=0 is none.
        for (input, expected) in [
            (serde_json::json!(99.0), Some(10.0)),
            (serde_json::json!(0.0), None),
            (serde_json::json!(-3.0), None),
            (serde_json::json!(7.25), Some(7.25)),
        ] {
            let filters =
                CatalogFilters::from_json_value(&serde_json::json!({ "min_rating": input }));
            assert_eq!(filters.min_rating, expected, "{input}");
        }
        // Normalized form sanitizes in-memory garbage the same way.
        let garbage = CatalogFilters {
            min_rating: Some(f64::NAN),
            min_seeds: -1,
            genres: vec![" Drama ".to_string(), String::new(), "drama".to_string()],
            ..CatalogFilters::default()
        };
        let normalized = garbage.normalized();
        assert_eq!(normalized.min_rating, None);
        assert_eq!(normalized.min_seeds, 0);
        assert_eq!(normalized.genres, ["Drama"]);
    }

    #[test]
    fn issue61_presets_json_roundtrip_and_garbage_entries_skipped() {
        let presets = vec![
            FilterPreset {
                name: "Weekend".to_string(),
                filters: CatalogFilters {
                    genres: vec!["Comedy".to_string()],
                    ..CatalogFilters::default()
                },
            },
            FilterPreset {
                name: "Highly rated".to_string(),
                filters: CatalogFilters {
                    min_rating: Some(8.0),
                    watched: WatchedStatus::Watched,
                    ..CatalogFilters::default()
                },
            },
        ];
        let value = super::filter_presets_to_json_value(&presets);
        assert_eq!(super::filter_presets_from_json_value(&value), presets);
        // Non-array -> empty; bad entries skipped, strangers bounded.
        assert_eq!(
            super::filter_presets_from_json_value(&serde_json::json!({})),
            [] as [FilterPreset; 0]
        );
        let mixed = serde_json::json!([
            {"name": "Ok", "filters": {"min_rating": 7.0}},
            {"filters": {}},
            {"name": "  ", "filters": {}},
            "nope",
            {"name": "Second", "filters": "garbage"},
        ]);
        let loaded = super::filter_presets_from_json_value(&mixed);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].name, "Ok");
        assert_eq!(loaded[1].name, "Second");
        assert_eq!(loaded[1].filters, CatalogFilters::default());
    }
}
