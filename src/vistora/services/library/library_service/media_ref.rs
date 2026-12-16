//! Local media reference construction from filenames, sidecars, and NFOs.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::vistora::services::{ExternalIds, MediaKind, MediaRef};

use super::nfo::{parse_nfo_poster, read_nfo_text, sibling_nfo_metadata, NfoMetadata};

/// File modified time for `path`, when its metadata can be read.
/// Filesystem probe; call from a background executor only (as
/// [`media_ref_for`] already is), never from `render`.
fn modified_at(path: &Path) -> Option<SystemTime> {
    path.metadata().ok()?.modified().ok()
}

/// Parsed release facts for one path: the stem parse plus the parent
/// folder-name parse (issue #63). Season/episode/quality combine
/// per-field (stem wins, parent fills) so the usual layouts —
/// `Show.S01E02.mkv`, `Show Season 1/track.mkv`,
/// `Show/Season 1/01.mkv` — all yield their numbers; kind detection
/// keeps the historical stem-first order in [`kind_from_facts`].
struct FilenameFacts {
    stem: crate::release::ReleaseInfo,
    parent: crate::release::ReleaseInfo,
    parent_name: String,
}

impl FilenameFacts {
    fn season(&self) -> Option<u32> {
        self.stem.season.or(self.parent.season)
    }

    fn episode(&self) -> Option<u32> {
        self.stem.episode.or(self.parent.episode)
    }

    fn quality(&self) -> Option<u32> {
        self.stem.quality.or(self.parent.quality)
    }
}

fn filename_facts(path: &Path, stem_title: &str) -> FilenameFacts {
    let parent_name = path
        .parent()
        .and_then(|dir| dir.file_name())
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let parent = if parent_name.is_empty() {
        crate::release::ReleaseInfo::default()
    } else {
        crate::release::parse(&parent_name)
    };
    FilenameFacts {
        stem: crate::release::parse(stem_title),
        parent,
        parent_name,
    }
}

/// Kind from effective coordinates (issue #63): an episode number
/// makes an episode, a season alone makes a season, else a plain
/// local video. This is the old `kind_for` order with the stem/parent
/// facts already combined per-field.
const fn kind_from_coords(season: Option<u32>, episode: Option<u32>) -> MediaKind {
    if episode.is_some() {
        MediaKind::Episode
    } else if season.is_some() {
        MediaKind::Season
    } else {
        MediaKind::LocalVideo
    }
}

/// `SxxExx` label in the HistoryItem spelling, `Sxx` for a bare
/// season, `None` without a season (issue #63; mirrors
/// `search_service`'s pack/episode labels).
fn episode_label_for(season: Option<u32>, episode: Option<u32>) -> Option<String> {
    match (season, episode) {
        (Some(season), Some(episode)) => Some(format!("S{season:02}E{episode:02}")),
        (Some(season), None) => Some(format!("S{season:02}")),
        _ => None,
    }
}

/// Same-stem subtitle sidecars for `video` (issue #63, store-only):
/// files in the same directory whose name is `{stem}` or
/// `{stem}.<tag>` plus `.srt`/`.vtt`/`.ass`/`.ssa` (the Jellyfin
/// `movie.en.srt` shape included), case-insensitive on the extension
/// and stem, sorted by path for determinism. A missing/unreadable
/// directory yields an empty list. Filesystem probe; call from a
/// background executor only (as [`media_ref_for`] already is).
fn subtitle_sidecars_for(video: &Path) -> Vec<PathBuf> {
    const SUBTITLE_EXTS: &[&str] = &["srt", "vtt", "ass", "ssa"];
    let Some(dir) = video.parent() else {
        return Vec::new();
    };
    let Some(stem) = video.file_stem() else {
        return Vec::new();
    };
    let stem_lower = stem.to_string_lossy().to_ascii_lowercase();
    let mut sidecars: Vec<PathBuf> = std::fs::read_dir(dir).map_or_else(
        |_| Vec::new(),
        |entries| {
            entries
                .flatten()
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
                .map(|entry| entry.path())
                .filter(|candidate| {
                    let Some(ext) = candidate.extension().and_then(|ext| ext.to_str()) else {
                        return false;
                    };
                    if !SUBTITLE_EXTS
                        .iter()
                        .any(|known| ext.eq_ignore_ascii_case(known))
                    {
                        return false;
                    }
                    let candidate_stem = candidate
                        .file_stem()
                        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
                        .to_ascii_lowercase();
                    candidate_stem == stem_lower
                        || candidate_stem
                            .strip_prefix(&stem_lower)
                            .is_some_and(|rest| rest.starts_with('.'))
                })
                .collect()
        },
    );
    sidecars.sort();
    sidecars
}

