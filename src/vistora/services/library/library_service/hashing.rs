//! Content hashing for duplicate verification: cache types, targets, and jobs.

use std::collections::BTreeMap;
use std::io::Read as _;
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use super::duplicate_types::DuplicateGroup;
use super::duplicates::validated_hash;
use super::scan::CancelToken;

/// One validated content hash (issue #62): the SHA-256 of a file plus
/// the `(size, mtime)` scan stamp it was validated against. A hash is
/// only ever attached to a group member while both stamp fields still
/// match that member's scan stamp exactly; a touched/resized file
/// makes the entry stale and it is ignored (and pruned).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileHash {
    /// File path the hash was computed for (the member's path string).
    pub path: String,
    /// Lowercase hex SHA-256 of the full file contents.
    pub sha256: String,
    /// File size when the hash was computed.
    pub size: Option<u64>,
    /// File modified time when the hash was computed.
    pub modified: Option<SystemTime>,
}

/// In-memory hash cache (issue #62): member path → validated hash.
/// Deliberately NOT persisted in the library index for this slice —
/// hashes recompute on demand after a restart, and stale entries are
/// dropped by [`prune_stale_hashes`] whenever a scan completes.
pub(crate) type HashCache = BTreeMap<String, FileHash>;

/// One file an opt-in hashing job should read (issue #62): a group
/// member plus the scan stamp its hash must validate against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HashTarget {
    /// File path to read.
    pub path: String,
    /// Expected size from the scan/index stamp, when known.
    pub size: Option<u64>,
    /// Expected modified time from the scan stamp, when known.
    pub modified: Option<SystemTime>,
}

/// The files worth hashing for `groups` (issue #62): members of a
/// shared-size subgroup only (identical content implies identical
/// size, so reading a different-size variant can never prove an
/// exact duplicate), with a known scan size, and without an already
/// validated hash. Deterministic path order; pure.
#[must_use]
pub(crate) fn duplicate_hash_targets(
    groups: &[DuplicateGroup],
    hashes: &HashCache,
) -> Vec<HashTarget> {
    let mut targets: Vec<HashTarget> = Vec::new();
    let mut seen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for group in groups {
        let mut size_counts: BTreeMap<u64, usize> = BTreeMap::new();
        for member in &group.members {
            if let Some(size) = member.size {
                *size_counts.entry(size).or_default() += 1;
            }
        }
        for member in &group.members {
            let Some(size) = member.size else {
                continue;
            };
            if size_counts.get(&size).copied().unwrap_or(0) < 2 {
                continue;
            }
            if member.hash_state.sha256().is_some()
                || validated_hash(&member.media, member.size, hashes).is_some()
            {
                continue;
            }
            let path = member.path().to_string();
            if seen.insert(path.clone()) {
                targets.push(HashTarget {
                    path,
                    size: member.size,
                    modified: member.media.added_at,
                });
            }
        }
    }
    targets.sort_by(|a, b| a.path.cmp(&b.path));
    targets
}

/// Running counts from a hashing job (issue #62): files finished (or
/// failed) so far, and the job's total. Totals are known upfront
/// here (the candidate list is fixed at job start), unlike a scan
/// walk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct HashProgress {
    /// Targets processed so far (hashed, skipped, or failed).
    pub completed: usize,
    /// Targets in this job.
    pub total: usize,
}

/// Outcome of [`hash_candidate_files`] (issue #62). Partial hashes
/// are kept on cancellation/abort: each finished file's digest is
/// valid for the stamp it was read under, and grouping revalidates
/// before attaching any of them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HashJobOutcome {
    /// Validated hashes for the files finished before the job ended.
    pub hashes: Vec<FileHash>,
    /// Targets processed (hashed or failed) before the job ended.
    pub completed_files: usize,
    /// Targets that could not be hashed (unreadable, or their
    /// on-disk stamp no longer matched the scan stamp).
    pub failed_files: usize,
    /// The job stopped early because its cancel token fired.
    pub cancelled: bool,
    /// The job stopped early because `should_abort` fired (playback
    /// started; see [`hash_candidate_files`]).
    pub aborted_for_playback: bool,
}

/// Why a single-file hash stopped (issue #62, internal).
enum HashInterrupt {
    /// The cancel token fired.
    Cancelled,
    /// The abort predicate fired (playback started).
    AbortedForPlayback,
}

