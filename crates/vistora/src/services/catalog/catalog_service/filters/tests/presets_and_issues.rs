use super::*;

#[test]
fn default_query_is_empty() {
    assert_eq!(CatalogFilters::default().query, "");
}

#[test]
fn query_matches_title_case_insensitive_substring() {
    let items = shelf();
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

#[test]
fn seed_floor_semantics_unknown_zero_seeds_excluded_by_positive_floor() {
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
    for (input, expected) in [
        (serde_json::json!(99.0), Some(10.0)),
        (serde_json::json!(0.0), None),
        (serde_json::json!(-3.0), None),
        (serde_json::json!(7.25), Some(7.25)),
    ] {
        let filters = CatalogFilters::from_json_value(&serde_json::json!({ "min_rating": input }));
        assert_eq!(filters.min_rating, expected, "{input}");
    }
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
