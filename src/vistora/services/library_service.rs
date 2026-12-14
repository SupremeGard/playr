//! Local-library reads over `crate::library` (same configured folders).
//!
//! Directory resolution and walks are filesystem work: call from a
//! background executor, never from `render`.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering as AtomicOrdering};
use std::sync::Arc;
use std::time::SystemTime;

use sha2::{Digest, Sha256};

use crate::{library, media};

use super::library_index::{self, CachedMedia, IndexEntry};
use super::{ExternalIds, MediaKind, MediaRef};

/// Default library folders (explicit flags > `PLAYR_LIBRARY` > defaults),
/// resolved exactly as the CLI resolves them.
#[must_use]
pub fn directories() -> Vec<PathBuf> {
    library::directories(&[])
}

/// Library folders with VISTORA settings applied: non-empty settings dirs
/// win (filtered to existing directories by the backend resolver);
/// otherwise the CLI resolution (env/defaults) applies.
#[must_use]
pub fn directories_with(settings_dirs: &[String]) -> Vec<PathBuf> {
    if settings_dirs.is_empty() {
        return directories();
    }
    let paths: Vec<PathBuf> = settings_dirs
        .iter()
        .map(|dir| PathBuf::from(dir.trim()))
        .filter(|path| !path.as_os_str().is_empty())
        .collect();
    if paths.is_empty() {
        library::directories_with_missing(&[])
    } else {
        library::directories_with_missing(&paths)
    }
}

/// What a local-library scan could not fully cover, for the Library
/// page to state honestly instead of collapsing every failure into
/// the empty-library message. Threaded out of the background scan
/// (see [`list_local_with_report`]); never blocks rendering.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScanReport {
    /// Configured folders that are not existing directories.
    pub missing_dirs: Vec<PathBuf>,
    /// First few unreadable directories/entries skipped, in walk order
    /// (capped by the backend; the total is `unreadable_count`).
    pub unreadable_paths: Vec<PathBuf>,
    /// Every unreadable directory/entry skipped during the walk.
    pub unreadable_count: usize,
    /// The walk's depth cap cut off at least one subtree.
    pub depth_capped: bool,
}

impl ScanReport {
    /// Whether the scan covered everything it was asked to.
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        self.missing_dirs.is_empty() && self.unreadable_count == 0 && !self.depth_capped
    }

    /// One line naming every gap, or `None` for a clean scan. Paths
    /// are shown verbatim (they are the user's own configured folders,
    /// already displayed on the page) so the message stays specific:
    /// a missing folder names itself instead of reading as "empty".
    #[must_use]
    pub fn summary_line(&self) -> Option<String> {
        let display_list = |paths: &[PathBuf]| -> String {
            paths
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut parts = Vec::new();
        if !self.missing_dirs.is_empty() {
            let label = if self.missing_dirs.len() == 1 {
                "Configured library folder not found"
            } else {
                "Configured library folders not found"
            };
            parts.push(format!("{label}: {}.", display_list(&self.missing_dirs)));
        }
        if self.unreadable_count > 0 {
            let noun = if self.unreadable_count == 1 {
                "entry"
            } else {
                "entries"
            };
            let more = self
                .unreadable_count
                .saturating_sub(self.unreadable_paths.len());
            let suffix = if more > 0 {
                format!(" (+{more} more)")
            } else {
                String::new()
            };
            parts.push(format!(
                "{} unreadable {noun} skipped: {}{suffix}.",
                self.unreadable_count,
                display_list(&self.unreadable_paths)
            ));
        }
        if self.depth_capped {
            // 8 mirrors MAX_DEPTH in crate::library, where the walk stops.
            parts.push("Folders deeper than 8 levels were not scanned.".to_string());
        }
        if parts.is_empty() {
            None
        } else {
            Some(parts.join(" "))
        }
    }
}

/// Every local video file in the default folders, as media references.
#[must_use]
pub fn list_local() -> Vec<MediaRef> {
    list_local_with(&[])
}

/// [`list_local`] with VISTORA settings folders applied.
#[must_use]
pub fn list_local_with(settings_dirs: &[String]) -> Vec<MediaRef> {
    library::list(&directories_with(settings_dirs))
        .iter()
        .map(|path| media_ref_for(path))
        .collect()
}

/// File modified time for `path`, when its metadata can be read.
/// Filesystem probe; call from a background executor only (as
/// [`media_ref_for`] already is), never from `render`.
fn modified_at(path: &Path) -> Option<SystemTime> {
    path.metadata().ok()?.modified().ok()
}

/// Items ordered for Home's "Recently added" row: most recent file
/// modified time first ([`MediaRef::added_at`], captured at scan time —
/// see that field's docs for the mtime-vs-indexed semantics), ties
/// broken by path ascending, items with no timestamp last (also by
/// path). Pure: reads only fields already captured by the background
/// scan, so it is safe (and cheap) on the render path, and it does not
/// mutate `items` — the caller's path-sorted order (Explore/Library)
/// is unchanged.
#[must_use]
pub fn recently_added(items: &[MediaRef]) -> Vec<&MediaRef> {
    fn path_key(media: &MediaRef) -> &str {
        // For local refs both the play target and the id are the file
        // path; prefer the play target, fall back to the id.
        media.play_target.as_deref().unwrap_or(&media.id)
    }
    let mut ordered: Vec<&MediaRef> = items.iter().collect();
    ordered.sort_by(|a, b| match (a.added_at, b.added_at) {
        (Some(a_time), Some(b_time)) => b_time
            .cmp(&a_time)
            .then_with(|| path_key(a).cmp(path_key(b))),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => path_key(a).cmp(path_key(b)),
    });
    ordered
}

