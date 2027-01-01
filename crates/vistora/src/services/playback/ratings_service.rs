use std::path::Path;

#[cfg(test)]
use std::path::PathBuf;

use super::super::MediaKind;
use super::super::MediaRef;
use super::super::ProfileContext;
use super::super::error::{Result, ServiceError};
use super::super::{decode_string_array, guarded_profile_path, load_json_from, save_json_array_to};

#[cfg(test)]
use super::super::profile_scoped_path;

mod model;

pub(crate) use model::{RatingChange, RatingItem, RatingValue, rating_for};
use model::{rating_matches, sanitize_genres, tmdb_id_for};

pub(crate) const RATINGS_FILE: &str = "vistora-ratings.json";
pub(crate) const MAX_RATINGS: usize = 1000;
pub(crate) const MAX_RATING_ID_CHARS: usize = 4096;
pub(crate) const MAX_RATING_GENRES: usize = 32;

#[must_use]
#[cfg(test)]
pub(crate) fn ratings_path_for_profile(
    state_home: Option<&Path>,
    profile: Option<&str>,
) -> PathBuf {
    profile_scoped_path(state_home, RATINGS_FILE, profile)
}

#[must_use]
pub(crate) fn list(ctx: &ProfileContext) -> Vec<RatingItem> {
    let Ok(path) = guarded_profile_path(ctx, RATINGS_FILE) else {
        return Vec::new();
    };
    list_from(&path)
}

fn list_from(path: &Path) -> Vec<RatingItem> {
    load_json_from(path, decode_loaded).unwrap_or_default()
}

fn decode_loaded(value: &serde_json::Value) -> Option<Vec<RatingItem>> {
    let rows = value.as_array()?;
    Some(sanitize_loaded(rows.iter().filter_map(from_json).collect()))
}

fn from_json(value: &serde_json::Value) -> Option<RatingItem> {
    let object = value.as_object()?;
    let string = |key: &str| object.get(key).and_then(serde_json::Value::as_str);
    let kind_label = string("kind_label").unwrap_or_default().to_string();
    Some(RatingItem {
        id: string("id")?.to_string(),
        title: string("title").unwrap_or_default().to_string(),
        kind: MediaKind::from_legacy_label(&kind_label).unwrap_or(MediaKind::Generic),
        kind_label,
        year: object.get("year").and_then(serde_json::Value::as_i64),
        play_target: string("play_target").map(ToString::to_string),
        tmdb_id: string("tmdb_id").map(ToString::to_string),
        genres: object
            .get("genres")
            .and_then(decode_string_array)
            .unwrap_or_default(),
        episode_label: string("episode_label").map(ToString::to_string),
        value: RatingValue::from_label(string("value")?)?,
    })
}

fn to_json(item: &RatingItem) -> serde_json::Value {
    serde_json::json!({
        "id": item.id,
        "title": item.title,
        "kind_label": item.kind_label,
        "year": item.year,
        "play_target": item.play_target,
        "tmdb_id": item.tmdb_id,
        "genres": item.genres,
        "episode_label": item.episode_label,
        "value": item.value.as_str(),
    })
}

fn sanitize_loaded(items: Vec<RatingItem>) -> Vec<RatingItem> {
    let mut out: Vec<RatingItem> = Vec::new();
    for item in items {
        let id = item.id.trim().to_string();
        if id.is_empty() || id.chars().count() > MAX_RATING_ID_CHARS {
            continue;
        }
        let title = item.title.trim().to_string();
        let candidate = RatingItem {
            title: if title.is_empty() { id.clone() } else { title },
            id,
            kind_label: item.kind_label,
            kind: item.kind,
            year: item.year,
            play_target: item.play_target.filter(|target| !target.trim().is_empty()),
            tmdb_id: item
                .tmdb_id
                .as_deref()
                .map(str::trim)
                .filter(|tmdb| !tmdb.is_empty())
                .map(ToString::to_string),
            genres: sanitize_genres(&item.genres),
            episode_label: item.episode_label.filter(|label| !label.trim().is_empty()),
            value: item.value,
        };
        if out.iter().any(|kept| {
            rating_matches(
                kept,
                &candidate.id,
                candidate.tmdb_id.as_deref(),
                &candidate.title,
            )
        }) {
            continue;
        }
        out.push(candidate);
        if out.len() >= MAX_RATINGS {
            break;
        }
    }
    out
}

