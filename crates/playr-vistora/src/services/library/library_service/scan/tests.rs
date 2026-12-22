use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use super::super::duplicate_types::DuplicateClassification;
use super::super::duplicates::group_duplicates;
use super::super::hashing::HashCache;
use super::{
    CancelToken, IndexedScanOutcome, list_local_indexed_at, list_local_with_report,
    missing_local_file_reason,
};
use crate::services::MediaRef;

fn empty_hashes() -> HashCache {
    HashCache::new()
}

#[test]
fn list_local_with_report_surfaces_a_missing_settings_dir() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("Sintel (2010).mkv"), b"x").expect("film");
    let missing = dir.path().join("no-such-folder");
    let settings = vec![
        dir.path().to_string_lossy().into_owned(),
        missing.to_string_lossy().into_owned(),
    ];

    let (items, report) = list_local_with_report(&settings);
    assert_eq!(items.len(), 1, "the reachable film is still listed");
    assert_eq!(report.missing_dirs, vec![missing.clone()]);
    let line = report
        .summary_line()
        .expect("a missing configured dir must produce a specific line");
    assert!(
        line.contains(&missing.display().to_string()),
        "line names the missing dir, got: {line}"
    );
    assert!(
        line.contains("not found"),
        "line says what happened: {line}"
    );
}

#[test]
fn list_local_with_report_clean_scan_has_no_summary_line() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("Sintel (2010).mkv"), b"x").expect("film");
    let settings = vec![dir.path().to_string_lossy().into_owned()];

    let (items, report) = list_local_with_report(&settings);
    assert_eq!(items.len(), 1);
    assert!(report.is_clean());
    assert_eq!(report.summary_line(), None);
}

fn set_mtime(path: &Path, secs: u64) {
    let file = std::fs::OpenOptions::new()
        .write(true)
        .open(path)
        .expect("open for set_times");
    file.set_times(std::fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(secs)))
        .expect("set mtime");
}

fn complete_items(outcome: IndexedScanOutcome) -> Vec<MediaRef> {
    match outcome {
        IndexedScanOutcome::Complete(items, _report, _sizes) => items,
        IndexedScanOutcome::Cancelled => panic!("scan unexpectedly cancelled"),
    }
}

#[test]
fn local_scan_preserves_release_title_punctuation_and_raw_play_target() {
    let dir = tempfile::tempdir().expect("tempdir");
    let movie_dir = dir.path().join("Spider-Man No Way Home");
    std::fs::create_dir_all(&movie_dir).expect("movie dir");
    let video = movie_dir.join("Spider.Man.No.Way.Home.2021.1080p.mp4");
    std::fs::write(&video, b"x").expect("video");
    let settings = vec![dir.path().to_string_lossy().into_owned()];
    let (items, _report) = list_local_with_report(&settings);
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].title, "Spider-Man No Way Home");
    assert_eq!(items[0].play_target, Some(video.display().to_string()));
}

#[test]
fn indexed_scan_reuses_cached_nfo_title_until_video_mtime_changes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let index_path = dir.path().join("state/vistora-library-index.json");
    let video = dir.path().join("Ugly-1999.mkv");
    std::fs::write(&video, b"video-bytes").expect("video");
    std::fs::write(
        dir.path().join("Ugly-1999.nfo"),
        "<movie><title>Pretty Title</title><year>2005</year></movie>",
    )
    .expect("nfo");
    let cover = dir.path().join("cover.jpg");
    std::fs::write(&cover, b"x").expect("cover");
    let settings = vec![dir.path().to_string_lossy().into_owned()];

    let first = complete_items(list_local_indexed_at(
        &settings,
        &index_path,
        &CancelToken::new(),
        &|_| {},
    ));
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].title, "Pretty Title");
    assert!(
        first[0].available,
        "files present in the walk are available"
    );
    assert_eq!(first[0].poster_path.as_deref(), Some(cover.as_path()));
    assert!(index_path.exists(), "index persisted beside the scan");

    std::fs::remove_file(dir.path().join("Ugly-1999.nfo")).expect("remove nfo");
    std::fs::remove_file(&cover).expect("remove cover");
    let second = complete_items(list_local_indexed_at(
        &settings,
        &index_path,
        &CancelToken::new(),
        &|_| {},
    ));
    assert_eq!(
        second[0].title, "Pretty Title",
        "cached title reused on stamp hit"
    );
    assert_eq!(
        second[0].poster_path.as_deref(),
        Some(cover.as_path()),
        "cached local artwork reused on stamp hit"
    );

    set_mtime(&video, 1_700_000_000);
    let third = complete_items(list_local_indexed_at(
        &settings,
        &index_path,
        &CancelToken::new(),
        &|_| {},
    ));
    assert_eq!(
        third[0].title, "Ugly",
        "mtime change forces a fresh parse (clean title)"
    );
}

