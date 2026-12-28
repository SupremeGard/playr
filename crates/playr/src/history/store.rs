use serde_json::{Map, Value};
use tracing::debug;

#[cfg(test)]
use super::data::HistoryKind;
use super::data::{FORMAT_VERSION, HistoryEntry};
use super::index::HistoryIndex;
#[cfg(test)]
use super::index::HistoryKey;
use crate::util::normalize;

/// Watch history with an in-memory deduplication index.
#[derive(Debug, Clone, Default)]
pub struct History {
    /// History entries, most records kept in insertion order.
    pub entries: Vec<HistoryEntry>,
    index: HistoryIndex,
}

impl PartialEq for History {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
    }
}

impl Eq for History {}

impl History {
    pub(super) fn from_entries(entries: Vec<HistoryEntry>) -> Self {
        let index = HistoryIndex::rebuild(&entries);
        Self { entries, index }
    }

    const fn index_is_current(&self) -> bool {
        self.index.indexed_len == self.entries.len()
    }

    fn sync_index(&mut self) {
        if !self.index_is_current() {
            self.index = HistoryIndex::rebuild(&self.entries);
        }
    }

    /// Record a play, merging it into an existing entry when applicable.
    ///
    /// Returns whether the history changed.
    pub fn record(&mut self, entry: HistoryEntry) -> bool {
        self.sync_index();
        let key = entry.dedup_key();
        if let Some(position) = self.index.dedup.get(&key).copied() {
            if entry.played_at < self.entries[position].played_at {
                return false;
            }
            let existing = &mut self.entries[position];
            let play_count = existing.play_count.saturating_add(entry.play_count.max(1));
            let watched_secs = existing.watched_secs.saturating_add(entry.watched_secs);
            let duration_secs = entry.duration_secs.or(existing.duration_secs);
            let completed = entry.completed.or(existing.completed);
            *existing = entry;
            existing.play_count = play_count;
            existing.watched_secs = watched_secs;
            existing.duration_secs = duration_secs;
            existing.completed = completed;
            self.index.note_best(&self.entries, position, &key.title);
            return true;
        }
        let mut entry = entry;
        entry.play_count = entry.play_count.max(1);
        let position = self.entries.len();
        self.entries.push(entry);
        self.index.dedup.insert(key.clone(), position);
        self.index.note_best(&self.entries, position, &key.title);
        self.index.indexed_len = self.entries.len();
        true
    }

    pub(crate) fn last_played(&self, title: &str) -> Option<&HistoryEntry> {
        let needle = normalize(title);
        if self.index_is_current() {
            return self
                .index
                .by_title
                .get(&needle)
                .and_then(|&position| self.entries.get(position));
        }
        self.entries
            .iter()
            .filter(|entry| normalize(&entry.title) == needle)
            .max_by_key(|entry| entry.played_at)
    }

    pub(crate) fn latest(&self) -> Option<&HistoryEntry> {
        if self.index_is_current() {
            return self
                .index
                .latest
                .and_then(|position| self.entries.get(position));
        }
        self.entries.iter().max_by_key(|entry| entry.played_at)
    }

    #[cfg(test)]
    pub(crate) fn is_watched(&self, title: &str, season: u32, episode: u32) -> bool {
        let needle = normalize(title);
        if self.index_is_current() {
            return self.index.dedup.contains_key(&HistoryKey {
                title: needle,
                kind: HistoryKind::Episode,
                season: Some(season),
                episode: Some(episode),
            });
        }
        self.entries.iter().any(|entry| {
            entry.kind == HistoryKind::Episode
                && normalize(&entry.title) == needle
                && entry.season == Some(season)
                && entry.episode == Some(episode)
        })
    }

    /// Serialize this history to its persisted JSON value.
    pub fn to_json_value(&self) -> Value {
        let mut object = Map::new();
        object.insert("version".to_string(), Value::from(FORMAT_VERSION));
        object.insert(
            "entries".to_string(),
            Value::Array(
                self.entries
                    .iter()
                    .map(HistoryEntry::to_json_value)
                    .collect(),
            ),
        );
        Value::Object(object)
    }

    /// Decode a history from its persisted JSON value.
    pub fn from_json_value(value: &Value) -> Self {
        let Some(object) = value.as_object() else {
            debug!("history: top level is not a JSON object; starting empty");
            return Self::default();
        };
        let version = object.get("version").and_then(Value::as_u64);
        if version != Some(FORMAT_VERSION) {
            debug!(
                version = ?object.get("version"),
                supported = FORMAT_VERSION,
                "history: missing or unsupported version; starting empty"
            );
            return Self::default();
        }
        let Some(raw_entries) = object.get("entries").and_then(Value::as_array) else {
            debug!("history: missing or non-array entries; starting empty");
            return Self::default();
        };
        let mut entries = Vec::with_capacity(raw_entries.len());
        for raw in raw_entries {
            match HistoryEntry::from_json_value(raw) {
                Some(entry) => entries.push(entry),
                None => {
                    debug!(entry = %raw, "history: skipping malformed entry");
                }
            }
        }
        Self::from_entries(entries)
    }

    #[cfg(test)]
    pub(crate) fn to_json_str(&self) -> String {
        serde_json::to_string(&self.to_json_value()).unwrap_or_else(|error| {
            debug!(%error, "history: serialization failed");
            "{}".to_string()
        })
    }

    /// Decode a history from a JSON string.
    #[cfg(any(feature = "frontend-api", test))]
    pub fn from_json_str(text: &str) -> Self {
        match serde_json::from_str::<Value>(text) {
            Ok(value) => Self::from_json_value(&value),
            Err(error) => {
                debug!(%error, "history: unparseable JSON; starting empty");
                Self::default()
            }
        }
    }
}