fn validate_rating_id(raw: &str) -> Result<String> {
    let id = raw.trim();
    if id.is_empty() {
        return Err(ServiceError::Validation(
            "This title has no stable id to rate".to_string(),
        ));
    }
    if id.chars().count() > MAX_RATING_ID_CHARS {
        return Err(ServiceError::Validation(format!(
            "This title's id is too long to rate (max {MAX_RATING_ID_CHARS} characters)"
        )));
    }
    Ok(id.to_string())
}

fn save_to(path: &Path, items: &[RatingItem]) -> Result<()> {
    save_json_array_to(path, items.iter().map(to_json))
}

fn with_mutation_path<T>(ctx: &ProfileContext, f: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    let path = guarded_profile_path(ctx, RATINGS_FILE)?;
    f(&path)
}

fn validated_rating_item(media: &MediaRef, value: RatingValue) -> Result<RatingItem> {
    let mut item = RatingItem::new(media, value);
    item.id = validate_rating_id(&item.id)?;
    Ok(item)
}

fn remove_matching_item(items: &mut Vec<RatingItem>, item: &RatingItem) {
    items.retain(|existing| {
        !rating_matches(existing, &item.id, item.tmdb_id.as_deref(), &item.title)
    });
}

fn remove_matching_media(items: &mut Vec<RatingItem>, media: &MediaRef) {
    let tmdb = tmdb_id_for(media);
    let id = media.id.trim();
    items.retain(|existing| !rating_matches(existing, id, tmdb.as_deref(), &media.title));
}

pub(crate) fn apply_set_in_memory(
    items: &mut Vec<RatingItem>,
    media: &MediaRef,
    value: RatingValue,
) -> Result<RatingItem> {
    let item = validated_rating_item(media, value)?;
    remove_matching_item(items, &item);
    if items.len() >= MAX_RATINGS {
        return Err(ServiceError::Validation(format!(
            "You can rate at most {MAX_RATINGS} titles"
        )));
    }
    items.push(item.clone());
    Ok(item)
}

pub(crate) fn apply_clear_in_memory(items: &mut Vec<RatingItem>, media: &MediaRef) {
    remove_matching_media(items, media);
}

#[cfg(test)]
fn set_in(path: &Path, media: &MediaRef, value: RatingValue) -> Result<RatingItem> {
    let mut items = list_from(path);
    let item = apply_set_in_memory(&mut items, media, value)?;
    save_to(path, &items)?;
    Ok(item)
}

#[cfg(test)]
fn clear_in(path: &Path, media: &MediaRef) -> Result<()> {
    let mut items = list_from(path);
    apply_clear_in_memory(&mut items, media);
    save_to(path, &items)
}

pub(crate) fn apply_changes(ctx: &ProfileContext, changes: &[RatingChange]) -> Result<()> {
    with_mutation_path(ctx, |path| {
        let mut items = list_from(path);
        for change in changes {
            match change {
                RatingChange::Set { media, value } => {
                    apply_set_in_memory(&mut items, media, *value)?;
                }
                RatingChange::Clear { media } => apply_clear_in_memory(&mut items, media),
            }
        }
        save_to(path, &items)
    })
}

#[cfg(test)]
pub(crate) fn set(
    ctx: &ProfileContext,
    media: &MediaRef,
    value: RatingValue,
) -> Result<RatingItem> {
    with_mutation_path(ctx, |path| set_in(path, media, value))
}

#[cfg(test)]
pub(crate) fn clear(ctx: &ProfileContext, media: &MediaRef) -> Result<()> {
    with_mutation_path(ctx, |path| clear_in(path, media))
}

#[cfg(test)]
mod tests;
