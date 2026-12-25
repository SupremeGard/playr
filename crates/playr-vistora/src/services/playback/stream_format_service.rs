use std::fmt::Write as _;

use playr::backend::media;

mod embed_html;
mod embed_menu;
mod escape;

pub(crate) use embed_html::build_embed_html_with_subtitles;
#[cfg(test)]
use escape::{escape_html_attr, escape_html_text, escape_js_string};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum EmbedCapability {
    Embeddable,
    ExternalOnly,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Copy)]
struct ContainerDescriptor {
    extension: &'static str,
    mime: &'static str,
    capability: EmbedCapability,
    remux_candidate: bool,
}

impl ContainerDescriptor {
    const fn embeddable(extension: &'static str, mime: &'static str) -> Self {
        Self {
            extension,
            mime,
            capability: EmbedCapability::Embeddable,
            remux_candidate: false,
        }
    }

    const fn external_only(extension: &'static str, mime: &'static str) -> Self {
        Self {
            extension,
            mime,
            capability: EmbedCapability::ExternalOnly,
            remux_candidate: false,
        }
    }

    const fn remux_candidate(extension: &'static str, mime: &'static str) -> Self {
        Self {
            extension,
            mime,
            capability: EmbedCapability::ExternalOnly,
            remux_candidate: true,
        }
    }
}

const CONTAINER_DESCRIPTORS: &[ContainerDescriptor] = &[
    ContainerDescriptor::embeddable("aac", "audio/aac"),
    ContainerDescriptor::external_only("avi", "video/x-msvideo"),
    ContainerDescriptor::embeddable("flac", "audio/flac"),
    ContainerDescriptor::external_only("flv", "video/x-flv"),
    ContainerDescriptor::remux_candidate("m2ts", "video/mp2t"),
    ContainerDescriptor::embeddable("m3u8", "application/vnd.apple.mpegurl"),
    ContainerDescriptor::embeddable("m4a", "audio/mp4"),
    ContainerDescriptor::embeddable("m4v", "video/mp4"),
    ContainerDescriptor::remux_candidate("mkv", "video/x-matroska"),
    ContainerDescriptor::embeddable("mov", "video/quicktime"),
    ContainerDescriptor::embeddable("mp3", "audio/mpeg"),
    ContainerDescriptor::embeddable("mp4", "video/mp4"),
    ContainerDescriptor::external_only("mpd", "application/dash+xml"),
    ContainerDescriptor::external_only("mpeg", "video/mpeg"),
    ContainerDescriptor::external_only("mpg", "video/mpeg"),
    ContainerDescriptor::remux_candidate("mts", "video/mp2t"),
    ContainerDescriptor::embeddable("oga", "audio/ogg"),
    ContainerDescriptor::embeddable("ogg", "audio/ogg"),
    ContainerDescriptor::embeddable("ogv", "video/ogg"),
    ContainerDescriptor::embeddable("opus", "audio/ogg"),
    ContainerDescriptor::remux_candidate("ts", "video/mp2t"),
    ContainerDescriptor::embeddable("wav", "audio/wav"),
    ContainerDescriptor::embeddable("webm", "video/webm"),
    ContainerDescriptor::external_only("wma", "audio/x-ms-wma"),
    ContainerDescriptor::external_only("wmv", "video/x-ms-wmv"),
];

fn container_descriptor(extension: &str) -> Option<&'static ContainerDescriptor> {
    CONTAINER_DESCRIPTORS
        .iter()
        .find(|container| container.extension == extension)
}

const HLS_BUNDLE: &str = include_str!("../../../assets/vendor/hls/hls.min.js");

const HLS_BANNER: &str =
    "/*! hls.js 1.5.13 | Apache-2.0 | https://github.com/video-dev/hls.js */\n";

pub(crate) const IPC_FULLSCREEN: &str = "vistora-fullscreen";

pub(crate) const IPC_BACK: &str = "vistora-back";

