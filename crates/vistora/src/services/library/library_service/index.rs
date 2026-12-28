use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

#[cfg(test)]
use super::super::super::ProfileContext;
use super::super::super::error::Result;
#[cfg(test)]
use super::super::super::guarded_profile_path;
use super::super::super::{
    ExternalIds, MediaKind, MediaRef, decode_string_array, load_json_from, profile_scoped_path,
    save_json_to,
};
use playr::backend::history;

pub(crate) const INDEX_FORMAT_VERSION: u64 = 3;

const INDEX_FILE_NAME: &str = "vistora-library-index.json";

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CachedMedia {
    pub title: String,
    pub year: Option<i64>,
    pub kind: MediaKind,
    pub overview: String,
    pub rating: Option<f64>,
    pub genres: Vec<String>,
    pub poster_path: Option<PathBuf>,
    pub quality: Option<u32>,
    pub episode_label: Option<String>,
    pub cast: Vec<String>,
    pub director: Vec<String>,
    pub runtime_secs: Option<u64>,
    pub subtitle_sidecars: Vec<PathBuf>,
}

impl CachedMedia {
    #[must_use]
    pub fn from_media_ref(media: &MediaRef) -> Self {
        Self {
            title: media.title.clone(),
            year: media.year,
            kind: media.kind,
            overview: media.overview.clone(),
            rating: media.rating.filter(|rating| rating.is_finite()),
            genres: media.genres.clone(),
            poster_path: media.poster_path.clone(),
            quality: media.quality,
            episode_label: media.episode_label.clone(),
            cast: media.cast.clone(),
            director: media.director.clone(),
            runtime_secs: media.runtime_secs,
            subtitle_sidecars: media.subtitle_sidecars.clone(),
        }
    }

