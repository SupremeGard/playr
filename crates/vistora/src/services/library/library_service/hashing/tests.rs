use std::collections::BTreeMap;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::super::duplicate_types::{DuplicateClassification, DuplicateHashState};
use super::super::duplicates::{duplicate_summary, group_duplicates, prune_stale_hashes};
use super::super::scan::CancelToken;
use super::{FileHash, HashCache, HashTarget, duplicate_hash_targets, hash_candidate_files};
use crate::services::{MediaKind, MediaRef};

fn at_secs(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs)
}

fn dup_ref(
    path: &str,
    title: &str,
    year: Option<i64>,
    kind: MediaKind,
    added_at: Option<SystemTime>,
) -> MediaRef {
    MediaRef {
        id: path.to_string(),
        title: title.to_string(),
        year,
        kind,
        source_label: "Local Library".to_string(),
        play_target: Some(path.to_string()),
        added_at,
        ..MediaRef::default()
    }
}

fn sizes_of(pairs: &[(&str, u64)]) -> BTreeMap<String, u64> {
    pairs
        .iter()
        .map(|(path, size)| ((*path).to_string(), *size))
        .collect()
}

fn empty_hashes() -> HashCache {
    HashCache::new()
}

#[test]
fn issue62_equal_hashes_upgrade_to_exact_and_mark_members() {
    let stamp = at_secs(1_700_000_000);
    let items = vec![
        dup_ref(
            "/lib/a/Film (2005).mkv",
            "Film (2005)",
            Some(2005),
            MediaKind::LocalVideo,
            Some(stamp),
        ),
        dup_ref(
            "/lib/b/Film (2005).mkv",
            "Film (2005)",
            Some(2005),
            MediaKind::LocalVideo,
            Some(stamp),
        ),
        dup_ref(
            "/lib/c/Film (2005).mkv",
            "Film (2005)",
            Some(2005),
            MediaKind::LocalVideo,
            Some(stamp),
        ),
    ];
    let sizes = sizes_of(&[
        ("/lib/a/Film (2005).mkv", 100),
        ("/lib/b/Film (2005).mkv", 100),
        ("/lib/c/Film (2005).mkv", 100),
    ]);
    let mut hashes = HashCache::new();
    for (path, hash) in [
        ("/lib/a/Film (2005).mkv", "aa".repeat(32)),
        ("/lib/b/Film (2005).mkv", "aa".repeat(32)),
        ("/lib/c/Film (2005).mkv", "bb".repeat(32)),
    ] {
        hashes.insert(
            path.to_string(),
            FileHash {
                path: path.to_string(),
                sha256: hash,
                size: Some(100),
                modified: Some(stamp),
            },
        );
    }
    let groups = group_duplicates(&items, &sizes, &hashes);
    assert_eq!(groups.len(), 1);
    assert_eq!(
        groups[0].classification,
        DuplicateClassification::ExactDuplicate
    );
    assert!(matches!(
        groups[0].members[0].hash_state,
        DuplicateHashState::ExactMatch(_)
    ));
    assert!(matches!(
        groups[0].members[1].hash_state,
        DuplicateHashState::ExactMatch(_)
    ));
    assert!(matches!(
        groups[0].members[2].hash_state,
        DuplicateHashState::Hashed(_)
    ));
    let summary = duplicate_summary(&groups);
    assert_eq!(summary.exact_duplicates, 1);
    assert_eq!(
        summary.line(),
        "1 group \u{b7} 1 likely duplicate \u{b7} 1 exact by hash"
    );

    let unhashed_groups = group_duplicates(&items, &sizes, &empty_hashes());
    let targets = duplicate_hash_targets(&unhashed_groups, &HashCache::new());
    assert_eq!(targets.len(), 3);
    let targets = duplicate_hash_targets(&groups, &hashes);
    assert_eq!(targets.len(), 0, "already-validated hashes are not redone");
}

