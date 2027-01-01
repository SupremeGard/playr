mod filters;
mod genres;
mod presets;
mod source;
#[cfg(test)]
mod test_support;
mod watched;

pub(crate) use filters::{
    AVAILABLE_ONLY_TOGGLE_NAME, CLEAR_FILTERS_LABEL, CatalogFilters, KindFilter,
    LOCAL_ONLY_TOGGLE_NAME, MISSING_ARTWORK_TOGGLE_NAME, MISSING_METADATA_TOGGLE_NAME,
    SAVE_PRESET_LABEL, SortOrder, WatchedStatus, delete_preset_label, genre_label,
    next_quality_floor, next_rating_preset, next_seed_preset, next_year_preset, quality_label,
    rating_label, seeds_label, sort_label, toggle_label, watched_label, year_label,
};
pub(crate) use genres::{available_genres, cycle_genre_selection, sanitize_genres};
pub(crate) use presets::{
    FilterPreset, filter_presets_from_json_value, filter_presets_to_json_value,
    remove_filter_preset, sanitize_filter_presets, upsert_filter_preset,
};
pub(crate) use source::effective_id;
pub(crate) use source::{ExploreSource, PagedCatalog};
pub(crate) use watched::{watched_key_title, watched_key_tmdb};