#[test]
fn indexed_scan_drops_vanished_files_from_items_and_index() {
    let dir = tempfile::tempdir().expect("tempdir");
    let index_path = dir.path().join("state/vistora-library-index.json");
    std::fs::write(dir.path().join("Alpha (2001).mkv"), b"a").expect("a");
    let bravo = dir.path().join("Bravo (2002).mkv");
    std::fs::write(&bravo, b"b").expect("b");
    let settings = vec![dir.path().to_string_lossy().into_owned()];

    let first = complete_items(list_local_indexed_at(
        &settings,
        &index_path,
        &CancelToken::new(),
        &|_| {},
    ));
    assert_eq!(first.len(), 2);

    std::fs::remove_file(&bravo).expect("remove bravo");
    let second = complete_items(list_local_indexed_at(
        &settings,
        &index_path,
        &CancelToken::new(),
        &|_| {},
    ));
    assert_eq!(
        second.len(),
        1,
        "vanished file is not listed after a fresh scan"
    );
    assert!(second[0].title.contains("Alpha"));

    let index = crate::services::library::library_service::index::load_from(&index_path);
    assert_eq!(
        index.entries.len(),
        1,
        "vanished entry dropped from the index"
    );
    let key = index.entries.keys().next().expect("one entry");
    assert!(
        key.ends_with("Alpha (2001).mkv"),
        "remaining entry is Alpha: {key}"
    );
}

#[test]
fn indexed_scan_cancelled_leaves_previous_index_intact() {
    let dir = tempfile::tempdir().expect("tempdir");
    let index_path = dir.path().join("state/vistora-library-index.json");
    for index in 0..6 {
        std::fs::write(dir.path().join(format!("Film {index} (2020).mkv")), b"x").expect("film");
    }
    let settings = vec![dir.path().to_string_lossy().into_owned()];

    let first = complete_items(list_local_indexed_at(
        &settings,
        &index_path,
        &CancelToken::new(),
        &|_| {},
    ));
    assert_eq!(first.len(), 6);
    let index_bytes = std::fs::read(&index_path).expect("read index bytes");

    let token = CancelToken::new();
    let canceller = token.clone();
    let outcome = list_local_indexed_at(&settings, &index_path, &token, &move |progress| {
        if progress.files_seen >= 1 {
            canceller.cancel();
        }
    });
    assert!(
        matches!(outcome, IndexedScanOutcome::Cancelled),
        "cancelled walk reports Cancelled, not partial results"
    );
    assert_eq!(
        std::fs::read(&index_path).expect("read index bytes after cancel"),
        index_bytes,
        "cancelled scan must not rewrite the previous index"
    );

    let fresh_index = dir.path().join("state2/vistora-library-index.json");
    let token = CancelToken::new();
    token.cancel();
    let outcome = list_local_indexed_at(&settings, &fresh_index, &token, &|_| {});
    assert!(matches!(outcome, IndexedScanOutcome::Cancelled));
    assert!(
        !fresh_index.exists(),
        "pre-cancelled scan creates no index file"
    );
}

#[test]
fn indexed_scan_quarantines_corrupt_index_and_rebuilds() {
    let dir = tempfile::tempdir().expect("tempdir");
    let state = dir.path().join("state");
    std::fs::create_dir_all(&state).expect("mkdir state");
    let index_path = state.join("vistora-library-index.json");
    let garbage: &[u8] = b"\xff\xfe\x00 not json {";
    std::fs::write(&index_path, garbage).expect("write garbage index");
    let video = dir.path().join("Real Name (2010).mkv");
    std::fs::write(&video, b"x").expect("video");
    let settings = vec![dir.path().to_string_lossy().into_owned()];

    let items = complete_items(list_local_indexed_at(
        &settings,
        &index_path,
        &CancelToken::new(),
        &|_| {},
    ));
    assert_eq!(items.len(), 1, "corrupt index falls back to a full rebuild");
    assert!(
        video.exists(),
        "user media is never touched by index repair"
    );
    assert!(
        !index_path.exists() || {
            crate::services::library::library_service::index::load_from(&index_path)
                .entries
                .len()
                == 1
        }
    );

    let backups: Vec<PathBuf> = std::fs::read_dir(&state)
        .expect("read state dir")
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("vistora-library-index.json.corrupt-"))
        })
        .collect();
    assert_eq!(backups.len(), 1, "exactly one quarantine backup");
    assert_eq!(
        std::fs::read(&backups[0]).expect("read backup"),
        garbage,
        "the only copy of the corrupt index is preserved"
    );
}

#[test]
fn indexed_scan_write_failure_does_not_fail_the_scan() {
    let dir = tempfile::tempdir().expect("tempdir");
    let blocker = dir.path().join("blocker");
    std::fs::write(&blocker, b"not a dir").expect("blocker file");
    let index_path = blocker.join("vistora-library-index.json");
    std::fs::write(dir.path().join("Sintel (2010).mkv"), b"x").expect("film");
    let settings = vec![dir.path().to_string_lossy().into_owned()];

    let items = complete_items(list_local_indexed_at(
        &settings,
        &index_path,
        &CancelToken::new(),
        &|_| {},
    ));
    assert_eq!(
        items.len(),
        1,
        "uncached results are served when the index unwritable"
    );
    assert_eq!(items[0].title, "Sintel", "clean title");
}

