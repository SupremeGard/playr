use serde_json::{Map, Value};

use super::data::{HistoryEntry, HistoryKind, SubtitlePref};

impl HistoryEntry {
    pub(super) fn to_json_value(&self) -> Value {
        let mut object = Map::new();
        object.insert("title".to_string(), Value::String(self.title.clone()));
        object.insert(
            "kind".to_string(),
            Value::String(self.kind.as_str().to_string()),
        );
        if let Some(season) = self.season {
            object.insert("season".to_string(), Value::from(season));
        }
        if let Some(episode) = self.episode {
            object.insert("episode".to_string(), Value::from(episode));
        }
        object.insert("played_at".to_string(), Value::from(self.played_at));
        if let Some(position_secs) = self.position_secs {
            object.insert("position_secs".to_string(), Value::from(position_secs));
        }
        if let Some(subtitle_pref) = &self.subtitle_pref {
            object.insert(
                "subtitle_pref".to_string(),
                Value::String(subtitle_pref.as_str().to_string()),
            );
        }
        if let Some(tmdb_id) = &self.tmdb_id {
            object.insert("tmdb_id".to_string(), Value::String(tmdb_id.clone()));
        }
        if !self.genres.is_empty() {
            object.insert(
                "genres".to_string(),
                Value::Array(
                    self.genres
                        .iter()
                        .map(|genre| Value::String(genre.clone()))
                        .collect(),
                ),
            );
        }
        if let Some(duration_secs) = self.duration_secs {
            object.insert("duration_secs".to_string(), Value::from(duration_secs));
        }
        if let Some(completed) = self.completed {
            object.insert("completed".to_string(), Value::Bool(completed));
        }
        if self.watched_secs != 0 {
            object.insert("watched_secs".to_string(), Value::from(self.watched_secs));
        }
        if self.play_count != 0 {
            object.insert("play_count".to_string(), Value::from(self.play_count));
        }
        Value::Object(object)
    }

    pub(super) fn from_json_value(value: &Value) -> Option<Self> {
        let object = value.as_object()?;
        let title = object.get("title")?.as_str()?.to_string();
        let kind = HistoryKind::from_json(object.get("kind")?.as_str()?)?;
        let played_at = object.get("played_at")?.as_u64()?;
        let season = optional_u32_field(object, "season").ok()?;
        let episode = optional_u32_field(object, "episode").ok()?;
        let position_secs = optional_u64_field(object, "position_secs").ok()?;
        let subtitle_pref = optional_subtitle_pref_field(object, "subtitle_pref").ok()?;
        let tmdb_id = optional_string_field(object, "tmdb_id").ok()?;
        let genres = optional_string_list_field(object, "genres").ok()?;
        let duration_secs = optional_u64_field(object, "duration_secs").ok()?;
        let completed = optional_bool_field(object, "completed").ok()?;
        let watched_secs = optional_u64_field(object, "watched_secs")
            .ok()?
            .unwrap_or(0);
        let play_count = optional_u32_field(object, "play_count").ok()?.unwrap_or(0);
        Some(Self {
            title,
            kind,
            season,
            episode,
            played_at,
            position_secs,
            subtitle_pref,
            tmdb_id,
            genres,
            duration_secs,
            completed,
            watched_secs,
            play_count,
        })
    }
}

fn optional_u32_field(object: &Map<String, Value>, key: &str) -> Result<Option<u32>, ()> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_u64()
            .and_then(|number| u32::try_from(number).ok())
            .map(Some)
            .ok_or(()),
    }
}

fn optional_u64_field(object: &Map<String, Value>, key: &str) -> Result<Option<u64>, ()> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value.as_u64().map(Some).ok_or(()),
    }
}

fn optional_bool_field(object: &Map<String, Value>, key: &str) -> Result<Option<bool>, ()> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value.as_bool().map(Some).ok_or(()),
    }
}

fn optional_subtitle_pref_field(
    object: &Map<String, Value>,
    key: &str,
) -> Result<Option<SubtitlePref>, ()> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_str()
            .and_then(SubtitlePref::from_json)
            .map(Some)
            .ok_or(()),
    }
}

fn optional_string_field(object: &Map<String, Value>, key: &str) -> Result<Option<String>, ()> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value.as_str().map(|text| Some(text.to_string())).ok_or(()),
    }
}

fn optional_string_list_field(object: &Map<String, Value>, key: &str) -> Result<Vec<String>, ()> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(value) => value
            .as_array()
            .ok_or(())?
            .iter()
            .map(|item| item.as_str().map(ToString::to_string).ok_or(()))
            .collect(),
    }
}
