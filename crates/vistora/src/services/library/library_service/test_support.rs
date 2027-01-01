use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::hashing::HashCache;
use crate::services::{MediaKind, MediaRef};

pub(crate) fn at_secs(secs: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(secs)
}

pub(crate) fn dup_ref(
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

pub(crate) fn sizes_of(pairs: &[(&str, u64)]) -> BTreeMap<String, u64> {
    pairs
        .iter()
        .map(|(path, size)| ((*path).to_string(), *size))
        .collect()
}

pub(crate) fn empty_hashes() -> HashCache {
    HashCache::new()
}
