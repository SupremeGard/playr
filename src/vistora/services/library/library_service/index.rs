//! Persistent incremental library index (VISTORA-only state, never
//! read by the CLI; issue #60).
//!
//! One versioned JSON file beside the other per-profile Vistora state
//! (`vistora-library-index.json`, resolved exactly like the watchlist:
//! canonical sibling for the default profile, `profiles/<slug>/` for a
//! named one). Each entry is keyed by the file's canonical path and
//! stores the `(mtime, size)` stamp captured at scan time plus the
//! parsed fields needed to rebuild the library `MediaRef` with no
//! `.nfo` reparse and no local-artwork re-resolution. A scan whose
//! walk reproduces an entry's stamp reuses its snapshot; changed or
//! new files are parsed fresh by `library_service`, vanished files
//! simply never make it into the rewritten index.
//!
//! Honesty bounds: the stamp covers the VIDEO file only, so editing a
//! sibling `.nfo`, sidecar poster, or subtitle sidecar (issue #63)
//! without touching the video is deliberately picked up only when the
//! video changes (or the index is rebuilt) — that is the incremental
//! trade this file makes.
//!
//! Failure rules mirror the watchlist/history state files: writes are
//! atomic (`util::atomic_write_unique`); a corrupt file (bad UTF-8/
//! JSON, wrong top-level shape, unknown future `version`) is
//! quarantined once via the shared store loader and the index
//! rebuilds empty — never a panic, and user media is never touched
//! (this file's only writes are itself and its `.corrupt-*.bak`
//! sibling). Individually malformed entries are skipped without
//! quarantining the whole file. The front doors take a validated
//! [`ProfileContext`] (valid by construction) and apply the
//! containment guard: a symlinked `profiles/<slug>` loads/saves
//! nothing. The env mirror remains on the `index_path` helpers
//! until its deletion slice. Callers treat a save error as "serve
//! uncached results", never as a failed scan.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::super::super::ProfileContext;
use super::super::super::error::Result;
use super::super::super::{
    ExternalIds, MediaKind, MediaRef, guarded_profile_path, load_json_from, profile_scoped_path,
    save_json_to,
};
use crate::history;

/// On-disk format version written as `"version"` in the JSON. A file
/// declaring any other version is quarantined and rebuilt (additive
/// changes stay within a version; a bump is how a future format
/// announces itself).
///
/// v2 (issue #63) snapshots the parsed release facts threaded onto
/// local refs (quality, episode label, cast, director, runtime,
/// subtitle sidecars). Migration choice for v1 files: quarantine +
/// rebuild through the normal corrupt path instead of field-default
/// fill — a filled entry would serve a stamp hit forever without the
/// new facts until the video's mtime happened to change, while a
/// rebuild re-parses fresh on the next scan and preserves the old
/// file beside it as `.corrupt-*.bak`.
pub(crate) const INDEX_FORMAT_VERSION: u64 = 2;

const INDEX_FILE_NAME: &str = "vistora-library-index.json";

/// The parsed fields of one local file needed to rebuild its
/// `MediaRef` without re-reading its `.nfo` or re-resolving local
/// artwork. Everything else on the ref is a constant of the library
/// construction (source label, no seeds, ...) or derived from the
/// walk itself (id/play target from the current path spelling,
/// `added_at` from the current stamp).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CachedMedia {
    /// Display title (NFO `<title>` or filename-derived).
    pub title: String,
    /// Release year, when known.
    pub year: Option<i64>,
    /// Structured kind.
    pub kind: MediaKind,
    /// Synopsis from the `.nfo`, empty when unknown.
    pub overview: String,
    /// Community rating from the `.nfo`, when known.
    pub rating: Option<f64>,
    /// Genre names from the `.nfo`.
    pub genres: Vec<String>,
    /// Local artwork resolved at scan time, when found.
    pub poster_path: Option<PathBuf>,
    /// Advertised quality height from the release name (issue #63).
    pub quality: Option<u32>,
    /// `SxxExx`/`Sxx` episode label from the filename/NFO (issue #63).
    pub episode_label: Option<String>,
    /// Cast names from the `.nfo` (issue #63).
    pub cast: Vec<String>,
    /// Director names from the `.nfo` (issue #63).
    pub director: Vec<String>,
    /// Runtime in seconds from the `.nfo` (issue #63).
    pub runtime_secs: Option<u64>,
    /// Same-stem subtitle sidecar paths found at scan time (issue #63).
    pub subtitle_sidecars: Vec<PathBuf>,
}

