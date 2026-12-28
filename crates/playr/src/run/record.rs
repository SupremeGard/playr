//! Watch-history playback records and `--next`/`--continue` helpers.

use std::path::{Path, PathBuf};

use crate::cli::{Cli, FindArgs};
use crate::error::{Error, Result};
use crate::history::{History, HistoryEntry, HistoryKind, SubtitlePref};
use crate::media::FormatSpec;
use crate::player::Player;
use crate::search::Hit;
use crate::state_lock::StateLockGuard;
use crate::ytdlp::YtDlp;
use tracing::debug;

pub(super) struct PlayHistory {
    path: PathBuf,
    state_root: Option<PathBuf>,
    history: History,
}

impl PlayHistory {
    pub(super) fn load(profile: Option<&str>) -> Self {
        let state_root = crate::history::resolve_state_home();
        Self::load_with_state_root(crate::history::cli_history_path(profile), state_root)
    }

    fn load_with_state_root(path: PathBuf, state_root: Option<PathBuf>) -> Self {
        let history = crate::history::load(&path);
        Self {
            path,
            state_root,
            history,
        }
    }

    pub(super) fn remembered(&self, title: &str) -> (Option<u64>, Option<SubtitlePref>) {
        remembered_play(&self.history, title)
    }

    pub(super) fn record_play(
        &mut self,
        hit: &Hit,
        position_secs: Option<u64>,
        subtitle_pref: Option<SubtitlePref>,
    ) {
        let entry = history_entry(hit, position_secs, subtitle_pref);
        let _guard = match StateLockGuard::try_acquire(self.state_root.as_deref()) {
            Ok(guard) => guard,
            Err(error) => {
                debug!(%error, "could not lock watch history; skipping save");
                return;
            }
        };
        let mut history = crate::history::load(&self.path);
        record_history(&mut history, &self.path, entry);
        self.history = history;
    }

    pub(super) fn record_if_played(
        &mut self,
        cli: &Cli,
        hit: &Hit,
        result: &Result<Option<u64>>,
        subtitle_pref: Option<SubtitlePref>,
    ) {
        if let Ok(position) = result
            && !cli.dry_run
        {
            self.record_play(hit, *position, subtitle_pref);
        }
    }
}

pub(super) fn remembered_play(
    history: &History,
    title: &str,
) -> (Option<u64>, Option<SubtitlePref>) {
    let Some(entry) = history.last_played(title) else {
        return (None, None);
    };
    (
        entry.position_secs.filter(|secs| *secs > 0),
        entry.subtitle_pref.clone(),
    )
}

fn history_entry(
    hit: &Hit,
    position_secs: Option<u64>,
    subtitle_pref: Option<SubtitlePref>,
) -> HistoryEntry {
    (if hit.season.is_some() {
        HistoryEntry::now_with_position(
            hit.title.clone(),
            HistoryKind::Episode,
            hit.season,
            hit.episode,
            position_secs,
        )
    } else {
        HistoryEntry::now_with_position(
            hit.title.clone(),
            HistoryKind::Movie,
            None,
            None,
            position_secs,
        )
    })
    .with_subtitle_pref(subtitle_pref)
    .with_tmdb_id(None)
    .with_genres(Vec::new())
}

