use super::*;

#[test]
fn to_catalog_filters_composes_with_documented_precedence() {
    let q = translate("comedy movies after 2020", &vocab());
    let merged = q.to_catalog_filters(&CatalogFilters::default());
    assert_eq!(merged.kind, KindFilter::Movies);
    assert_eq!(merged.year_from, Some(2020));
    assert_eq!(merged.year_to, None);
    assert_eq!(merged.genres, ["Comedy"]);

    let base = CatalogFilters {
        kind: KindFilter::Series,
        ..CatalogFilters::default()
    };
    let merged = q.to_catalog_filters(&base);
    assert_eq!(merged.kind, KindFilter::Series);

    let base = CatalogFilters {
        year_from: Some(2010),
        year_to: Some(2019),
        genres: vec!["Drama".to_string()],
        ..CatalogFilters::default()
    };
    let merged = q.to_catalog_filters(&base);
    assert_eq!(merged.year_from, Some(2020));
    assert_eq!(merged.year_to, Some(2019));
    assert!(merged.genres.iter().any(|g| g == "Drama"), "{merged:?}");
    assert!(merged.genres.iter().any(|g| g == "Comedy"), "{merged:?}");
}

#[test]
fn local_passes_applies_person_genre_year_and_kind() {
    let mut hit = local_ref("/lib/Dune.mkv", "Dune", Some(2021));
    hit.cast = vec!["Timothee Chalamet".to_string()];
    hit.director = vec!["Denis Villeneuve".to_string()];
    hit.genres = vec!["Science Fiction".to_string(), "Adventure".to_string()];

    let q = translate("with Timothee Chalamet", &vocab());
    assert!(q.local_passes(&hit), "{q:?}");
    let q = translate("directed by Denis Villeneuve", &vocab());
    assert!(q.local_passes(&hit), "{q:?}");
    let q = translate("with Zendaya", &vocab());
    assert!(!q.local_passes(&hit), "{q:?}");

    let q = translate("Science Fiction Adventure", &{
        let mut v = vocab();
        v.push("Adventure".to_string());
        v
    });
    assert!(q.local_passes(&hit), "{q:?}");
    let q = translate("Science Fiction Comedy", &vocab());
    assert!(!q.local_passes(&hit), "{q:?}");

    let q = translate("after 2020", &vocab());
    assert!(q.local_passes(&hit), "{q:?}");
    let q = translate("before 2020", &vocab());
    assert!(!q.local_passes(&hit), "{q:?}");

    let undated = local_ref("/lib/X.mkv", "X", None);
    let q = translate("after 2020", &vocab());
    assert!(!q.local_passes(&undated), "{q:?}");

    let q = translate("movies", &vocab());
    assert!(q.local_passes(&hit), "{q:?}");
    let q = translate("series", &vocab());
    assert!(!q.local_passes(&hit), "{q:?}");
}

#[test]
fn tmdb_passes_applies_year_kind_genre_but_not_person() {
    let mut hit = tmdb_ref(693_134, "Dune: Part Two", Some(2024), false);
    hit.genres = vec!["Science Fiction".to_string()];

    let q = translate("with Timothee Chalamet", &vocab());
    assert!(q.tmdb_passes(&hit), "{q:?}");
    assert!(!q.local_passes(&hit), "{q:?}");

    let q = translate("Science Fiction after 2020", &vocab());
    assert!(q.tmdb_passes(&hit), "{q:?}");
    let q = translate("Comedy after 2020", &vocab());
    assert!(!q.tmdb_passes(&hit), "{q:?}");

    let q = translate("series", &vocab());
    assert!(!q.tmdb_passes(&hit), "{q:?}");
}

#[test]
fn merge_collapses_same_film_local_and_tmdb_preferring_local() {
    let local = vec![local_ref("/lib/Dune (2021).mkv", "Dune", Some(2021))];
    let tmdb = vec![tmdb_ref(438_631, "Dune", Some(2021), false)];
    let merged = merge_search_results(local, Vec::new(), tmdb);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].id, "/lib/Dune (2021).mkv");
    assert_eq!(merged[0].source_label, "Local Library");
}

#[test]
fn merge_collapses_local_with_unknown_year_against_tmdb() {
    let local = vec![local_ref("/lib/Dune.mkv", "Dune", None)];
    let tmdb = vec![tmdb_ref(438_631, "Dune", Some(2021), false)];
    let merged = merge_search_results(local, Vec::new(), tmdb);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].source_label, "Local Library");
}

#[test]
fn merge_keeps_remakes_with_different_known_years() {
    let local = vec![local_ref("/lib/Dune (1984).mkv", "Dune", Some(1984))];
    let tmdb = vec![tmdb_ref(438_631, "Dune", Some(2021), false)];
    let merged = merge_search_results(local, Vec::new(), tmdb);
    assert_eq!(merged.len(), 2);
}