/// Build the UI reference for one local video file, Jellyfin-style:
/// year parsed from the filename (or its folder), and poster artwork
/// resolved from sidecar images next to the file before any remote
/// lookup is attempted by the caller's enrichment pass.
///
/// Sibling `.nfo` precedence (the `.nfo` is user-owned metadata, MORE
/// authoritative than anything derived from the filename):
/// - title: non-blank NFO `<title>` > filename stem.
/// - year: NFO `<year>`, else the year of NFO `<premiered>`, >
///   filename/folder-parsed year.
/// - genres / overview (`<plot>`, else `<outline>`) / rating: filled
///   from the NFO (a fresh local ref starts empty/`None`, so this is
///   fill-only in practice); absent NFO fields leave them empty.
/// - poster: UNCHANGED — see `local_artwork_for_inner` (stem sidecar >
///   single-video folder art > NFO poster/thumb ref > remote).
/// - runtime / originaltitle: parsed by [`parse_nfo_metadata`] but not
///   threaded onto the ref — `MediaRef` has no such fields today.
/// - kind detection stays filename-based; episode `.nfo`s are not
///   interpreted differently.
///
/// A missing, unreadable, or malformed `.nfo` never fails the scan:
/// each field degrades independently to the filename-derived value.
fn media_ref_for(path: &Path) -> MediaRef {
    let filename_title = path.file_stem().map_or_else(
        || path.display().to_string(),
        |stem| stem.to_string_lossy().into_owned(),
    );
    let filename_year = parse_year(&filename_title).or_else(|| {
        path.parent()
            .and_then(|dir| dir.file_name())
            .and_then(|name| parse_year(&name.to_string_lossy()))
    });
    let kind = kind_for(path, &filename_title);
    let nfo = sibling_nfo_metadata(path);
    let mut title = filename_title;
    let mut year = filename_year;
    let mut overview = String::new();
    let mut rating = None;
    let mut genres = Vec::new();
    if let Some(meta) = &nfo {
        if let Some(nfo_title) = &meta.title {
            title.clone_from(nfo_title);
        }
        if let Some(nfo_year) = meta.year {
            year = Some(nfo_year);
        }
        if let Some(nfo_overview) = &meta.overview {
            overview.clone_from(nfo_overview);
        }
        rating = meta.rating;
        genres.clone_from(&meta.genres);
    }
    MediaRef {
        id: path.display().to_string(),
        title,
        year,
        kind,
        external_ids: ExternalIds::default(),
        kind_label: super::kind_label_for(kind).to_string(),
        source_label: "Local Library".to_string(),
        quality: None,
        seeds: 0,
        episode_label: None,
        play_target: Some(path.display().to_string()),
        poster_path: local_artwork_for_inner(path, nfo.as_ref()),
        backdrop_path: None,
        overview,
        rating,
        genres,
        cast: Vec::new(),
        added_at: modified_at(path),
    }
}

/// [`MediaKind::Episode`] when [`crate::release::parse`] finds an
/// episode in the file stem, falling back to the parent folder name
/// (the usual `Show.S01E02.mkv` / `Show Season 1/track.mkv` layouts);
/// [`MediaKind::Season`] when only a season is parsed there; otherwise
/// [`MediaKind::LocalVideo`]. This reuses the exact season/episode
/// detection that previously produced the `series`/`movie` labels (both
/// Episode and Season shim-label as `series`, LocalVideo as `movie`),
/// so catalog Movies/Series filters behave over the local library
/// exactly as before. Pure.
fn kind_for(path: &Path, title: &str) -> MediaKind {
    let from_stem = crate::release::parse(title);
    if from_stem.episode.is_some() {
        return MediaKind::Episode;
    }
    if from_stem.season.is_some() {
        return MediaKind::Season;
    }
    let from_parent = path
        .parent()
        .and_then(|dir| dir.file_name())
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    if !from_parent.is_empty() {
        let parsed = crate::release::parse(&from_parent);
        if parsed.episode.is_some() {
            return MediaKind::Episode;
        }
        if parsed.season.is_some() {
            return MediaKind::Season;
        }
    }
    MediaKind::LocalVideo
}

/// Extract a release year from a media filename/folder name:
/// `(2019)`, `[2019]`, or a trailing bare year token.
fn parse_year(name: &str) -> Option<i64> {
    let digits = |s: &str| -> Option<i64> {
        if s.len() == 4 && s.bytes().all(|b| b.is_ascii_digit()) {
            s.parse().ok()
        } else {
            None
        }
    };
    for token in name.split(|c: char| !(c.is_alphanumeric())) {
        if let Some(year) = digits(token) {
            let year_in_range = (1900..=2100).contains(&year);
            if year_in_range {
                return Some(year);
            }
        }
    }
    None
}

