mod enums;
mod filter;
mod labels;

pub(crate) use enums::{
    KindFilter, RatingPreset, SeedPreset, SortOrder, WatchedStatus, YearPreset,
};
pub(crate) use filter::CatalogFilters;
pub(crate) use labels::{
    AVAILABLE_ONLY_TOGGLE_NAME, CLEAR_FILTERS_LABEL, LOCAL_ONLY_TOGGLE_NAME,
    MISSING_ARTWORK_TOGGLE_NAME, MISSING_METADATA_TOGGLE_NAME, SAVE_PRESET_LABEL,
    delete_preset_label, genre_label, next_quality_floor, next_rating_preset, next_seed_preset,
    next_year_preset, quality_label, rating_label, seeds_label, sort_label, toggle_label,
    watched_label, year_label,
};

#[must_use]
pub(crate) fn sanitize_min_rating(min_rating: Option<f64>) -> Option<f64> {
    let rating = min_rating?;
    if !rating.is_finite() || rating <= 0.0 {
        None
    } else {
        Some(rating.min(10.0))
    }
}

#[cfg(test)]
mod tests;
