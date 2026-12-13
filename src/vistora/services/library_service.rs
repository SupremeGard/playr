//! Local-library reads over `crate::library` (same configured folders).
//!
//! Directory resolution and walks are filesystem work: call from a
//! background executor, never from `render`.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::{library, media};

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
        directories()
    } else {
        library::directories(&paths)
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
fn media_ref_for(path: &Path) -> MediaRef {
    let title = path.file_stem().map_or_else(
        || path.display().to_string(),
        |stem| stem.to_string_lossy().into_owned(),
    );
    let year = parse_year(&title).or_else(|| {
        path.parent()
            .and_then(|dir| dir.file_name())
            .and_then(|name| parse_year(&name.to_string_lossy()))
    });
    let kind = kind_for(path, &title);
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
        poster_path: local_artwork_for(path),
        backdrop_path: None,
        overview: String::new(),
        rating: None,
        genres: Vec::new(),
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

/// Sidecar poster text from a Kodi/Jellyfin `.nfo`: the first
/// `<poster>…</poster>` or `<thumb …>…</thumb>` payload, trimmed. Pure.
fn parse_nfo_poster(text: &str) -> Option<String> {
    for tag in ["poster", "thumb"] {
        let open = format!("<{tag}");
        if let Some(start) = text.find(&open) {
            let after_open = &text[start..];
            if let Some(gt) = after_open.find('>') {
                let rest = &after_open[gt + 1..];
                if let Some(end) = rest.find(&format!("</{tag}>")) {
                    let value = rest[..end].trim();
                    if !value.is_empty() {
                        return Some(value.to_string());
                    }
                }
            }
        }
    }
    None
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
fn local_artwork_for(video: &Path) -> Option<PathBuf> {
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
    let nfo = dir.join(format!("{stem}.nfo"));
    if nfo.is_file() {
        if let Ok(text) = std::fs::read_to_string(&nfo) {
            if let Some(reference) = parse_nfo_poster(&text) {
                let candidate = if Path::new(&reference).is_absolute() {
                    PathBuf::from(&reference)
                } else {
                    dir.join(&reference)
                };
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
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
        kind_for, local_artwork_for, media_ref_for, parse_nfo_poster, parse_year, recently_added,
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
}
