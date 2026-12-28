use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::progress::resumable_position_fields;
use crate::services::error::Result;
use crate::services::{ProfileContext, guarded_profile_path, load_json_from, save_json_to};

pub(crate) const VIEWING_RESUME_FILE: &str = "vistora-viewing-resume.json";
const FORMAT_VERSION: u64 = 1;
const MAX_RESUME_ENTRIES: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct TorrentResumeKey {
    infohash: String,
    file_index: u32,
}

impl TorrentResumeKey {
    #[must_use]
    pub(crate) fn new(infohash: &str, file_index: u32) -> Option<Self> {
        Some(Self {
            infohash: normalize_infohash(infohash)?,
            file_index,
        })
    }

    #[must_use]
    pub(crate) fn infohash(&self) -> &str {
        &self.infohash
    }

    #[must_use]
    pub(crate) const fn file_index(&self) -> u32 {
        self.file_index
    }
}

fn normalize_infohash(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (trimmed.len() == 40 && trimmed.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| trimmed.to_ascii_lowercase())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ResumeRecord {
    position_secs: u64,
    duration_secs: Option<u64>,
    completed: Option<bool>,
    updated_at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ViewingResumeUpdate {
    pub(crate) key: TorrentResumeKey,
    pub(crate) position_secs: u64,
    pub(crate) duration_secs: Option<u64>,
    pub(crate) completed: Option<bool>,
    pub(crate) updated_at: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TorrentResumeDecision {
    Missing,
    Resumable(u64),
    Suppressed,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ViewingResumeStore {
    entries: BTreeMap<TorrentResumeKey, ResumeRecord>,
}

impl ViewingResumeStore {
    #[must_use]
    pub(crate) fn lookup(&self, key: &TorrentResumeKey) -> TorrentResumeDecision {
        let Some(record) = self.entries.get(key) else {
            return TorrentResumeDecision::Missing;
        };
        resumable_position_fields(
            Some(record.position_secs),
            record.duration_secs,
            record.completed,
        )
        .map_or(TorrentResumeDecision::Suppressed, |position| {
            TorrentResumeDecision::Resumable(position)
        })
    }

    pub(crate) fn apply(&mut self, update: &ViewingResumeUpdate) -> bool {
        if self
            .entries
            .get(&update.key)
            .is_some_and(|existing| existing.updated_at > update.updated_at)
        {
            return false;
        }
        self.entries.insert(
            update.key.clone(),
            ResumeRecord {
                position_secs: update.position_secs,
                duration_secs: update.duration_secs,
                completed: update.completed,
                updated_at: update.updated_at,
            },
        );
        self.prune();
        true
    }

    pub(crate) fn apply_all(&mut self, updates: &[ViewingResumeUpdate]) {
        for update in updates {
            self.apply(update);
        }
    }

    pub(crate) fn merge_loaded(&mut self, loaded: Self) {
        for (key, record) in loaded.entries {
            if self
                .entries
                .get(&key)
                .is_some_and(|existing| existing.updated_at >= record.updated_at)
            {
                continue;
            }
            self.entries.insert(key, record);
        }
        self.prune();
    }

    fn prune(&mut self) {
        if self.entries.len() <= MAX_RESUME_ENTRIES {
            return;
        }
        let mut ranked: Vec<(u64, TorrentResumeKey)> = self
            .entries
            .iter()
            .map(|(key, record)| (record.updated_at, key.clone()))
            .collect();
        ranked.sort_by(|(left_at, left_key), (right_at, right_key)| {
            right_at.cmp(left_at).then_with(|| left_key.cmp(right_key))
        });
        ranked.truncate(MAX_RESUME_ENTRIES);
        let keep: std::collections::BTreeSet<TorrentResumeKey> =
            ranked.into_iter().map(|(_, key)| key).collect();
        self.entries.retain(|key, _| keep.contains(key));
    }

    #[must_use]
    pub(crate) fn to_json_value(&self) -> Value {
        let mut entries: Vec<(&TorrentResumeKey, &ResumeRecord)> = self.entries.iter().collect();
        entries.sort_by(|(left_key, left), (right_key, right)| {
            right
                .updated_at
                .cmp(&left.updated_at)
                .then_with(|| left_key.cmp(right_key))
        });
        entries.truncate(MAX_RESUME_ENTRIES);
        let rows: Vec<Value> = entries
            .into_iter()
            .map(|(key, record)| {
                let mut object = Map::new();
                object.insert(
                    "infohash".to_string(),
                    Value::String(key.infohash().to_string()),
                );
                object.insert("file_index".to_string(), Value::from(key.file_index()));
                object.insert(
                    "position_secs".to_string(),
                    Value::from(record.position_secs),
                );
                if let Some(duration_secs) = record.duration_secs {
                    object.insert("duration_secs".to_string(), Value::from(duration_secs));
                }
                if let Some(completed) = record.completed {
                    object.insert("completed".to_string(), Value::Bool(completed));
                }
                object.insert("updated_at".to_string(), Value::from(record.updated_at));
                Value::Object(object)
            })
            .collect();
        let mut root = Map::new();
        root.insert("version".to_string(), Value::from(FORMAT_VERSION));
        root.insert("entries".to_string(), Value::Array(rows));
        Value::Object(root)
    }

    #[must_use]
    pub(crate) fn from_json_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        if object.get("version").and_then(Value::as_u64) != Some(FORMAT_VERSION) {
            return None;
        }
        let rows = object.get("entries")?.as_array()?;
        let mut store = Self::default();
        for row in rows {
            let Some(record_object) = row.as_object() else {
                continue;
            };
            let Some(infohash) = record_object.get("infohash").and_then(Value::as_str) else {
                continue;
            };
            let Some(file_index) = record_object
                .get("file_index")
                .and_then(Value::as_u64)
                .and_then(|value| u32::try_from(value).ok())
            else {
                continue;
            };
            let Some(key) = TorrentResumeKey::new(infohash, file_index) else {
                continue;
            };
            let Some(position_secs) = record_object.get("position_secs").and_then(Value::as_u64)
            else {
                continue;
            };
            let record = ResumeRecord {
                position_secs,
                duration_secs: record_object.get("duration_secs").and_then(Value::as_u64),
                completed: record_object.get("completed").and_then(Value::as_bool),
                updated_at: record_object
                    .get("updated_at")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
            };
            let update = ViewingResumeUpdate {
                key,
                position_secs: record.position_secs,
                duration_secs: record.duration_secs,
                completed: record.completed,
                updated_at: record.updated_at,
            };
            store.apply(&update);
        }
        Some(store)
    }
}

#[must_use]
pub(crate) fn resolve_viewing_resume(
    store: &ViewingResumeStore,
    key: Option<&TorrentResumeKey>,
    history_fallback: impl FnOnce() -> Option<u64>,
) -> Option<u64> {
    match key.map(|key| store.lookup(key)) {
        Some(TorrentResumeDecision::Resumable(position)) => Some(position),
        Some(TorrentResumeDecision::Suppressed) => None,
        Some(TorrentResumeDecision::Missing) | None => history_fallback(),
    }
}

#[must_use]
pub(crate) fn load(ctx: &ProfileContext) -> ViewingResumeStore {
    let Ok(path) = guarded_profile_path(ctx, VIEWING_RESUME_FILE) else {
        return ViewingResumeStore::default();
    };
    load_json_from(&path, ViewingResumeStore::from_json_value).unwrap_or_default()
}

pub(crate) fn apply_updates(ctx: &ProfileContext, updates: &[ViewingResumeUpdate]) -> Result<()> {
    let mut store = load(ctx);
    store.apply_all(updates);
    let path = guarded_profile_path(ctx, VIEWING_RESUME_FILE)?;
    save_json_to(
        &path,
        &store.to_json_value(),
        playr::backend::util::FileMode::User,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::{StateHomeGuard, corrupt_backups};

    fn key(index: u32) -> TorrentResumeKey {
        TorrentResumeKey::new("0123456789abcdef0123456789abcdef01234567", index).expect("valid key")
    }

    fn update(index: u32, position: u64, updated_at: u64) -> ViewingResumeUpdate {
        ViewingResumeUpdate {
            key: key(index),
            position_secs: position,
            duration_secs: Some(3600),
            completed: None,
            updated_at,
        }
    }

    #[test]
    fn key_validates_normalizes_infohash_and_keeps_file_index() {
        let parsed = TorrentResumeKey::new(" AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA ", 7)
            .expect("valid key");
        assert_eq!(parsed.infohash(), "a".repeat(40).as_str());
        assert_eq!(parsed.file_index(), 7);
        assert_eq!(TorrentResumeKey::new("short", 0), None);
        assert_eq!(TorrentResumeKey::new(&"g".repeat(40), 0), None);
        assert_ne!(key(0), key(1), "file index is part of identity");
    }

    #[test]
    fn store_round_trips_sanitizes_and_dedupes_newest() {
        let mut store = ViewingResumeStore::default();
        store.apply(&update(1, 120, 10));
        store.apply(&update(2, 240, 20));
        store.apply(&update(3, 600, 30));
        let duplicate_old = ViewingResumeUpdate {
            key: key(1),
            position_secs: 60,
            duration_secs: Some(3600),
            completed: None,
            updated_at: 5,
        };
        assert!(!store.apply(&duplicate_old), "older update is ignored");
        let json = store.to_json_value();
        let loaded = ViewingResumeStore::from_json_value(&json).expect("valid store");
        assert_eq!(loaded, store);
        assert_eq!(
            loaded.lookup(&key(2)),
            TorrentResumeDecision::Resumable(240)
        );

        let garbage = serde_json::json!({
            "version": 1,
            "entries": [
                {"infohash": "0123456789abcdef0123456789abcdef01234567", "file_index": 1, "position_secs": 90, "updated_at": 1},
                {"infohash": "bad", "file_index": 1, "position_secs": 90, "updated_at": 2},
                {"infohash": "0123456789abcdef0123456789abcdef01234567", "file_index": "x", "position_secs": 90},
                {"infohash": "0123456789abcdef0123456789abcdef01234567", "file_index": 2, "position_secs": -1},
                "not a row",
                {"infohash": "0123456789abcdef0123456789abcdef01234567", "file_index": 1, "position_secs": 150, "updated_at": 3},
            ]
        });
        let parsed = ViewingResumeStore::from_json_value(&garbage).expect("valid shape");
        assert_eq!(
            parsed.lookup(&key(1)),
            TorrentResumeDecision::Resumable(150)
        );
        assert_eq!(parsed.lookup(&key(2)), TorrentResumeDecision::Missing);
        assert_eq!(
            ViewingResumeStore::from_json_value(&serde_json::json!({})),
            None
        );
        assert_eq!(
            ViewingResumeStore::from_json_value(&serde_json::json!({"version": 2, "entries": []})),
            None
        );
        assert_eq!(
            ViewingResumeStore::from_json_value(&serde_json::json!({"version": 1})),
            None
        );
    }

    #[test]
    fn store_caps_entries_to_newest_keys() {
        let entries = u32::try_from(MAX_RESUME_ENTRIES).expect("entry cap fits u32");
        let mut store = ViewingResumeStore::default();
        for index in 0..(entries + 10) {
            store.apply(&update(index, 100, u64::from(index)));
        }
        assert_eq!(store.entries.len(), MAX_RESUME_ENTRIES);
        assert_eq!(store.lookup(&key(0)), TorrentResumeDecision::Missing);
        assert_eq!(
            store.lookup(&key(entries + 5)),
            TorrentResumeDecision::Resumable(100)
        );
    }

    #[test]
    fn precedence_prefers_torrent_key_and_falls_back_additively() {
        let mut store = ViewingResumeStore::default();
        store.apply(&ViewingResumeUpdate {
            key: key(0),
            position_secs: 540,
            duration_secs: Some(3600),
            completed: None,
            updated_at: 10,
        });
        assert_eq!(
            resolve_viewing_resume(&store, Some(&key(0)), || Some(99)),
            Some(540),
            "torrent-keyed position takes precedence over title history"
        );
        assert_eq!(
            resolve_viewing_resume(&store, Some(&key(1)), || Some(99)),
            Some(99),
            "missing torrent key falls back to existing history identity"
        );
        assert_eq!(
            resolve_viewing_resume(&store, None, || Some(99)),
            Some(99),
            "local and stream sources keep existing history resume"
        );
        assert_eq!(
            resolve_viewing_resume(&ViewingResumeStore::default(), Some(&key(0)), || None),
            None
        );

        for (label, mut completed_update) in [
            ("completed", update(2, 1200, 20)),
            ("near-end", update(2, 3598, 20)),
            ("too-low", update(2, 2, 20)),
        ] {
            if label == "completed" {
                completed_update.completed = Some(true);
            }
            store.apply(&completed_update);
            assert_eq!(
                resolve_viewing_resume(&store, Some(&key(2)), || Some(99)),
                None,
                "{label} torrent record suppresses older title fallback"
            );
        }
    }

    #[test]
    fn merge_loaded_keeps_newer_in_memory_records() {
        let mut live = ViewingResumeStore::default();
        live.apply(&update(0, 600, 20));
        let mut loaded = ViewingResumeStore::default();
        loaded.apply(&update(0, 300, 10));
        loaded.apply(&update(1, 240, 15));
        live.merge_loaded(loaded);
        assert_eq!(live.lookup(&key(0)), TorrentResumeDecision::Resumable(600));
        assert_eq!(live.lookup(&key(1)), TorrentResumeDecision::Resumable(240));
    }

    #[test]
    fn persisted_store_round_trips_and_quarantines_corrupt_file() {
        let state = tempfile::tempdir().expect("state home");
        let _guard = StateHomeGuard::set(state.path());
        let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
        let empty = load(&ctx);
        assert_eq!(empty, ViewingResumeStore::default());
        let updates = vec![update(0, 300, 10), update(1, 600, 20)];
        apply_updates(&ctx, &updates).expect("apply updates");
        let loaded = load(&ctx);
        assert_eq!(
            loaded.lookup(&key(0)),
            TorrentResumeDecision::Resumable(300)
        );
        assert_eq!(
            loaded.lookup(&key(1)),
            TorrentResumeDecision::Resumable(600)
        );
        let path = ctx.path(VIEWING_RESUME_FILE);
        std::fs::write(&path, b"{not json").expect("write corrupt");
        assert_eq!(load(&ctx), ViewingResumeStore::default());
        assert_eq!(
            corrupt_backups(&ctx.state_dir(), VIEWING_RESUME_FILE).len(),
            1
        );
    }
}