#[test]
fn missing_local_file_reason_only_fires_for_missing_local_targets() {
    let dir = tempfile::tempdir().expect("tempdir");
    let present = dir.path().join("Present (2020).mkv");
    std::fs::write(&present, b"x").expect("present");
    let gone = dir.path().join("Gone (2021).mkv");

    let local = |path: &Path| MediaRef {
        id: path.display().to_string(),
        title: "Gone (2021)".to_string(),
        source_label: "Local Library".to_string(),
        play_target: Some(path.display().to_string()),
        ..MediaRef::default()
    };
    assert_eq!(missing_local_file_reason(&local(&present)), None);
    let reason = missing_local_file_reason(&local(&gone))
        .expect("deleted local file must explain itself at play time");
    assert!(
        reason.contains("Gone (2021)"),
        "reason names the title: {reason}"
    );
    assert!(
        reason.contains(&gone.display().to_string()),
        "reason names the missing path: {reason}"
    );

    let mut watchlist_ref = local(&gone);
    watchlist_ref.source_label = "Watchlist".to_string();
    assert!(
        missing_local_file_reason(&watchlist_ref).is_some(),
        "path-shaped targets are rechecked whatever the source label"
    );

    let catalog = MediaRef {
        title: "Sintel".to_string(),
        source_label: "Catalog".to_string(),
        play_target: Some("Sintel".to_string()),
        ..MediaRef::default()
    };
    assert_eq!(missing_local_file_reason(&catalog), None);
    let magnet = MediaRef {
        title: "Sintel".to_string(),
        source_label: "Stream".to_string(),
        play_target: Some("magnet:?xt=urn:btih:abc".to_string()),
        ..MediaRef::default()
    };
    assert_eq!(missing_local_file_reason(&magnet), None);
    let metadata_only = MediaRef {
        title: "Sintel".to_string(),
        source_label: "Local Library".to_string(),
        play_target: None,
        ..MediaRef::default()
    };
    assert_eq!(missing_local_file_reason(&metadata_only), None);

    let mut episode_ref = local(&gone);
    episode_ref.play_target = Some("Gone (2021) s01e01".to_string());
    assert_eq!(missing_local_file_reason(&episode_ref), None);
}

#[test]
fn missing_local_file_reason_accepts_video_and_audio_extensions_case_insensitively() {
    let media = |target: &str| MediaRef {
        title: "Missing".to_string(),
        source_label: "Catalog".to_string(),
        play_target: Some(target.to_string()),
        ..MediaRef::default()
    };
    for target in [
        "/media/missing.MKV",
        "/media/missing.mp4",
        "/media/missing.MP3",
        "/media/missing.wma",
    ] {
        assert!(
            missing_local_file_reason(&media(target)).is_some(),
            "{target}"
        );
    }
    for target in [
        "/media/missing.srt",
        "/media/missing.txt",
        "/media/missing.m3u8",
    ] {
        assert_eq!(missing_local_file_reason(&media(target)), None, "{target}");
    }
}

#[test]
fn issue62_indexed_scan_sizes_feed_grouping_across_release_names() {
    let dir = tempfile::tempdir().expect("tempdir");
    let index_path = dir.path().join("state/vistora-library-index.json");
    let a_dir = dir.path().join("a");
    let b_dir = dir.path().join("b");
    std::fs::create_dir_all(&a_dir).expect("mkdir a");
    std::fs::create_dir_all(&b_dir).expect("mkdir b");
    std::fs::write(
        a_dir.join("Sintel.2010.1080p.BluRay.x264.mkv"),
        b"0123456789",
    )
    .expect("a copy");
    std::fs::write(b_dir.join("Sintel (2010).mkv"), b"9876543210").expect("b copy");
    std::fs::write(dir.path().join("Other (2020).mkv"), b"short").expect("other");
    let settings = vec![dir.path().to_string_lossy().into_owned()];

    let (items, sizes) =
        match list_local_indexed_at(&settings, &index_path, &CancelToken::new(), &|_| {}) {
            IndexedScanOutcome::Complete(items, _report, sizes) => (items, sizes),
            IndexedScanOutcome::Cancelled => panic!("scan unexpectedly cancelled"),
        };
    assert_eq!(items.len(), 3);
    assert_eq!(sizes.len(), 3, "every scanned file carries its walk size");

    let groups = group_duplicates(&items, &sizes, &empty_hashes());
    assert_eq!(groups.len(), 1, "the two Sintel rips group, Other does not");
    assert_eq!(groups[0].normalized_title, "sintel");
    assert_eq!(
        groups[0].classification,
        DuplicateClassification::LikelyDuplicate
    );
    assert!(
        groups[0]
            .members
            .iter()
            .all(|member| member.size == Some(10))
    );
}