#[test]
fn merge_dedups_repeated_tmdb_rows_by_effective_id() {
    let tmdb = vec![
        tmdb_ref(438_631, "Dune", Some(2021), false),
        tmdb_ref(438_631, "Dune", Some(2021), false),
    ];
    let merged = merge_search_results(Vec::new(), Vec::new(), tmdb);
    assert_eq!(merged.len(), 1);
}

#[test]
fn merge_keeps_within_source_torrent_variants_but_collapses_cross_source() {
    let mut v1 = media(
        "Dune.2021.1080p|Magnet(A)",
        "Dune.2021.1080p.WEBRip",
        Some(2021),
        MediaKind::ExternalRef,
        "Stream",
    );
    v1.id = "Dune.2021.1080p.WEBRip|Magnet(a)".to_string();
    let mut v2 = v1.clone();
    v2.id = "Dune.2021.1080p.WEBRip|Magnet(b)".to_string();
    let merged = merge_search_results(Vec::new(), vec![v1, v2], Vec::new());
    assert_eq!(merged.len(), 2, "torrent variants within one source stay");

    let local = vec![local_ref("/lib/Dune (2021).mkv", "Dune", Some(2021))];
    let stream = vec![media(
        "stream-1",
        "Dune.2021.1080p.WEBRip",
        Some(2021),
        MediaKind::ExternalRef,
        "Stream",
    )];
    let merged = merge_search_results(local, stream, Vec::new());
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].source_label, "Local Library");
}

#[test]
fn merge_orders_local_then_stream_then_catalog() {
    let local = vec![local_ref("/lib/A.mkv", "Alpha", Some(2020))];
    let catalog = vec![media(
        "s1",
        "Bravo Release",
        Some(2020),
        MediaKind::ExternalRef,
        "Stream",
    )];
    let tmdb = vec![tmdb_ref(1, "Charlie", Some(2020), false)];
    let merged = merge_search_results(local, catalog, tmdb);
    let labels: Vec<&str> = merged.iter().map(|m| m.source_label.as_str()).collect();
    assert_eq!(labels, ["Local Library", "Stream", "Catalog"]);
}

#[test]
fn merge_keeps_distinct_episodes_and_movie_tv_namesakes() {
    let mut e1 = local_ref("/lib/Show.S01E01.mkv", "Show", Some(2020));
    e1.episode_label = Some("S01E01".to_string());
    e1.kind = MediaKind::Episode;
    let mut e2 = local_ref("/lib/Show.S01E02.mkv", "Show", Some(2020));
    e2.episode_label = Some("S01E02".to_string());
    e2.kind = MediaKind::Episode;
    let merged = merge_search_results(vec![e1, e2], Vec::new(), Vec::new());
    assert_eq!(merged.len(), 2);

    let local = vec![local_ref("/lib/Dune (2021).mkv", "Dune", Some(2021))];
    let tmdb = vec![tmdb_ref(999, "Dune", Some(2021), true)];
    let merged = merge_search_results(local, Vec::new(), tmdb);
    assert_eq!(merged.len(), 2);
}

#[test]
fn grouping_orders_local_stream_catalog_and_preserves_within_order() {
    let results = vec![
        tmdb_ref(2, "Charlie", Some(2020), false),
        local_ref("/lib/A.mkv", "Alpha", Some(2020)),
        media("s1", "Bravo", Some(2020), MediaKind::ExternalRef, "Stream"),
        media(
            "c1",
            "Delta Archive",
            Some(2019),
            MediaKind::Movie,
            "Catalog",
        ),
        local_ref("/lib/B.mkv", "Beta", Some(2020)),
        tmdb_ref(1, "Echo", Some(2020), false),
    ];
    let groups = group_search_results(&results);
    let labels: Vec<&str> = groups.iter().map(|g| g.label).collect();
    assert_eq!(labels, ["Local", "Stream", "Catalog"]);
    let titles =
        |g: &super::SearchGroup| g.items.iter().map(|m| m.title.clone()).collect::<Vec<_>>();
    assert_eq!(
        titles(&groups[0]),
        ["Alpha".to_string(), "Beta".to_string()]
    );
    assert_eq!(titles(&groups[1]), ["Bravo".to_string()]);
    assert_eq!(
        titles(&groups[2]),
        [
            "Charlie".to_string(),
            "Delta Archive".to_string(),
            "Echo".to_string()
        ]
    );
}

#[test]
fn grouping_single_group_and_empty_input() {
    assert_eq!(group_search_results(&[]), Vec::<SearchGroup>::new());
    let results = vec![local_ref("/lib/A.mkv", "Alpha", Some(2020))];
    let groups = group_search_results(&results);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].label, "Local");
    assert_eq!(groups[0].items.len(), 1);
    let results = vec![media("x", "X", None, MediaKind::Generic, "Direct")];
    let groups = group_search_results(&results);
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].label, "Catalog");
}