fn record_history(history: &mut History, path: &Path, entry: HistoryEntry) {
    if history.record(entry)
        && let Err(error) = crate::history::save(path, history)
    {
        debug!(%error, "could not save watch history");
    }
}
pub(super) fn last_watched_from_history(
    history: &crate::history::History,
) -> Option<(String, u32, u32)> {
    use crate::history::HistoryKind;

    let latest = history
        .entries
        .iter()
        .filter(|entry| {
            entry.kind == HistoryKind::Episode && entry.season.is_some() && entry.episode.is_some()
        })
        .max_by_key(|entry| entry.played_at)?;
    let parsed = crate::release::parse(&latest.title);
    let title = if parsed.clean_title.is_empty() {
        latest.title.clone()
    } else {
        parsed.clean_title
    };
    Some((title, latest.season?, latest.episode?))
}
pub(super) fn resolve_next(title: &str, season: u32, episode: u32) -> Result<(u32, u32)> {
    let no_verified = || Error::NoVerifiedNextEpisode {
        title: title.to_string(),
        season,
        episode,
    };
    let show = match crate::tvmaze::search_show(title) {
        Ok(show) => show,
        Err(error) => {
            debug!(%error, title, "tvmaze lookup failed; no verified next episode");
            return Err(no_verified());
        }
    };
    let Some(show) = show else {
        debug!(title, "tvmaze has no such show; no verified next episode");
        return Err(no_verified());
    };
    let episodes = match crate::tvmaze::episodes(show.id) {
        Ok(episodes) => episodes,
        Err(error) => {
            debug!(%error, title, "tvmaze episode list failed; no verified next episode");
            return Err(no_verified());
        }
    };
    verified_next_from_list(title, season, episode, &episodes)
}
pub(super) fn verified_next_from_list(
    title: &str,
    season: u32,
    episode: u32,
    episodes: &[crate::tvmaze::EpisodeInfo],
) -> Result<(u32, u32)> {
    if episodes.is_empty() {
        debug!(
            title,
            "tvmaze returned no episodes; no verified next episode"
        );
        return Err(Error::NoVerifiedNextEpisode {
            title: title.to_string(),
            season,
            episode,
        });
    }
    crate::tvmaze::next_after(episodes, season, episode).ok_or_else(|| Error::SeriesFinished {
        title: title.to_string(),
        season,
        episode,
    })
}
/// Resolved title and episode context for `--next` or `--continue`.
struct Resume<'a> {
    history: PlayHistory,
    title: &'a str,
    season: Option<u32>,
    episode: Option<u32>,
}

/// Replay a resolved continuation through the normal catalog search path.
fn resume_find(
    cli: &Cli,
    player: &Player,
    ytdlp: &YtDlp,
    spec: &FormatSpec,
    resume: Resume<'_>,
) -> Result<()> {
    let Resume {
        history,
        title,
        season,
        episode,
    } = resume;
    let args = FindArgs {
        query: vec![title.to_string()],
        list: false,
        json: false,
        pick: None,
        serve_find: false,
    };
    super::find::find_with_episode(super::find::FindJob {
        cli,
        player,
        ytdlp,
        spec,
        args: &args,
        query: title,
        search_query: title,
        season,
        episode,
        history: Some(history),
    })
}

pub(super) fn continue_next(
    cli: &Cli,
    player: &Player,
    ytdlp: &YtDlp,
    spec: &FormatSpec,
) -> Result<()> {
    let history = PlayHistory::load(cli.profile.as_deref());
    let Some((title, last_season, last_episode)) = last_watched_from_history(&history.history)
    else {
        return Err(Error::NoWatchHistory);
    };
    let (season, episode) = resolve_next(&title, last_season, last_episode)?;
    eprintln!("playr: continuing \"{title}\" S{season:02}E{episode:02}");
    resume_find(
        cli,
        player,
        ytdlp,
        spec,
        Resume {
            history,
            title: &title,
            season: Some(season),
            episode: Some(episode),
        },
    )
}
pub(super) fn latest_from_history(
    history: &crate::history::History,
) -> Option<(String, Option<u32>, Option<u32>)> {
    use crate::history::HistoryKind;

    let latest = history
        .latest()
        .filter(|entry| !entry.title.trim().is_empty())?;
    let parsed = crate::release::parse(&latest.title);
    let title = if parsed.clean_title.is_empty() {
        latest.title.clone()
    } else {
        parsed.clean_title
    };
    let (season, episode) = if latest.kind == HistoryKind::Episode {
        (latest.season, latest.episode)
    } else {
        (None, None)
    };
    Some((title, season, episode))
}
pub(super) fn continue_latest(
    cli: &Cli,
    player: &Player,
    ytdlp: &YtDlp,
    spec: &FormatSpec,
) -> Result<()> {
    let history = PlayHistory::load(cli.profile.as_deref());
    let Some((title, season, episode)) = latest_from_history(&history.history) else {
        return Err(Error::NoWatchHistory);
    };
    eprintln!("playr: resuming \"{title}\"");
    resume_find(
        cli,
        player,
        ytdlp,
        spec,
        Resume {
            history,
            title: &title,
            season,
            episode,
        },
    )
}

#[cfg(test)]
mod tests;
