use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

#[cfg(unix)]
use super::super::super::super::error::ServiceError;
use super::{
    CachedMedia, INDEX_FILE_NAME, INDEX_FORMAT_VERSION, IndexEntry, LibraryIndex, ProfileContext,
    load, load_from, save, save_to, stamp_of, time_of,
};
use crate::services::MediaKind;

fn sample_entry(title: &str) -> IndexEntry {
    IndexEntry {
        mtime_secs: 1_700_000_000,
        mtime_nanos: 123,
        size: 42,
        media: CachedMedia {
            title: title.to_string(),
            year: Some(2005),
            kind: MediaKind::Episode,
            overview: "A plot.".to_string(),
            rating: Some(7.25),
            genres: vec!["Drama".to_string(), "Thriller".to_string()],
            poster_path: Some(PathBuf::from("/lib/art/cover.jpg")),
            quality: Some(1080),
            episode_label: Some("S01E02".to_string()),
            cast: vec!["Jane Doe".to_string()],
            director: vec!["Dir One".to_string()],
            runtime_secs: Some(7260),
            subtitle_sidecars: vec![PathBuf::from("/lib/Bravo (2002).en.srt")],
        },
    }
}

#[test]
fn save_and_load_roundtrip_preserves_entries_and_rebuilds_refs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-library-index.json");
    let mut entries = BTreeMap::new();
    entries.insert("/lib/Bravo (2002).mkv".to_string(), sample_entry("Bravo"));
    let mut second = sample_entry("Alpha");
    second.media.kind = MediaKind::LocalVideo;
    second.media.year = None;
    second.media.rating = None;
    second.media.poster_path = None;
    entries.insert("/lib/Alpha (2001).mkv".to_string(), second);

    save_to(&path, &entries).expect("save index");
    let loaded = load_from(&path);
    assert_eq!(loaded.entries, entries);

    let text = std::fs::read_to_string(&path).expect("read index");
    let value: serde_json::Value = serde_json::from_str(&text).expect("index json");
    assert_eq!(value["version"], INDEX_FORMAT_VERSION);
    let rows = value["entries"].as_array().expect("entries array");
    assert_eq!(rows[0]["path"], "/lib/Alpha (2001).mkv", "sorted by path");

    let hit = loaded.lookup("/lib/Bravo (2002).mkv", 1_700_000_000, 123, 42);
    assert!(hit.is_some());
    assert!(
        loaded
            .lookup("/lib/Bravo (2002).mkv", 1_700_000_001, 123, 42)
            .is_none()
    );
    assert!(
        loaded
            .lookup("/lib/Bravo (2002).mkv", 1_700_000_000, 124, 42)
            .is_none()
    );
    assert!(
        loaded
            .lookup("/lib/Bravo (2002).mkv", 1_700_000_000, 123, 43)
            .is_none()
    );
    assert!(
        loaded
            .lookup("/lib/Missing.mkv", 1_700_000_000, 123, 42)
            .is_none()
    );

    let media = hit
        .expect("hit")
        .media
        .to_media_ref(Path::new("/lib/Bravo (2002).mkv"), None);
    assert_eq!(media.title, "Bravo");
    assert_eq!(media.kind, MediaKind::Episode);
    assert_eq!(media.genres, ["Drama", "Thriller"]);
    assert_eq!(media.rating, Some(7.25));
    assert_eq!(media.quality, Some(1080));
    assert_eq!(media.episode_label.as_deref(), Some("S01E02"));
    assert_eq!(media.cast, ["Jane Doe"]);
    assert_eq!(media.director, ["Dir One"]);
    assert_eq!(media.runtime_secs, Some(7260));
    assert_eq!(
        media.subtitle_sidecars,
        [PathBuf::from("/lib/Bravo (2002).en.srt")]
    );
    assert!(media.available);
    assert_eq!(media.source_label, "Local Library");
}

#[test]
fn stamp_roundtrips_post_and_pre_epoch() {
    for (secs, nanos) in [
        (1_700_000_000_i64, 999_u32),
        (0, 0),
        (-1, 500_000_000),
        (-2, 0),
    ] {
        let time = time_of(secs, nanos).expect("stamp in range");
        assert_eq!(stamp_of(time), (secs, nanos), "roundtrip {secs}/{nanos}");
    }
    let epoch = UNIX_EPOCH + Duration::from_secs(5);
    assert_eq!(stamp_of(epoch), (5, 0));
}

fn corrupt_backups(dir: &Path) -> Vec<PathBuf> {
    let mut backups: Vec<PathBuf> = std::fs::read_dir(dir)
        .expect("read dir")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| {
                    name.starts_with("vistora-library-index.json.corrupt-")
                        && Path::new(name)
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("bak"))
                })
        })
        .collect();
    backups.sort();
    backups
}

#[test]
fn corrupt_index_quarantines_once_and_loads_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-library-index.json");
    let garbage: &[u8] = b"\xff\xfe\x00 not json {";
    std::fs::write(&path, garbage).expect("write garbage");

    assert!(load_from(&path).entries.is_empty());
    assert!(!path.exists(), "corrupt original moved aside");
    let backups = corrupt_backups(dir.path());
    assert_eq!(backups.len(), 1);
    assert_eq!(std::fs::read(&backups[0]).expect("read backup"), garbage);

    assert!(load_from(&path).entries.is_empty());
    assert_eq!(corrupt_backups(dir.path()).len(), 1);
}

