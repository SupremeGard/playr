//! Orchestration: decide *what* to play, then hand it to the player.
//!
//! Catalog plays record watch history (with the mpv-captured resume
//! position when available). `--next` continues a series at its next
//! episode; `--continue` replays the latest title (movie or episode)
//! and the catalog pipeline resumes it at the position stored for
//! that exact title, when one was recorded.

use std::fs;
use std::path::PathBuf;
use std::process::Stdio;

use tracing::{debug, info};

use crate::cli::{Cli, Command as CliCommand, FindArgs};
use crate::engine::SearchContext;
use crate::error::{Error, Result};
use crate::library;
use crate::media::{
    is_direct_media, is_existing_path, is_local_host, is_magnet, is_url, FormatSpec,
};
use crate::player::Player;
use crate::search::{self, Hit};
use crate::util::describe;
use crate::ytdlp::{Probe, YtDlp};

/// How many catalog matches `find` considers before picking one.
const SEARCH_LIMIT: usize = 10;

/// Where playback will come from.
#[derive(Debug)]
enum Source {
    /// A URL or path the player can open directly.
    Direct(String),
    /// Separate streams that must be muxed first.
    Merge,
}

/// Entry point used by `main`: run the parsed command line.
///
/// # Errors
///
/// Propagates the [`Error`] of whichever step fails (usage, missing tools,
/// unresolved stream, search, player, download, or I/O); call
/// [`Error::exit_code`] for the documented process exit code.
pub fn run(cli: &Cli) -> Result<()> {
    let player = Player::parse(&cli.player)?;
    let ytdlp = build_ytdlp(cli);
    let spec = FormatSpec {
        audio: cli.audio,
        quality: cli.quality,
    };

    if cli.next {
        return continue_next(cli, &player, &ytdlp, &spec);
    }

    if cli.continue_playback {
        return continue_latest(cli, &player, &ytdlp, &spec);
    }

    if let Some(CliCommand::Find(args)) = &cli.command {
        return find(cli, &player, &ytdlp, &spec, args);
    }

    let target = cli.target.as_deref().ok_or(Error::NothingToPlay)?;

    if is_magnet(target) {
        return magnet(cli, &player, target, cli.season, cli.episode, None).map(|_position| ());
    }

    if !cli.no_search && looks_like_title(target) {
        debug!(target, "not a URL or an existing file; searching by title");
        if !cli.no_library {
            let dirs = library::directories(&cli.library);
            if let Some(path) = library::search(&dirs, target) {
                eprintln!("playr: matched \"{}\" (library)", display_name(&path));
                return play(cli, &player, &ytdlp, &spec, &path.to_string_lossy());
            }
        }

        let args = FindArgs {
            query: vec![target.to_string()],
            list: false,
            pick: None,
        };
        return find(cli, &player, &ytdlp, &spec, &args);
    }

    play(cli, &player, &ytdlp, &spec, target)
}

fn build_ytdlp(cli: &Cli) -> YtDlp {
    let mut args = cli.ytdlp_args.clone();
    if let Some(browser) = &cli.cookies {
        args.push("--cookies-from-browser".to_string());
        args.push(browser.clone());
    }
    // Resolution only (no auto-download): a provisioned yt-dlp is used
    // when the requested bare default name is not on PATH.
    let bin = crate::tools::resolve_ytdlp_bin(&cli.ytdlp_bin);
    YtDlp::new(bin, args)
}

/// Short label for a local file in messages.
///
/// Generic release names ("video.mkv") are prefixed with their folder, so the
/// matched line says which film was chosen rather than just the container name.
fn display_name(path: &std::path::Path) -> String {
    const GENERIC: &[&str] = &[
        "video", "movie", "film", "main", "index", "part", "part1", "part2", "title", "untitled",
    ];

    let file = path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let generic = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .is_some_and(|stem| GENERIC.contains(&stem.to_ascii_lowercase().as_str()));
    if generic {
        if let Some(parent) = path.parent().and_then(std::path::Path::file_name) {
            return format!("{}/{}", parent.to_string_lossy(), file);
        }
    }
    file
}