    #[must_use]
    pub fn to_media_ref(&self, path: &Path, added_at: Option<SystemTime>) -> MediaRef {
        let display = path.display().to_string();
        MediaRef {
            id: display.clone(),
            title: self.title.clone(),
            year: self.year,
            kind: self.kind,
            external_ids: ExternalIds::default(),
            source_label: "Local Library".to_string(),
            quality: self.quality,
            seeds: 0,
            episode_label: self.episode_label.clone(),
            play_target: Some(display),
            poster_path: self.poster_path.clone(),
            backdrop_path: None,
            overview: self.overview.clone(),
            rating: self.rating,
            genres: self.genres.clone(),
            cast: self.cast.clone(),
            director: self.director.clone(),
            runtime_secs: self.runtime_secs,
            subtitle_sidecars: self.subtitle_sidecars.clone(),
            added_at,
            progress: None,
            resume_position_secs: None,
            torrent_file_index: None,
            available: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct IndexEntry {
    pub mtime_secs: i64,
    pub mtime_nanos: u32,
    pub size: u64,
    pub media: CachedMedia,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct LibraryIndex {
    pub entries: BTreeMap<String, IndexEntry>,
}

impl LibraryIndex {
    #[must_use]
    pub fn lookup(
        &self,
        key: &str,
        mtime_secs: i64,
        mtime_nanos: u32,
        size: u64,
    ) -> Option<&IndexEntry> {
        self.entries.get(key).filter(|entry| {
            entry.mtime_secs == mtime_secs && entry.mtime_nanos == mtime_nanos && entry.size == size
        })
    }
}

#[must_use]
pub(crate) fn stamp_of(time: SystemTime) -> (i64, u32) {
    match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => (
            i64::try_from(duration.as_secs()).unwrap_or(i64::MAX),
            duration.subsec_nanos(),
        ),
        Err(error) => {
            let duration = error.duration();
            let secs = i64::try_from(duration.as_secs()).unwrap_or(i64::MAX);
            if duration.subsec_nanos() == 0 {
                (-secs, 0)
            } else {
                (
                    (-secs).saturating_sub(1),
                    1_000_000_000 - duration.subsec_nanos(),
                )
            }
        }
    }
}

#[must_use]
pub(crate) fn time_of(secs: i64, nanos: u32) -> Option<SystemTime> {
    if secs >= 0 {
        let secs = u64::try_from(secs).ok()?;
        UNIX_EPOCH.checked_add(Duration::new(secs, nanos))
    } else if nanos == 0 {
        let back = u64::try_from(secs.checked_neg()?).ok()?;
        UNIX_EPOCH.checked_sub(Duration::new(back, 0))
    } else {
        let whole = u64::try_from(secs.checked_add(1)?.checked_neg()?).ok()?;
        UNIX_EPOCH.checked_sub(Duration::new(whole, 1_000_000_000 - nanos))
    }
}

const fn kind_name(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Movie => "Movie",
        MediaKind::Series => "Series",
        MediaKind::Season => "Season",
        MediaKind::Episode => "Episode",
        MediaKind::LocalVideo => "LocalVideo",
        MediaKind::LocalAudio => "LocalAudio",
        MediaKind::Generic => "Generic",
        MediaKind::ExternalRef => "ExternalRef",
    }
}

fn kind_from_name(name: &str) -> Option<MediaKind> {
    Some(match name {
        "Movie" => MediaKind::Movie,
        "Series" => MediaKind::Series,
        "Season" => MediaKind::Season,
        "Episode" => MediaKind::Episode,
        "LocalVideo" => MediaKind::LocalVideo,
        "LocalAudio" => MediaKind::LocalAudio,
        "Generic" => MediaKind::Generic,
        "ExternalRef" => MediaKind::ExternalRef,
        _ => return None,
    })
}

#[must_use]
pub(crate) fn index_path_for_profile(state_home: Option<&Path>, profile: Option<&str>) -> PathBuf {
    profile_scoped_path(state_home, INDEX_FILE_NAME, profile)
}

#[must_use]
#[cfg(test)]
pub(crate) fn load(ctx: &ProfileContext) -> LibraryIndex {
    let Ok(path) = guarded_profile_path(ctx, INDEX_FILE_NAME) else {
        return LibraryIndex::default();
    };
    load_from(&path)
}

#[must_use]
pub(crate) fn load_guarded_from(path: &Path) -> LibraryIndex {
    if history::validate_profile_containment(path).is_err() {
        return LibraryIndex::default();
    }
    load_from(path)
}

#[must_use]
pub(crate) fn load_from(path: &Path) -> LibraryIndex {
    load_json_from(path, decode_loaded).unwrap_or_default()
}

fn decode_loaded(value: &Value) -> Option<LibraryIndex> {
    has_supported_shape(value).then(|| LibraryIndex {
        entries: supported_entries(value),
    })
}

fn has_supported_shape(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    object.get("version").and_then(Value::as_u64) == Some(INDEX_FORMAT_VERSION)
        && object.get("entries").is_some_and(Value::is_array)
}

fn supported_entries(value: &Value) -> BTreeMap<String, IndexEntry> {
    let Some(rows) = value.get("entries").and_then(Value::as_array) else {
        return BTreeMap::new();
    };
    rows.iter().filter_map(entry_from_json).collect()
}

fn entry_from_json(value: &Value) -> Option<(String, IndexEntry)> {
    let object = value.as_object()?;
    let string = |key: &str| {
        object
            .get(key)
            .and_then(Value::as_str)
            .map(ToString::to_string)
    };
    let path = string("path")?;
    if path.is_empty() {
        return None;
    }
    let mtime_secs = object.get("mtime_secs").and_then(Value::as_i64)?;
    let mtime_nanos = u32::try_from(object.get("mtime_nanos").and_then(Value::as_u64)?).ok()?;
    if mtime_nanos >= 1_000_000_000 {
        return None;
    }
    let size = object.get("size").and_then(Value::as_u64)?;
    let string_list = |key: &str| -> Option<Vec<String>> {
        object
            .get(key)
            .map_or_else(|| Some(Vec::new()), decode_string_array)
    };
    let genres = string_list("genres")?;
    let cast = string_list("cast")?;
    let director = string_list("director")?;
    let subtitle_sidecars: Vec<PathBuf> = string_list("subtitle_sidecars")?
        .into_iter()
        .map(PathBuf::from)
        .collect();
    let rating = object
        .get("rating")
        .and_then(Value::as_f64)
        .filter(|rating| rating.is_finite());
    Some((
        path,
        IndexEntry {
            mtime_secs,
            mtime_nanos,
            size,
            media: CachedMedia {
                title: string("title")?,
                year: object.get("year").and_then(Value::as_i64),
                kind: kind_from_name(&string("kind")?)?,
                overview: string("overview").unwrap_or_default(),
                rating,
                genres,
                poster_path: string("poster_path").map(PathBuf::from),
                quality: object
                    .get("quality")
                    .and_then(Value::as_u64)
                    .and_then(|quality| u32::try_from(quality).ok()),
                episode_label: string("episode_label"),
                cast,
                director,
                runtime_secs: object.get("runtime_secs").and_then(Value::as_u64),
                subtitle_sidecars,
            },
        },
    ))
}

fn entry_to_json(path: &str, entry: &IndexEntry) -> Value {
    json!({
        "path": path,
        "mtime_secs": entry.mtime_secs,
        "mtime_nanos": entry.mtime_nanos,
        "size": entry.size,
        "title": entry.media.title,
        "year": entry.media.year,
        "kind": kind_name(entry.media.kind),
        "overview": entry.media.overview,
        "rating": entry.media.rating,
        "genres": entry.media.genres,
        "poster_path": entry.media.poster_path.as_ref().map(|p| p.display().to_string()),
        "quality": entry.media.quality,
        "episode_label": entry.media.episode_label,
        "cast": entry.media.cast,
        "director": entry.media.director,
        "runtime_secs": entry.media.runtime_secs,
        "subtitle_sidecars": entry.media.subtitle_sidecars.iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>(),
    })
}

#[cfg(test)]
pub(crate) fn save(ctx: &ProfileContext, entries: &BTreeMap<String, IndexEntry>) -> Result<()> {
    save_guarded_to(&ctx.path(INDEX_FILE_NAME), entries)
}

pub(crate) fn save_guarded_to(path: &Path, entries: &BTreeMap<String, IndexEntry>) -> Result<()> {
    save_to(path, entries)
}

pub(crate) fn save_to(path: &Path, entries: &BTreeMap<String, IndexEntry>) -> Result<()> {
    let value = json!({
        "version": INDEX_FORMAT_VERSION,
        "entries": entries.iter().map(|(path, entry)| entry_to_json(path, entry)).collect::<Vec<_>>(),
    });
    save_json_to(path, &value, playr::backend::util::FileMode::User)
}

#[cfg(test)]
mod tests;