#[test]
fn issue62_hash_targets_only_cover_shared_sizes() {
    let items = vec![
        dup_ref(
            "/lib/a/Film (2005).mkv",
            "Film (2005)",
            Some(2005),
            MediaKind::LocalVideo,
            None,
        ),
        dup_ref(
            "/lib/b/Film (2005).mkv",
            "Film (2005)",
            Some(2005),
            MediaKind::LocalVideo,
            None,
        ),
        dup_ref(
            "/lib/c/Film (2005).mkv",
            "Film (2005)",
            Some(2005),
            MediaKind::LocalVideo,
            None,
        ),
    ];
    let sizes = sizes_of(&[
        ("/lib/a/Film (2005).mkv", 100),
        ("/lib/b/Film (2005).mkv", 100),
        ("/lib/c/Film (2005).mkv", 50),
    ]);
    let groups = group_duplicates(&items, &sizes, &empty_hashes());
    let targets = duplicate_hash_targets(&groups, &empty_hashes());
    let paths: Vec<&str> = targets.iter().map(|target| target.path.as_str()).collect();
    assert_eq!(
        paths,
        ["/lib/a/Film (2005).mkv", "/lib/b/Film (2005).mkv"],
        "identical content requires identical size; the 50-byte variant is never read"
    );
}

#[test]
fn issue62_stale_hashes_are_ignored_and_pruned_on_stamp_change() {
    let hashed_at = at_secs(1_700_000_000);
    let touched_at = at_secs(1_700_000_500);
    let items = vec![
        dup_ref(
            "/lib/a/Film (2005).mkv",
            "Film (2005)",
            Some(2005),
            MediaKind::LocalVideo,
            Some(touched_at),
        ),
        dup_ref(
            "/lib/b/Film (2005).mkv",
            "Film (2005)",
            Some(2005),
            MediaKind::LocalVideo,
            Some(hashed_at),
        ),
    ];
    let sizes = sizes_of(&[
        ("/lib/a/Film (2005).mkv", 100),
        ("/lib/b/Film (2005).mkv", 100),
    ]);
    let mut hashes = HashCache::new();
    hashes.insert(
        "/lib/a/Film (2005).mkv".to_string(),
        FileHash {
            path: "/lib/a/Film (2005).mkv".to_string(),
            sha256: "aa".repeat(32),
            size: Some(100),
            modified: Some(hashed_at),
        },
    );
    hashes.insert(
        "/lib/b/Film (2005).mkv".to_string(),
        FileHash {
            path: "/lib/b/Film (2005).mkv".to_string(),
            sha256: "aa".repeat(32),
            size: Some(100),
            modified: Some(hashed_at),
        },
    );
    hashes.insert(
        "/lib/gone/Film (2005).mkv".to_string(),
        FileHash {
            path: "/lib/gone/Film (2005).mkv".to_string(),
            sha256: "cc".repeat(32),
            size: Some(100),
            modified: Some(hashed_at),
        },
    );
    let groups = group_duplicates(&items, &sizes, &hashes);
    assert_eq!(groups.len(), 1);
    assert_eq!(
        groups[0].classification,
        DuplicateClassification::LikelyDuplicate,
        "a stale hash must not upgrade the group to exact"
    );
    assert_eq!(
        groups[0].members[0].hash_state,
        DuplicateHashState::NotHashed
    );
    assert!(matches!(
        groups[0].members[1].hash_state,
        DuplicateHashState::Hashed(_)
    ));

    prune_stale_hashes(&mut hashes, &items, &sizes);
    assert_eq!(hashes.len(), 1, "stale and vanished entries dropped");
    assert!(hashes.contains_key("/lib/b/Film (2005).mkv"));
}

fn hash_target_for(path: &Path) -> HashTarget {
    let meta = std::fs::metadata(path).expect("fixture metadata");
    HashTarget {
        path: path.display().to_string(),
        size: Some(meta.len()),
        modified: meta.modified().ok(),
    }
}

