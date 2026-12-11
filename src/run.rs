//! Orchestration: decide *what* to play, then hand it to the player.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};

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

    if let Some(CliCommand::Find(args)) = &cli.command {
        return find(cli, &player, &ytdlp, &spec, args);
    }

    let target = cli.target.as_deref().ok_or(Error::NothingToPlay)?;

    if is_magnet(target) {
        return magnet(cli, target);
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
    YtDlp::new(cli.ytdlp_bin.clone(), args)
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

/// Hand a magnet link to bitplay, which owns the VPN gate, the session and the
/// auto-purge when the player exits. playr only forwards the player choice.
fn magnet(cli: &Cli, target: &str) -> Result<()> {
    if cli.print_url || cli.list_formats || cli.download {
        return Err(Error::MagnetFlagsUnsupported);
    }

    if cli.dry_run {
        let mut add = Command::new(&cli.bitplay_bin);
        add.arg("add").arg(target);
        println!("{}", describe(&add));

        let mut play = Command::new(&cli.bitplay_bin);
        play.arg("play").arg("<session-id>");
        if !cli.player_args.is_empty() {
            play.arg("--").args(&cli.player_args);
        }
        println!("{}", describe(&play));
        return Ok(());
    }

    let output = Command::new(&cli.bitplay_bin)
        .arg("add")
        .arg(target)
        .output()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Error::BitPlayMissing(cli.bitplay_bin.clone())
            } else {
                Error::Io(error)
            }
        })?;

    if !output.status.success() {
        let detail = String::from_utf8_lossy(&output.stderr);
        let detail = detail.trim();
        return Err(Error::BitPlayFailed {
            detail: if detail.is_empty() {
                format!("add exited with {}", output.status)
            } else {
                detail.to_string()
            },
        });
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let id = stdout
        .lines()
        .find_map(|line| line.trim().strip_prefix("Play it with: bitplay play "))
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .ok_or(Error::BitPlayNoSessionId)?;

    let mut command = Command::new(&cli.bitplay_bin);
    command
        .arg("play")
        .arg(id)
        .env("BITPLAY_PLAYER", &cli.player);
    if !cli.player_args.is_empty() {
        command.arg("--").args(&cli.player_args);
    }

    let status = command.status()?;
    if status.success() {
        Ok(())
    } else {
        Err(Error::BitPlayPlayFailed {
            status: status.to_string(),
        })
    }
}

/// Search by title, then play the chosen match.
///
/// The torrent indexes (YTS, then 1337x Movies) are the main search
/// engines: when they find anything, their hits are the matches. Only when
/// neither has the title (or `--no-torrent` was given, or both are
/// unreachable) does the search fall back to the Internet Archive. A
/// torrent match resolves to a magnet link and is played through bitplay
/// like any other magnet; an archive match plays its direct file URL.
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

    let context = SearchContext {
        curl_bin: &cli.curl_bin,
        flaresolverr_url: &cli.flaresolverr_url,
        quality: cli.quality,
        limit: SEARCH_LIMIT,
    };
    let mut hits = if cli.no_torrent {
        Vec::new()
    } else {
        crate::engine::search_torrent_group(&context, &search_query)
    };
    if hits.is_empty() {
        hits = crate::engine::search_archive(&context, &search_query)?;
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
    // and bitplay's add then waits (up to its own 120s) for metadata no
    // peer ever sends. That must not end the search: try the chosen match,
    // then each following one, and finally the Archive's best copy.
    let mut last_error: Option<Error> = None;
    for hit in &hits[start..] {
        let source =
            match search::best_source(&cli.curl_bin, &cli.flaresolverr_url, hit, cli.quality) {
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
            return play(cli, player, ytdlp, spec, &source.url);
        }
        match magnet(cli, &source.url) {
            Ok(()) => return Ok(()),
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
        let archive_hits = match crate::engine::search_archive(&context, &search_query) {
            Ok(hits) => hits,
            Err(error) => {
                debug!(%error, "archive fallback search failed; reporting last torrent error");
                Vec::new()
            }
        };
        if let Some(hit) = archive_hits.first() {
            let source =
                search::best_source(&cli.curl_bin, &cli.flaresolverr_url, hit, cli.quality)?;
            eprintln!("playr: matched \"{}\"", hit.describe());
            info!(title = %source.title, magnet = is_magnet(&source.url), "catalog match");
            return play(cli, player, ytdlp, spec, &source.url);
        }
    }

    Err(last_error.unwrap_or_else(|| Error::NoMatch(query.to_string())))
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
    if cli.list_formats {
        ytdlp.ensure_installed()?;
        return ytdlp.formats(target);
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
        return ytdlp.download(target, spec, &dir, cli.dry_run);
    }

    match decide(cli, ytdlp, spec, target)? {
        Source::Direct(url) => {
            if cli.print_url {
                println!("{url}");
                return Ok(());
            }
            if !cli.dry_run {
                player.ensure_installed()?;
            }
            player.play(&url, &cli.player_args, cli.audio, cli.dry_run)
        }
        Source::Merge => {
            if cli.print_url {
                return Err(Error::StreamNeedsMerge);
            }
            if !cli.dry_run {
                player.ensure_installed()?;
            }
            if cli.pipe {
                return pipe(cli, player, ytdlp, spec, target);
            }
            play_merged(cli, player, ytdlp, spec, target)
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
) -> Result<()> {
    let dir = temp_dir();
    fs::create_dir_all(&dir).map_err(|source| Error::TempDir {
        path: dir.clone(),
        source,
    })?;

    let media = ytdlp.fetch(target, spec, &dir)?;
    debug!(path = %media.display(), "merged download ready");

    let result = player.play(
        &media.to_string_lossy(),
        &cli.player_args,
        cli.audio,
        cli.dry_run,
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
    fn temp_dir_is_per_process() {
        let dir = temp_dir();
        assert!(dir
            .to_string_lossy()
            .contains(&std::process::id().to_string()));
    }
}