impl CachedMedia {
    /// Snapshot the cacheable fields of a freshly built local ref.
    /// Non-finite ratings (unrepresentable in JSON) degrade to `None`.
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

    /// Rebuild the library ref for `path` from this snapshot. The id
    /// and play target use the CURRENT walk spelling of the file (the
    /// index key is canonical, the displayed path is not), and
    /// `added_at` is the stamp the walk just measured.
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
            available: true,
        }
    }
}

/// One indexed file: the walk stamp that validates the snapshot, and
/// the snapshot itself.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct IndexEntry {
    /// File mtime, whole seconds since the Unix epoch (may be
    /// negative for pre-epoch timestamps).
    pub mtime_secs: i64,
    /// File mtime, nanoseconds within its second (`0..1_000_000_000`).
    pub mtime_nanos: u32,
    /// File size in bytes at scan time.
    pub size: u64,
    /// Parsed fields captured at scan time.
    pub media: CachedMedia,
}

/// The whole index: canonical path string → entry. `BTreeMap` keeps
/// the on-disk order (and equality checks) deterministic.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct LibraryIndex {
    /// Entries by canonical path.
    pub entries: BTreeMap<String, IndexEntry>,
}

impl LibraryIndex {
    /// The entry for `key` when its stored stamp exactly matches the
    /// just-walked `(mtime, size)`; `None` on any mismatch (changed
    /// file, or no entry) so the caller parses fresh.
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

/// Split a modified time into the stored `(secs, nanos)` stamp.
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

/// Reassemble a modified time from a stored `(secs, nanos)` stamp;
/// `None` when the value is out of `SystemTime` range.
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

/// JSON spelling of a [`MediaKind`] in the index.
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

/// Inverse of [`kind_name`]; `None` for anything unrecognized (the
/// entry is then skipped, never guessed at).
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

/// The index file for `profile`: the canonical sibling for the
/// default profile and `profiles/<slug>/…` for a valid named one.
#[must_use]
pub(crate) fn index_path_for_profile(profile: Option<&str>) -> PathBuf {
    profile_scoped_path(INDEX_FILE_NAME, profile)
}

/// Load `ctx`'s profile index with the profile guards applied; a
/// missing file, a refused profile path, or a corrupt file (after
/// quarantine) all load as an empty index. The `ctx` is valid by
/// construction (boot-validated), so no env-profile check is
/// needed; the containment guard still applies.
#[must_use]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "used only by this module's unit tests")
)]
pub(crate) fn load(ctx: &ProfileContext) -> LibraryIndex {
    let Ok(path) = guarded_profile_path(ctx, INDEX_FILE_NAME) else {
        return LibraryIndex::default();
    };
    load_from(&path)
}

/// [`load_from`] behind the front-door guard (issue #51 shape): a
/// failed containment check loads nothing. Scan callers pass
/// `ctx`-derived paths, whose profile is valid by construction;
/// seam tests pass explicit temp paths. ([`load`] reaches the same
/// guard through the shared store's `guarded_profile_path`.)
#[must_use]
pub(crate) fn load_guarded_from(path: &Path) -> LibraryIndex {
    if history::validate_profile_containment(path).is_err() {
        return LibraryIndex::default();
    }
    load_from(path)
}

