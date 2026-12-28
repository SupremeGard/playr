//! Per-source playback bookmarks: canonical source keys, bounded sorted
//! collections, and settings JSON persistence.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub(crate) const BOOKMARK_DEDUPE_WINDOW_SECS: f64 = 2.0;
pub(crate) const MAX_BOOKMARKS_PER_SOURCE: usize = 100;
pub(crate) const MAX_BOOKMARK_SOURCES: usize = 200;
pub(crate) const MAX_BOOKMARK_LABEL_CHARS: usize = 80;
pub(crate) const MAX_BOOKMARK_KEY_CHARS: usize = 512;

const FNV_OFFSET_BASIS_128: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
const FNV_PRIME_128: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct BookmarkSourceKey(String);

impl BookmarkSourceKey {
    #[must_use]
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        canonical_key_string(raw).map(Self)
    }

    #[must_use]
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for BookmarkSourceKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Bookmark {
    pub(crate) position_secs: f64,
    pub(crate) label: String,
    pub(crate) created_at_unix_secs: u64,
}

impl Default for Bookmark {
    fn default() -> Self {
        Self {
            position_secs: 0.0,
            label: String::new(),
            created_at_unix_secs: 0,
        }
    }
}

impl Bookmark {
    #[must_use]
    pub(crate) fn sanitized(&self) -> Option<Self> {
        let position_secs = sanitize_bookmark_position(self.position_secs)?;
        let label = sanitize_bookmark_label(&self.label)?;
        Some(Self {
            position_secs,
            label,
            created_at_unix_secs: self.created_at_unix_secs,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum BookmarkAddOutcome {
    Added { bookmark: Bookmark, index: usize },
    Duplicate { bookmark: Bookmark, index: usize },
    LimitReached { limit: usize },
    InvalidPosition,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BookmarkStore {
    sources: BTreeMap<BookmarkSourceKey, Vec<Bookmark>>,
}

impl BookmarkStore {
    #[must_use]
    pub(crate) fn for_source(&self, key: &BookmarkSourceKey) -> &[Bookmark] {
        self.sources.get(key).map_or(&[], Vec::as_slice)
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn has_source(&self, key: &BookmarkSourceKey) -> bool {
        self.sources.contains_key(key)
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn is_empty(&self) -> bool {
        self.sources.is_empty()
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn source_count(&self) -> usize {
        self.sources.len()
    }

    pub(crate) fn add(
        &mut self,
        key: &BookmarkSourceKey,
        position_secs: f64,
        chapter_title: Option<&str>,
        created_at_unix_secs: u64,
    ) -> BookmarkAddOutcome {
        let Some(position_secs) = sanitize_bookmark_position(position_secs) else {
            return BookmarkAddOutcome::InvalidPosition;
        };
        let is_new_source = !self.sources.contains_key(key);
        if is_new_source && self.sources.len() >= MAX_BOOKMARK_SOURCES {
            return BookmarkAddOutcome::LimitReached {
                limit: MAX_BOOKMARK_SOURCES,
            };
        }
        let list = self.sources.entry(key.clone()).or_default();
        if let Some((index, bookmark)) = list.iter().enumerate().find(|(_, bookmark)| {
            (bookmark.position_secs - position_secs).abs() <= BOOKMARK_DEDUPE_WINDOW_SECS
        }) {
            return BookmarkAddOutcome::Duplicate {
                bookmark: bookmark.clone(),
                index,
            };
        }
        if list.len() >= MAX_BOOKMARKS_PER_SOURCE {
            return BookmarkAddOutcome::LimitReached {
                limit: MAX_BOOKMARKS_PER_SOURCE,
            };
        }
        let label = chapter_title
            .and_then(sanitize_bookmark_label)
            .unwrap_or_else(|| generated_bookmark_label(list));
        let bookmark = Bookmark {
            position_secs,
            label,
            created_at_unix_secs,
        };
        let index = list.partition_point(|existing| bookmark_order(existing, &bookmark).is_le());
        list.insert(index, bookmark.clone());
        BookmarkAddOutcome::Added { bookmark, index }
    }

    pub(crate) fn remove(&mut self, key: &BookmarkSourceKey, index: usize) -> Option<Bookmark> {
        let list = self.sources.get_mut(key)?;
        if index >= list.len() {
            return None;
        }
        let removed = list.remove(index);
        if list.is_empty() {
            self.sources.remove(key);
        }
        Some(removed)
    }

    #[must_use]
    pub(crate) fn sanitized(&self) -> Self {
        let mut sources = BTreeMap::new();
        for (key, list) in &self.sources {
            if sources.len() >= MAX_BOOKMARK_SOURCES {
                break;
            }
            let mut cleaned: Vec<Bookmark> = list.iter().filter_map(Bookmark::sanitized).collect();
            cleaned.sort_by(bookmark_order);
            let mut deduped: Vec<Bookmark> = Vec::with_capacity(cleaned.len());
            for bookmark in cleaned {
                if deduped.last().is_some_and(|last| {
                    (bookmark.position_secs - last.position_secs).abs()
                        <= BOOKMARK_DEDUPE_WINDOW_SECS
                }) {
                    continue;
                }
                deduped.push(bookmark);
            }
            deduped.truncate(MAX_BOOKMARKS_PER_SOURCE);
            if !deduped.is_empty() {
                sources.insert(key.clone(), deduped);
            }
        }
        Self { sources }
    }

    #[must_use]
    pub(crate) fn to_json_value(&self) -> Value {
        let sanitized = self.sanitized();
        let mut object = Map::new();
        for (key, list) in sanitized.sources {
            let rows = list
                .into_iter()
                .map(|bookmark| {
                    serde_json::json!({
                        "position_secs": bookmark.position_secs,
                        "label": bookmark.label,
                        "created_at_unix_secs": bookmark.created_at_unix_secs,
                    })
                })
                .collect();
            object.insert(key.as_str().to_string(), Value::Array(rows));
        }
        Value::Object(object)
    }

    #[must_use]
    pub(crate) fn from_json_value(value: Option<&Value>) -> Self {
        let Some(object) = value.and_then(Value::as_object) else {
            return Self::default();
        };
        let mut sources: BTreeMap<BookmarkSourceKey, Vec<Bookmark>> = BTreeMap::new();
        for (raw_key, raw_list) in object {
            let Some(key) = BookmarkSourceKey::parse(raw_key) else {
                continue;
            };
            let Some(rows) = raw_list.as_array() else {
                continue;
            };
            let bookmarks: Vec<Bookmark> = rows.iter().filter_map(bookmark_from_value).collect();
            if !bookmarks.is_empty() {
                sources.entry(key).or_default().extend(bookmarks);
            }
        }
        Self { sources }.sanitized()
    }
}

fn bookmark_order(left: &Bookmark, right: &Bookmark) -> Ordering {
    left.position_secs
        .total_cmp(&right.position_secs)
        .then_with(|| left.label.cmp(&right.label))
        .then_with(|| left.created_at_unix_secs.cmp(&right.created_at_unix_secs))
}

fn bookmark_from_value(value: &Value) -> Option<Bookmark> {
    let object = value.as_object()?;
    let position_secs = object.get("position_secs")?.as_f64()?;
    let label = object.get("label")?.as_str()?;
    let created_at_unix_secs = object
        .get("created_at_unix_secs")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    Bookmark {
        position_secs,
        label: label.to_string(),
        created_at_unix_secs,
    }
    .sanitized()
}

fn generated_bookmark_label(existing: &[Bookmark]) -> String {
    let mut number = 1_u32;
    loop {
        let candidate = format!("Bookmark {number}");
        if !existing
            .iter()
            .any(|bookmark| bookmark.label.eq_ignore_ascii_case(&candidate))
        {
            return candidate;
        }
        let Some(next) = number.checked_add(1) else {
            return "Bookmark".to_string();
        };
        number = next;
    }
}

#[must_use]
pub(crate) fn sanitize_bookmark_position(secs: f64) -> Option<f64> {
    if !secs.is_finite() || secs < 0.0 {
        return None;
    }
    let rounded = (secs * 1000.0).round() / 1000.0;
    if !rounded.is_finite() {
        return None;
    }
    Some(rounded)
}

#[must_use]
pub(crate) fn sanitize_bookmark_label(raw: &str) -> Option<String> {
    let flattened: String = raw
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    let collapsed = flattened.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.is_empty() {
        return None;
    }
    let truncated: String = collapsed.chars().take(MAX_BOOKMARK_LABEL_CHARS).collect();
    let trimmed = truncated.trim_end();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

#[must_use]
pub(crate) fn bookmark_source_key(play_target: Option<&str>) -> Option<BookmarkSourceKey> {
    let raw = play_target?.trim();
    if raw.is_empty() || raw.chars().any(char::is_control) {
        return None;
    }
    let lower = raw.to_ascii_lowercase();
    let canonical = if lower.starts_with("magnet:") {
        torrent_source_key(raw)?
    } else if lower.starts_with("file://") {
        let path = file_url_to_local_path(raw)?;
        local_source_key(&path)?
    } else if stream_scheme(raw).is_some() {
        stream_source_key(raw)?
    } else {
        local_source_key(raw)?
    };
    BookmarkSourceKey::parse(&canonical)
}

fn canonical_key_string(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(char::is_control)
        || trimmed.chars().count() > MAX_BOOKMARK_KEY_CHARS
    {
        return None;
    }
    if let Some(body) = trimmed.strip_prefix("local:") {
        return local_source_key(body);
    }
    if let Some(body) = trimmed.strip_prefix("torrent:") {
        return torrent_source_key_from_stored(body);
    }
    if let Some(body) = trimmed.strip_prefix("stream:") {
        return stream_source_key(body);
    }
    for (kind, prefix) in [
        ("local", "local-hash:"),
        ("torrent", "torrent-hash:"),
        ("stream", "stream-hash:"),
    ] {
        if let Some(hash) = trimmed.strip_prefix(prefix) {
            if hash.len() == 32 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return Some(format!("{kind}-hash:{}", hash.to_ascii_lowercase()));
            }
            return None;
        }
    }
    None
}

fn finish_key(kind: &str, full_key: String) -> Option<String> {
    if full_key.is_empty() || full_key.chars().any(char::is_control) {
        return None;
    }
    if full_key.chars().count() <= MAX_BOOKMARK_KEY_CHARS {
        return Some(full_key);
    }
    Some(format!(
        "{kind}-hash:{:032x}",
        stable_hash_128(full_key.as_bytes())
    ))
}

fn stable_hash_128(bytes: &[u8]) -> u128 {
    let mut hash = FNV_OFFSET_BASIS_128;
    for &byte in bytes {
        hash ^= u128::from(byte);
        hash = hash.wrapping_mul(FNV_PRIME_128);
    }
    hash
}

fn file_url_to_local_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let prefix = trimmed.get(..7)?;
    if !prefix.eq_ignore_ascii_case("file://") {
        return None;
    }
    let after_scheme = &trimmed[7..];
    let path_part = if after_scheme.starts_with('/') {
        after_scheme.to_string()
    } else if let Some(local) = after_scheme
        .strip_prefix("localhost")
        .filter(|rest| rest.starts_with('/'))
    {
        local.to_string()
    } else {
        if after_scheme.is_empty() {
            return None;
        }
        format!("//{after_scheme}")
    };
    let decoded = percent_decode(&path_part)?;
    Some(strip_leading_slash_before_drive(&decoded))
}

fn strip_leading_slash_before_drive(path: &str) -> String {
    let bytes = path.as_bytes();
    if bytes.len() >= 3 && bytes[0] == b'/' && bytes[1].is_ascii_alphabetic() && bytes[2] == b':' {
        path[1..].to_string()
    } else {
        path.to_string()
    }
}

fn local_source_key(raw: &str) -> Option<String> {
    let normalized = normalize_local_path(raw)?;
    finish_key("local", format!("local:{normalized}"))
}

fn normalize_local_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    let replaced = trimmed.replace('\\', "/");
    let replaced = strip_leading_slash_before_drive(&replaced);
    if let Some(rest) = replaced.strip_prefix("//") {
        let mut segments = rest.split('/').filter(|segment| !segment.is_empty());
        let host = segments.next()?.to_ascii_lowercase();
        let mut stack: Vec<&str> = Vec::new();
        for segment in segments {
            match segment {
                "." => {}
                ".." => {
                    if stack.len() > 1 {
                        stack.pop();
                    }
                }
                other => stack.push(other),
            }
        }
        let tail = if stack.is_empty() {
            String::new()
        } else {
            format!("/{}", stack.join("/"))
        };
        return Some(format!("//{host}{tail}"));
    }
    if has_drive_prefix(&replaced) {
        let drive = char::from(replaced.as_bytes()[0].to_ascii_uppercase());
        let after = &replaced[2..];
        let absolute = after.starts_with('/');
        let stack = normalize_segments(after.split('/'), absolute);
        let joined = stack.join("/");
        return Some(if absolute {
            format!("{drive}:/{joined}")
        } else {
            format!("{drive}:{joined}")
        });
    }
    let absolute = replaced.starts_with('/');
    let stack = normalize_segments(replaced.split('/'), absolute);
    if absolute {
        Some(format!("/{}", stack.join("/")))
    } else if stack.is_empty() {
        Some(".".to_string())
    } else {
        Some(stack.join("/"))
    }
}

const fn has_drive_prefix(path: &str) -> bool {
    let bytes = path.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

fn normalize_segments<'a>(segments: impl Iterator<Item = &'a str>, absolute: bool) -> Vec<&'a str> {
    let mut stack: Vec<&'a str> = Vec::new();
    for segment in segments {
        match segment {
            "" | "." => {}
            ".." => {
                if stack.last().is_some_and(|last| *last != "..") {
                    stack.pop();
                } else if !absolute {
                    stack.push("..");
                }
            }
            other => stack.push(other),
        }
    }
    stack
}

fn torrent_source_key(raw_magnet: &str) -> Option<String> {
    let raw = raw_magnet.trim();
    if raw.is_empty() || raw.chars().any(char::is_control) {
        return None;
    }
    let base = magnet_info_hash(raw).map_or_else(
        || format!("torrent:{raw}"),
        |hash| format!("torrent:{hash}"),
    );
    finish_key("torrent", base)
}

fn torrent_source_key_from_stored(body: &str) -> Option<String> {
    let body = body.trim();
    if body.is_empty() || body.chars().any(char::is_control) {
        return None;
    }
    if body
        .get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("magnet:"))
    {
        return torrent_source_key(body);
    }
    let hash = plain_info_hash_hex(body)?;
    finish_key("torrent", format!("torrent:{hash}"))
}

fn magnet_info_hash(raw: &str) -> Option<String> {
    let query = raw.split_once('?').map_or("", |(_, query)| query);
    for pair in query.split('&') {
        let Some((name, value)) = pair.split_once('=') else {
            continue;
        };
        if !name.eq_ignore_ascii_case("xt") {
            continue;
        }
        let decoded = percent_decode(value).unwrap_or_else(|| value.to_string());
        if let Some(hash) = info_hash_hex(&decoded) {
            return Some(hash);
        }
    }
    None
}

fn plain_info_hash_hex(hash: &str) -> Option<String> {
    if hash.len() == 40 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Some(hash.to_ascii_lowercase());
    }
    if hash.len() == 32 {
        return base32_to_hex(hash);
    }
    None
}

fn info_hash_hex(xt: &str) -> Option<String> {
    let trimmed = xt.trim();
    let prefix_len = "urn:btih:".len();
    if trimmed.len() <= prefix_len
        || !trimmed
            .get(..prefix_len)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("urn:btih:"))
    {
        return None;
    }
    plain_info_hash_hex(trimmed.get(prefix_len..)?.trim())
}

fn base32_to_hex(text: &str) -> Option<String> {
    if text.len() != 32 {
        return None;
    }
    let mut output = Vec::with_capacity(20);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for byte in text.bytes() {
        let value = match byte.to_ascii_uppercase() {
            b'A'..=b'Z' => u32::from(byte.to_ascii_uppercase() - b'A'),
            b'2'..=b'7' => u32::from(byte - b'2') + 26,
            _ => return None,
        };
        buffer = (buffer << 5) | value;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            output.push(u8::try_from((buffer >> bits) & 0xFF).ok()?);
            buffer &= (1_u32 << bits) - 1;
        }
    }
    if output.len() != 20 {
        return None;
    }
    let mut hex = String::with_capacity(40);
    for byte in output {
        use std::fmt::Write as _;
        write!(&mut hex, "{byte:02x}").expect("writing hex into a String cannot fail");
    }
    Some(hex)
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut output = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let high = hex_value(*bytes.get(index + 1)?)?;
            let low = hex_value(*bytes.get(index + 2)?)?;
            output.push(high * 16 + low);
            index += 3;
        } else {
            output.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(output).ok()
}

const fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn stream_scheme(raw: &str) -> Option<&str> {
    let (scheme, _) = raw.split_once("://")?;
    if scheme.is_empty()
        || !scheme.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.')
        })
    {
        return None;
    }
    Some(scheme)
}

