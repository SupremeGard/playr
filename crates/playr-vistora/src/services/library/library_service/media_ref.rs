use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::services::display_title::clean_display_title;
use crate::services::episode_label::episode_label_for;
use crate::services::{ExternalIds, MediaKind, MediaRef};

use super::nfo::{NfoMetadata, parse_nfo_poster, read_nfo_text, sibling_nfo_metadata};

fn modified_at(path: &Path) -> Option<SystemTime> {
    path.metadata().ok()?.modified().ok()
}

struct FilenameFacts {
    stem: playr::backend::release::ReleaseInfo,
    parent: playr::backend::release::ReleaseInfo,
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
        playr::backend::release::ReleaseInfo::default()
    } else {
        playr::backend::release::parse(&parent_name)
    };
    FilenameFacts {
        stem: playr::backend::release::parse(stem_title),
        parent,
        parent_name,
    }
}

const fn kind_from_coords(season: Option<u32>, episode: Option<u32>) -> MediaKind {
    if episode.is_some() {
        MediaKind::Episode
    } else if season.is_some() {
        MediaKind::Season
    } else {
        MediaKind::LocalVideo
    }
}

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

fn is_title_punctuation(ch: char) -> bool {
    !ch.is_alphanumeric() && !ch.is_whitespace() && ch != '_'
}

fn local_display_title(filename_title: &str, facts: &FilenameFacts) -> String {
    let cleaned = clean_display_title(filename_title);
    let cleaned = cleaned.trim();
    let stem = if cleaned.is_empty() {
        filename_title.trim().to_string()
    } else {
        cleaned.to_string()
    };
    if facts.season().is_some() || facts.episode().is_some() {
        return stem;
    }
    let parent = clean_display_title(&facts.parent_name);
    let parent = parent.trim();
    if parent.is_empty()
        || !parent.chars().any(char::is_alphanumeric)
        || playr::backend::normalize(parent) != playr::backend::normalize(&stem)
        || !parent.chars().any(is_title_punctuation)
    {
        return stem;
    }
    parent.to_string()
}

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
    let mut title = local_display_title(&filename_title, &facts);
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
        available: true,
    }
}

#[cfg(test)]
fn kind_for(path: &Path, title: &str) -> MediaKind {
    let facts = filename_facts(path, title);
    kind_from_coords(facts.season(), facts.episode())
}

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

fn count_video_files(dir: &Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
            .filter(|entry| {
                entry
                    .path()
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(playr::backend::media::is_video_extension)
            })
            .count()
    })
}

#[cfg(test)]
fn local_artwork_for(video: &Path) -> Option<PathBuf> {
    local_artwork_for_inner(video, None)
}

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
mod tests;