#[test]
fn wrong_shape_or_future_version_quarantines() {
    for text in [
        "{}",
        "\"nope\"",
        "42",
        "{\"version\":99,\"entries\":[]}",
        "{\"version\":1,\"entries\":{}}",
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-library-index.json");
        std::fs::write(&path, text).expect("write file");
        assert!(load_from(&path).entries.is_empty(), "input: {text}");
        assert!(!path.exists(), "quarantined: {text}");
        assert_eq!(corrupt_backups(dir.path()).len(), 1, "input: {text}");
    }
}

#[test]
fn missing_index_loads_empty_without_creating_anything() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-library-index.json");
    assert!(load_from(&path).entries.is_empty());
    assert_eq!(
        std::fs::read_dir(dir.path()).expect("read dir").count(),
        0,
        "missing-file load must not create files"
    );
}

#[test]
fn partially_malformed_entries_are_skipped_without_quarantine() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-library-index.json");
    let text = format!(
        r#"{{"version":{INDEX_FORMAT_VERSION},"entries":[
        {{"path":"/lib/Good (2001).mkv","mtime_secs":10,"mtime_nanos":5,"size":3,
         "title":"Good","year":2001,"kind":"LocalVideo","overview":"","rating":null,
         "genres":[],"poster_path":null}},
        {{"path":"/lib/BadKind.mkv","mtime_secs":10,"mtime_nanos":5,"size":3,
         "title":"Bad","kind":"Banana"}},
        {{"title":"NoPath"}}
    ]}}"#
    );
    std::fs::write(&path, &text).expect("write index");

    let loaded = load_from(&path);
    assert_eq!(loaded.entries.len(), 1, "only the well-formed entry loads");
    assert!(loaded.entries.contains_key("/lib/Good (2001).mkv"));
    assert!(path.exists(), "partially valid file stays in place");
    assert_eq!(corrupt_backups(dir.path()), [] as [PathBuf; 0]);
}

#[test]
fn issue63_v1_index_quarantines_and_rebuilds_empty() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-library-index.json");
    let v1 = r#"{"version":1,"entries":[
        {"path":"/lib/Good (2001).mkv","mtime_secs":10,"mtime_nanos":5,"size":3,
         "title":"Good","year":2001,"kind":"LocalVideo","overview":"","rating":null,
         "genres":[],"poster_path":null}
    ]}"#;
    std::fs::write(&path, v1).expect("write v1 index");
    assert!(
        load_from(&path).entries.is_empty(),
        "v1 entries are not served under the current shape"
    );
    assert!(!path.exists(), "v1 file quarantined aside");
    let backups = corrupt_backups(dir.path());
    assert_eq!(backups.len(), 1);
    assert_eq!(
        std::fs::read_to_string(&backups[0]).expect("read backup"),
        v1
    );
}

#[test]
fn index_path_for_profile_keeps_default_canonical_and_nests_named() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = Some(dir.path());
    let canonical_dir = dir.path().join("playr");
    assert_eq!(
        super::index_path_for_profile(root, None),
        canonical_dir.join("vistora-library-index.json")
    );
    assert_eq!(
        super::index_path_for_profile(root, Some("../x")),
        super::index_path_for_profile(root, None)
    );
    assert_eq!(
        super::index_path_for_profile(root, Some("alice")),
        canonical_dir
            .join("profiles")
            .join("alice")
            .join("vistora-library-index.json")
    );
}

#[cfg(unix)]
#[test]
fn save_to_rejects_symlinked_profile_dir_escaping_state_home() {
    let dir = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("outside tempdir");
    let profiles = dir.path().join("profiles");
    std::fs::create_dir_all(&profiles).expect("mkdir profiles");
    std::os::unix::fs::symlink(outside.path(), profiles.join("alice")).expect("plant symlink");
    let path = profiles.join("alice").join("vistora-library-index.json");

    let result = save_to(&path, &BTreeMap::new());
    assert!(result.is_err(), "symlinked profile dir must be rejected");
    assert!(
        matches!(result, Err(ServiceError::Containment(_))),
        "symlinked profile dir must fail with Containment: {result:?}"
    );
    assert!(
        !outside.path().join("vistora-library-index.json").exists(),
        "no write may escape through the symlink"
    );
}

#[test]
fn empty_index_roundtrips() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("nested/vistora-library-index.json");
    save_to(&path, &BTreeMap::new()).expect("save empty index");
    assert_eq!(load_from(&path), LibraryIndex::default());
}

#[test]
fn ctx_save_then_load_round_trips_named_profile_under_temp_state_home() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = super::super::super::super::StateHomeGuard::set(dir.path());
    let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let mut entries = BTreeMap::new();
    entries.insert("/lib/Bravo (2002).mkv".to_string(), sample_entry("Bravo"));

    save(&ctx, &entries).expect("save ctx index");
    assert_eq!(
        ctx.path(INDEX_FILE_NAME),
        dir.path()
            .join("playr")
            .join("profiles")
            .join("alice")
            .join(INDEX_FILE_NAME)
    );
    assert_eq!(load(&ctx).entries, entries);
    let default_ctx = ProfileContext::from_validated_slug(None);
    assert!(
        load(&default_ctx).entries.is_empty(),
        "default profile sees no named-profile index"
    );
}