pub(crate) const IPC_SPEED_CYCLE: &str = "vistora-speed-cycle";

pub(crate) const IPC_NEXT_EPISODE: &str = "vistora-next-episode";

pub(crate) const IPC_PREV_EPISODE: &str = "vistora-prev-episode";

#[must_use]
pub(crate) fn classify_embeddable(target: &str) -> EmbedCapability {
    let target = target.trim();
    if target.is_empty() || media::is_magnet(target) {
        return EmbedCapability::Unknown;
    }
    let Some(ext) = container_extension(target) else {
        return EmbedCapability::Unknown;
    };
    container_descriptor(&ext).map_or(EmbedCapability::Unknown, |container| container.capability)
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum EmbedPlan {
    Direct,
    RemuxCandidate,
    ExternalOnly,
    #[default]
    Unknown,
}

#[must_use]
pub(crate) fn embed_plan(target: &str) -> EmbedPlan {
    match classify_embeddable(target) {
        EmbedCapability::Embeddable => EmbedPlan::Direct,
        EmbedCapability::Unknown => EmbedPlan::Unknown,
        EmbedCapability::ExternalOnly => {
            let is_candidate = container_extension(target)
                .and_then(|ext| container_descriptor(&ext))
                .is_some_and(|container| container.remux_candidate);
            if is_candidate {
                EmbedPlan::RemuxCandidate
            } else {
                EmbedPlan::ExternalOnly
            }
        }
    }
}

#[must_use]
pub(crate) fn known_container_token(target: &str) -> Option<String> {
    if matches!(classify_embeddable(target), EmbedCapability::Unknown) {
        return None;
    }
    container_extension(target)
}

#[must_use]
#[cfg(test)]
pub(crate) fn is_browser_playable_container(container: &str) -> bool {
    container_extension(container)
        .and_then(|ext| container_descriptor(&ext))
        .is_some_and(|container| container.capability == EmbedCapability::Embeddable)
}

#[must_use]
pub(crate) fn mime_for(url: &str) -> Option<&'static str> {
    let ext = container_extension(url)?;
    container_descriptor(&ext).map(|container| container.mime)
}

