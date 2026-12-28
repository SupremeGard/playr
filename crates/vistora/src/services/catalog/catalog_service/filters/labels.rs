use super::super::genres::sanitize_genres;
use super::super::source::ExploreSource;
use super::{CatalogFilters, RatingPreset, SeedPreset, SortOrder, WatchedStatus, YearPreset};

pub(crate) const MISSING_METADATA_TOGGLE_NAME: &str = "Missing metadata";
pub(crate) const MISSING_ARTWORK_TOGGLE_NAME: &str = "Missing artwork";
pub(crate) const LOCAL_ONLY_TOGGLE_NAME: &str = "Local only";
pub(crate) const AVAILABLE_ONLY_TOGGLE_NAME: &str = "Available only";

pub(crate) const SAVE_PRESET_LABEL: &str = "Save preset";
pub(crate) const CLEAR_FILTERS_LABEL: &str = "Clear filters";

#[must_use]
pub(crate) fn sort_label(source: Option<ExploreSource>, sort: SortOrder) -> String {
    let text = match (source, sort) {
        (None, SortOrder::Relevance) => "Relevance",
        (None, SortOrder::YearNewest) => "Newest",
        (Some(ExploreSource::Library), SortOrder::Relevance) => "Recently added",
        (Some(ExploreSource::Trending), SortOrder::Relevance) => "Trending order",
        (Some(ExploreSource::Popular), SortOrder::Relevance) => "Popular order",
        (Some(_), SortOrder::YearNewest) => "Year",
        (_, SortOrder::QualityHighest) => "Quality",
        (_, SortOrder::SeedsHighest) => "Seeds",
        (_, SortOrder::TitleAsc) => "Title",
    };
    format!("Sort: {text}")
}

#[must_use]
pub(crate) const fn next_quality_floor(current: Option<u32>) -> Option<u32> {
    match current {
        None => Some(720),
        Some(720) => Some(1080),
        _ => None,
    }
}

#[must_use]
pub(crate) fn quality_label(min_quality: Option<u32>) -> String {
    min_quality.map_or_else(
        || "Quality: Any".to_string(),
        |quality| format!("Quality: {quality}p+"),
    )
}

#[must_use]
pub(crate) fn year_label(filters: &CatalogFilters) -> String {
    YearPreset::from_filters(filters).map_or_else(
        || "Year: Custom".to_string(),
        |preset| format!("Year: {}", preset.label()),
    )
}

#[must_use]
pub(crate) fn next_year_preset(filters: &CatalogFilters) -> YearPreset {
    YearPreset::from_filters(filters).map_or(YearPreset::Any, YearPreset::next)
}

#[must_use]
pub(crate) fn seeds_label(filters: &CatalogFilters) -> String {
    SeedPreset::from_filters(filters).map_or_else(
        || "Seeds: Custom".to_string(),
        |preset| format!("Seeds: {}", preset.label()),
    )
}

#[must_use]
pub(crate) fn next_seed_preset(filters: &CatalogFilters) -> SeedPreset {
    SeedPreset::from_filters(filters).map_or(SeedPreset::Any, SeedPreset::next)
}

#[must_use]
pub(crate) fn genre_label(genres: &[String]) -> String {
    let selected = sanitize_genres(genres);
    match selected.as_slice() {
        [] => "Genre: Any".to_string(),
        [genre] => format!("Genre: {genre}"),
        many => format!("Genre: {} selected", many.len()),
    }
}

#[must_use]
pub(crate) fn rating_label(filters: &CatalogFilters) -> String {
    RatingPreset::from_filters(filters).map_or_else(
        || "Rating: Custom".to_string(),
        |preset| format!("Rating: {}", preset.label()),
    )
}

#[must_use]
pub(crate) fn next_rating_preset(filters: &CatalogFilters) -> RatingPreset {
    RatingPreset::from_filters(filters).map_or(RatingPreset::Any, RatingPreset::next)
}

#[must_use]
pub(crate) fn watched_label(watched: WatchedStatus) -> String {
    format!("Watched: {}", watched.label())
}

#[must_use]
pub(crate) fn toggle_label(name: &str, on: bool) -> String {
    format!("{name}: {}", if on { "On" } else { "Off" })
}

