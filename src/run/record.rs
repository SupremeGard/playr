//! History recording and `--next` / `--continue` resolution.

use std::path::{Path, PathBuf};

use crate::cli::{Cli, FindArgs};
use crate::error::{Error, Result};
use crate::history::{History, HistoryEntry, HistoryKind, SubtitlePref};
use crate::media::FormatSpec;
use crate::player::Player;
use crate::search::Hit;
use crate::ytdlp::YtDlp;
use tracing::debug;

/// Loaded history plus its save target for one catalog play command
/// (issue #113): lookups and the eventual record share the same
/// in-memory document, so a command loads once and writes at most once.
pub(super) struct PlayHistory {
    path: PathBuf,
    history: History,
}

impl PlayHistory {
    pub(super) fn load(profile: Option<&str>) -> Self {
        Self::load_path(crate::history::cli_history_path(profile))
    }

    fn load_path(path: PathBuf) -> Self {
        let history = crate::history::load(&path);
        Self { path, history }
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
        let Self { path, history } = self;
        record_history(history, path, hit, position_secs, subtitle_pref);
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

/// Resume position (`> 0` only) and remembered subtitle preference
/// from one [`History::last_played`] lookup (issue #113): `find`
/// resolves both from the same entry per candidate.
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

/// Record a successfully played catalog hit into `history` and persist
/// it when the stored entries changed. History failures are logged only
/// — they must never fail a playback that succeeded.
/// `tmdb_id`/`genres` stay `None`/empty here: a catalog [`Hit`] carries
/// neither (its source is an Archive identifier or a magnet/page URL —
/// neither is a TMDB id, and genre data the engines may report is
/// dropped before a `Hit` exists), so there is no genuine value to
/// record; never derive one from the title.
pub(super) fn record_history(
    history: &mut History,
    path: &Path,
    hit: &Hit,
    position_secs: Option<u64>,
    subtitle_pref: Option<SubtitlePref>,
) {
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
    if history.record(entry)
        && let Err(error) = crate::history::save(path, history)
    {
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
    let history = PlayHistory::load(cli.profile.as_deref());
    let Some((title, last_season, last_episode)) = last_watched_from_history(&history.history)
    else {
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
    super::find::find_with_episode(super::find::FindJob {
        cli,
        player,
        ytdlp,
        spec,
        args: &args,
        query: &title,
        search_query: &title,
        season: Some(season),
        episode: Some(episode),
        history: Some(history),
    })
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
    let history = PlayHistory::load(cli.profile.as_deref());
    let Some((title, season, episode)) = latest_from_history(&history.history) else {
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
    super::find::find_with_episode(super::find::FindJob {
        cli,
        player,
        ytdlp,
        spec,
        args: &args,
        query: &title,
        search_query: &title,
        season,
        episode,
        history: Some(history),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalog_hit(title: &str, season: Option<u32>, episode: Option<u32>) -> Hit {
        Hit {
            title: title.to_string(),
            year: None,
            downloads: 0,
            seeds: 0,
            quality: None,
            season,
            episode,
            episode_end: None,
            is_pack: false,
            source_name: None,
            source: crate::search::HitSource::Archive {
                identifier: "test".to_string(),
            },
        }
    }

    #[test]
    fn remembered_play_uses_latest_entry_for_both_position_and_pref() {
        let mut history = History::default();
        history.record(
            HistoryEntry::movie("Sintel", 100)
                .with_position(Some(42))
                .with_subtitle_pref(Some(SubtitlePref::Lang("en".to_string()))),
        );
        history.record(
            HistoryEntry::movie("Other", 999)
                .with_position(Some(90))
                .with_subtitle_pref(Some(SubtitlePref::None)),
        );
        assert_eq!(
            remembered_play(&history, "sintel"),
            (Some(42), Some(SubtitlePref::Lang("en".to_string())))
        );
        assert_eq!(remembered_play(&history, "Unknown"), (None, None));

        // Position zero is not a resume point, but the pref is still
        // remembered from the same entry.
        let mut zero = History::default();
        zero.record(
            HistoryEntry::movie("Zero", 10)
                .with_position(Some(0))
                .with_subtitle_pref(Some(SubtitlePref::None)),
        );
        assert_eq!(
            remembered_play(&zero, "Zero"),
            (None, Some(SubtitlePref::None))
        );
    }

    #[test]
    fn record_play_reuses_loaded_history_and_writes_atomically() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("history.json");
        let mut original = History::default();
        original.record(HistoryEntry::movie("Sintel", 10));
        crate::history::save(&path, &original).expect("seed history");

        let mut history = PlayHistory::load_path(path.clone());
        // Remove the on-disk file: recording must use the document
        // already loaded by the find pipeline, not re-read the path.
        std::fs::remove_file(&path).expect("remove seeded file");
        history.record_play(
            &catalog_hit("New Film", None, None),
            Some(77),
            Some(SubtitlePref::Lang("fr".to_string())),
        );

        let saved = crate::history::load(&path);
        assert_eq!(
            saved.entries.len(),
            2,
            "loaded entry survived without a second load: {:?}",
            saved.entries
        );
        assert_eq!(saved.entries[0].title, "Sintel");
        let new_entry = saved
            .entries
            .iter()
            .find(|entry| entry.title == "New Film")
            .expect("new entry saved");
        assert_eq!(new_entry.position_secs, Some(77));
        assert_eq!(
            new_entry.subtitle_pref,
            Some(SubtitlePref::Lang("fr".to_string()))
        );
        assert_eq!(new_entry.play_count, 1);

        let mut names: Vec<_> = std::fs::read_dir(dir.path())
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|entry| entry.file_name())
            .collect();
        names.sort();
        assert_eq!(names, vec![std::ffi::OsString::from("history.json")]);
    }

    #[test]
    fn record_play_skips_rewrite_when_entry_is_stale() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("history.json");
        let mut seeded = History::default();
        seeded.record(HistoryEntry::movie("Sintel", u64::MAX).with_position(Some(5)));
        crate::history::save(&path, &seeded).expect("seed history");
        let before = std::fs::read(&path).expect("read before");
        #[cfg(unix)]
        let inode_before = {
            use std::os::unix::fs::MetadataExt as _;
            std::fs::metadata(&path).expect("metadata").ino()
        };

        let mut history = PlayHistory::load_path(path.clone());
        history.record_play(&catalog_hit("Sintel", None, None), Some(99), None);

        assert_eq!(std::fs::read(&path).expect("read after"), before);
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            assert_eq!(
                std::fs::metadata(&path).expect("metadata").ino(),
                inode_before,
                "stale record must not rewrite the whole history file"
            );
        }
        assert_eq!(history.remembered("Sintel").0, Some(5));
    }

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
