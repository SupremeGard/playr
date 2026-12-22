use super::super::super::MediaKind;
use super::*;

fn media_ref(title: &str, source_label: &str, overview: &str) -> MediaRef {
    MediaRef {
        id: format!("id-{title}"),
        title: title.to_string(),
        year: None,
        source_label: source_label.to_string(),
        quality: None,
        seeds: 0,
        episode_label: None,
        play_target: None,
        poster_path: None,
        backdrop_path: None,
        overview: overview.to_string(),
        rating: None,
        genres: Vec::new(),
        cast: Vec::new(),
        ..MediaRef::default()
    }
}

#[test]
fn retain_visible_media_refs_hides_blank_denylisted_and_tainted_without_override() {
    let mut items = vec![
        media_ref("Sintel", "Catalog", "A wholesome short film."),
        media_ref("  ", "Catalog", ""),
        media_ref("Clean Title 2024", "PornHub mirror", ""),
        media_ref("Clean Title 2024", "Catalog", "a pornographic description"),
        media_ref("Hot.Porn.Stars.XXX.2023", "Catalog", ""),
    ];
    retain_visible_media_refs(&mut items, VisibilityPolicy::new(Visibility::Enforce));
    let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
    assert_eq!(titles, ["Sintel"]);

    let mut items = vec![
        media_ref("  ", "Catalog", ""),
        media_ref("Hot.Porn.Stars.XXX.2023", "PornHub mirror", "pornographic"),
    ];
    retain_visible_media_refs(&mut items, VisibilityPolicy::new(Visibility::Allow));
    assert_eq!(items.len(), 2);
}

#[test]
fn person_search_blocked_title_never_surfaces_through_display_filter() {
    let mut items = vec![
        media_ref("Dune: Part Two", "Catalog", "A wholesome epic."),
        media_ref("Hot.Porn.Stars.XXX.2023", "Catalog", ""),
    ];
    retain_visible_media_refs(&mut items, VisibilityPolicy::new(Visibility::Enforce));
    let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
    assert_eq!(titles, ["Dune: Part Two"]);
}

#[test]
fn retain_visible_history_items_hides_blank_and_adult_without_override() {
    let mut items = vec![
        HistoryItem {
            title: "Sintel".to_string(),
            kind: MediaKind::Movie,
            episode_label: None,
            position_secs: None,
            played_at: 100,
            tmdb_id: None,
            genres: Vec::new(),
            duration_secs: None,
            completed: None,
            watched_secs: 0,
            play_count: 0,
        },
        HistoryItem {
            title: String::new(),
            kind: MediaKind::Movie,
            episode_label: None,
            position_secs: None,
            played_at: 200,
            tmdb_id: None,
            genres: Vec::new(),
            duration_secs: None,
            completed: None,
            watched_secs: 0,
            play_count: 0,
        },
        HistoryItem {
            title: "Hot.Porn.Stars.XXX.2023".to_string(),
            kind: MediaKind::Movie,
            episode_label: None,
            position_secs: None,
            played_at: 300,
            tmdb_id: None,
            genres: Vec::new(),
            duration_secs: None,
            completed: None,
            watched_secs: 0,
            play_count: 0,
        },
    ];
    retain_visible_history_items(&mut items, VisibilityPolicy::new(Visibility::Enforce));
    let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
    assert_eq!(titles, ["Sintel"]);

    let mut items = vec![HistoryItem {
        title: String::new(),
        kind: MediaKind::Movie,
        episode_label: None,
        position_secs: None,
        played_at: 100,
        tmdb_id: None,
        genres: Vec::new(),
        duration_secs: None,
        completed: None,
        watched_secs: 0,
        play_count: 0,
    }];
    retain_visible_history_items(&mut items, VisibilityPolicy::new(Visibility::Allow));
    assert_eq!(items.len(), 1);
}

#[test]
fn retain_visible_watchlist_items_hides_blank_adult_and_tainted_target() {
    let item = |id: &str, title: &str, play_target: Option<&str>| WatchlistItem {
        id: id.to_string(),
        title: title.to_string(),
        kind_label: "movie".to_string(),
        kind: MediaKind::Movie,
        year: None,
        play_target: play_target.map(ToString::to_string),
        added_at: 0,
    };
    let mut items = vec![
        item("clean", "Sintel", None),
        item("blank", "", None),
        item("adult", "Hot.Porn.Stars.XXX.2023", None),
        item(
            "tainted-target",
            "Clean Title 2024",
            Some("https://pornhub.example/watch"),
        ),
    ];
    retain_visible_watchlist_items(&mut items, VisibilityPolicy::new(Visibility::Enforce));
    let ids: Vec<&str> = items.iter().map(|item| item.id.as_str()).collect();
    assert_eq!(ids, ["clean"]);

    let mut items = vec![item("blank", "", None)];
    retain_visible_watchlist_items(&mut items, VisibilityPolicy::new(Visibility::Allow));
    assert_eq!(items.len(), 1);
}

#[test]
fn visible_collections_hides_blocked_names_without_override() {
    use crate::services::collections_service::Collection;
    let collection = |id: &str, name: &str| Collection {
        id: id.to_string(),
        name: name.to_string(),
        members: Vec::new(),
        created_at: None,
    };
    let visible = visible_collections(
        vec![
            collection("a", "Sintel Picks"),
            collection("b", "Hot.Porn.Stars.XXX.2023"),
        ],
        VisibilityPolicy::new(Visibility::Enforce),
    );
    let ids: Vec<&str> = visible.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["a"]);

    let visible = visible_collections(
        vec![
            collection("a", "Sintel Picks"),
            collection("b", "Hot.Porn.Stars.XXX.2023"),
        ],
        VisibilityPolicy::new(Visibility::Allow),
    );
    assert_eq!(visible.len(), 2);
}

