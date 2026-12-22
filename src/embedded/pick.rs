use crate::error::Result;
use crate::release::is_pick_preview_name;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TorrentFile {
    pub id: usize,
    pub name: String,
    pub len: u64,
}

fn is_video(name: &str) -> bool {
    name.rsplit_once('.')
        .is_some_and(|(_, ext)| crate::media::is_video_extension(ext))
}

pub(super) fn chosen_file_blocked(
    name: &str,
    torrent_name: Option<&str>,
    internal_name: Option<&str>,
    trackers: &[String],
    subtitle_name: Option<&str>,
) -> bool {
    chosen_file_blocked_with_override(
        &ChosenFileGateInputs {
            name,
            torrent_name,
            internal_name,
            trackers,
            subtitle_name,
        },
        crate::moderation::admin_override(),
    )
}

struct ChosenFileGateInputs<'a> {
    name: &'a str,
    torrent_name: Option<&'a str>,
    internal_name: Option<&'a str>,
    trackers: &'a [String],
    subtitle_name: Option<&'a str>,
}

fn chosen_file_blocked_with_override(
    inputs: &ChosenFileGateInputs<'_>,
    allow_override: bool,
) -> bool {
    use crate::moderation::Verdict;

    let name = inputs.name;
    let torrent_name = inputs.torrent_name;
    let internal_name = inputs.internal_name;
    let trackers = inputs.trackers;
    let subtitle_name = inputs.subtitle_name;
    if allow_override {
        return false;
    }
    let mut extra: Vec<&str> = Vec::new();
    extra.extend(torrent_name);
    extra.extend(internal_name);
    extra.extend(subtitle_name);
    if crate::moderation::check(name, &extra, None) != Verdict::Allow {
        return true;
    }
    if [torrent_name, internal_name, subtitle_name]
        .into_iter()
        .flatten()
        .any(|other| crate::moderation::check(other, &[name], None) != Verdict::Allow)
    {
        return true;
    }
    trackers
        .iter()
        .any(|tracker| crate::moderation::check(name, &extra, Some(tracker)) != Verdict::Allow)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FileChoiceError {
    HintNotFound,
    NoPlayableFile,
    RequestedEpisodeNotFound,
    TooLarge { name: String, bytes: u64 },
}

pub(crate) fn choose_file(
    files: &[TorrentFile],
    season: Option<u32>,
    episode: Option<u32>,
    hint: Option<&str>,
) -> Result<usize, FileChoiceError> {
    choose_file_with_limit(
        files,
        season,
        episode,
        hint,
        crate::media_limit::remote_video_limit(),
    )
}

pub(crate) fn choose_file_with_limit(
    files: &[TorrentFile],
    season: Option<u32>,
    episode: Option<u32>,
    hint: Option<&str>,
    max_bytes: u64,
) -> Result<usize, FileChoiceError> {
    let videos: Vec<usize> = files
        .iter()
        .enumerate()
        .filter(|(_, file)| is_video(&file.name))
        .map(|(index, _)| index)
        .collect();
    if let Some(hint) = hint {
        let needle = hint.to_lowercase();
        let matching: Vec<usize> = videos
            .iter()
            .copied()
            .filter(|&index| files[index].name.to_lowercase().contains(&needle))
            .collect();
        if matching.is_empty() {
            return Err(FileChoiceError::HintNotFound);
        }
        return pick_fitting(files, &matching, max_bytes);
    }
    if videos.is_empty() {
        return Err(FileChoiceError::NoPlayableFile);
    }
    if season.is_some() || episode.is_some() {
        let matching: Vec<usize> = videos
            .iter()
            .copied()
            .filter(|&index| {
                let info = crate::release::parse(&files[index].name);
                season.is_none_or(|wanted_season| info.season == Some(wanted_season))
                    && episode.is_none_or(|wanted| {
                        info.episode == Some(wanted)
                            || matches!(
                                (info.episode, info.episode_end),
                                (Some(start), Some(end)) if (start..=end).contains(&wanted)
                            )
                    })
            })
            .collect();
        if matching.is_empty() {
            return Err(FileChoiceError::RequestedEpisodeNotFound);
        }
        return pick_fitting(files, &matching, max_bytes);
    }
    let real_features: Vec<usize> = videos
        .iter()
        .copied()
        .filter(|&index| !is_pick_preview_name(&files[index].name))
        .collect();
    let pool = if real_features.is_empty() {
        &videos
    } else {
        &real_features
    };
    pick_fitting(files, pool, max_bytes)
}

fn pick_fitting(
    files: &[TorrentFile],
    candidates: &[usize],
    max_bytes: u64,
) -> Result<usize, FileChoiceError> {
    largest_fitting_candidate(files, candidates, max_bytes)
        .map_or_else(|| Err(too_large_error(files, candidates)), Ok)
}

fn largest_candidate(files: &[TorrentFile], candidates: &[usize]) -> Option<usize> {
    candidates
        .iter()
        .copied()
        .max_by_key(|&index| (files[index].len, std::cmp::Reverse(index)))
}

fn largest_fitting_candidate(
    files: &[TorrentFile],
    candidates: &[usize],
    max_bytes: u64,
) -> Option<usize> {
    candidates
        .iter()
        .copied()
        .filter(|&index| crate::media_limit::within_remote_limit(files[index].len, max_bytes))
        .max_by_key(|&index| (files[index].len, std::cmp::Reverse(index)))
}

fn too_large_error(files: &[TorrentFile], candidates: &[usize]) -> FileChoiceError {
    largest_candidate(files, candidates).map_or(FileChoiceError::NoPlayableFile, |best| {
        FileChoiceError::TooLarge {
            name: files[best].name.clone(),
            bytes: files[best].len,
        }
    })
}

#[cfg(test)]
mod tests;
