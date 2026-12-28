use std::path::PathBuf;

use super::{ExternalIds, MediaKind, MediaRef, ProfileContext, kind_label_for};
use crate::services::metadata_service::TmdbTitle;

fn tmdb(media_type: &str, id: i64) -> TmdbTitle {
    TmdbTitle {
        id,
        media_type: media_type.to_string(),
        title: "Example".to_string(),
        year: Some(2020),
        overview: String::new(),
        poster_url: None,
        backdrop_url: None,
        rating: 0.0,
        genre_ids: Vec::new(),
        cast: Vec::new(),
    }
}

#[test]
fn tmdb_tv_becomes_series_with_structured_tmdb_id() {
    let media = MediaRef::from_tmdb(&tmdb("tv", 1399), None, None);
    assert_eq!(media.kind, MediaKind::Series);
    assert_eq!(media.external_ids.tmdb.as_deref(), Some("1399"));
    assert_eq!(media.external_ids.archive, None);
    assert_eq!(media.external_ids.tvmaze, None);
    assert_eq!(media.external_ids.infohash, None);
    assert_eq!(media.id, "tmdb-tv-1399");
}

#[test]
fn tmdb_movie_becomes_movie_with_structured_tmdb_id() {
    let media = MediaRef::from_tmdb(&tmdb("movie", 42), None, None);
    assert_eq!(media.kind, MediaKind::Movie);
    assert_eq!(media.external_ids.tmdb.as_deref(), Some("42"));
    assert_eq!(media.id, "tmdb-movie-42");
}

#[test]
fn tmdb_metadata_hits_are_not_labelled_playable_until_confirmed() {
    for (media_type, id) in [("movie", 42), ("tv", 1399)] {
        let media = MediaRef::from_tmdb(&tmdb(media_type, id), None, None);
        assert!(
            media.play_target.is_none(),
            "{media_type} metadata hit must not carry a play_target before playback confirms it"
        );
        assert!(media.available, "metadata refs are still displayable");
    }
}

#[test]
fn shares_bucket_groups_kinds_by_their_legacy_bucket() {
    assert!(MediaKind::Movie.shares_bucket(MediaKind::LocalVideo));
    assert!(MediaKind::Movie.shares_bucket(MediaKind::ExternalRef));
    assert!(!MediaKind::Movie.shares_bucket(MediaKind::Series));
    assert!(!MediaKind::LocalVideo.shares_bucket(MediaKind::Episode));
    assert!(MediaKind::Series.shares_bucket(MediaKind::Season));
    assert!(MediaKind::Series.shares_bucket(MediaKind::Episode));
    assert!(MediaKind::Season.shares_bucket(MediaKind::Episode));
    assert!(MediaKind::LocalAudio.shares_bucket(MediaKind::LocalAudio));
    assert!(!MediaKind::LocalAudio.shares_bucket(MediaKind::Generic));
    assert!(!MediaKind::LocalAudio.shares_bucket(MediaKind::Movie));
    assert!(MediaKind::Generic.shares_bucket(MediaKind::Generic));
    assert!(!MediaKind::Generic.shares_bucket(MediaKind::Movie));
}

#[test]
fn kind_label_for_matches_legacy_labels_per_kind() {
    assert_eq!(kind_label_for(MediaKind::Movie), "movie");
    assert_eq!(kind_label_for(MediaKind::Series), "series");
    assert_eq!(kind_label_for(MediaKind::Season), "series");
    assert_eq!(kind_label_for(MediaKind::Episode), "series");
    assert_eq!(kind_label_for(MediaKind::LocalVideo), "movie");
    assert_eq!(kind_label_for(MediaKind::ExternalRef), "movie");
    assert_eq!(kind_label_for(MediaKind::Generic), "");
    assert_eq!(kind_label_for(MediaKind::LocalAudio), "audio");
}

#[test]
fn media_kind_from_legacy_label_table() {
    assert_eq!(
        MediaKind::from_legacy_label("movie"),
        Some(MediaKind::Movie)
    );
    assert_eq!(
        MediaKind::from_legacy_label("series"),
        Some(MediaKind::Series)
    );
    assert_eq!(
        MediaKind::from_legacy_label("episode"),
        Some(MediaKind::Episode)
    );
    assert_eq!(
        MediaKind::from_legacy_label("audio"),
        Some(MediaKind::LocalAudio)
    );
    assert_eq!(MediaKind::from_legacy_label(""), None);
    assert_eq!(MediaKind::from_legacy_label("podcast"), None);
}

#[test]
fn profile_context_slug_roundtrips_some_and_none() {
    let named = ProfileContext::from_validated_slug(Some("alice".to_string()));
    assert_eq!(named.slug(), Some("alice"));
    let default = ProfileContext::from_validated_slug(None);
    assert_eq!(default.slug(), None);
}