#[must_use]
pub(crate) fn delete_preset_label(name: &str) -> String {
    format!("Delete preset {name}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::catalog_service::KindFilter;

    fn filters_with_year(from: i64, to: i64) -> CatalogFilters {
        CatalogFilters {
            year_from: Some(from),
            year_to: Some(to),
            ..CatalogFilters::default()
        }
    }

    #[test]
    fn sort_labels_preserve_generic_library_and_search_strings() {
        assert_eq!(sort_label(None, SortOrder::Relevance), "Sort: Relevance");
        assert_eq!(sort_label(None, SortOrder::YearNewest), "Sort: Newest");
        assert_eq!(sort_label(None, SortOrder::QualityHighest), "Sort: Quality");
        assert_eq!(sort_label(None, SortOrder::SeedsHighest), "Sort: Seeds");
        assert_eq!(sort_label(None, SortOrder::TitleAsc), "Sort: Title");
    }

    #[test]
    fn sort_labels_preserve_explore_source_aware_strings() {
        assert_eq!(
            sort_label(Some(ExploreSource::Library), SortOrder::Relevance),
            "Sort: Recently added"
        );
        assert_eq!(
            sort_label(Some(ExploreSource::Trending), SortOrder::Relevance),
            "Sort: Trending order"
        );
        assert_eq!(
            sort_label(Some(ExploreSource::Popular), SortOrder::Relevance),
            "Sort: Popular order"
        );
        for source in [
            ExploreSource::Library,
            ExploreSource::Trending,
            ExploreSource::Popular,
        ] {
            assert_eq!(
                sort_label(Some(source), SortOrder::YearNewest),
                "Sort: Year"
            );
            assert_eq!(
                sort_label(Some(source), SortOrder::QualityHighest),
                "Sort: Quality"
            );
            assert_eq!(
                sort_label(Some(source), SortOrder::SeedsHighest),
                "Sort: Seeds"
            );
            assert_eq!(sort_label(Some(source), SortOrder::TitleAsc), "Sort: Title");
        }
    }

    #[test]
    fn sort_order_cycles_through_all_five_orders() {
        let mut order = SortOrder::Relevance;
        let expected = [
            SortOrder::YearNewest,
            SortOrder::QualityHighest,
            SortOrder::SeedsHighest,
            SortOrder::TitleAsc,
            SortOrder::Relevance,
        ];
        for want in expected {
            order = order.next();
            assert_eq!(order, want);
        }
    }

    #[test]
    fn quality_floor_cycles_and_labels() {
        assert_eq!(next_quality_floor(None), Some(720));
        assert_eq!(next_quality_floor(Some(720)), Some(1080));
        assert_eq!(next_quality_floor(Some(1080)), None);
        assert_eq!(next_quality_floor(Some(480)), None);
        assert_eq!(quality_label(None), "Quality: Any");
        assert_eq!(quality_label(Some(720)), "Quality: 720p+");
        assert_eq!(quality_label(Some(1080)), "Quality: 1080p+");
    }

    #[test]
    fn year_labels_and_next_preset_follow_filters() {
        let custom = filters_with_year(1995, 1999);
        assert_eq!(year_label(&custom), "Year: Custom");
        assert_eq!(next_year_preset(&custom), YearPreset::Any);

        let cases = [
            (
                YearPreset::Any,
                CatalogFilters::default(),
                "Year: Any",
                YearPreset::Decade2020s,
            ),
            (
                YearPreset::Decade2020s,
                filters_with_year(2020, 2029),
                "Year: 2020s",
                YearPreset::Decade2010s,
            ),
            (
                YearPreset::Decade2010s,
                filters_with_year(2010, 2019),
                "Year: 2010s",
                YearPreset::Pre2010,
            ),
            (
                YearPreset::Pre2010,
                CatalogFilters {
                    year_to: Some(2009),
                    ..CatalogFilters::default()
                },
                "Year: pre-2010",
                YearPreset::Any,
            ),
        ];
        for (preset, filters, label, next) in cases {
            let mut applied = CatalogFilters::default();
            preset.apply_to(&mut applied);
            assert_eq!(applied, filters);
            assert_eq!(year_label(&filters), label);
            assert_eq!(next_year_preset(&filters), next);
        }
    }

    #[test]
    fn seeds_labels_and_next_preset_follow_filters() {
        let custom = CatalogFilters {
            min_seeds: 5,
            ..CatalogFilters::default()
        };
        assert_eq!(seeds_label(&custom), "Seeds: Custom");
        assert_eq!(next_seed_preset(&custom), SeedPreset::Any);

        let cases = [
            (
                CatalogFilters::default(),
                "Seeds: Any",
                SeedPreset::AtLeast10,
            ),
            (
                CatalogFilters {
                    min_seeds: 10,
                    ..CatalogFilters::default()
                },
                "Seeds: 10+",
                SeedPreset::AtLeast100,
            ),
            (
                CatalogFilters {
                    min_seeds: 100,
                    ..CatalogFilters::default()
                },
                "Seeds: 100+",
                SeedPreset::Any,
            ),
        ];
        for (filters, label, next) in cases {
            assert_eq!(seeds_label(&filters), label);
            assert_eq!(next_seed_preset(&filters), next);
        }
    }

    #[test]
    fn rating_labels_and_next_preset_follow_filters() {
        let custom = CatalogFilters {
            min_rating: Some(6.5),
            ..CatalogFilters::default()
        };
        assert_eq!(rating_label(&custom), "Rating: Custom");
        assert_eq!(next_rating_preset(&custom), RatingPreset::Any);

        let cases = [
            (
                CatalogFilters::default(),
                "Rating: Any",
                RatingPreset::AtLeast7,
            ),
            (
                CatalogFilters {
                    min_rating: Some(7.0),
                    ..CatalogFilters::default()
                },
                "Rating: 7+",
                RatingPreset::AtLeast8,
            ),
            (
                CatalogFilters {
                    min_rating: Some(8.0),
                    ..CatalogFilters::default()
                },
                "Rating: 8+",
                RatingPreset::Any,
            ),
        ];
        for (filters, label, next) in cases {
            assert_eq!(rating_label(&filters), label);
            assert_eq!(next_rating_preset(&filters), next);
        }
    }

    #[test]
    fn watched_genre_and_kind_labels_match_exact_ui_strings() {
        assert_eq!(watched_label(WatchedStatus::Any), "Watched: Any");
        assert_eq!(watched_label(WatchedStatus::Watched), "Watched: Watched");
        assert_eq!(
            watched_label(WatchedStatus::Unwatched),
            "Watched: Unwatched"
        );

        assert_eq!(genre_label(&[]), "Genre: Any");
        assert_eq!(genre_label(&["  ".to_string()]), "Genre: Any");
        assert_eq!(
            genre_label(&[" Drama ".to_string(), "drama".to_string()]),
            "Genre: Drama"
        );
        assert_eq!(
            genre_label(&["Drama".to_string(), "Comedy".to_string()]),
            "Genre: 2 selected"
        );

        assert_eq!(KindFilter::All.label(), "All");
        assert_eq!(KindFilter::Movies.label(), "Movies");
        assert_eq!(KindFilter::Series.label(), "TV Series");
    }

    #[test]
    fn toggle_and_preset_copy_match_exact_ui_strings() {
        assert_eq!(MISSING_METADATA_TOGGLE_NAME, "Missing metadata");
        assert_eq!(MISSING_ARTWORK_TOGGLE_NAME, "Missing artwork");
        assert_eq!(LOCAL_ONLY_TOGGLE_NAME, "Local only");
        assert_eq!(AVAILABLE_ONLY_TOGGLE_NAME, "Available only");
        assert_eq!(
            toggle_label(MISSING_METADATA_TOGGLE_NAME, true),
            "Missing metadata: On"
        );
        assert_eq!(
            toggle_label(MISSING_ARTWORK_TOGGLE_NAME, false),
            "Missing artwork: Off"
        );
        assert_eq!(toggle_label(LOCAL_ONLY_TOGGLE_NAME, true), "Local only: On");
        assert_eq!(
            toggle_label(AVAILABLE_ONLY_TOGGLE_NAME, false),
            "Available only: Off"
        );

        assert_eq!(SAVE_PRESET_LABEL, "Save preset");
        assert_eq!(CLEAR_FILTERS_LABEL, "Clear filters");
        assert_eq!(delete_preset_label("Favorites"), "Delete preset Favorites");
    }
}
