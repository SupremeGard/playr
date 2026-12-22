use std::collections::HashMap;

use super::data::{HistoryEntry, HistoryKind};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct HistoryKey {
    pub(super) title: String,
    pub(super) kind: HistoryKind,
    pub(super) season: Option<u32>,
    pub(super) episode: Option<u32>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct HistoryIndex {
    pub(super) dedup: HashMap<HistoryKey, usize>,
    pub(super) by_title: HashMap<String, usize>,
    pub(super) latest: Option<usize>,
    pub(super) indexed_len: usize,
}

impl HistoryIndex {
    pub(super) fn rebuild(entries: &[HistoryEntry]) -> Self {
        let mut index = Self::default();
        for (position, entry) in entries.iter().enumerate() {
            let key = entry.dedup_key();
            let title = key.title.clone();
            index.dedup.entry(key).or_insert(position);
            index.note_best(entries, position, &title);
        }
        index.indexed_len = entries.len();
        index
    }

    pub(super) fn note_best(&mut self, entries: &[HistoryEntry], position: usize, title: &str) {
        let played_at = entries[position].played_at;
        let better_title = self.by_title.get(title).copied().is_none_or(|best| {
            let best_at = entries[best].played_at;
            played_at > best_at || (played_at == best_at && position > best)
        });
        if better_title {
            self.by_title.insert(title.to_string(), position);
        }
        let better_latest = self.latest.is_none_or(|best| {
            let best_at = entries[best].played_at;
            played_at > best_at || (played_at == best_at && position > best)
        });
        if better_latest {
            self.latest = Some(position);
        }
    }
}
