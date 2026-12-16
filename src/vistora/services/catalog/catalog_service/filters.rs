use std::collections::HashSet;

use serde_json::{Value, json};

use super::super::super::decode_string_array;
use super::super::super::{MediaKind, MediaRef};
use super::genres::sanitize_genres;
use super::watched::{media_is_missing_artwork, media_is_missing_metadata, media_is_watched};

/// Which kinds a page shows (matched on the structured
/// [`MediaRef::kind`] only; see [`KindFilter::allows`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum KindFilter {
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
    /// Matched on the structured [`MediaRef::kind`] only. Movies =
    /// [`MediaKind::Movie`] / [`MediaKind::LocalVideo`] /
    /// [`MediaKind::ExternalRef`]; Series = [`MediaKind::Series`] /
    /// [`MediaKind::Season`] / [`MediaKind::Episode`] (episode/season
    /// refs were labelled `series` before the enum). Other kinds
    /// (`Generic`, `LocalAudio`) pass only [`KindFilter::All`].
    #[must_use]
    pub const fn allows(self, media: &MediaRef) -> bool {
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
pub(crate) enum SortOrder {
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
pub(crate) enum YearPreset {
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
pub(crate) enum SeedPreset {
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
pub(crate) enum WatchedStatus {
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
pub(crate) enum RatingPreset {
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
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent filter toggles (missing-metadata/artwork, local-only, available-only)"
)]
pub(crate) struct CatalogFilters {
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
pub(crate) fn sanitize_min_rating(min_rating: Option<f64>) -> Option<f64> {
    let rating = min_rating?;
    if !rating.is_finite() || rating <= 0.0 {
        None
    } else {
        Some(rating.min(10.0))
    }
}

/// Precomputed match inputs for [`CatalogFilters::includes`], bundled so
/// the per-item predicate stays within the argument budget.
struct FilterMatchInputs<'a> {
    /// Trimmed, lowercased query; empty means no title restriction.
    needle: &'a str,
    /// Sanitized, lowercased selected genres.
    selected_genres: &'a [String],
    /// Sanitized rating floor, when set.
    min_rating: Option<f64>,
    /// Watched-title keys for the watched criterion.
    watched_keys: &'a HashSet<String>,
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
            .and_then(decode_string_array)
            .unwrap_or_default();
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
    #[cfg(test)]
    pub fn apply(&self, items: &[MediaRef]) -> Vec<MediaRef> {
        self.apply_with_watched(items, &HashSet::new())
    }

    /// The items passing every filter, in `sort` order, with watched
    /// status (issue #61) evaluated against `watched_keys` (keys as
    /// defined by [`super::watched_key_title`]/[`super::watched_key_tmdb`]; build the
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
        let match_inputs = FilterMatchInputs {
            needle: &needle,
            selected_genres: &selected_genres,
            min_rating,
            watched_keys,
        };
        let mut filtered: Vec<MediaRef> = items
            .iter()
            .filter(|media| self.includes(media, &match_inputs))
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
    fn includes(&self, media: &MediaRef, match_inputs: &FilterMatchInputs<'_>) -> bool {
        let needle = match_inputs.needle;
        let selected_genres = match_inputs.selected_genres;
        let min_rating = match_inputs.min_rating;
        let watched_keys = match_inputs.watched_keys;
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
        if let Some(min_quality) = self.min_quality
            && media.quality.is_none_or(|quality| quality < min_quality)
        {
            return false;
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
        if let Some(floor) = min_rating
            && media
                .rating
                .is_none_or(|rating| !rating.is_finite() || rating < floor)
        {
            return false;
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

#[cfg(test)]
mod tests {
    use super::super::super::super::MediaRef;
    use super::*;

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
            // Fixtures pass the legacy label spellings; derive the
            // structured kind from them so fixtures stay meaningful
            // under the structured-only `allows`.
            kind: MediaKind::from_legacy_label(kind).unwrap_or(MediaKind::Generic),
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
    fn kind_filter_matches_on_media_kind_preserving_current_semantics() {
        use crate::vistora::services::MediaKind;

        fn with_kind(kind: MediaKind) -> MediaRef {
            MediaRef {
                kind,
                ..media("k", "K", None, "", None, 0)
            }
        }

        // The decision is purely the enum's.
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
    fn kind_filter_generic_passes_neither() {
        use crate::vistora::services::MediaKind;

        // Structured-only filtering: a Generic ref passes neither
        // Movies nor Series, only All.
        let item = MediaRef {
            kind: MediaKind::Generic,
            ..media("x", "X", None, "", None, 0)
        };
        assert!(
            !KindFilter::Movies.allows(&item),
            "Generic must not pass Movies"
        );
        assert!(
            !KindFilter::Series.allows(&item),
            "Generic must not pass Series"
        );
        assert!(KindFilter::All.allows(&item), "Generic passes All");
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
}