#[must_use]
pub(crate) fn is_video_file_target(target: &str) -> bool {
    container_extension(target)
        .and_then(|ext| container_descriptor(&ext))
        .is_some_and(|container| container.mime.starts_with("video/"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SubtitleTrack {
    pub src: String,
    pub lang: Option<String>,
    pub label: Option<String>,
    pub size_percent: u32,
}

impl SubtitleTrack {
    #[must_use]
    pub(crate) fn from_path(
        path: &std::path::Path,
        lang: Option<String>,
        size_percent: u32,
    ) -> Self {
        Self {
            src: file_url_for_path(&path.to_string_lossy()),
            label: lang.clone(),
            lang,
            size_percent: clamp_subtitle_size_percent(size_percent),
        }
    }
}

#[must_use]
pub(crate) fn file_url_for_path(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    let mut out = String::from("file://");
    if !normalized.starts_with('/') {
        out.push('/');
    }
    for ch in normalized.chars() {
        match ch {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | '~' | '/' | ':' => {
                out.push(ch);
            }
            _ => {
                let mut buf = [0u8; 4];
                for byte in ch.encode_utf8(&mut buf).bytes() {
                    let _ = write!(out, "%{byte:02X}");
                }
            }
        }
    }
    out
}

#[cfg(any(test, all(feature = "native-player", target_os = "linux")))]
#[must_use]
pub(crate) fn local_path_from_file_url(url: &str) -> Option<String> {
    let trimmed = url.trim();
    let prefix = trimmed.get(..7)?;
    if !prefix.eq_ignore_ascii_case("file://") {
        return None;
    }
    let rest = &trimmed[7..];
    let path = if let Some(after_localhost) = rest.strip_prefix("localhost") {
        after_localhost
            .starts_with('/')
            .then_some(after_localhost)?
    } else {
        rest.starts_with('/').then_some(rest)?
    };
    percent_decode_path(path)
}

#[cfg(any(test, all(feature = "native-player", target_os = "linux")))]
#[must_use]
pub(crate) fn mpv_source_path(url: &str) -> String {
    local_path_from_file_url(url).unwrap_or_else(|| url.to_string())
}

#[cfg(any(test, all(feature = "native-player", target_os = "linux")))]
fn percent_decode_path(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = hex_value(*bytes.get(index + 1)?)?;
            let low = hex_value(*bytes.get(index + 2)?)?;
            out.push(high * 16 + low);
            index += 3;
        } else {
            out.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(any(test, all(feature = "native-player", target_os = "linux")))]
const fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[must_use]
fn clamp_subtitle_size_percent(percent: u32) -> u32 {
    percent.clamp(50, 300)
}

#[must_use]
#[cfg(test)]
pub(crate) fn build_embed_html(title: &str, source_url: &str, mime: Option<&str>) -> String {
    build_embed_html_with_subtitles(title, source_url, mime, None)
}

fn mime_container_token(mime: &str) -> Option<&'static str> {
    match mime {
        "audio/mp4" => Some("m4a"),
        "video/mp4" | "video/m4v" => Some("mp4"),
        "video/webm" | "audio/webm" => Some("webm"),
        "video/quicktime" => Some("mov"),
        "video/x-matroska" => Some("mkv"),
        "video/x-msvideo" => Some("avi"),
        "video/mp2t" => Some("ts"),
        "video/x-flv" => Some("flv"),
        "video/x-ms-wmv" => Some("wmv"),
        "audio/x-ms-wma" => Some("wma"),
        "video/mpeg" => Some("mpeg"),
        "application/dash+xml" => Some("mpd"),
        "application/vnd.apple.mpegurl" | "application/x-mpegurl" => Some("m3u8"),
        "audio/mpeg" => Some("mp3"),
        "audio/aac" | "audio/x-aac" => Some("aac"),
        "audio/flac" | "audio/x-flac" => Some("flac"),
        "audio/wav" | "audio/x-wav" | "audio/wave" => Some("wav"),
        "audio/ogg" => Some("ogg"),
        "video/ogg" => Some("ogv"),
        "audio/opus" => Some("opus"),
        _ => None,
    }
}

fn container_extension(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let without_query = trimmed.split(['?', '#']).next().unwrap_or(trimmed);

    let is_mime_like = !without_query.contains("://")
        && !without_query.contains('\\')
        && without_query.matches('/').count() == 1
        && without_query.split_once('/').is_some_and(|(top_level, _)| {
            [
                "application",
                "audio",
                "example",
                "font",
                "image",
                "message",
                "model",
                "multipart",
                "text",
                "video",
            ]
            .iter()
            .any(|known| top_level.eq_ignore_ascii_case(known))
        });
    if is_mime_like {
        let mime = without_query
            .split(';')
            .next()
            .unwrap_or(without_query)
            .trim()
            .to_ascii_lowercase();
        if let Some(token) = mime_container_token(&mime) {
            return Some(token.to_string());
        }
        let subtype = mime.split('/').next_back().unwrap_or(&mime);
        let token = subtype.rsplit('.').next().unwrap_or(subtype);
        return (!token.is_empty()).then(|| token.to_string());
    }

    let segment = without_query
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(without_query)
        .trim();
    if segment.is_empty() {
        return None;
    }
    if let Some((_stem, ext)) = segment.rsplit_once('.') {
        return (!ext.is_empty()).then(|| ext.to_ascii_lowercase());
    }
    let lower = segment.to_ascii_lowercase();
    if let Some((_stem, ext)) = lower.rsplit_once("%2e") {
        return (!ext.is_empty()).then(|| ext.to_string());
    }
    Some(lower)
}

#[cfg(test)]
mod tests;
