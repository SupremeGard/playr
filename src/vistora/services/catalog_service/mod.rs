//! Pure catalog filtering and sorting over [`super::MediaRef`] lists.
//!
//! No I/O and no GPUI: given the items a page already holds and a
//! [`CatalogFilters`] value describing the user's current controls,
//! [`CatalogFilters::apply`] returns the filtered, sorted view. Pages own
//! the controls and the resulting ids; this module owns the semantics.
//!
//! Semantics worth knowing before wiring controls to it:
//!
//! - Kind comes from the structured [`super::MediaRef::kind`] ([`super::MediaKind`]) only.
//!   Movies accepts movie/local-video/external refs; Series accepts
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

mod filters;
mod genres;
mod presets;
mod source;
mod watched;

pub use filters::sanitize_min_rating;
pub use filters::{
    CatalogFilters, KindFilter, RatingPreset, SeedPreset, SortOrder, WatchedStatus, YearPreset,
};
pub use genres::{available_genres, cycle_genre_selection, sanitize_genres, MAX_FILTER_GENRES};
pub use presets::{
    filter_presets_from_json_value, filter_presets_to_json_value, remove_filter_preset,
    sanitize_filter_preset_name, sanitize_filter_presets, upsert_filter_preset, FilterPreset,
    MAX_FILTER_PRESETS, MAX_FILTER_PRESET_NAME_CHARS,
};
pub(crate) use source::effective_id;
pub use source::{ExploreSource, PagedCatalog};
pub use watched::{
    media_is_missing_artwork, media_is_missing_metadata, media_is_watched, media_watched_keys,
    watched_key_title, watched_key_tmdb,
};