#[test]
fn profile_context_path_suffixes_by_profile() {
    let named = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let named_path = named.path("settings.json");
    assert!(
        named_path.ends_with(
            std::path::Path::new("profiles")
                .join("alice")
                .join("settings.json")
        ),
        "named path {named_path:?} ends with profiles/alice/settings.json"
    );

    let default = ProfileContext::from_validated_slug(None);
    let default_path = default.path("settings.json");
    assert!(
        default_path.ends_with("settings.json"),
        "default path {default_path:?} ends with settings.json"
    );
    assert_eq!(
        default_path.parent().and_then(|dir| dir.file_name()),
        Some(std::ffi::OsStr::new("playr")),
        "default path {default_path:?} sits directly in the playr dir"
    );
    assert!(
        !default_path.ends_with(
            std::path::Path::new("profiles")
                .join("alice")
                .join("settings.json")
        ),
        "default path {default_path:?} has no profiles/<slug> suffix"
    );
}

#[test]
fn profile_context_history_path_suffixes_by_profile() {
    let named = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let named_path = named.history_path();
    assert_eq!(
        named_path.file_name().and_then(|name| name.to_str()),
        Some("history.json"),
        "named history path {named_path:?} ends with history.json"
    );
    assert!(
        named_path.ends_with(
            std::path::Path::new("profiles")
                .join("alice")
                .join("history.json")
        ),
        "named history path {named_path:?} carries the alice segment"
    );

    let default = ProfileContext::from_validated_slug(None);
    let default_path = default.history_path();
    assert_eq!(
        default_path.file_name().and_then(|name| name.to_str()),
        Some("history.json"),
        "default history path {default_path:?} ends with history.json"
    );
    assert_eq!(
        default_path.parent().and_then(|dir| dir.file_name()),
        Some(std::ffi::OsStr::new("playr")),
        "default history path {default_path:?} sits directly in the playr dir"
    );
}

#[test]
fn carried_state_roots_resolve_disjoint_exact_paths() {
    let root_a = std::env::temp_dir().join("playr-carried-root-a");
    let root_b = std::env::temp_dir().join("playr-carried-root-b");
    let named_a = ProfileContext::with_state_root(Some("alice".to_string()), Some(root_a.clone()));
    let default_b = ProfileContext::with_state_root(None, Some(root_b.clone()));

    assert_eq!(named_a.state_root(), Some(root_a.as_path()));
    assert_eq!(
        named_a.path("settings.json"),
        root_a
            .join("playr")
            .join("profiles")
            .join("alice")
            .join("settings.json")
    );
    assert_eq!(
        named_a.history_path(),
        root_a
            .join("playr")
            .join("profiles")
            .join("alice")
            .join("history.json")
    );
    assert_eq!(
        named_a.state_dir(),
        root_a.join("playr").join("profiles").join("alice")
    );
    assert_eq!(
        default_b.path("settings.json"),
        root_b.join("playr").join("settings.json")
    );
    assert_eq!(
        default_b.history_path(),
        root_b.join("playr").join("history.json")
    );
    assert_eq!(default_b.state_dir(), root_b.join("playr"));
    assert!(!named_a.path("settings.json").starts_with(&root_b));
    assert!(!default_b.path("settings.json").starts_with(&root_a));
    assert_ne!(named_a, default_b);

    let unresolved = ProfileContext::with_state_root(Some("alice".to_string()), None);
    assert_eq!(
        unresolved.path("settings.json"),
        PathBuf::from("playr")
            .join("profiles")
            .join("alice")
            .join("settings.json")
    );
    assert_eq!(
        unresolved.history_path(),
        PathBuf::from("playr")
            .join("profiles")
            .join("alice")
            .join("history.json")
    );
}

#[test]
fn carried_state_root_ignores_state_home_override() {
    use crate::services::StateHomeGuard;

    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = StateHomeGuard::set(dir.path());
    let from_override = ProfileContext::from_validated_slug(None);
    assert_eq!(
        from_override.state_root(),
        Some(dir.path()),
        "guard supplies the test state-home override"
    );
    let carried = std::env::temp_dir().join("playr-carried-root-fixed");
    let ctx = ProfileContext::with_state_root(None, Some(carried.clone()));
    assert_eq!(
        ctx.path("settings.json"),
        carried.join("playr").join("settings.json"),
        "carried root wins over the test state-home override"
    );
    assert_eq!(
        ctx.history_path(),
        carried.join("playr").join("history.json")
    );
}

#[test]
fn defaults_are_available_so_non_local_refs_are_never_stale_rows() {
    assert!(MediaRef::default().available);
    let media = MediaRef::from_tmdb(&tmdb("movie", 42), None, None);
    assert!(media.available);
}

#[test]
fn defaults_are_generic_and_id_less() {
    assert_eq!(MediaKind::default(), MediaKind::Generic);
    assert_eq!(
        ExternalIds::default(),
        ExternalIds {
            tmdb: None,
            archive: None,
            tvmaze: None,
            infohash: None,
        }
    );
    let media = MediaRef {
        poster_path: Some(PathBuf::from("p.jpg")),
        ..MediaRef::default()
    };
    assert_eq!(media.director, Vec::<String>::new());
    assert_eq!(media.runtime_secs, None);
    assert_eq!(media.subtitle_sidecars, Vec::<PathBuf>::new());
    assert_eq!(media.kind, MediaKind::Generic);
    assert_eq!(media.external_ids, ExternalIds::default());
}