/// Build the UI reference for one local video file, Jellyfin-style:
/// parsed release facts (clean title, year, quality, season/episode —
/// issue #63, via [`crate::release::parse`] on the stem plus the
/// parent folder) threaded onto the ref instead of discarded, and
/// poster artwork resolved from sidecar images next to the file
/// before any remote lookup is attempted by the caller's enrichment
/// pass.
///
/// Sibling `.nfo` precedence (the `.nfo` is user-owned metadata, MORE
/// authoritative than anything derived from the filename), per field:
/// - title: non-blank NFO `<title>`, else `<originaltitle>`, else the
///   release clean title, else the raw stem.
/// - year: NFO `<year>`, else the year of NFO `<premiered>`, >
///   filename/folder-parsed year.
/// - season/episode: NFO `<season>`/`<episode>` override the
///   filename-derived numbers per-field (mirroring title/year); the
///   filename parse fills whichever the NFO lacks. The effective
///   pair drives both `kind` and `episode_label`.
/// - genres / overview (`<plot>`, else `<outline>`) / rating / cast
///   (`<actor>` names) / director / runtime (`<runtime>` minutes →
///   `runtime_secs`): filled from the NFO; absent fields stay empty.
/// - quality: release-parser height from the stem (parent folder as
///   fallback); the NFO carries no quality signal.
/// - subtitle sidecars: same-stem subtitle files, stored for the
///   player slice (issue #63; no player wiring here).
/// - poster: UNCHANGED — see `local_artwork_for_inner` (stem sidecar >
///   single-video folder art > NFO poster/thumb ref > remote).
///
/// A missing, unreadable, or malformed `.nfo` never fails the scan:
/// each field degrades independently to the filename-derived value.
pub(super) fn media_ref_for(path: &Path) -> MediaRef {
    let filename_title = path.file_stem().map_or_else(
        || path.display().to_string(),
        |stem| stem.to_string_lossy().into_owned(),
    );
    let facts = filename_facts(path, &filename_title);
    let filename_year = parse_year(&filename_title)
        .or(facts.stem.year)
        .or_else(|| parse_year(&facts.parent_name))
        .or(facts.parent.year);
    let nfo = sibling_nfo_metadata(path);
    let clean_title = {
        let cleaned = facts.stem.clean_title.trim();
        if cleaned.is_empty() {
            filename_title.clone()
        } else {
            cleaned.to_string()
        }
    };
    let mut title = clean_title;
    let mut year = filename_year;
    let mut season = facts.season();
    let mut episode = facts.episode();
    let mut overview = String::new();
    let mut rating = None;
    let mut genres = Vec::new();
    let mut cast = Vec::new();
    let mut director = Vec::new();
    let mut runtime_secs = None;
    if let Some(meta) = &nfo {
        if let Some(nfo_title) = meta.title.as_ref().or(meta.original_title.as_ref()) {
            title.clone_from(nfo_title);
        }
        if let Some(nfo_year) = meta.year {
            year = Some(nfo_year);
        }
        if let Some(nfo_season) = meta.season {
            season = Some(nfo_season);
        }
        if let Some(nfo_episode) = meta.episode {
            episode = Some(nfo_episode);
        }
        if let Some(nfo_overview) = &meta.overview {
            overview.clone_from(nfo_overview);
        }
        rating = meta.rating;
        genres.clone_from(&meta.genres);
        cast.clone_from(&meta.cast);
        director.clone_from(&meta.director);
        runtime_secs = meta
            .runtime_minutes
            .and_then(|minutes| u64::try_from(minutes).ok())
            .and_then(|minutes| minutes.checked_mul(60));
    }
    let kind = kind_from_coords(season, episode);
    MediaRef {
        id: path.display().to_string(),
        title,
        year,
        kind,
        external_ids: ExternalIds::default(),
        source_label: "Local Library".to_string(),
        quality: facts.quality(),
        seeds: 0,
        episode_label: episode_label_for(season, episode),
        play_target: Some(path.display().to_string()),
        poster_path: local_artwork_for_inner(path, nfo.as_ref()),
        backdrop_path: None,
        overview,
        rating,
        genres,
        cast,
        director,
        runtime_secs,
        subtitle_sidecars: subtitle_sidecars_for(path),
        added_at: modified_at(path),
        progress: None,
        resume_position_secs: None,
        // Built from a path the walk just yielded: present by
        // construction (issue #60). A later deletion is caught by the
        // play-time recheck, not here.
        available: true,
    }
}

