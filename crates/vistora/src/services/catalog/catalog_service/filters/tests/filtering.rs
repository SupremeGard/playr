use super::*;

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
    use crate::services::MediaKind;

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
    use crate::services::MediaKind;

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
    use crate::services::MediaKind;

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
    use crate::services::MediaKind;

    fn with_kind(kind: MediaKind) -> MediaRef {
        MediaRef {
            kind,
            ..media("k", "K", None, "", None, 0)
        }
    }

    assert!(KindFilter::Movies.allows(&with_kind(MediaKind::Movie)));
    assert!(KindFilter::Movies.allows(&with_kind(MediaKind::LocalVideo)));
    assert!(KindFilter::Movies.allows(&with_kind(MediaKind::ExternalRef)));
    assert!(!KindFilter::Movies.allows(&with_kind(MediaKind::Series)));
    assert!(!KindFilter::Movies.allows(&with_kind(MediaKind::Season)));
    assert!(!KindFilter::Movies.allows(&with_kind(MediaKind::Episode)));
    assert!(!KindFilter::Movies.allows(&with_kind(MediaKind::LocalAudio)));
    assert!(!KindFilter::Movies.allows(&with_kind(MediaKind::Generic)));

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
    use crate::services::MediaKind;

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