fn stream_source_key(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_control) {
        return None;
    }
    stream_scheme(trimmed)?;
    let (scheme, rest) = trimmed.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    let without_fragment = rest.split_once('#').map_or(rest, |(before, _)| before);
    let split_at = without_fragment
        .find(['/', '?'])
        .unwrap_or(without_fragment.len());
    let (authority, tail) = without_fragment.split_at(split_at);
    if authority.is_empty() {
        return None;
    }
    let authority = normalize_authority(&scheme, authority);
    finish_key("stream", format!("stream:{scheme}://{authority}{tail}"))
}

fn normalize_authority(scheme: &str, authority: &str) -> String {
    let (userinfo, host_port) = match authority.rsplit_once('@') {
        Some((userinfo, host)) => (Some(userinfo), host),
        None => (None, authority),
    };
    let host_port = host_port.to_ascii_lowercase();
    let host_port = match scheme {
        "http" => host_port
            .strip_suffix(":80")
            .unwrap_or(&host_port)
            .to_string(),
        "https" => host_port
            .strip_suffix(":443")
            .unwrap_or(&host_port)
            .to_string(),
        _ => host_port,
    };
    match userinfo {
        Some(userinfo) => format!("{userinfo}@{host_port}"),
        None => host_port,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn key(target: &str) -> BookmarkSourceKey {
        bookmark_source_key(Some(target)).expect("canonical bookmark source key")
    }

    #[test]
    fn source_keys_canonicalize_local_paths_and_file_urls() {
        assert_eq!(
            key("/library/Films/../Films/./Dune.mkv"),
            key("/library/Films/Dune.mkv"),
            "lexical normalization makes stable local keys"
        );
        assert_eq!(
            key("file:///library/Films/My%20Film.mkv"),
            key("/library/Films/My Film.mkv"),
            "file URLs share the local path identity"
        );
        assert_ne!(
            key("/library/Films/Dune.mkv"),
            key("/library/Shows/Dune.mkv"),
            "different local paths stay isolated"
        );
        assert_eq!(key("/library/Dune.mkv").as_str(), "local:/library/Dune.mkv");
        assert_eq!(
            key("relative/./clip.mp4").as_str(),
            "local:relative/clip.mp4"
        );
        assert_eq!(key(".").as_str(), "local:.");
    }

    #[test]
    fn source_keys_use_torrent_identity_and_ignore_trackers() {
        let hex = "0123456789abcdef0123456789abcdef01234567";
        let base32 = "AERUKZ4JVPG66AJDIVTYTK6N54ASGRLH";
        assert_eq!(
            key(&format!(
                "magnet:?xt=urn:btih:{hex}&dn=My+Flim&tr=udp%3A%2F%2Ftracker.example%3A80"
            )),
            key(&format!("magnet:?xt=urn:btih:{hex}&tr=other")),
            "tracker and display parameters do not change torrent identity"
        );
        assert_eq!(
            key(&format!("magnet:?xt=urn:btih:{hex}&dn=One")),
            key(&format!(
                "magnet:?XT=URN:BTIH:{}&dn=Two",
                hex.to_ascii_uppercase()
            )),
            "hash case and parameter order are canonical"
        );
        assert_eq!(
            key(&format!("magnet:?xt=urn:btih:{base32}")).as_str(),
            format!("torrent:{hex}"),
            "base32 and hex representations share one torrent identity"
        );
        assert_eq!(
            key(&format!("magnet:?xt=urn%3Abtih%3A{hex}")).as_str(),
            format!("torrent:{hex}"),
            "percent-encoded xt values decode"
        );
        assert_ne!(
            key(&format!("magnet:?xt=urn:btih:{hex}")),
            key("magnet:?xt=urn:btih:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );
        assert_eq!(
            key("magnet:?dn=NoHash").as_str(),
            "torrent:magnet:?dn=NoHash",
            "malformed magnet fallback remains isolated"
        );
    }

    #[test]
    fn source_keys_canonicalize_stream_urls_and_reject_missing_sources() {
        assert_eq!(
            key("HTTPS://Example.COM:443/Shows/Episode.MKV?token=AbC#t=12").as_str(),
            "stream:https://example.com/Shows/Episode.MKV?token=AbC"
        );
        assert_eq!(
            key("http://EXAMPLE.com:80/live.m3u8"),
            key("http://example.com/live.m3u8")
        );
        assert_ne!(
            key("https://example.com/live?token=one"),
            key("https://example.com/live?token=two"),
            "query distinguishes streams"
        );
        assert_eq!(bookmark_source_key(None), None);
        assert_eq!(bookmark_source_key(Some("   ")), None);
        assert_eq!(bookmark_source_key(Some(" /tmp/a\nb ")), None);
        assert_eq!(
            key("file:///library/Films/Dune.mkv"),
            key("/library/Films/Dune.mkv"),
            "local path and file URL identities match"
        );
    }

    #[test]
    fn keys_hash_overlong_sources_deterministically_without_collapsing_them() {
        let long_prefix = format!("/library/{}/", "a".repeat(MAX_BOOKMARK_KEY_CHARS * 2));
        let first = key(&format!("{long_prefix}x"));
        let second = key(&format!("{long_prefix}y"));
        let with_parent = format!("{long_prefix}sub/../x");
        assert!(first.as_str().starts_with("local-hash:"));
        assert_eq!(first.as_str().len(), "local-hash:".len() + 32);
        assert!(first.as_str().chars().count() <= MAX_BOOKMARK_KEY_CHARS);
        assert_eq!(
            key(&with_parent),
            first,
            "parent segments normalize before hashing"
        );
        assert_ne!(first, second, "distinct long paths stay isolated");
        assert_eq!(
            BookmarkSourceKey::parse(first.as_str()),
            Some(first.clone()),
            "generated hashed keys parse canonically"
        );
        let mut store = BookmarkStore::default();
        assert!(matches!(
            store.add(&first, 5.0, None, 1),
            BookmarkAddOutcome::Added { .. }
        ));
        let recovered = BookmarkStore::from_json_value(Some(&store.to_json_value()));
        assert_eq!(
            recovered.for_source(&first).len(),
            1,
            "hashed overlong source keys round-trip through settings JSON"
        );
        assert_eq!(
            BookmarkSourceKey::parse("local-hash:0123456789ABCDEF0123456789ABCDEF")
                .map(|key| key.as_str().to_string()),
            Some("local-hash:0123456789abcdef0123456789abcdef".to_string()),
            "hash keys canonicalize hex case"
        );
        let stream = key(&format!(
            "https://example.com/{}",
            "segment/".repeat(MAX_BOOKMARK_KEY_CHARS)
        ));
        assert!(stream.as_str().starts_with("stream-hash:"));
        let torrent = key(&format!(
            "magnet:?dn={}",
            "x".repeat(MAX_BOOKMARK_KEY_CHARS * 2)
        ));
        assert!(torrent.as_str().starts_with("torrent-hash:"));
    }

    #[test]
    fn keys_reject_malformed_junk_and_canonicalize_loaded_keys() {
        let canonical = key("/library/Film.mkv");
        assert_eq!(
            BookmarkSourceKey::parse("local: /library/./Film.mkv"),
            Some(canonical.clone()),
            "whitespace and ./ canonicalize to the stored key"
        );
        assert_eq!(
            BookmarkSourceKey::parse("local:/library/Other/../Film.mkv"),
            Some(canonical.clone()),
            "parent segments canonicalize to the stored key"
        );
        assert_eq!(
            BookmarkSourceKey::parse("stream:HTTPS://Example.COM:443/Film.MKV?q=1#frag"),
            Some(key("https://example.com/Film.MKV?q=1"))
        );
        let hash = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(
            BookmarkSourceKey::parse(&format!("torrent:{}", hash.to_ascii_uppercase())),
            Some(key(&format!("magnet:?xt=urn:btih:{hash}")))
        );
        assert_eq!(
            BookmarkSourceKey::parse(&format!("torrent:magnet:?xt=urn:btih:{hash}")),
            Some(key(&format!("magnet:?xt=urn:btih:{hash}")))
        );
        for invalid in [
            "",
            "   ",
            "film.mkv",
            "unknown:/film",
            "local:",
            "local:   ",
            "local:/a\nb",
            "torrent: ",
            "torrent:zzz",
            "torrent:",
            "stream:not-a-url",
            "stream://example.com/x",
            "local-hash:",
            "local-hash:xyz",
            "local-hash:0123",
            "local-hash:0123456789abcdef0123456789abcdef0",
            "torrent-hash:0123456789abcdef0123456789abcdeg",
            "other-hash:0123456789abcdef0123456789abcdef",
        ] {
            assert_eq!(
                BookmarkSourceKey::parse(invalid),
                None,
                "invalid stored key {invalid:?} is refused"
            );
        }
        let too_long = format!("local:{}", "x".repeat(MAX_BOOKMARK_KEY_CHARS + 1));
        assert_eq!(BookmarkSourceKey::parse(&too_long), None);
    }

    #[test]
    fn source_keys_normalize_windows_and_unc_paths_consistently() {
        assert_eq!(
            key("file:///C:/Users/Viewer/Film.mkv"),
            key("C:/Users/Viewer/Film.mkv"),
            "Windows file URLs match drive paths"
        );
        assert_eq!(
            key("file:///C:/Users/Viewer/Film.mkv").as_str(),
            "local:C:/Users/Viewer/Film.mkv"
        );
        assert_eq!(
            key("file:///c:/Users/../Viewer/Film.mkv"),
            key("c:\\Viewer\\Film.mkv"),
            "drive letter case, backslashes, and parent segments normalize"
        );
        assert_eq!(
            key("file://localhost/C:/Users/Film.mkv"),
            key("C:/Users/Film.mkv")
        );
        assert_eq!(
            key("file://server/share/Film.mkv"),
            key("\\\\SERVER\\share\\Film.mkv"),
            "UNC file URLs and backslash UNC paths share one normalizer"
        );
        assert_eq!(
            key("file://server/share/Film.mkv").as_str(),
            "local://server/share/Film.mkv"
        );
        assert_eq!(
            key("file://server/share/./Sub/../Film.mkv"),
            key("\\\\server\\share\\Film.mkv")
        );
        assert_ne!(
            key("file://server/share/Film.mkv"),
            key("file://other/share/Film.mkv"),
            "UNC server identity stays isolated"
        );
        assert_eq!(
            key("file://localhost/library/Film.mkv"),
            key("/library/Film.mkv")
        );
    }

    #[test]
    fn add_uses_chapter_or_generated_label_dedupes_sorts_and_removes() {
        let local = key("/library/Film.mkv");
        let mut store = BookmarkStore::default();
        let BookmarkAddOutcome::Added {
            bookmark: first,
            index: first_index,
        } = store.add(&local, 30.0, Some("  Opening\nChapter  "), 10)
        else {
            panic!("first bookmark adds");
        };
        assert_eq!(first_index, 0);
        assert_eq!(first.label, "Opening Chapter");
        assert_eq!(first.created_at_unix_secs, 10);

        let BookmarkAddOutcome::Added {
            bookmark: second,
            index: second_index,
        } = store.add(&local, 10.0, None, 11)
        else {
            panic!("second bookmark adds");
        };
        assert_eq!(second_index, 0, "sorted by position");
        assert_eq!(second.label, "Bookmark 1");
        let list = store.for_source(&local);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].position_secs, 10.0);
        assert_eq!(list[1].position_secs, 30.0);

        let duplicate = store.add(&local, 30.8, Some("Other"), 12);
        assert_eq!(
            duplicate,
            BookmarkAddOutcome::Duplicate {
                bookmark: first.clone(),
                index: 1
            },
            "positions within the dedupe window reuse the existing bookmark"
        );
        assert_eq!(store.for_source(&local).len(), 2);

        let BookmarkAddOutcome::Added {
            bookmark: third,
            index: 1,
        } = store.add(&local, 20.0, None, 13)
        else {
            panic!("third bookmark adds");
        };
        assert_eq!(third.label, "Bookmark 2");
        assert_eq!(store.for_source(&local)[1].label, "Bookmark 2");

        let removed = store.remove(&local, 1).expect("remove middle bookmark");
        assert_eq!(removed.label, "Bookmark 2");
        assert_eq!(store.for_source(&local).len(), 2);
        assert_eq!(store.remove(&local, 99), None);
        assert_eq!(store.remove(&local, 0).map(|b| b.position_secs), Some(10.0));
        assert_eq!(store.remove(&local, 0).map(|b| b.position_secs), Some(30.0));
        assert!(!store.has_source(&local), "empty sources are pruned");
        assert!(store.is_empty());
    }

    #[test]
    fn labels_are_sanitized_and_positions_validated() {
        let local = key("/library/Film.mkv");
        let mut store = BookmarkStore::default();
        for (position, chapter, expected) in [
            (0.0, Some("  \t\n "), "Bookmark 1"),
            (3.0, Some("A\u{0000}B\tC"), "A B C"),
            (-1.0, Some("Negative"), ""),
            (f64::NAN, Some("NaN"), ""),
            (f64::INFINITY, Some("Inf"), ""),
        ] {
            let outcome = store.add(&local, position, chapter, 1);
            if expected.is_empty() {
                assert_eq!(outcome, BookmarkAddOutcome::InvalidPosition, "{position}");
            } else {
                let BookmarkAddOutcome::Added { bookmark, .. } = outcome else {
                    panic!("expected add for {position}");
                };
                assert_eq!(bookmark.label, expected);
                assert_eq!(bookmark.position_secs.round(), position.round());
            }
        }
        let long = "x".repeat(MAX_BOOKMARK_LABEL_CHARS + 25);
        let BookmarkAddOutcome::Added { bookmark, .. } = store.add(&local, 100.0, Some(&long), 2)
        else {
            panic!("long label add");
        };
        assert_eq!(bookmark.label.chars().count(), MAX_BOOKMARK_LABEL_CHARS);
        assert_eq!(sanitize_bookmark_position(1.23456), Some(1.235));
        assert_eq!(sanitize_bookmark_position(0.0), Some(0.0));
        assert_eq!(
            sanitize_bookmark_position(f64::MAX),
            None,
            "overflow after millisecond scaling is rejected"
        );
        assert_eq!(
            sanitize_bookmark_label("  two\nlines  "),
            Some("two lines".to_string())
        );
        assert_eq!(sanitize_bookmark_label("\u{0007}"), None);
    }

    #[test]
    fn limits_bound_per_source_and_total_sources() {
        let local = key("/library/Film.mkv");
        let mut store = BookmarkStore::default();
        for index in 0..MAX_BOOKMARKS_PER_SOURCE {
            let position = f64::from(u32::try_from(index).expect("index fits")) * 5.0;
            assert!(
                matches!(
                    store.add(&local, position, None, 1),
                    BookmarkAddOutcome::Added { .. }
                ),
                "index {index} within per-source limit"
            );
        }
        assert_eq!(
            store.add(&local, 999_999.0, None, 1),
            BookmarkAddOutcome::LimitReached {
                limit: MAX_BOOKMARKS_PER_SOURCE
            }
        );
        assert_eq!(store.for_source(&local).len(), MAX_BOOKMARKS_PER_SOURCE);

        let mut many = BookmarkStore::default();
        for index in 0..MAX_BOOKMARK_SOURCES {
            let source = key(&format!("/library/Film-{index}.mkv"));
            assert!(
                matches!(
                    many.add(&source, 1.0, None, 1),
                    BookmarkAddOutcome::Added { .. }
                ),
                "source {index} within total source limit"
            );
        }
        let overflow = key("/library/Overflow.mkv");
        assert_eq!(
            many.add(&overflow, 1.0, None, 1),
            BookmarkAddOutcome::LimitReached {
                limit: MAX_BOOKMARK_SOURCES
            }
        );
        assert_eq!(many.source_count(), MAX_BOOKMARK_SOURCES);
    }

    #[test]
    fn json_roundtrip_isolates_sources_and_recovers_malformed_entries() {
        let local = key("/library/Film.mkv");
        let torrent = key("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567");
        let stream = key("https://example.com/live.m3u8?x=1");
        let mut store = BookmarkStore::default();
        assert!(matches!(
            store.add(&local, 42.0, Some("Opening"), 100),
            BookmarkAddOutcome::Added { .. }
        ));
        assert!(matches!(
            store.add(&torrent, 10.0, None, 101),
            BookmarkAddOutcome::Added { .. }
        ));
        assert!(matches!(
            store.add(&stream, 5.0, Some("Scene"), 102),
            BookmarkAddOutcome::Added { .. }
        ));

        let value = store.to_json_value();
        assert_eq!(
            value["local:/library/Film.mkv"][0]["label"],
            json!("Opening")
        );
        assert!(
            value
                .get("torrent:0123456789abcdef0123456789abcdef01234567")
                .is_some()
        );
        assert_eq!(
            BookmarkStore::from_json_value(Some(&value)),
            store,
            "valid store round-trips"
        );
        assert_eq!(
            BookmarkStore::from_json_value(Some(&value))
                .for_source(&local)
                .len(),
            1,
            "different source identities stay isolated"
        );

        let malformed = json!({
            "local:/library/Film.mkv": [
                {"position_secs": 20.0, "label": "  Scene\tone  ", "created_at_unix_secs": 5},
                {"position_secs": 20.5, "label": "Duplicate Window"},
                {"position_secs": -3.0, "label": "Negative"},
                {"position_secs": "not a number", "label": "Bad"},
                {"position_secs": 9.0},
                {"position_secs": 8.0, "label": ""},
                "not an object",
                {"position_secs": 30.0, "label": "Last", "created_at_unix_secs": -4},
                {"position_secs": 30.2, "label": "Near Last"},
                {"position_secs": 60.0, "label": "End"}
            ],
            "bad-key": [{"position_secs": 1.0, "label": "Ignored"}],
            "stream:https://example.com/live": "not an array",
            "torrent:zzz": null
        });
        let recovered = BookmarkStore::from_json_value(Some(&malformed));
        let list = recovered.for_source(&local);
        assert_eq!(
            list.len(),
            3,
            "malformed rows and near duplicates are dropped"
        );
        assert_eq!(list[0].position_secs, 20.0);
        assert_eq!(list[0].label, "Scene one");
        assert_eq!(list[0].created_at_unix_secs, 5);
        assert_eq!(list[1].position_secs, 30.0);
        assert_eq!(list[1].created_at_unix_secs, 0);
        assert_eq!(list[2].position_secs, 60.0);
        assert_eq!(recovered.source_count(), 1);
        assert!(BookmarkStore::from_json_value(Some(&json!([]))).is_empty());
        assert!(BookmarkStore::from_json_value(None).is_empty());
    }

    #[test]
    fn json_load_canonicalizes_keys_and_merges_duplicate_sources() {
        let local = key("/library/Film.mkv");
        let raw = json!({
            "local: /library/./Film.mkv": [
                {"position_secs": 10.0, "label": "One", "created_at_unix_secs": 1}
            ],
            "local:/library/Film.mkv": [
                {"position_secs": 50.0, "label": "Two", "created_at_unix_secs": 2}
            ],
            "local:/library/Sub/../Film.mkv": [
                {"position_secs": 10.4, "label": "Near duplicate"}
            ],
            "torrent:0123456789ABCDEF0123456789ABCDEF01234567": [
                {"position_secs": 5.0, "label": "Torrent"}
            ],
            "stream:HTTPS://Example.COM:443/Live?q=1#frag": [
                {"position_secs": 7.0, "label": "Stream"}
            ]
        });
        let recovered = BookmarkStore::from_json_value(Some(&raw));
        assert_eq!(
            recovered.source_count(),
            3,
            "noncanonical local keys merge into one canonical source"
        );
        let list = recovered.for_source(&local);
        assert_eq!(list.len(), 2, "near-duplicate canonical rows dedupe");
        assert_eq!(list[0].position_secs, 10.0);
        assert_eq!(list[0].label, "One");
        assert_eq!(list[1].position_secs, 50.0);
        assert_eq!(list[1].label, "Two");
        let torrent = key("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567");
        assert_eq!(recovered.for_source(&torrent).len(), 1);
        let stream = key("https://example.com/Live?q=1");
        assert_eq!(recovered.for_source(&stream).len(), 1);
        assert_eq!(
            recovered.to_json_value()["local:/library/Film.mkv"][0]["label"],
            json!("One"),
            "canonical keys are written back"
        );
    }

    #[test]
    fn sanitized_store_enforces_bounds_and_clears_empty_sources() {
        let local = key("/library/Film.mkv");
        let mut oversized = Vec::new();
        for index in 0..(MAX_BOOKMARKS_PER_SOURCE + 5) {
            oversized.push(json!({
                "position_secs": f64::from(u32::try_from(index).expect("fits")) * 5.0,
                "label": format!("Bookmark {index}")
            }));
        }
        let mut raw = Map::new();
        raw.insert(
            "local:/library/Film.mkv".to_string(),
            Value::Array(oversized),
        );
        for index in 0..(MAX_BOOKMARK_SOURCES + 5) {
            raw.insert(
                format!("local:/library/Other-{index}.mkv"),
                json!([{"position_secs": 1.0, "label": "One"}]),
            );
        }
        let cleaned = BookmarkStore::from_json_value(Some(&Value::Object(raw)));
        assert!(cleaned.source_count() <= MAX_BOOKMARK_SOURCES);
        assert!(cleaned.for_source(&local).len() <= MAX_BOOKMARKS_PER_SOURCE);
        assert!(
            cleaned
                .to_json_value()
                .as_object()
                .is_some_and(|object| !object.is_empty())
        );
        let mut empty = BookmarkStore::default();
        let empty_key = key("/library/Empty.mkv");
        assert_eq!(
            empty.add(&empty_key, 1.0, Some("  "), 1),
            BookmarkAddOutcome::Added {
                bookmark: Bookmark {
                    position_secs: 1.0,
                    label: "Bookmark 1".to_string(),
                    created_at_unix_secs: 1,
                },
                index: 0
            }
        );
        assert_eq!(empty.sanitized().for_source(&empty_key).len(), 1);
    }
}