/// [`MediaKind::Episode`] when [`crate::release::parse`] finds an
/// episode in the file stem, falling back to the parent folder name
/// (the usual `Show.S01E02.mkv` / `Show Season 1/track.mkv` layouts);
/// [`MediaKind::Season`] when only a season is parsed there; otherwise
/// [`MediaKind::LocalVideo`]. Both Episode and Season map to the
/// `series` bucket, LocalVideo to `movie`, so catalog Movies/Series filters
/// behave over the local library exactly as before. Pure. (Issue #63:
/// now delegates to the shared [`filename_facts`] parse so the kind,
/// label, clean title and quality all read the same facts; the
/// stem/parent combine is per-field, which only differs from the old
/// whole-parse fallback when stem and parent each carry half a
/// coordinate — the combination the grouping needs.)
#[cfg(test)]
fn kind_for(path: &Path, title: &str) -> MediaKind {
    let facts = filename_facts(path, title);
    kind_from_coords(facts.season(), facts.episode())
}

/// Extract a release year from a media filename/folder name:
/// `(2019)`, `[2019]`, or a trailing bare year token.
pub(super) fn parse_year(name: &str) -> Option<i64> {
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

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::super::nfo::MAX_NFO_BYTES;
    use super::super::recently_added::recently_added;
    use super::{kind_for, local_artwork_for, media_ref_for, parse_year};
    use crate::vistora::services::MediaKind;

    fn at_secs(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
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
    fn media_ref_for_episode_files_are_episode_kind() {
        let media = media_ref_for(Path::new("Show.S01E01.mkv"));
        assert_eq!(media.kind, MediaKind::Episode);
        let film = media_ref_for(Path::new("Sintel (2010).mkv"));
        assert_eq!(film.kind, MediaKind::LocalVideo);
        assert_eq!(film.year, Some(2010));
    }

    #[test]
    fn media_ref_for_populates_kind() {
        use crate::vistora::services::{ExternalIds, MediaKind};

        let episode = media_ref_for(Path::new("Show.S01E01.mkv"));
        assert_eq!(episode.kind, MediaKind::Episode);
        assert_eq!(episode.external_ids, ExternalIds::default());

        let film = media_ref_for(Path::new("Sintel (2010).mkv"));
        assert_eq!(film.kind, MediaKind::LocalVideo);
        assert_eq!(film.external_ids, ExternalIds::default());

        // Season is parsed (from the parent folder) but no episode
        // number is: Season kind.
        let in_season_folder = media_ref_for(Path::new("Breaking Bad S01/video.mkv"));
        assert_eq!(in_season_folder.kind, MediaKind::Season);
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
        // Issue #63: the filename fallback is the release clean title
        // (year stripped), still carrying the parsed year separately.
        assert_eq!(media.title, "Real Name");
        assert_eq!(media.year, Some(2010));
        assert_eq!(media.year, Some(2010));
        assert_eq!(media.rating, None);
        assert_eq!(media.genres, Vec::<String>::new());
        assert_eq!(media.overview, "");
    }

    // ---- Issue #63 Wave A: parsed release facts threaded onto refs ----

    #[test]
    fn issue63_media_ref_carries_clean_title_quality_and_episode_label() {
        let dir = tempfile::tempdir().expect("tempdir");
        let episode = dir.path().join("Breaking Bad.S01E02.1080p.WEB-DL.mkv");
        std::fs::write(&episode, b"x").expect("episode");
        let media = media_ref_for(&episode);
        assert_eq!(
            media.title, "Breaking Bad",
            "release clean title, not raw stem"
        );
        assert_eq!(media.quality, Some(1080));
        assert_eq!(media.episode_label.as_deref(), Some("S01E02"));
        assert_eq!(media.kind, MediaKind::Episode);

        let movie = dir.path().join("Sintel.2010.1080p.mkv");
        std::fs::write(&movie, b"x").expect("movie");
        let media = media_ref_for(&movie);
        assert_eq!(media.title, "Sintel");
        assert_eq!(media.quality, Some(1080));
        assert_eq!(media.year, Some(2010));
        assert_eq!(media.episode_label, None);
        assert_eq!(media.kind, MediaKind::LocalVideo);
    }

    #[test]
    fn issue63_episode_nfo_threads_cast_and_season_episode() {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("Pilot.mkv");
        std::fs::write(&video, b"x").expect("video");
        std::fs::write(
            dir.path().join("Pilot.nfo"),
            "<episodedetails><title>Pilot</title><season>2</season><episode>5</episode>\
             <actor><name>Jane Doe</name><role>Lead</role></actor>\
             <actor>Tom &amp; Co</actor></episodedetails>",
        )
        .expect("nfo");
        let media = media_ref_for(&video);
        assert_eq!(media.title, "Pilot");
        assert_eq!(media.cast, ["Jane Doe", "Tom & Co"]);
        assert_eq!(media.episode_label.as_deref(), Some("S02E05"));
        assert_eq!(media.kind, MediaKind::Episode);
    }

    #[test]
    fn issue63_nfo_season_episode_override_filename_per_field() {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("Show.S01E01.mkv");
        std::fs::write(&video, b"x").expect("video");
        std::fs::write(
            dir.path().join("Show.S01E01.nfo"),
            "<episodedetails><season>3</season><episode>4</episode></episodedetails>",
        )
        .expect("nfo");
        let media = media_ref_for(&video);
        assert_eq!(media.episode_label.as_deref(), Some("S03E04"));
        assert_eq!(media.title, "Show");
    }

    #[test]
    fn issue63_originaltitle_is_title_fallback_when_title_absent() {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("Ugly-1999.mkv");
        std::fs::write(&video, b"x").expect("video");
        std::fs::write(
            dir.path().join("Ugly-1999.nfo"),
            "<movie><originaltitle>Original Name</originaltitle></movie>",
        )
        .expect("nfo");
        let media = media_ref_for(&video);
        assert_eq!(media.title, "Original Name");
    }

    #[test]
    fn issue63_media_ref_threads_director_runtime_and_subtitle_sidecars() {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("Film (2020).mkv");
        std::fs::write(&video, b"x").expect("video");
        std::fs::write(
            dir.path().join("Film (2020).nfo"),
            "<movie><title>Film</title><runtime>121</runtime>\
             <director>Dir One</director><director><name>Dir Two</name></director>\
             <actor><name>Jane Doe</name></actor></movie>",
        )
        .expect("nfo");
        for name in [
            "Film (2020).srt",
            "Film (2020).en.vtt",
            "Other.srt",
            "notes.txt",
        ] {
            std::fs::write(dir.path().join(name), b"x").expect("sidecar");
        }
        let media = media_ref_for(&video);
        assert_eq!(media.director, ["Dir One", "Dir Two"]);
        assert_eq!(media.runtime_secs, Some(121 * 60));
        assert_eq!(media.cast, ["Jane Doe"]);
        assert_eq!(
            media.subtitle_sidecars,
            [
                dir.path().join("Film (2020).en.vtt"),
                dir.path().join("Film (2020).srt"),
            ],
            "same-stem subtitle sidecars only, sorted"
        );
    }

    #[test]
    fn issue63_malformed_episode_nfo_degrades_per_field_and_scan_survives() {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("Show.S01E02.mkv");
        std::fs::write(&video, b"x").expect("video");
        std::fs::write(
            dir.path().join("Show.S01E02.nfo"),
            "<episodedetails><title>Good</title><season>junk</season>\
             <actor><name>Unclosed</episodedetails>",
        )
        .expect("nfo");
        let media = media_ref_for(&video);
        assert_eq!(media.title, "Good");
        assert_eq!(media.cast, Vec::<String>::new(), "unclosed actor dropped");
        assert_eq!(media.director, Vec::<String>::new());
        assert_eq!(
            media.episode_label.as_deref(),
            Some("S01E02"),
            "junk NFO season degrades to the filename parse"
        );
    }

    #[test]
    fn issue63_oversized_nfo_beyond_cap_falls_back_to_clean_title() {
        let dir = tempfile::tempdir().expect("tempdir");
        let video = dir.path().join("Real.2020.mkv");
        std::fs::write(&video, b"x").expect("video");
        let mut content = "<movie><!--".to_string();
        content.push_str(&"x".repeat(MAX_NFO_BYTES));
        content.push_str("--><title>Late Title</title></movie>");
        std::fs::write(dir.path().join("Real.2020.nfo"), content).expect("nfo");
        let media = media_ref_for(&video);
        assert_eq!(media.title, "Real", "fields past the 1 MiB cap are absent");
        assert_eq!(media.year, Some(2020));
    }
}
