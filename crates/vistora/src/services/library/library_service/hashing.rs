use std::collections::BTreeMap;
use std::io::Read as _;
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use super::duplicate_types::DuplicateGroup;
use super::duplicates::validated_hash;
use super::scan::CancelToken;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FileHash {
    pub path: String,
    pub sha256: String,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
}

pub(crate) type HashCache = BTreeMap<String, FileHash>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HashTarget {
    pub path: String,
    pub size: Option<u64>,
    pub modified: Option<SystemTime>,
}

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

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct HashProgress {
    pub completed: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct HashJobOutcome {
    pub hashes: Vec<FileHash>,
    pub completed_files: usize,
    pub failed_files: usize,
    pub cancelled: bool,
    pub aborted_for_playback: bool,
}

enum HashInterrupt {
    Cancelled,
    AbortedForPlayback,
}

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
mod tests;