#[test]
fn issue62_hashing_matches_known_sha256_vectors_in_chunks() {
    use sha2::{Digest, Sha256};

    let dir = tempfile::tempdir().expect("tempdir");
    let empty = dir.path().join("empty.mkv");
    let abc = dir.path().join("abc.mkv");
    let big = dir.path().join("big.mkv");
    std::fs::write(&empty, b"").expect("empty");
    std::fs::write(&abc, b"abc").expect("abc");
    let big_bytes = vec![b'x'; 200_000];
    std::fs::write(&big, &big_bytes).expect("big");
    let targets = vec![
        hash_target_for(&empty),
        hash_target_for(&abc),
        hash_target_for(&big),
    ];
    let progress = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = std::sync::Arc::clone(&progress);
    let outcome = hash_candidate_files(&targets, &CancelToken::new(), &|| false, &move |step| {
        seen.lock().expect("progress lock").push(step);
    });
    assert!(!outcome.cancelled);
    assert!(!outcome.aborted_for_playback);
    assert_eq!(outcome.failed_files, 0);
    assert_eq!(outcome.hashes.len(), 3);
    assert_eq!(
        outcome.hashes[0].sha256,
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        outcome.hashes[1].sha256,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let mut hasher = Sha256::new();
    hasher.update(&big_bytes);
    assert_eq!(outcome.hashes[2].sha256, format!("{:x}", hasher.finalize()));
    let progress = progress.lock().expect("progress lock");
    assert_eq!(progress.len(), 3);
    assert_eq!(progress[2].completed, 3);
    assert_eq!(progress[2].total, 3);
}

#[test]
fn issue62_hashing_cancellation_stops_mid_job_keeping_partial_results() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut targets = Vec::new();
    for index in 0..3 {
        let file = dir.path().join(format!("film{index}.mkv"));
        std::fs::write(&file, b"data").expect("fixture");
        targets.push(hash_target_for(&file));
    }
    let token = CancelToken::new();
    let canceller = token.clone();
    let outcome = hash_candidate_files(&targets, &token, &|| false, &move |step| {
        if step.completed >= 1 {
            canceller.cancel();
        }
    });
    assert!(outcome.cancelled);
    assert_eq!(outcome.hashes.len(), 1, "the finished file keeps its hash");
    assert_eq!(outcome.completed_files, 1);

    let token = CancelToken::new();
    token.cancel();
    let outcome = hash_candidate_files(&targets, &token, &|| false, &|_| {});
    assert!(outcome.cancelled);
    assert_eq!(outcome.hashes, [] as [FileHash; 0]);
    assert_eq!(outcome.completed_files, 0);
}

#[test]
fn issue62_hashing_aborts_when_playback_starts_and_skips_unreadable() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut targets = Vec::new();
    for index in 0..3 {
        let file = dir.path().join(format!("film{index}.mkv"));
        std::fs::write(&file, b"data").expect("fixture");
        targets.push(hash_target_for(&file));
    }
    let blocked = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let shared = std::sync::Arc::clone(&blocked);
    let outcome = hash_candidate_files(
        &targets,
        &CancelToken::new(),
        &move || shared.load(std::sync::atomic::Ordering::Relaxed),
        &move |step| {
            if step.completed >= 1 {
                blocked.store(true, std::sync::atomic::Ordering::Relaxed);
            }
        },
    );
    assert!(outcome.aborted_for_playback);
    assert!(!outcome.cancelled);
    assert_eq!(outcome.hashes.len(), 1);

    let mut targets = vec![hash_target_for(&dir.path().join("film0.mkv"))];
    targets.push(HashTarget {
        path: dir.path().join("missing.mkv").display().to_string(),
        size: Some(4),
        modified: Some(at_secs(1_700_000_000)),
    });
    targets.push(hash_target_for(&dir.path().join("film1.mkv")));
    let outcome = hash_candidate_files(&targets, &CancelToken::new(), &|| false, &|_| {});
    assert_eq!(outcome.failed_files, 1);
    assert_eq!(outcome.hashes.len(), 2);
    assert_eq!(outcome.completed_files, 3);
}