/// Hash one target file: stream it through SHA-256 in chunks,
/// polling cancellation/abort before every chunk. Returns `Ok(None)`
/// for a file that cannot be hashed (unreadable, or its current
/// `(size, mtime)` no longer matches the expected scan stamp — the
/// file changed since the scan, so a digest computed now could not
/// be validated against the member later). Read-only: the file is
/// opened for reading only and never modified. Filesystem work:
/// call from a background executor only.
fn hash_one_file(
    target: &HashTarget,
    cancel: &CancelToken,
    should_abort: &(dyn Fn() -> bool + Send + Sync),
) -> Result<Option<FileHash>, HashInterrupt> {
    const CHUNK_BYTES: usize = 64 * 1024;

    if cancel.is_cancelled() {
        return Err(HashInterrupt::Cancelled);
    }
    if should_abort() {
        return Err(HashInterrupt::AbortedForPlayback);
    }
    let Ok(mut file) = std::fs::File::open(&target.path) else {
        return Ok(None);
    };
    let metadata = file.metadata().ok();
    let actual_size = metadata.as_ref().map(std::fs::Metadata::len);
    let actual_modified = metadata.and_then(|meta| meta.modified().ok());
    if target.size.is_some() && actual_size != target.size {
        return Ok(None);
    }
    if target.modified.is_some() && actual_modified != target.modified {
        return Ok(None);
    }

    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; CHUNK_BYTES];
    loop {
        if cancel.is_cancelled() {
            return Err(HashInterrupt::Cancelled);
        }
        if should_abort() {
            return Err(HashInterrupt::AbortedForPlayback);
        }
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => hasher.update(&buffer[..read]),
            Err(_) => return Ok(None),
        }
    }
    Ok(Some(FileHash {
        path: target.path.clone(),
        sha256: format!("{:x}", hasher.finalize()),
        size: actual_size,
        modified: actual_modified,
    }))
}

/// Hash every target's full contents with streaming SHA-256
/// (issue #62): each file is read in 64 KiB chunks on the caller's
/// (background) thread, polling `cancel` and `should_abort` before
/// every file and every chunk, so cancellation is prompt even
/// mid-file. `should_abort` is the never-during-playback guard: the
/// shell refuses to START a job while a player session is active and
/// then flips a shared flag the moment one starts, and this job
/// aborts (keeping finished hashes) as soon as it observes it.
/// `on_progress` fires after each processed target. Read-only —
/// target files are opened for reading only, never modified.
/// Filesystem work: call from a background executor only.
#[must_use]
pub(crate) fn hash_candidate_files(
    targets: &[HashTarget],
    cancel: &CancelToken,
    should_abort: &(dyn Fn() -> bool + Send + Sync),
    on_progress: &(dyn Fn(HashProgress) + Send + Sync),
) -> HashJobOutcome {
    let mut outcome = HashJobOutcome::default();
    for target in targets {
        if cancel.is_cancelled() {
            outcome.cancelled = true;
            break;
        }
        if should_abort() {
            outcome.aborted_for_playback = true;
            break;
        }
        match hash_one_file(target, cancel, should_abort) {
            Ok(Some(hash)) => outcome.hashes.push(hash),
            Ok(None) => outcome.failed_files += 1,
            Err(HashInterrupt::Cancelled) => {
                outcome.cancelled = true;
                break;
            }
            Err(HashInterrupt::AbortedForPlayback) => {
                outcome.aborted_for_playback = true;
                break;
            }
        }
        outcome.completed_files += 1;
        on_progress(HashProgress {
            completed: outcome.completed_files,
            total: targets.len(),
        });
    }
    outcome
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::super::duplicate_types::{DuplicateClassification, DuplicateHashState};
    use super::super::duplicates::{duplicate_summary, group_duplicates, prune_stale_hashes};
    use super::super::scan::CancelToken;
    use super::{FileHash, HashCache, HashTarget, duplicate_hash_targets, hash_candidate_files};
    use crate::vistora::services::{MediaKind, MediaRef};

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

        // Hash targets: only same-size members of groups, skipping
        // members whose hash is already validated. Groups built
        // without hashes target all three; the hashed groups target
        // none (their members already carry validated states).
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
        // File was touched after hashing: its scan stamp no longer
        // matches the cached hash stamp.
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
        let outcome =
            hash_candidate_files(&targets, &CancelToken::new(), &|| false, &move |step| {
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

        // A token cancelled before the job starts hashes nothing.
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

        // An unreadable candidate is skipped and counted, not fatal.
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
}