/// Play a magnet link through the embedded torrent engine, behind the
/// fail-closed VPN gate. Dry-run prints what would happen without
/// touching the network or requiring a VPN (or a parseable magnet).
fn magnet(
    cli: &Cli,
    player: &Player,
    target: &str,
    season: Option<u32>,
    episode: Option<u32>,
    start_secs: Option<u64>,
) -> Result<Option<u64>> {
    if cli.print_url || cli.list_formats || cli.download {
        return Err(Error::MagnetFlagsUnsupported);
    }

    let parsed = crate::embedded::parse_magnet(target).ok();

    if cli.dry_run {
        let name = parsed
            .as_ref()
            .and_then(|parsed| parsed.name.clone())
            .unwrap_or_else(|| "magnet link".to_string());
        let file = if name == "magnet link" {
            "file".to_string()
        } else {
            crate::search::percent_encode(&name.replace('/', " "), false)
        };
        println!("embedded torrent (librqbit): magnet \"{name}\"");
        let url = format!("http://127.0.0.1:0/{file}");
        println!(
            "{}",
            describe(&player.build_from(&url, &cli.player_args, cli.audio, None, start_secs))
        );
        return Ok(None);
    }

    let parsed = crate::embedded::parse_magnet(target)?;
    crate::embedded::ensure_vpn(cli.vpn_iface.as_deref(), cli.allow_no_vpn)?;
    crate::embedded::play_magnet(
        player,
        target,
        &parsed.infohash,
        &crate::embedded::MagnetPlayOptions {
            player_args: &cli.player_args,
            audio: cli.audio,
            season,
            episode,
            keep: cli.keep,
            start_secs,
        },
    )
}

