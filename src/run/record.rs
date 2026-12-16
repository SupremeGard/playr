//! History recording and `--next` / `--continue` resolution.

use crate::cli::{Cli, FindArgs};
use crate::error::{Error, Result};
use crate::history::SubtitlePref;
use crate::media::FormatSpec;
use crate::player::Player;
use crate::search::Hit;
use crate::ytdlp::YtDlp;
use tracing::debug;

/// Record a successfully played catalog hit in the watch history.
/// Dry-runs record nothing (nothing was watched), and history failures
/// are logged only — they must never fail a playback that succeeded.
/// `tmdb_id`/`genres` stay `None`/empty here: a catalog [`Hit`] carries
/// neither (its source is an Archive identifier or a magnet/page URL —
/// neither is a TMDB id, and genre data the engines may report is
/// dropped before a `Hit` exists), so there is no genuine value to
/// record; never derive one from the title.
pub(super) fn record_if_played(
    cli: &Cli,
    hit: &Hit,
    result: &Result<Option<u64>>,
    subtitle_pref: Option<SubtitlePref>,
) {
    if let Ok(position) = result {
        if !cli.dry_run {
            record_history(cli.profile.as_deref(), hit, *position, subtitle_pref);
        }
    }
}
pub(super) fn record_history(
    cli_profile: Option<&str>,
    hit: &Hit,
    position_secs: Option<u64>,
    subtitle_pref: Option<SubtitlePref>,
) {
    use crate::history::{HistoryEntry, HistoryKind};

    let path = crate::history::cli_history_path(cli_profile);
    let mut history = crate::history::load(&path);
    let entry = (if hit.season.is_some() {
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
    .with_genres(Vec::new());
    history.record(entry);
    if let Err(error) = crate::history::save(&path, &history) {
        debug!(%error, "could not save watch history");
    }
}
/// The most recently played episode: clean title plus its (season,
/// episode). The *next* episode is derived by [`resolve_next`].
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
/// The episode after `(season, episode)` for `title`, verified-list
/// only (issue #52): the next episode must come from the TVMaze episode
/// list. A TVMaze failure, an unknown show, or an empty list yields
/// [`Error::NoVerifiedNextEpisode`] — playr never invents
/// `episode + 1`. A non-empty list with nothing after `(season,
/// episode)` is a confident end-of-series ([`Error::SeriesFinished`],
/// via [`verified_next_from_list`]).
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
/// The verified episode after `(season, episode)` in `episodes`.
///
/// An empty list verifies nothing ([`Error::NoVerifiedNextEpisode`]);
/// a list with nothing strictly after the input is a confident
/// end-of-series ([`Error::SeriesFinished`]). Pure: no network, no I/O.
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
/// `--next`: continue the most recently watched series at its next episode.
pub(super) fn continue_next(
    cli: &Cli,
    player: &Player,
    ytdlp: &YtDlp,
    spec: &FormatSpec,
) -> Result<()> {
    let history = crate::history::load(&crate::history::default_history_path());
    let Some((title, last_season, last_episode)) = last_watched_from_history(&history) else {
        return Err(Error::NoWatchHistory);
    };
    let (season, episode) = resolve_next(&title, last_season, last_episode)?;
    eprintln!("playr: continuing \"{title}\" S{season:02}E{episode:02}");
    let args = FindArgs {
        query: vec![title.clone()],
        list: false,
        json: false,
        pick: None,
        serve_find: false,
    };
    super::find::find_with_episode(
        cli,
        player,
        ytdlp,
        spec,
        &args,
        &title,
        &title,
        Some(season),
        Some(episode),
    )
}
/// The latest title to resume: clean title plus its stored
/// season/episode, for any entry kind. Movies resume with no
/// season/episode, so the plain movie search replays the film; an
/// episode entry replays that same episode.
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
/// `--continue`: replay the most recently watched title. The resume
/// position itself is attached inside the catalog pipeline, which
/// looks it up by the chosen hit's title (see `find_with_episode`).
pub(super) fn continue_latest(
    cli: &Cli,
    player: &Player,
    ytdlp: &YtDlp,
    spec: &FormatSpec,
) -> Result<()> {
    let history = crate::history::load(&crate::history::default_history_path());
    let Some((title, season, episode)) = latest_from_history(&history) else {
        // Shared with `--next`: with no history at all there is nothing
        // to continue from, episode wording notwithstanding.
        return Err(Error::NoWatchHistory);
    };
    eprintln!("playr: resuming \"{title}\"");
    let args = FindArgs {
        query: vec![title.clone()],
        list: false,
        json: false,
        pick: None,
        serve_find: false,
    };
    super::find::find_with_episode(
        cli, player, ytdlp, spec, &args, &title, &title, season, episode,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verified_next_from_list_returns_the_listed_next_episode() {
        use crate::tvmaze::EpisodeInfo;

        fn ep(season: u32, episode: u32) -> EpisodeInfo {
            EpisodeInfo {
                season,
                episode,
                name: None,
                image: None,
                runtime: None,
                airdate: None,
            }
        }

        let episodes = vec![ep(1, 1), ep(1, 3), ep(2, 1)];
        // A numbering gap is not filled by invention: S01E03 is next.
        assert_eq!(
            verified_next_from_list("Dark", 1, 1, &episodes).expect("verified next"),
            (1, 3)
        );
        // Season rollover comes from the list itself.
        assert_eq!(
            verified_next_from_list("Dark", 1, 3, &episodes).expect("verified rollover"),
            (2, 1)
        );
    }

    #[test]
    fn verified_next_from_list_empty_list_is_no_verified_next_episode() {
        // Issue #52: an empty list verifies nothing — never episode+1.
        let error = verified_next_from_list("Dark", 1, 2, &[])
            .expect_err("empty list has no verified next episode");
        assert_eq!(
            error.to_string(),
            "no verified next episode for \"Dark\" after S01E02\n  \
             TVMaze did not provide a verified episode list for this series; \
             playr does not guess episode numbers"
        );
        assert_eq!(
            error.exit_code(),
            std::process::ExitCode::from(crate::EXIT_UNSUPPORTED)
        );
        assert!(!error.is_usage());
    }

    #[test]
    fn verified_next_from_list_at_the_last_episode_is_series_finished() {
        use crate::tvmaze::EpisodeInfo;

        let episodes = vec![EpisodeInfo {
            season: 1,
            episode: 1,
            name: None,
            image: None,
            runtime: None,
            airdate: None,
        }];
        // A confident non-empty list with nothing later is the series
        // end, distinct from "unverified" — and still never episode+1.
        let error = verified_next_from_list("Dark", 1, 1, &episodes)
            .expect_err("no listed episode after the last one");
        assert_eq!(
            error.to_string(),
            "no next episode after \"Dark\" S01E01 (the series has ended)"
        );
        assert_eq!(
            error.exit_code(),
            std::process::ExitCode::from(crate::EXIT_UNSUPPORTED)
        );
    }

    #[test]
    fn last_watched_from_history_picks_the_latest_series_episode() {
        use crate::history::{History, HistoryEntry};

        let mut history = History::default();
        history.record(HistoryEntry::movie("Sintel", 100));
        history.record(HistoryEntry::episode(
            "Breaking Bad S01E02 1080p",
            Some(1),
            Some(2),
            200,
        ));
        history.record(HistoryEntry::episode(
            "Breaking Bad S01E03 720p",
            Some(1),
            Some(3),
            300,
        ));
        history.record(HistoryEntry::episode(
            "Older Show S02E09",
            Some(2),
            Some(9),
            50,
        ));

        // Latest played_at wins as the series; the clean title is kept
        // with that entry's own (season, episode) for resolve_next.
        assert_eq!(
            last_watched_from_history(&history),
            Some(("Breaking Bad".to_string(), 1, 3))
        );

        // No episode entries -> nothing to continue.
        let mut movies_only = History::default();
        movies_only.record(HistoryEntry::movie("Sintel", 100));
        assert_eq!(last_watched_from_history(&movies_only), None);
        assert_eq!(last_watched_from_history(&History::default()), None);
    }

    #[test]
    fn latest_from_history_picks_the_most_recent_any_kind() {
        use crate::history::{History, HistoryEntry};

        let mut history = History::default();
        assert_eq!(latest_from_history(&history), None);
        history.record(HistoryEntry::episode(
            "Breaking Bad S01E02 1080p",
            Some(1),
            Some(2),
            200,
        ));
        history.record(HistoryEntry::movie("Sintel", 100));
        // Latest played_at wins regardless of kind; movies carry no S/E.
        assert_eq!(
            latest_from_history(&history),
            Some(("Breaking Bad".to_string(), Some(1), Some(2)))
        );
        history.record(HistoryEntry::movie("Sintel (2010)", 300));
        assert_eq!(
            latest_from_history(&history),
            Some(("Sintel".to_string(), None, None))
        );
    }
}