/// Load the index at `path`; see [`load`] for the fallback rules.
/// A file that exists but is unparseable is quarantined once via
/// the shared store loader before the empty index is returned;
/// a missing or otherwise unreadable file (other than invalid
/// UTF-8, which proves corruption) quarantines nothing.
#[must_use]
pub(crate) fn load_from(path: &Path) -> LibraryIndex {
    load_json_from(path, decode_loaded).unwrap_or_default()
}

/// The accepted shape for the shared store loader: a document
/// [`has_supported_shape`] accepts (current `version`, array
/// `entries`); anything else — wrong version included — decodes
/// to `None` and is quarantined + rebuilt empty exactly as
/// before. Well-formed entries survive via [`supported_entries`].
fn decode_loaded(value: &Value) -> Option<LibraryIndex> {
    has_supported_shape(value).then(|| LibraryIndex {
        entries: supported_entries(value),
    })
}

/// Whether `value` has the top-level shape [`load_from`] accepts: an
/// object with `"version"` equal to [`INDEX_FORMAT_VERSION`] and an
/// array `entries`. Individually malformed entries do not affect this.
fn has_supported_shape(value: &Value) -> bool {
    let Some(object) = value.as_object() else {
        return false;
    };
    object.get("version").and_then(Value::as_u64) == Some(INDEX_FORMAT_VERSION)
        && object.get("entries").is_some_and(Value::is_array)
}

/// The well-formed entries of a shape-validated document; malformed
/// rows are skipped individually (the file stays in place).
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
    // String-list fields (issue #63): absent degrades to empty;
    // a present non-array invalidates only this entry.
    let string_list = |key: &str| -> Option<Vec<String>> {
        match object.get(key) {
            Some(Value::Array(rows)) => Some(
                rows.iter()
                    .filter_map(Value::as_str)
                    .map(ToString::to_string)
                    .collect(),
            ),
            Some(_) => None,
            None => Some(Vec::new()),
        }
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

/// Save `ctx`'s profile index behind the profile guards.
///
/// # Errors
/// `ServiceError::Containment` when profile containment refuses
/// the path, or `ServiceError::Io` / `ServiceError::Json` when the
/// file cannot be written. Callers serving a scan must log and
/// continue with uncached results rather than fail the scan.
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "used only by this module's unit tests")
)]
pub(crate) fn save(ctx: &ProfileContext, entries: &BTreeMap<String, IndexEntry>) -> Result<()> {
    save_guarded_to(&ctx.path(INDEX_FILE_NAME), entries)
}

/// [`save_to`] behind the containment guard (see
/// [`load_guarded_from`]): `ctx`-derived production paths are
/// valid by construction; seam tests pass explicit temp paths.
///
/// # Errors
/// `ServiceError::Containment` when profile containment refuses
/// the path, or `ServiceError::Io` / `ServiceError::Json` when the
/// file cannot be written.
pub(crate) fn save_guarded_to(path: &Path, entries: &BTreeMap<String, IndexEntry>) -> Result<()> {
    save_to(path, entries)
}