/// Search by title, then play the chosen match.
///
/// The torrent indexes (YTS, then 1337x Movies) are the main search
/// engines: when they find anything, their hits are the matches. Only when
/// neither has the title (or `--no-torrent` was given, or both are
/// unreachable) does the search fall back to the Internet Archive. A
/// torrent match resolves to a magnet link and is played through the
/// embedded torrent engine like any other magnet; an archive match
/// plays its direct file URL.
fn find(
    cli: &Cli,
    player: &Player,
    ytdlp: &YtDlp,
    spec: &FormatSpec,
    args: &FindArgs,
) -> Result<()> {
    let query = args.query.join(" ");
    let query = query.trim();

    // Season/episode come from --season/--episode when given, else from
    // an S/E token in the query text itself ("breaking bad s01e02"). In
    // the token case the marker is stripped from the text engines see;
    // a plain title (the movie path) is passed through untouched.
    let (search_query, parsed_season, parsed_episode) = crate::release::query_episode(query);
    let season = cli.season.or(parsed_season);
    let episode = cli.episode.or(parsed_episode);
    find_with_episode(
        cli,
        player,
        ytdlp,
        spec,
        args,
        query,
        &search_query,
        season,
        episode,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "shared search/play pipeline for find and --next; splitting the state would obscure the flow"
)]
fn find_with_episode(
    cli: &Cli,
    player: &Player,
    ytdlp: &YtDlp,
    spec: &FormatSpec,
    args: &FindArgs,
    query: &str,
    search_query: &str,
    season: Option<u32>,
    episode: Option<u32>,
) -> Result<()> {
    let context = SearchContext {
        quality: cli.quality,
        limit: SEARCH_LIMIT,
    };
    let mut hits = if cli.no_torrent {
        Vec::new()
    } else {
        crate::engine::search_torrent_group(&context, search_query)
    };
    if hits.is_empty() {
        hits = crate::engine::search_archive(&context, search_query)?;
    }
    // Requested episodes first (stable within each side); with no
    // season requested this is a no-op and movie order is unchanged.
    prefer_episode(&mut hits, season, episode);
    if hits.is_empty() {
        return Err(Error::NoMatch(query.to_string()));
    }

    if args.list {
        for (index, hit) in hits.iter().enumerate() {
            println!("{:>2}. {}", index + 1, hit.describe());
        }
        return Ok(());
    }

    let start = pick_index(&hits, args.pick)?;

    // A torrent hit can be dead in practice — YTS's seed counts are stale,
    // and the embedded engine then waits (up to its 120s metadata
    // timeout) for metadata no peer ever sends. That must not end the
    // search: try the chosen match, then each following one, and
    // finally the Archive's best copy. A VPN-down error is fatal
    // instead (see `Error::is_usage`): no copy can work without a VPN.
    // Resume positions keyed by the exact (normalized) hit title: a
    // catalog hit whose title was recorded with a position resumes
    // there. `--continue` picks the latest title; this lookup is what
    // attaches the saved position to the chosen hit.
    let resume_history = crate::history::load(&crate::history::default_history_path());
    let mut last_error: Option<Error> = None;
    for hit in &hits[start..] {
        let start_secs = resume_history
            .last_played(&hit.title)
            .and_then(|entry| entry.position_secs)
            .filter(|secs| *secs > 0);
        let source = match search::best_source(hit, cli.quality) {
            Ok(source) => source,
            Err(error) => {
                eprintln!("playr: skipping \"{}\": {error}", hit.describe());
                last_error = Some(error);
                continue;
            }
        };
        eprintln!("playr: matched \"{}\"", hit.describe());
        info!(title = %source.title, magnet = is_magnet(&source.url), "catalog match");

        if !is_magnet(&source.url) {
            let result = play_inner(cli, player, ytdlp, spec, &source.url, start_secs);
            record_if_played(cli, hit, &result);
            return result.map(|_position| ());
        }
        match magnet(cli, player, &source.url, season, episode, start_secs) {
            Ok(position) => {
                if !cli.dry_run {
                    record_history(hit, position);
                }
                return Ok(());
            }
            // Usage errors (e.g. --print-url on a magnet) are the caller's
            // mistake, not this copy's; retrying another copy cannot help.
            Err(error) if error.is_usage() => return Err(error),
            Err(error) => {
                eprintln!("playr: that copy failed ({error}); trying the next match");
                last_error = Some(error);
            }
        }
    }

    if !cli.no_torrent {
        let archive_hits = match crate::engine::search_archive(&context, search_query) {
            Ok(hits) => hits,
            Err(error) => {
                debug!(%error, "archive fallback search failed; reporting last torrent error");
                Vec::new()
            }
        };
        if let Some(hit) = archive_hits.first() {
            let source = search::best_source(hit, cli.quality)?;
            eprintln!("playr: matched \"{}\"", hit.describe());
            info!(title = %source.title, magnet = is_magnet(&source.url), "catalog match");
            let start_secs = resume_history
                .last_played(&hit.title)
                .and_then(|entry| entry.position_secs)
                .filter(|secs| *secs > 0);
            let result = play_inner(cli, player, ytdlp, spec, &source.url, start_secs);
            record_if_played(cli, hit, &result);
            return result.map(|_position| ());
        }
    }

    Err(last_error.unwrap_or_else(|| Error::NoMatch(query.to_string())))
}

/// Record a successfully played catalog hit in the watch history.
/// Dry-runs record nothing (nothing was watched), and history failures
/// are logged only — they must never fail a playback that succeeded.
fn record_if_played(cli: &Cli, hit: &Hit, result: &Result<Option<u64>>) {
    if let Ok(position) = result {
        if !cli.dry_run {
            record_history(hit, *position);
        }
    }
}

fn record_history(hit: &Hit, position_secs: Option<u64>) {
    use crate::history::{HistoryEntry, HistoryKind};

    let path = crate::history::default_history_path();
    let mut history = crate::history::load(&path);
    let entry = if hit.season.is_some() {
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
    };
    history.record(entry);
    if let Err(error) = crate::history::save(&path, &history) {
        debug!(%error, "could not save watch history");
    }
}

/// The next episode to continue: clean title plus (season, episode)
/// after the most recently played episode entry.
fn next_from_history(history: &crate::history::History) -> Option<(String, u32, u32)> {
    use crate::history::HistoryKind;

    let latest = history
        .entries
        .iter()
        .filter(|entry| {
            entry.kind == HistoryKind::Episode && entry.season.is_some() && entry.episode.is_some()
        })
        .max_by_key(|entry| entry.played_at)?;
    let (season, episode) = history.next_episode(&latest.title)?;
    let parsed = crate::release::parse(&latest.title);
    let title = if parsed.clean_title.is_empty() {
        latest.title.clone()
    } else {
        parsed.clean_title
    };
    Some((title, season, episode))
}