/// Cap on `.nfo` bytes read per file (1 MiB): real Kodi/Jellyfin
/// `.nfo`s are a few KiB, so this only bounds pathological inputs.
const MAX_NFO_BYTES: usize = 1024 * 1024;

/// Metadata extracted from one Kodi/Jellyfin-style `.nfo`. Every field
/// is independently optional: malformed or partial XML degrades
/// per-field instead of failing the whole parse. `runtime_minutes`
/// and `original_title` are parsed (and tested) but not threaded onto
/// `MediaRef` — it has no such fields today.
#[derive(Debug, Clone, Default, PartialEq)]
struct NfoMetadata {
    /// `<title>` (never blank).
    title: Option<String>,
    /// `<originaltitle>` (never blank).
    original_title: Option<String>,
    /// `<year>`, else the leading year of `<premiered>` (validated to
    /// the same 1900..=2100 range as [`parse_year`]).
    year: Option<i64>,
    /// `<plot>`, else `<outline>` (never blank).
    overview: Option<String>,
    /// Plain-float `<rating>` payload only (e.g. `8.5`); forms like
    /// `85/100` or nested `<ratings><value>…` do not parse → `None`.
    rating: Option<f64>,
    /// Every non-blank `<genre>`, in document order.
    genres: Vec<String>,
    /// Plain-integer `<runtime>` in minutes.
    runtime_minutes: Option<i64>,
    /// First non-blank `<poster>`, else `<thumb>` payload.
    poster_ref: Option<String>,
}

/// Sidecar poster text from a Kodi/Jellyfin `.nfo`: the first
/// `<poster>…</poster>` or `<thumb …>…</thumb>` payload, trimmed. Pure.
fn parse_nfo_poster(text: &str) -> Option<String> {
    nfo_tag_values(text, "poster")
        .into_iter()
        .next()
        .or_else(|| nfo_tag_values(text, "thumb").into_iter().next())
}

/// Parse the fields this service threads from a Kodi/Jellyfin `.nfo`
/// document (see [`NfoMetadata`] and the precedence table on
/// [`media_ref_for`]). Hand-rolled tag scanning, like the poster
/// extraction that preceded it — no XML dependency. Pure and total:
/// empty/malformed input yields unset fields, never a panic/error.
fn parse_nfo_metadata(text: &str) -> NfoMetadata {
    let lower = text.to_ascii_lowercase();
    let values = |tag: &str| nfo_tag_values_lower(text, &lower, tag);
    let first = |tag: &str| values(tag).into_iter().next();
    let year = first("year")
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|year| (1900..=2100).contains(year))
        .or_else(|| first("premiered").and_then(|value| year_prefix(&value)));
    NfoMetadata {
        title: first("title"),
        original_title: first("originaltitle"),
        year,
        overview: first("plot").or_else(|| first("outline")),
        rating: first("rating")
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|rating| rating.is_finite()),
        genres: values("genre"),
        runtime_minutes: first("runtime")
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|minutes| *minutes > 0),
        poster_ref: first("poster").or_else(|| first("thumb")),
    }
}

/// Leading `YYYY` of a `<premiered>` value (`1999-03-04` → `1999`),
/// range-validated like [`parse_year`]; `None` for anything else.
fn year_prefix(value: &str) -> Option<i64> {
    let prefix = value.trim().get(..4)?;
    if prefix.bytes().all(|b| b.is_ascii_digit()) {
        prefix
            .parse::<i64>()
            .ok()
            .filter(|year| (1900..=2100).contains(year))
    } else {
        None
    }
}

/// All non-blank payloads of `<tag>…</tag>` in `text`, entity-decoded
/// and trimmed, in document order. Tag matching is ASCII
/// case-insensitive and boundary-checked (`<titles>` is not
/// `<title>`); attributes on the opening tag are skipped. An
/// unclosed tag ends the scan (that field is simply absent), and
/// `<!-- … -->` comments are skipped. Pure.
fn nfo_tag_values(text: &str, tag: &str) -> Vec<String> {
    let lower = text.to_ascii_lowercase();
    nfo_tag_values_lower(text, &lower, tag)
}