/// Write `entries` to `path` atomically (unique O_EXCL temp + rename,
/// issue #51); the seam the guarded save delegates to. A symlinked
/// `profiles/<slug>` ancestor is rejected before any write.
///
/// # Errors
/// Those of `save_json_to`: `ServiceError::Containment` when profile
/// containment refuses the path, or `ServiceError::Io` /
/// `ServiceError::Json` when the file cannot be written.
pub(crate) fn save_to(path: &Path, entries: &BTreeMap<String, IndexEntry>) -> Result<()> {
    // Building the value is pure, so building it before the shared
    // containment check in `save_json_to` (issue #51: reject a
    // symlinked `profiles/<slug>` ancestor before creating or
    // writing anything under it) changes nothing observable.
    let value = json!({
        "version": INDEX_FORMAT_VERSION,
        "entries": entries.iter().map(|(path, entry)| entry_to_json(path, entry)).collect::<Vec<_>>(),
    });
    save_json_to(path, &value, crate::util::FileMode::User)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::time::{Duration, UNIX_EPOCH};

    use super::super::super::super::error::ServiceError;
    use super::{
        CachedMedia, INDEX_FILE_NAME, INDEX_FORMAT_VERSION, IndexEntry, LibraryIndex,
        ProfileContext, load, load_from, save, save_to, stamp_of, time_of,
    };
    use crate::history;
    use crate::vistora::services::MediaKind;

    fn sample_entry(title: &str) -> IndexEntry {
        IndexEntry {
            mtime_secs: 1_700_000_000,
            mtime_nanos: 123,
            size: 42,
            media: CachedMedia {
                title: title.to_string(),
                year: Some(2005),
                kind: MediaKind::Episode,
                overview: "A plot.".to_string(),
                rating: Some(7.25),
                genres: vec!["Drama".to_string(), "Thriller".to_string()],
                poster_path: Some(PathBuf::from("/lib/art/cover.jpg")),
                quality: Some(1080),
                episode_label: Some("S01E02".to_string()),
                cast: vec!["Jane Doe".to_string()],
                director: vec!["Dir One".to_string()],
                runtime_secs: Some(7260),
                subtitle_sidecars: vec![PathBuf::from("/lib/Bravo (2002).en.srt")],
            },
        }
    }

    #[test]
    fn save_and_load_roundtrip_preserves_entries_and_rebuilds_refs() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-library-index.json");
        let mut entries = BTreeMap::new();
        entries.insert("/lib/Bravo (2002).mkv".to_string(), sample_entry("Bravo"));
        let mut second = sample_entry("Alpha");
        second.media.kind = MediaKind::LocalVideo;
        second.media.year = None;
        second.media.rating = None;
        second.media.poster_path = None;
        entries.insert("/lib/Alpha (2001).mkv".to_string(), second);

        save_to(&path, &entries).expect("save index");
        let loaded = load_from(&path);
        assert_eq!(loaded.entries, entries);

        // On disk: versioned envelope, entries sorted by path.
        let text = std::fs::read_to_string(&path).expect("read index");
        let value: serde_json::Value = serde_json::from_str(&text).expect("index json");
        assert_eq!(value["version"], INDEX_FORMAT_VERSION);
        let rows = value["entries"].as_array().expect("entries array");
        assert_eq!(rows[0]["path"], "/lib/Alpha (2001).mkv", "sorted by path");

        // Lookup is stamp-exact; any drift is a miss.
        let hit = loaded.lookup("/lib/Bravo (2002).mkv", 1_700_000_000, 123, 42);
        assert!(hit.is_some());
        assert!(
            loaded
                .lookup("/lib/Bravo (2002).mkv", 1_700_000_001, 123, 42)
                .is_none()
        );
        assert!(
            loaded
                .lookup("/lib/Bravo (2002).mkv", 1_700_000_000, 124, 42)
                .is_none()
        );
        assert!(
            loaded
                .lookup("/lib/Bravo (2002).mkv", 1_700_000_000, 123, 43)
                .is_none()
        );
        assert!(
            loaded
                .lookup("/lib/Missing.mkv", 1_700_000_000, 123, 42)
                .is_none()
        );

        // Rebuild uses the current path spelling and mark available.
        let media = hit
            .expect("hit")
            .media
            .to_media_ref(Path::new("/lib/Bravo (2002).mkv"), None);
        assert_eq!(media.title, "Bravo");
        assert_eq!(media.kind, MediaKind::Episode);
        assert_eq!(media.genres, ["Drama", "Thriller"]);
        assert_eq!(media.rating, Some(7.25));
        assert_eq!(media.quality, Some(1080));
        assert_eq!(media.episode_label.as_deref(), Some("S01E02"));
        assert_eq!(media.cast, ["Jane Doe"]);
        assert_eq!(media.director, ["Dir One"]);
        assert_eq!(media.runtime_secs, Some(7260));
        assert_eq!(
            media.subtitle_sidecars,
            [PathBuf::from("/lib/Bravo (2002).en.srt")]
        );
        assert!(media.available);
        assert_eq!(media.source_label, "Local Library");
    }

    #[test]
    fn stamp_roundtrips_post_and_pre_epoch() {
        for (secs, nanos) in [
            (1_700_000_000_i64, 999_u32),
            (0, 0),
            (-1, 500_000_000),
            (-2, 0),
        ] {
            let time = time_of(secs, nanos).expect("stamp in range");
            assert_eq!(stamp_of(time), (secs, nanos), "roundtrip {secs}/{nanos}");
        }
        let epoch = UNIX_EPOCH + Duration::from_secs(5);
        assert_eq!(stamp_of(epoch), (5, 0));
    }

    /// Sibling `.corrupt-*.bak` files for the index inside `dir`.
    fn corrupt_backups(dir: &Path) -> Vec<PathBuf> {
        let mut backups: Vec<PathBuf> = std::fs::read_dir(dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        name.starts_with("vistora-library-index.json.corrupt-")
                            && Path::new(name)
                                .extension()
                                .is_some_and(|ext| ext.eq_ignore_ascii_case("bak"))
                    })
            })
            .collect();
        backups.sort();
        backups
    }

    #[test]
    fn corrupt_index_quarantines_once_and_loads_empty() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-library-index.json");
        let garbage: &[u8] = b"\xff\xfe\x00 not json {";
        std::fs::write(&path, garbage).expect("write garbage");

        assert!(load_from(&path).entries.is_empty());
        assert!(!path.exists(), "corrupt original moved aside");
        let backups = corrupt_backups(dir.path());
        assert_eq!(backups.len(), 1);
        assert_eq!(std::fs::read(&backups[0]).expect("read backup"), garbage);

        // Second load: missing file, no further quarantine.
        assert!(load_from(&path).entries.is_empty());
        assert_eq!(corrupt_backups(dir.path()).len(), 1);
    }

    #[test]
    fn wrong_shape_or_future_version_quarantines() {
        for text in [
            "{}",
            "\"nope\"",
            "42",
            "{\"version\":99,\"entries\":[]}",
            "{\"version\":1,\"entries\":{}}",
        ] {
            let dir = tempfile::tempdir().expect("tempdir");
            let path = dir.path().join("vistora-library-index.json");
            std::fs::write(&path, text).expect("write file");
            assert!(load_from(&path).entries.is_empty(), "input: {text}");
            assert!(!path.exists(), "quarantined: {text}");
            assert_eq!(corrupt_backups(dir.path()).len(), 1, "input: {text}");
        }
    }

    #[test]
    fn missing_index_loads_empty_without_creating_anything() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-library-index.json");
        assert!(load_from(&path).entries.is_empty());
        assert_eq!(
            std::fs::read_dir(dir.path()).expect("read dir").count(),
            0,
            "missing-file load must not create files"
        );
    }

    #[test]
    fn partially_malformed_entries_are_skipped_without_quarantine() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-library-index.json");
        let text = r#"{"version":2,"entries":[
            {"path":"/lib/Good (2001).mkv","mtime_secs":10,"mtime_nanos":5,"size":3,
             "title":"Good","year":2001,"kind":"LocalVideo","overview":"","rating":null,
             "genres":[],"poster_path":null},
            {"path":"/lib/BadKind.mkv","mtime_secs":10,"mtime_nanos":5,"size":3,
             "title":"Bad","kind":"Banana"},
            {"title":"NoPath"}
        ]}"#;
        std::fs::write(&path, text).expect("write index");

        let loaded = load_from(&path);
        assert_eq!(loaded.entries.len(), 1, "only the well-formed entry loads");
        assert!(loaded.entries.contains_key("/lib/Good (2001).mkv"));
        assert!(path.exists(), "partially valid file stays in place");
        assert_eq!(corrupt_backups(dir.path()), [] as [PathBuf; 0]);
    }

    #[test]
    fn issue63_v1_index_quarantines_and_rebuilds_empty() {
        // Migration choice (issue #63): version mismatch quarantines +
        // rebuilds (existing corrupt path) instead of field-filling, so
        // a stamp hit can never serve pre-#63 refs missing the new
        // facts until the video happens to change.
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-library-index.json");
        let v1 = r#"{"version":1,"entries":[
            {"path":"/lib/Good (2001).mkv","mtime_secs":10,"mtime_nanos":5,"size":3,
             "title":"Good","year":2001,"kind":"LocalVideo","overview":"","rating":null,
             "genres":[],"poster_path":null}
        ]}"#;
        std::fs::write(&path, v1).expect("write v1 index");
        assert!(
            load_from(&path).entries.is_empty(),
            "v1 entries are not served under the v2 shape"
        );
        assert!(!path.exists(), "v1 file quarantined aside");
        let backups = corrupt_backups(dir.path());
        assert_eq!(backups.len(), 1);
        assert_eq!(
            std::fs::read_to_string(&backups[0]).expect("read backup"),
            v1
        );
    }

    #[test]
    fn index_path_for_profile_keeps_default_canonical_and_nests_named() {
        // Hold the state-home env lock: canonical_history_path() reads
        // $XDG_STATE_HOME and parallel StateHomeGuard tests mutate it;
        // both sides of each assert derive from the same locked env.
        let dir = tempfile::tempdir().expect("tempdir");
        let _state_home = super::super::super::super::StateHomeGuard::set(dir.path());
        assert_eq!(
            super::index_path_for_profile(None),
            history::canonical_history_path()
                .parent()
                .expect("parent")
                .join("vistora-library-index.json")
        );
        assert_eq!(
            super::index_path_for_profile(Some("../x")),
            super::index_path_for_profile(None),
            "invalid slug folds to the default profile (no traversal)"
        );
        assert_eq!(
            super::index_path_for_profile(Some("alice")),
            history::canonical_history_path()
                .parent()
                .expect("parent")
                .join("profiles")
                .join("alice")
                .join("vistora-library-index.json")
        );
    }

    #[cfg(unix)]
    #[test]
    fn save_to_rejects_symlinked_profile_dir_escaping_state_home() {
        let dir = tempfile::tempdir().expect("tempdir");
        let outside = tempfile::tempdir().expect("outside tempdir");
        let profiles = dir.path().join("profiles");
        std::fs::create_dir_all(&profiles).expect("mkdir profiles");
        std::os::unix::fs::symlink(outside.path(), profiles.join("alice")).expect("plant symlink");
        let path = profiles.join("alice").join("vistora-library-index.json");

        let result = save_to(&path, &BTreeMap::new());
        assert!(result.is_err(), "symlinked profile dir must be rejected");
        assert!(
            matches!(result, Err(ServiceError::Containment(_))),
            "symlinked profile dir must fail with Containment: {result:?}"
        );
        assert!(
            !outside.path().join("vistora-library-index.json").exists(),
            "no write may escape through the symlink"
        );
    }

    #[test]
    fn empty_index_roundtrips() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("nested/vistora-library-index.json");
        save_to(&path, &BTreeMap::new()).expect("save empty index");
        assert_eq!(load_from(&path), LibraryIndex::default());
    }

    #[test]
    fn ctx_save_then_load_round_trips_named_profile_under_temp_state_home() {
        let dir = tempfile::tempdir().expect("tempdir");
        let _state_home = super::super::super::super::StateHomeGuard::set(dir.path());
        let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
        let mut entries = BTreeMap::new();
        entries.insert("/lib/Bravo (2002).mkv".to_string(), sample_entry("Bravo"));

        save(&ctx, &entries).expect("save ctx index");
        assert_eq!(
            ctx.path(INDEX_FILE_NAME),
            dir.path()
                .join("playr")
                .join("profiles")
                .join("alice")
                .join(INDEX_FILE_NAME)
        );
        assert_eq!(load(&ctx).entries, entries);
        let default_ctx = ProfileContext::from_validated_slug(None);
        assert!(
            load(&default_ctx).entries.is_empty(),
            "default profile sees no named-profile index"
        );
    }
}
