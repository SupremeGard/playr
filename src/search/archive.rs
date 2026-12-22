use std::fmt::Write as _;

use serde_json::Value;
use tracing::debug;

use crate::error::{Error, Result};
use crate::media::{Height, is_video_extension};
use crate::media_limit::{MAX_REMOTE_VIDEO_BYTES, within_remote_limit};
use crate::release::is_preview_name;

use super::http::{get_json, metadata_api};
use super::{Hit, Source, percent_encode};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Choice {
    pub(super) name: String,
    pub(super) height: u32,
    pub(super) size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum FileChoice {
    Playable(Choice),
    TooLarge(Choice),
}

pub(super) fn archive_source(
    hit: &Hit,
    identifier: &str,
    quality: Option<Height>,
) -> Result<Source> {
    let url = format!("{}/{}", metadata_api(), percent_encode(identifier, false));
    let value = get_json(&url)?;
    let files = value
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| Error::SearchNoFileList {
            identifier: identifier.to_string(),
        })?;

    let choice = match choose_file(files, quality) {
        None => return Err(Error::NoMatch(hit.title.clone())),
        Some(FileChoice::Playable(choice)) => choice,
        Some(FileChoice::TooLarge(choice)) => {
            return Err(Error::RemoteVideoTooLarge {
                file: choice.name,
                bytes: choice.size,
                limit_bytes: MAX_REMOTE_VIDEO_BYTES,
            });
        }
    };
    debug!(file = %choice.name, height = choice.height, bytes = choice.size, "catalog file");

    let mut source = String::from("https://archive.org/download/");
    let _ = write!(
        source,
        "{}/{}",
        percent_encode(identifier, false),
        percent_encode(&choice.name, true)
    );

    Ok(Source {
        url: source,
        title: hit.title.clone(),
    })
}

fn parse_file(file: &Value) -> Option<Choice> {
    let name = file.get("name")?.as_str()?.to_owned();
    if file.get("private").and_then(Value::as_str) == Some("true") {
        return None;
    }

    let extension = name.rsplit_once('.')?.1;
    if !is_video_extension(extension) {
        return None;
    }

    Some(Choice {
        name,
        height: file
            .get("height")
            .and_then(super::number)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0),
        size: file
            .get("size")
            .and_then(super::number)
            .and_then(|n| u64::try_from(n).ok())
            .unwrap_or(0),
    })
}

pub(super) fn choose_file(files: &[Value], quality: Option<Height>) -> Option<FileChoice> {
    let mut choices: Vec<Choice> = files.iter().filter_map(parse_file).collect();
    if choices.is_empty() {
        return None;
    }

    if let Some(cap) = quality {
        let capped: Vec<Choice> = choices
            .iter()
            .filter(|choice| choice.height > 0 && choice.height <= cap.get())
            .cloned()
            .collect();
        if !capped.is_empty() {
            choices = capped;
        }
    }

    let real_features: Vec<Choice> = choices
        .iter()
        .filter(|choice| !is_preview_name(&choice.name))
        .cloned()
        .collect();
    let pool = if real_features.is_empty() {
        choices
    } else {
        real_features
    };

    let fitting: Vec<Choice> = pool
        .iter()
        .filter(|choice| {
            choice.size == 0 || within_remote_limit(choice.size, MAX_REMOTE_VIDEO_BYTES)
        })
        .cloned()
        .collect();
    if let Some(best) = fitting.into_iter().max_by_key(|c| (c.height, c.size)) {
        return Some(FileChoice::Playable(best));
    }
    pool.into_iter()
        .max_by_key(|c| (c.height, c.size))
        .map(FileChoice::TooLarge)
}

#[cfg(test)]
mod tests;