/// `--next`: continue the most recently watched series at its next episode.
fn continue_next(cli: &Cli, player: &Player, ytdlp: &YtDlp, spec: &FormatSpec) -> Result<()> {
    let history = crate::history::load(&crate::history::default_history_path());
    let Some((title, season, episode)) = next_from_history(&history) else {
        return Err(Error::NoWatchHistory);
    };
    eprintln!("playr: continuing \"{title}\" S{season:02}E{episode:02}");
    let args = FindArgs {
        query: vec![title.clone()],
        list: false,
        pick: None,
    };
    find_with_episode(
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
fn latest_from_history(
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
fn continue_latest(cli: &Cli, player: &Player, ytdlp: &YtDlp, spec: &FormatSpec) -> Result<()> {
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
        pick: None,
    };
    find_with_episode(
        cli, player, ytdlp, spec, &args, &title, &title, season, episode,
    )
}

/// Stable partition: hits for the requested season (and episode, when
/// given) move ahead of the rest, preserving ranking within each side.
/// No season requested: order untouched. A hit whose parsed range
/// spans the wanted episode counts as a match for it.
fn prefer_episode(hits: &mut Vec<Hit>, season: Option<u32>, episode: Option<u32>) {
    let Some(season) = season else {
        return;
    };
    let matches = |hit: &Hit| {
        hit.season == Some(season)
            && episode.is_none_or(|wanted| {
                hit.episode == Some(wanted)
                    || matches!(
                        (hit.episode, hit.episode_end),
                        (Some(start), Some(end)) if (start..=end).contains(&wanted)
                    )
            })
    };
    let taken = std::mem::take(hits);
    let (mut matching, rest): (Vec<Hit>, Vec<Hit>) = taken.into_iter().partition(matches);
    let mut rest = rest;
    matching.append(&mut rest);
    *hits = matching;
}

fn pick_index(hits: &[Hit], wanted: Option<u32>) -> Result<usize> {
    let Some(number) = wanted else {
        return Ok(0);
    };

    let index = usize::try_from(number)
        .ok()
        .and_then(|n| n.checked_sub(1))
        .ok_or(Error::InvalidPick { pick: number })?;

    if hits.get(index).is_some() {
        Ok(index)
    } else {
        Err(Error::PickOutOfRange {
            pick: number,
            available: hits.len(),
        })
    }
}

fn play(cli: &Cli, player: &Player, ytdlp: &YtDlp, spec: &FormatSpec, target: &str) -> Result<()> {
    play_inner(cli, player, ytdlp, spec, target, None).map(|_position| ())
}

/// Play a target, optionally resuming at `start_secs`, returning the
/// player-reported final position when one was captured (mpv IPC on
/// Unix; pipe and merged-download paths report what they can — pipe
/// mode captures nothing for now). Formats/downloads report `None`.
fn play_inner(
    cli: &Cli,
    player: &Player,
    ytdlp: &YtDlp,
    spec: &FormatSpec,
    target: &str,
    start_secs: Option<u64>,
) -> Result<Option<u64>> {
    if cli.list_formats {
        ytdlp.ensure_installed()?;
        return ytdlp.formats(target).map(|()| None);
    }

    if cli.download {
        // Dry-run only prints the command; requiring the tools it will not
        // run would make `-n` useless on a machine without them.
        if !cli.dry_run {
            ytdlp.ensure_installed()?;
        }
        let dir = cli.to.clone().unwrap_or_else(|| PathBuf::from("."));
        fs::create_dir_all(&dir).map_err(|source| Error::TempDir {
            path: dir.clone(),
            source,
        })?;
        return ytdlp
            .download(target, spec, &dir, cli.dry_run)
            .map(|()| None);
    }

    match decide(cli, ytdlp, spec, target)? {
        Source::Direct(url) => {
            if cli.print_url {
                println!("{url}");
                return Ok(None);
            }
            if !cli.dry_run {
                player.ensure_installed()?;
            }
            let ipc_socket = Player::default_ipc_socket_path();
            player.play_from(
                &url,
                &cli.player_args,
                cli.audio,
                cli.dry_run,
                None,
                start_secs,
                Some(&ipc_socket),
            )
        }
        Source::Merge => {
            if cli.print_url {
                return Err(Error::StreamNeedsMerge);
            }
            if !cli.dry_run {
                player.ensure_installed()?;
            }
            if cli.pipe {
                // Deferred: no resume/capture plumbing through --pipe yet.
                return pipe(cli, player, ytdlp, spec, target).map(|()| None);
            }
            play_merged(cli, player, ytdlp, spec, target, start_secs)
        }
    }
}

/// A bare word that is not a URL and not an existing file is treated as a
/// title, which is what "playr Some Film" should mean.
fn looks_like_title(target: &str) -> bool {
    !is_url(target)
        && !is_existing_path(target)
        && !is_direct_media(target)
        && !target.contains('/')
        && !target.contains('\\')
        && !target.starts_with('-')
        && !target.ends_with(".torrent")
}

fn decide(cli: &Cli, ytdlp: &YtDlp, spec: &FormatSpec, target: &str) -> Result<Source> {
    let skip_ytdlp = is_existing_path(target)
        || !is_url(target)
        || cli.no_ytdlp
        || is_direct_media(target)
        || is_local_host(target);

    if skip_ytdlp {
        return Ok(Source::Direct(target.to_string()));
    }

    ytdlp.ensure_installed()?;

    if cli.pipe {
        return Ok(Source::Merge);
    }

    match ytdlp.probe(target, spec) {
        Ok(Probe::Single(url)) => Ok(Source::Direct(url)),
        Ok(Probe::Merge) => Ok(Source::Merge),
        Err(error @ Error::Unsupported { .. }) => Err(error),
        Err(error) => {
            debug!(%error, "no single URL; downloading and merging instead");
            Ok(Source::Merge)
        }
    }
}

fn play_merged(
    cli: &Cli,
    player: &Player,
    ytdlp: &YtDlp,
    spec: &FormatSpec,
    target: &str,
    start_secs: Option<u64>,
) -> Result<Option<u64>> {
    let dir = temp_dir();
    fs::create_dir_all(&dir).map_err(|source| Error::TempDir {
        path: dir.clone(),
        source,
    })?;

    let media = ytdlp.fetch(target, spec, &dir)?;
    debug!(path = %media.display(), "merged download ready");

    let ipc_socket = Player::default_ipc_socket_path();
    let result = player.play_from(
        &media.to_string_lossy(),
        &cli.player_args,
        cli.audio,
        cli.dry_run,
        None,
        start_secs,
        Some(&ipc_socket),
    );

    if !cli.keep && !cli.dry_run {
        if let Err(error) = fs::remove_dir_all(&dir) {
            debug!(path = %dir.display(), %error, "could not remove temporary directory");
        }
    }
    result
}

fn pipe(cli: &Cli, player: &Player, ytdlp: &YtDlp, spec: &FormatSpec, target: &str) -> Result<()> {
    let mut producer = ytdlp.stream_command(target, spec);
    let consumer = player.build_stdin(&cli.player_args, cli.audio);

    if cli.dry_run {
        println!("{} | {}", describe(&producer), describe(&consumer));
        return Ok(());
    }

    let mut child = producer
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()?;
    let stream = child.stdout.take().ok_or(Error::YtDlpStreamCapture)?;

    let mut consumer = consumer;
    consumer.stdin(Stdio::from(stream));
    let status = consumer.status()?;
    match child.wait() {
        Ok(producer) if producer.success() => {}
        Ok(producer) => {
            // Logged only: a player the user quits early also makes the
            // producer fail (SIGPIPE), which must not turn into an error.
            debug!(status = %producer, "yt-dlp stream ended after the player");
        }
        Err(error) => debug!(%error, "could not wait for the yt-dlp stream"),
    }

    if status.success() {
        Ok(())
    } else {
        Err(Error::PlayerFailed {
            player: player.bin().to_string(),
            status: status.to_string(),
        })
    }
}

fn temp_dir() -> PathBuf {
    std::env::temp_dir().join(format!("playr-{}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cli(target: &str) -> Cli {
        use clap::Parser;
        Cli::parse_from(["playr", target])
    }

    #[test]
    fn local_paths_and_direct_media_skip_ytdlp() {
        let ytdlp = YtDlp::new("definitely-not-installed", Vec::new());
        let spec = FormatSpec::default();

        let source = decide(
            &cli("https://cdn.example.com/a.mp4"),
            &ytdlp,
            &spec,
            "https://cdn.example.com/a.mp4",
        )
        .unwrap();
        assert!(matches!(source, Source::Direct(url) if url.ends_with("a.mp4")));

        let source = decide(
            &cli("./some/local/file.mkv"),
            &ytdlp,
            &spec,
            "./some/local/file.mkv",
        )
        .unwrap();
        assert!(matches!(source, Source::Direct(_)));
    }

    #[test]
    fn web_pages_need_ytdlp() {
        let ytdlp = YtDlp::new("definitely-not-installed", Vec::new());
        let spec = FormatSpec::default();
        let error = decide(
            &cli("https://example.com/watch/1"),
            &ytdlp,
            &spec,
            "https://example.com/watch/1",
        )
        .unwrap_err();
        assert!(matches!(error, Error::YtDlpMissing));
    }

    #[test]
    fn bare_words_are_titles_but_urls_and_files_are_not() {
        assert!(looks_like_title("Sintel"));
        assert!(looks_like_title("night of the living dead"));
        assert!(!looks_like_title("https://example.com/watch/1"));
        assert!(!looks_like_title("https://cdn.example.com/a.mp4"));
        assert!(!looks_like_title("./some/file.mkv"));
        assert!(!looks_like_title("film.mkv"));
        assert!(!looks_like_title("Sintel.torrent"));
    }

    #[test]
    fn episode_preference_is_a_stable_partition() {
        use crate::search::HitSource;
        let hit = |season: Option<u32>, episode: Option<u32>, end: Option<u32>| Hit {
            title: format!("show-{season:?}-{episode:?}-{end:?}"),
            year: None,
            downloads: 0,
            seeds: 0,
            quality: None,
            season,
            episode,
            episode_end: end,
            is_pack: false,
            source: HitSource::Archive {
                identifier: "x".to_string(),
            },
        };
        let mut hits = vec![
            hit(Some(1), Some(2), None),
            hit(Some(1), Some(3), None),
            hit(None, None, None),
            hit(Some(1), Some(3), Some(4)),
        ];
        prefer_episode(&mut hits, Some(1), Some(3));
        // E03 hits first in their original relative order (the range
        // 3-4 matches episode 3 too), then everything else as ranked.
        assert_eq!(hits[0].episode, Some(3));
        assert_eq!(hits[0].episode_end, None);
        assert_eq!(hits[1].episode_end, Some(4));
        assert_eq!(hits[2].episode, Some(2));
        assert_eq!(hits[3].season, None);

        // No season requested: untouched. Season only: whole season first.
        let mut hits = vec![hit(None, None, None), hit(Some(2), Some(1), None)];
        prefer_episode(&mut hits, None, None);
        assert_eq!(hits[0].season, None);
        prefer_episode(&mut hits, Some(2), None);
        assert_eq!(hits[0].season, Some(2));
    }

    #[test]
    fn next_from_history_continues_the_latest_series() {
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

        // Latest played_at wins as the series; the clean title is searched.
        assert_eq!(
            next_from_history(&history),
            Some(("Breaking Bad".to_string(), 1, 4))
        );

        // No episode entries -> nothing to continue.
        let mut movies_only = History::default();
        movies_only.record(HistoryEntry::movie("Sintel", 100));
        assert_eq!(next_from_history(&movies_only), None);
        assert_eq!(next_from_history(&History::default()), None);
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

    #[test]
    fn temp_dir_is_per_process() {
        let dir = temp_dir();
        assert!(dir
            .to_string_lossy()
            .contains(&std::process::id().to_string()));
    }
}