/// [`nfo_tag_values`] over a pre-lowercased copy: `to_ascii_lowercase`
/// preserves byte lengths, so offsets into `lower` index `text` too.
fn nfo_tag_values_lower(text: &str, lower: &str, tag: &str) -> Vec<String> {
    let bytes = lower.as_bytes();
    let mut values = Vec::new();
    let mut pos = 0_usize;
    while let Some(rel) = lower[pos..].find('<') {
        let start = pos + rel;
        if lower[start..].starts_with("<!--") {
            match lower[start + 4..].find("-->") {
                Some(end) => {
                    pos = start + 4 + end + 3;
                    continue;
                }
                None => break,
            }
        }
        let name_start = start + 1;
        let mut name_end = name_start;
        while bytes.get(name_end).is_some_and(u8::is_ascii_alphanumeric) {
            name_end += 1;
        }
        if name_end == name_start || &lower[name_start..name_end] != tag {
            pos = name_start;
            continue;
        }
        // Boundary: the byte after the name must be `>`, `/`
        // (self-closing), or whitespace before attributes — anything
        // else (e.g. `<title-x>`) is a different tag.
        if !matches!(
            bytes.get(name_end).copied(),
            Some(b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n')
        ) {
            pos = name_end;
            continue;
        }
        let Some(gt_rel) = lower[name_end..].find('>') else {
            break;
        };
        if bytes[name_end + gt_rel - 1] == b'/' {
            // Self-closing `<tag/>`: no payload.
            pos = name_end + gt_rel + 1;
            continue;
        }
        let content_start = name_end + gt_rel + 1;
        let closing = format!("</{tag}>");
        let Some(end_rel) = lower[content_start..].find(&closing) else {
            // Unclosed tag: this field is absent, never an error.
            break;
        };
        if let Some(value) = clean_nfo_value(&text[content_start..content_start + end_rel]) {
            values.push(value);
        }
        pos = content_start + end_rel + closing.len();
    }
    values
}

/// Trim one raw tag payload; unwrap a whole-value `<![CDATA[…]]>`
/// verbatim (no entity decoding inside CDATA), otherwise decode XML
/// entities. Blank payloads are `None`.
fn clean_nfo_value(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let cleaned = trimmed
        .strip_prefix("<![CDATA[")
        .and_then(|rest| rest.strip_suffix("]]>"))
        .map_or_else(
            || decode_xml_entities(trimmed).trim().to_string(),
            |cdata| cdata.trim().to_string(),
        );
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Decode the basic XML entities in one left-to-right pass:
/// `&amp; &lt; &gt; &quot; &apos;`, decimal `&#39;`, hex `&#x27;`.
/// Single-pass means `&amp;lt;` decodes to the literal `&lt;`.
/// Unknown, unterminated, or invalid (e.g. surrogate/out-of-range)
/// entities are preserved verbatim. Pure.
fn decode_xml_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let decoded = after
            .find(';')
            .filter(|semi| *semi <= 10)
            .and_then(|semi| decode_entity(&after[..semi]).map(|value| (value, semi)));
        if let Some((value, semi)) = decoded {
            out.push_str(&value);
            rest = &after[semi + 1..];
        } else {
            out.push('&');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// One entity body (between `&` and `;`) → its replacement, if known
/// and valid. Numeric references must be a nonzero scalar value.
fn decode_entity(entity: &str) -> Option<String> {
    match entity {
        "amp" => Some("&".to_string()),
        "lt" => Some("<".to_string()),
        "gt" => Some(">".to_string()),
        "quot" => Some("\"".to_string()),
        "apos" => Some("'".to_string()),
        _ if entity.starts_with("#x") || entity.starts_with("#X") => {
            u32::from_str_radix(&entity[2..], 16)
                .ok()
                .filter(|value| *value != 0)
                .and_then(char::from_u32)
                .map(|ch| ch.to_string())
        }
        _ if entity.starts_with('#') => entity[1..]
            .parse::<u32>()
            .ok()
            .filter(|value| *value != 0)
            .and_then(char::from_u32)
            .map(|ch| ch.to_string()),
        _ => None,
    }
}

/// Read a `.nfo` file lossily as UTF-8, capped at [`MAX_NFO_BYTES`].
/// Any I/O failure is `None` — a bad sidecar must never fail a scan.
fn read_nfo_text(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    let cap = u64::try_from(MAX_NFO_BYTES).unwrap_or(u64::MAX);
    file.take(cap).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Parsed sibling `{stem}.nfo` for `video`, when that sidecar exists
/// and can be read. Fields beyond the read cap are simply absent.
fn sibling_nfo_metadata(video: &Path) -> Option<NfoMetadata> {
    let dir = video.parent()?;
    let stem = video.file_stem()?.to_string_lossy();
    let nfo = dir.join(format!("{stem}.nfo"));
    if !nfo.is_file() {
        return None;
    }
    let text = read_nfo_text(&nfo)?;
    Some(parse_nfo_metadata(&text))
}

/// How many video files sit directly in `dir` (non-recursive). Used to
/// decide whether folder-level art belongs to a single movie.
fn count_video_files(dir: &Path) -> usize {
    const VIDEO_EXTS: &[&str] = &[
        "mp4", "m4v", "mkv", "webm", "ogv", "avi", "mov", "flv", "wmv", "ts", "m2ts", "mpg", "mpeg",
    ];
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .filter(|entry| {
                entry
                    .path()
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| VIDEO_EXTS.contains(&ext.to_ascii_lowercase().as_str()))
            })
            .count()
    })
}

/// Local artwork for a video file, Jellyfin precedence — external images
/// placed alongside the media win over remote providers:
/// 1. `{stem}-poster|cover|folder.{jpg,png,webp}` next to the file,
/// 2. `poster|cover|folder.*` in the same folder — only when this is the
///    folder's sole video (per-movie folder convention),
/// 3. `{stem}.nfo` `<poster>`/`<thumb>` pointing at an existing local file
///    (absolute or relative to the media folder).
///
/// Filesystem probes only; call from a background executor.
#[cfg(test)]
fn local_artwork_for(video: &Path) -> Option<PathBuf> {
    local_artwork_for_inner(video, None)
}

/// Artwork resolution (see `local_artwork_for`) with the sibling
/// `.nfo` metadata already parsed by the caller (`Some` = reuse it,
/// so the `.nfo` is not read a second time; `None` = read it here,
/// on demand, only if the sidecar-image steps above miss).
fn local_artwork_for_inner(video: &Path, nfo: Option<&NfoMetadata>) -> Option<PathBuf> {
    const EXTS: &[&str] = &["jpg", "jpeg", "png", "webp"];
    let dir = video.parent()?;
    let stem = video.file_stem()?.to_string_lossy();
    for base in [
        format!("{stem}-poster"),
        format!("{stem}-cover"),
        format!("{stem}-folder"),
    ] {
        for ext in EXTS {
            let candidate = dir.join(format!("{base}.{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    // Folder-level art is per-movie-folder by convention (Jellyfin):
    // only apply it when this folder holds exactly one video, so a
    // cover.jpg in a shared downloads folder cannot stamp the same
    // poster onto every movie in it.
    if count_video_files(dir) == 1 {
        for base in ["poster", "cover", "folder"] {
            for ext in EXTS {
                let candidate = dir.join(format!("{base}.{ext}"));
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    let reference = nfo.map_or_else(
        || {
            let nfo_path = dir.join(format!("{stem}.nfo"));
            if nfo_path.is_file() {
                read_nfo_text(&nfo_path).and_then(|text| parse_nfo_poster(&text))
            } else {
                None
            }
        },
        |meta| meta.poster_ref.clone(),
    );
    if let Some(reference) = reference {
        let candidate = if Path::new(&reference).is_absolute() {
            PathBuf::from(&reference)
        } else {
            dir.join(&reference)
        };
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Best local copy for a title query, per `library::search` scoring.
#[must_use]
pub fn find_local(query: &str) -> Option<MediaRef> {
    find_local_with(&[], query)
}

/// [`find_local`] with VISTORA settings folders applied.
#[must_use]
pub fn find_local_with(settings_dirs: &[String], query: &str) -> Option<MediaRef> {
    let path = library::search(&directories_with(settings_dirs), query)?;
    Some(media_ref_for(&path))
}

/// Classify a raw search-box target the way the CLI would classify it.
/// Pure except for one path-existence probe; safe on the UI thread.
#[must_use]
pub fn classify(target: &str) -> TargetKind {
    if media::is_magnet(target) {
        TargetKind::Magnet
    } else if media::is_existing_path(target) {
        TargetKind::LocalFile
    } else if media::is_direct_media(target) || media::is_local_host(target) {
        TargetKind::DirectMedia
    } else if media::is_url(target) {
        TargetKind::WebPage
    } else {
        TargetKind::Title
    }
}

/// What a search-box string means, mirroring `run.rs`'s decision order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetKind {
    /// A `magnet:` URI (embedded engine, behind the VPN gate).
    Magnet,
    /// An existing local file.
    LocalFile,
    /// A direct media URL or localhost stream (player opens it as-is).
    DirectMedia,
    /// Any other URL (resolved through yt-dlp by the backend).
    WebPage,
    /// A bare title (local library first, then catalog engines).
    Title,
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::{
        decode_xml_entities, kind_for, local_artwork_for, media_ref_for, parse_nfo_metadata,
        parse_nfo_poster, parse_year, read_nfo_text, recently_added, MAX_NFO_BYTES,
    };
    use crate::vistora::services::{MediaKind, MediaRef};

    fn ref_at(path: &str, added_at: Option<SystemTime>) -> MediaRef {
        MediaRef {
            id: path.to_string(),
            title: path.to_string(),
            play_target: Some(path.to_string()),
            added_at,
            ..MediaRef::default()
        }
    }

    fn at_secs(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    #[test]
    fn recently_added_sorts_by_mtime_desc_path_tiebreak_missing_last() {
        let items = vec![
            ref_at("/lib/A-old.mkv", Some(at_secs(100))),
            ref_at("/lib/Y-missing.mkv", None),
            ref_at("/lib/M-mid.mkv", Some(at_secs(200))),
            ref_at("/lib/Z-new.mkv", Some(at_secs(300))),
            ref_at("/lib/D-missing.mkv", None),
            ref_at("/lib/C-tie.mkv", Some(at_secs(200))),
            ref_at("/lib/B-tie.mkv", Some(at_secs(200))),
        ];
        let ordered: Vec<&str> = recently_added(&items)
            .iter()
            .map(|media| media.id.as_str())
            .collect();
        assert_eq!(
            ordered,
            [
                "/lib/Z-new.mkv",
                "/lib/B-tie.mkv",
                "/lib/C-tie.mkv",
                "/lib/M-mid.mkv",
                "/lib/A-old.mkv",
                "/lib/D-missing.mkv",
                "/lib/Y-missing.mkv",
            ]
        );
        // Input order is untouched (Explore keeps the path-sorted vec).
        assert_eq!(items[0].id, "/lib/A-old.mkv");
    }

    #[test]
    fn recently_added_handles_empty_input() {
        let items: Vec<MediaRef> = Vec::new();
        assert_eq!(recently_added(&items), Vec::<&MediaRef>::new());
    }

    #[test]
    fn media_ref_for_captures_file_mtime_and_recently_added_prefers_it() {
        let dir = tempfile::tempdir().expect("tempdir");
        // Alphabetically-first file is the OLD one: path order (the old
        // `take(16)` behaviour) would wrongly surface it first.
        let old = dir.path().join("A-old.mkv");
        let new = dir.path().join("Z-new.mkv");
        std::fs::write(&old, b"x").expect("old file");
        std::fs::write(&new, b"x").expect("new file");
        let backdate = |path: &Path, secs: u64| {
            let file = std::fs::OpenOptions::new()
                .write(true)
                .open(path)
                .expect("open for set_times");
            file.set_times(
                std::fs::FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_secs(secs)),
            )
            .expect("set mtime");
        };
        backdate(&old, 1_000);
        backdate(&new, 2_000);

        let old_ref = media_ref_for(&old);
        let new_ref = media_ref_for(&new);
        assert_eq!(old_ref.added_at, Some(at_secs(1_000)));
        assert_eq!(new_ref.added_at, Some(at_secs(2_000)));

        let items = vec![old_ref, new_ref];
        let ordered: Vec<&str> = recently_added(&items)
            .iter()
            .map(|media| media.id.as_str())
            .collect();
        assert!(
            ordered[0].ends_with("Z-new.mkv"),
            "most recent mtime first, got {ordered:?}"
        );
    }

    #[test]
    fn media_ref_for_missing_file_has_no_added_at() {
        let media = media_ref_for(Path::new("/definitely/not/here-Nope.mkv"));
        assert_eq!(media.added_at, None);
    }

    #[test]
    fn parse_year_finds_parenthesised_bracketed_and_bare_years() {
        assert_eq!(parse_year("Sintel (2010)"), Some(2010));
        assert_eq!(parse_year("Movie [2019] 1080p"), Some(2019));
        assert_eq!(parse_year("Movie 2005"), Some(2005));
        assert_eq!(parse_year("No Year Here"), None);
        assert_eq!(parse_year("Studio 1899 Tales"), None);
    }

    #[test]
    fn kind_detects_episode_season_and_local_video_from_stem_or_parent() {
        assert_eq!(
            kind_for(Path::new("Show.S02E03.1080p.mkv"), "Show.S02E03.1080p"),
            MediaKind::Episode
        );
        assert_eq!(
            kind_for(Path::new("Sintel (2010).mkv"), "Sintel (2010)"),
            MediaKind::LocalVideo
        );
        // Generic file inside a series folder: the stem carries no
        // marker, the parent folder parses a season (no episode).
        assert_eq!(
            kind_for(Path::new("Breaking Bad S01/video.mkv"), "video"),
            MediaKind::Season
        );
        assert_eq!(
            kind_for(
                Path::new("Show Season 2 Episode 5.mkv"),
                "Show Season 2 Episode 5"
            ),
            MediaKind::Episode
        );
        assert_eq!(
            kind_for(Path::new("Movies/Sintel (2010).mkv"), "Sintel (2010)"),
            MediaKind::LocalVideo
        );
    }

    #[test]
    fn media_ref_for_labels_episode_files_as_series() {
        let media = media_ref_for(Path::new("Show.S01E01.mkv"));
        assert_eq!(media.kind_label, "series");
        let film = media_ref_for(Path::new("Sintel (2010).mkv"));
        assert_eq!(film.kind_label, "movie");
        assert_eq!(film.year, Some(2010));
    }

    #[test]
    fn media_ref_for_populates_kind_and_keeps_legacy_label() {
        use crate::vistora::services::{ExternalIds, MediaKind};

        let episode = media_ref_for(Path::new("Show.S01E01.mkv"));
        assert_eq!(episode.kind, MediaKind::Episode);
        assert_eq!(episode.kind_label, "series");
        assert_eq!(episode.external_ids, ExternalIds::default());

        let film = media_ref_for(Path::new("Sintel (2010).mkv"));
        assert_eq!(film.kind, MediaKind::LocalVideo);
        assert_eq!(film.kind_label, "movie");
        assert_eq!(film.external_ids, ExternalIds::default());

        // Season is parsed (from the parent folder) but no episode
        // number is: Season, still shim-labelled `series` as before.
        let in_season_folder = media_ref_for(Path::new("Breaking Bad S01/video.mkv"));
        assert_eq!(in_season_folder.kind, MediaKind::Season);
        assert_eq!(in_season_folder.kind_label, "series");
    }

    #[test]
    fn parse_nfo_poster_reads_poster_and_thumb_tags() {
        let nfo = "<movie><poster>art/poster.jpg</poster><thumb>http://x/t.jpg</thumb></movie>";
        assert_eq!(parse_nfo_poster(nfo).as_deref(), Some("art/poster.jpg"));
        let thumb_only = "<movie><thumb aspect=\"poster\">http://x/t.jpg</thumb></movie>";
        assert_eq!(
            parse_nfo_poster(thumb_only).as_deref(),
            Some("http://x/t.jpg")
        );
        assert_eq!(parse_nfo_poster("<movie><title>X</title></movie>"), None);
        assert_eq!(parse_nfo_poster("<movie><poster>  </poster></movie>"), None);
    }

    #[test]
    fn local_artwork_prefers_stem_specific_then_folder_cover_then_nfo() {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("My Film (2020).mkv");
        std::fs::write(&video, b"").expect("video");
        assert_eq!(local_artwork_for(&video), None);

        std::fs::write(dir.path().join("cover.jpg"), b"x").expect("cover");
        assert_eq!(
            local_artwork_for(&video),
            Some(dir.path().join("cover.jpg"))
        );

        let stem_poster = dir.path().join("My Film (2020)-poster.png");
        std::fs::write(&stem_poster, b"x").expect("stem poster");
        assert_eq!(local_artwork_for(&video), Some(stem_poster.clone()));

        // Folder-level art must not leak onto other movies in a shared
        // folder: with a second video present, cover.jpg no longer applies
        // (stem-specific art still would).
        std::fs::remove_file(&stem_poster).expect("remove stem poster");
        std::fs::write(dir.path().join("Other Film (2021).mkv"), b"").expect("second video");
        assert_eq!(local_artwork_for(&video), None);

        let dir2 = tempfile::tempdir().expect("tempdir2");
        let video2 = dir2.path().join("Other (2021).mkv");
        std::fs::write(&video2, b"").expect("video2");
        std::fs::write(dir2.path().join("art.jpg"), b"x").expect("art");
        std::fs::write(
            dir2.path().join("Other (2021).nfo"),
            "<movie><poster>art.jpg</poster></movie>",
        )
        .expect("nfo");
        assert_eq!(
            local_artwork_for(&video2),
            Some(dir2.path().join("art.jpg"))
        );
    }

    #[test]
    fn parse_nfo_metadata_reads_full_movie_fields() {
        let nfo = "<movie>\
            <title>Pretty Title</title>\
            <originaltitle>Original Título</originaltitle>\
            <year>2005</year>\
            <premiered>2004-12-31</premiered>\
            <rating>8.5</rating>\
            <runtime>121</runtime>\
            <plot>A long plot.</plot>\
            <outline>A short outline.</outline>\
            <genre>Drama</genre><genre>Comedy</genre>\
            <poster>art/poster.jpg</poster>\
            </movie>";
        let meta = parse_nfo_metadata(nfo);
        assert_eq!(meta.title.as_deref(), Some("Pretty Title"));
        assert_eq!(meta.original_title.as_deref(), Some("Original Título"));
        // <year> wins over <premiered> when both are present.
        assert_eq!(meta.year, Some(2005));
        assert_eq!(meta.rating, Some(8.5));
        assert_eq!(meta.runtime_minutes, Some(121));
        // <plot> wins over <outline>.
        assert_eq!(meta.overview.as_deref(), Some("A long plot."));
        assert_eq!(meta.genres, ["Drama", "Comedy"]);
        assert_eq!(meta.poster_ref.as_deref(), Some("art/poster.jpg"));
    }

    #[test]
    fn parse_nfo_metadata_decodes_xml_entities() {
        let nfo = "<movie>\
            <title>Tom &amp; Jerry &lt;3 &#39;toons&#39; &#65;&#x42; &quot;q&quot; &apos;a&apos;</title>\
            <plot>Fish &amp;lt; chips &bogus; & bare</plot>\
            </movie>";
        let meta = parse_nfo_metadata(nfo);
        assert_eq!(
            meta.title.as_deref(),
            Some("Tom & Jerry <3 'toons' AB \"q\" 'a'")
        );
        // Single-pass decoding: &amp;lt; stays literal "&lt;", unknown
        // or unterminated entities are preserved verbatim.
        assert_eq!(
            meta.overview.as_deref(),
            Some("Fish &lt; chips &bogus; & bare")
        );
        assert_eq!(decode_xml_entities("&gt;"), ">");
        assert_eq!(decode_xml_entities("&#x1F600;"), "\u{1F600}");
        assert_eq!(decode_xml_entities("&#xD800;"), "&#xD800;");
        assert_eq!(decode_xml_entities("plain"), "plain");
    }

    #[test]
    fn parse_nfo_metadata_handles_missing_and_blank_fields() {
        let meta = parse_nfo_metadata("<movie><title>Only Title</title></movie>");
        assert_eq!(meta.title.as_deref(), Some("Only Title"));
        assert_eq!(meta.original_title, None);
        assert_eq!(meta.year, None);
        assert_eq!(meta.rating, None);
        assert_eq!(meta.runtime_minutes, None);
        assert_eq!(meta.overview, None);
        assert_eq!(meta.genres, Vec::<String>::new());
        assert_eq!(meta.poster_ref, None);

        let blank = parse_nfo_metadata(
            "<movie><title>  </title><plot></plot><genre> </genre><genre>Drama</genre></movie>",
        );
        assert_eq!(blank.title, None);
        assert_eq!(blank.overview, None);
        assert_eq!(blank.genres, ["Drama"]);
    }

    #[test]
    fn parse_nfo_metadata_degrades_per_field_on_malformed_xml() {
        assert_eq!(parse_nfo_metadata(""), parse_nfo_metadata("not xml at all"));
        let meta = parse_nfo_metadata("<movie><title>Good</title><genre>Drama<rating>8.0</movie>");
        // Complete fields survive; unclosed ones are dropped, no panic.
        assert_eq!(meta.title.as_deref(), Some("Good"));
        assert_eq!(meta.genres, Vec::<String>::new());
        assert_eq!(meta.rating, None);
    }

    #[test]
    fn parse_nfo_metadata_year_falls_back_to_premiered_and_validates_range() {
        let from_premiered = parse_nfo_metadata("<movie><premiered>1999-03-04</premiered></movie>");
        assert_eq!(from_premiered.year, Some(1999));
        // Out-of-range <year> is ignored, then <premiered> applies.
        let invalid_year =
            parse_nfo_metadata("<movie><year>1899</year><premiered>2001-01-01</premiered></movie>");
        assert_eq!(invalid_year.year, Some(2001));
        let junk_year = parse_nfo_metadata("<movie><year>soon</year></movie>");
        assert_eq!(junk_year.year, None);
        let junk_premiered = parse_nfo_metadata("<movie><premiered>unknown</premiered></movie>");
        assert_eq!(junk_premiered.year, None);
    }

    #[test]
    fn parse_nfo_metadata_rating_accepts_plain_floats_only() {
        let rating_of = |text: &str| {
            parse_nfo_metadata(&format!("<movie><rating>{text}</rating></movie>")).rating
        };
        assert_eq!(rating_of("8.5"), Some(8.5));
        assert_eq!(rating_of(" 7 "), Some(7.0));
        assert_eq!(rating_of("85/100"), None);
        assert_eq!(rating_of("N/A"), None);
        assert_eq!(rating_of(""), None);
    }

    #[test]
    fn parse_nfo_metadata_outline_fallback_runtime_and_tag_boundaries() {
        let meta = parse_nfo_metadata(
            "<movie><outline>Short.</outline><runtime> 90 </runtime><titles>Wrong</titles></movie>",
        );
        assert_eq!(meta.overview.as_deref(), Some("Short."));
        assert_eq!(meta.runtime_minutes, Some(90));
        // <titles> must not be read as <title>.
        assert_eq!(meta.title, None);

        let junk_runtime = parse_nfo_metadata("<movie><runtime>90 min</runtime></movie>");
        assert_eq!(junk_runtime.runtime_minutes, None);
    }

    #[test]
    fn parse_nfo_metadata_unwraps_cdata_in_plot() {
        let meta =
            parse_nfo_metadata("<movie><plot><![CDATA[A <b>raw</b> &amp; plot]]></plot></movie>");
        assert_eq!(meta.overview.as_deref(), Some("A <b>raw</b> &amp; plot"));
    }

    #[test]
    fn media_ref_for_nfo_fields_beat_filename_title_and_year() {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("Ugly-Filename-1999.mkv");
        std::fs::write(&video, b"x").expect("video");
        std::fs::write(
            dir.path().join("Ugly-Filename-1999.nfo"),
            "<movie><title>Pretty Title</title><year>2005</year>\
             <rating>7.25</rating><plot>From the .nfo.</plot>\
             <genre>Drama</genre><genre>Thriller</genre></movie>",
        )
        .expect("nfo");

        let media = media_ref_for(&video);
        assert_eq!(media.title, "Pretty Title");
        assert_eq!(media.year, Some(2005));
        assert_eq!(media.rating, Some(7.25));
        assert_eq!(media.overview, "From the .nfo.");
        assert_eq!(media.genres, ["Drama", "Thriller"]);
    }

    #[test]
    fn media_ref_for_blank_or_malformed_nfo_keeps_filename_values() {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("Real Name (2010).mkv");
        std::fs::write(&video, b"x").expect("video");
        std::fs::write(
            dir.path().join("Real Name (2010).nfo"),
            "<movie><title>   </title><year>junk</movie>",
        )
        .expect("nfo");
        let media = media_ref_for(&video);
        assert_eq!(media.title, "Real Name (2010)");
        assert_eq!(media.year, Some(2010));
        assert_eq!(media.rating, None);
        assert_eq!(media.genres, Vec::<String>::new());
        assert_eq!(media.overview, "");
    }

    #[test]
    fn read_nfo_text_caps_oversized_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let nfo = dir.path().join("big.nfo");
        let mut content = "<movie><!--".to_string();
        content.push_str(&"x".repeat(MAX_NFO_BYTES));
        content.push_str("--><title>Late Title</title></movie>");
        std::fs::write(&nfo, content).expect("nfo");
        let text = read_nfo_text(&nfo).expect("capped read");
        assert!(text.len() <= MAX_NFO_BYTES, "read must be capped");
        // Fields beyond the cap are simply absent, never a failure.
        assert_eq!(parse_nfo_metadata(&text).title, None);
    }
}