#[test]
fn tmdb_title_visibility_hides_blank_and_tainted_extras_without_override() {
    let title = |title: &str, overview: &str, cast: &[&str]| TmdbTitle {
        id: 1,
        media_type: "movie".to_string(),
        title: title.to_string(),
        year: None,
        overview: overview.to_string(),
        poster_url: None,
        backdrop_url: None,
        rating: 0.0,
        genre_ids: Vec::new(),
        cast: cast.iter().copied().map(ToString::to_string).collect(),
    };
    assert!(tmdb_title_is_visible(
        &title("Sintel", "A wholesome short film.", &["Cast Member"]),
        VisibilityPolicy::new(Visibility::Enforce)
    ));
    assert!(!tmdb_title_is_visible(
        &title("", "", &[]),
        VisibilityPolicy::new(Visibility::Enforce)
    ));
    assert!(!tmdb_title_is_visible(
        &title("Clean Title 2024", "a pornographic description", &[]),
        VisibilityPolicy::new(Visibility::Enforce)
    ));
    assert!(!tmdb_title_is_visible(
        &title("Clean Title 2024", "wholesome", &["PornHub Star"]),
        VisibilityPolicy::new(Visibility::Enforce)
    ));
    assert!(tmdb_title_is_visible(
        &title("", "pornographic", &[]),
        VisibilityPolicy::new(Visibility::Allow)
    ));
}

#[test]
fn visibility_policy_media_ref_honours_the_captured_override() {
    let blank = media_ref("  ", "Catalog", "");
    assert!(VisibilityPolicy::new(Visibility::Allow).media_ref_is_visible(&blank));
    assert!(!VisibilityPolicy::new(Visibility::Enforce).media_ref_is_visible(&blank));
}

#[test]
fn visibility_policy_derivations_are_fail_closed_without_override() {
    let enforce = VisibilityPolicy::new(Visibility::Enforce);
    assert!(enforce.safe_filter());
    assert!(!enforce.allow_adult());
    let allow = VisibilityPolicy::new(Visibility::Allow);
    assert!(!allow.safe_filter());
    assert!(allow.allow_adult());
}

#[test]
fn local_library_paths_are_moderated_by_filename_not_parent_directories() {
    let policy = VisibilityPolicy::new(Visibility::Enforce);
    let clean = MediaRef {
        id: "/tmp/.tmpOrnWpr/Harbor.Light.2024.mp4".to_string(),
        title: "Harbor Light".to_string(),
        source_label: "Local Library".to_string(),
        play_target: Some("/tmp/.tmpOrnWpr/Harbor.Light.2024.mp4".to_string()),
        poster_path: Some(std::path::PathBuf::from(
            "/tmp/.tmpOrnWpr/Harbor.Light.2024-poster.png",
        )),
        ..MediaRef::default()
    };
    assert!(
        policy.media_ref_is_visible(&clean),
        "random parent directory tokens must not hide a clean local library item"
    );
    assert!(
        policy.play_path_allowed(
            "Harbor Light",
            "/tmp/.tmpOrnWpr/Harbor.Light.2024.mp4",
            Some("Local Library"),
        ),
        "random parent directory tokens must not block a clean local file"
    );

    let adult_filename = MediaRef {
        id: "/tmp/clean/Hot.Porn.Stars.XXX.2023.mp4".to_string(),
        title: "Clean Title".to_string(),
        source_label: "Local Library".to_string(),
        play_target: Some("/tmp/clean/Hot.Porn.Stars.XXX.2023.mp4".to_string()),
        ..MediaRef::default()
    };
    assert!(
        !policy.media_ref_is_visible(&adult_filename),
        "adult filename tokens still hide a local item with a clean title"
    );
    assert!(
        !policy.play_path_allowed(
            "Clean Title",
            "/tmp/clean/Hot.Porn.Stars.XXX.2023.mp4",
            Some("Local Library"),
        ),
        "adult filename tokens still block playback"
    );
    assert!(
        !policy.play_path_allowed(
            "Clean Title",
            "https://pornhub.example/watch",
            Some("Stream"),
        ),
        "adult source URL tokens still block playback"
    );
}

#[test]
fn visibility_policy_play_path_allowed_requires_an_allow_verdict_without_override() {
    assert!(VisibilityPolicy::new(Visibility::Allow).play_path_allowed(
        "Hot.Porn.Stars.XXX.2023",
        "Sintel",
        Some("Catalog"),
    ));
    assert!(
        VisibilityPolicy::new(Visibility::Enforce).play_path_allowed(
            "Sintel",
            "Sintel",
            Some("Catalog")
        )
    );
    assert!(
        !VisibilityPolicy::new(Visibility::Enforce).play_path_allowed(
            "Hot.Porn.Stars.XXX.2023",
            "Sintel",
            Some("Catalog"),
        )
    );
    assert!(
        !VisibilityPolicy::new(Visibility::Enforce).play_path_allowed(
            "Sintel",
            "Hot.Porn.Stars.XXX.2023",
            Some("Catalog"),
        )
    );
}
