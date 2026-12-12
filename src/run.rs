//! Orchestration: decide *what* to play, then hand it to the player.
//!
//! Catalog plays record watch history (with the mpv-captured resume
//! position when available). `--next` continues a series at its next
//! episode; `--continue` replays the latest title (movie or episode)
//! and the catalog pipeline resumes it at the position stored for
//! that exact title, when one was recorded.

use std::fs;
use std::io::Read as _;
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
use crate::player::{Player, PositionWatcher};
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
    // Setup/doctor run before player parsing etc.: both are diagnostics
    // about the environment, not playback, so an empty --player must not
    // keep `doctor` from reporting (it is meant to exit 0 always).
    match &cli.command {
        Some(CliCommand::Setup) => return setup(cli),
        Some(CliCommand::Doctor) => {
            doctor(cli);
            return Ok(());
        }
        _ => {}
    }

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
        return magnet(
            cli,
            &player,
            target,
            cli.season,
            cli.episode,
            cli.torrent_file.as_deref(),
            cli.sub_lang.as_deref(),
            None,
        )
        .map(|_position| ());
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

/// `playr setup`: ensure a working yt-dlp exists, then report (and if
/// needed provision) ffmpeg. A working configured or system yt-dlp is
/// reported as-is; a missing/broken bare default is provisioned
/// (managed download) and then verified with `--version`. An explicit
/// non-default binary that does not work is respected: provisioning a
/// different binary would not fix the configured one.
///
/// Exit-code contract: a yt-dlp failure fails setup (non-zero). An
/// ffmpeg failure does not: it prints a warning line and setup still
/// exits 0 when yt-dlp is fine (see [`setup_ffmpeg`]) — ffmpeg only
/// affects merging, so it must not mask a working yt-dlp install.
fn setup(cli: &Cli) -> Result<()> {
    let resolved = crate::tools::resolve_ytdlp_bin(&cli.ytdlp_bin);
    if let Some(version) = crate::tools::probe_version(&resolved) {
        println!(
            "yt-dlp: {} ({}) {version}",
            resolved,
            ytdlp_kind(&resolved, &cli.ytdlp_bin)
        );
    } else if cli.ytdlp_bin != "yt-dlp" {
        return Err(Error::YtDlpMissing);
    } else {
        let path = crate::tools::provision(crate::tools::Tool::YtDlp)?;
        let path = path.to_string_lossy().into_owned();
        let version = crate::tools::probe_version(&path).ok_or(Error::ToolDownloadFailed {
            tool: "yt-dlp",
            detail: format!("downloaded yt-dlp at {path} does not run (--version failed)"),
        })?;
        println!("yt-dlp: {path} (managed) {version}");
    }
    setup_ffmpeg();
    Ok(())
}

/// `playr setup`'s ffmpeg step: report the system ffmpeg when present;
/// otherwise provision a managed copy (which returns instantly when
/// one is already installed) and report it as
/// `ffmpeg: <path> (managed) <version?>`. Any provisioning failure is
/// a warning line only — never a setup failure once yt-dlp is fine.
fn setup_ffmpeg() {
    if crate::util::command_exists("ffmpeg") {
        println!("ffmpeg: ffmpeg (system){}", version_suffix("ffmpeg"));
        return;
    }
    match crate::tools::provision(crate::tools::Tool::Ffmpeg) {
        Ok(path) => println!(
            "ffmpeg: {} (managed){}",
            path.display(),
            version_suffix(&path.to_string_lossy())
        ),
        Err(error) => println!(
            "ffmpeg: MISSING (could not provision a managed copy: {error}; \
             install ffmpeg manually for merging support)"
        ),
    }
}

/// ` <version>` for a binary that answers `--version`, else empty —
/// so setup/doctor lines keep one trailing space less when unprobed.
fn version_suffix(bin: &str) -> String {
    crate::tools::probe_version(bin).map_or_else(String::new, |version| format!(" {version}"))
}

/// `playr doctor`: print one diagnostic line per environment piece and
/// always exit 0 (a diagnostic, never a failure).
fn doctor(cli: &Cli) {
    // Player: the parsed bin plus PATH presence (no version probe).
    match Player::parse(&cli.player) {
        Ok(player) => {
            let found = crate::util::command_exists(player.bin());
            println!(
                "player: {} ({})",
                player.bin(),
                if found { "found" } else { "not found" }
            );
        }
        Err(_) => println!("player: {} (not found)", cli.player),
    }

    let resolved = crate::tools::resolve_ytdlp_bin(&cli.ytdlp_bin);
    match crate::tools::probe_version(&resolved) {
        Some(version) => println!(
            "yt-dlp: {} ({}) {version}",
            resolved,
            ytdlp_kind(&resolved, &cli.ytdlp_bin)
        ),
        None => println!("yt-dlp: MISSING (run `playr setup` to install one)"),
    }

    if crate::util::command_exists("ffmpeg") {
        println!("ffmpeg: ffmpeg (system){}", version_suffix("ffmpeg"));
    } else if let Some(managed) = crate::tools::provisioned_path(
        crate::tools::Tool::Ffmpeg,
        &crate::tools::default_tools_dir(),
    ) {
        println!(
            "ffmpeg: {} (managed){}",
            managed.display(),
            version_suffix(&managed.to_string_lossy())
        );
    } else {
        println!("ffmpeg: MISSING (run `playr setup` to install one)");
    }

    let ifaces = crate::embedded::list_interfaces();
    if crate::embedded::vpn_present(&ifaces, cli.vpn_iface.as_deref()) {
        let name = cli
            .vpn_iface
            .clone()
            .filter(|wanted| ifaces.contains(wanted))
            .or_else(|| {
                ifaces
                    .iter()
                    .find(|iface| crate::embedded::vpn_present(std::slice::from_ref(*iface), None))
                    .cloned()
            })
            .unwrap_or_else(|| "present".to_string());
        println!("vpn interface: present ({name})");
    } else {
        println!("vpn interface: not present");
    }

    println!(
        "history: {}",
        crate::history::default_history_path().display()
    );
}

/// Label for a resolved yt-dlp binary in setup/doctor output.
fn ytdlp_kind(resolved: &str, requested: &str) -> &'static str {
    let managed = crate::tools::provisioned_path(
        crate::tools::Tool::YtDlp,
        &crate::tools::default_tools_dir(),
    );
    if managed.is_some_and(|path| path.to_string_lossy() == resolved) {
        "managed"
    } else if requested == "yt-dlp" {
        "system"
    } else {
        "configured"
    }
}

/// Auto-heal a missing yt-dlp: when the wrapper's binary is the bare
/// default `"yt-dlp"` and does not resolve, provision a managed copy
/// (unless opted out) and swap it into `ytdlp`. Plumbing: callers in
/// the play path own a cloned [`YtDlp`] (see `play`) so the swapped bin
/// is visible to every downstream step (probe/fetch/pipe) without
/// changing the shared reference threaded through find/--next. Direct
/// files never reach here, so they never trigger a download.
fn ensure_ytdlp(cli: &Cli, ytdlp: &mut YtDlp) -> Result<()> {
    match ytdlp.ensure_installed() {
        Ok(()) => Ok(()),
        Err(error @ Error::YtDlpMissing) => {
            let allowed = !cli.dry_run && crate::tools::auto_download_allowed();
            if !crate::tools::should_provision(ytdlp.bin(), false, allowed) {
                return Err(error);
            }
            let path = crate::tools::provision(crate::tools::Tool::YtDlp)?;
            *ytdlp = ytdlp.with_bin(path.to_string_lossy().into_owned());
            ytdlp.ensure_installed()
        }
        Err(error) => Err(error),
    }
}

/// Whether an outdated-extractor failure on `ytdlp`'s current binary may
/// be healed by force-provisioning: the bare default (system copy is
/// stale, a managed one replaces it) or the managed copy itself (stale
/// pin, re-downloaded once). An explicit custom binary is left alone.
fn outdated_heal_allowed(cli: &Cli, ytdlp: &YtDlp) -> bool {
    if cli.dry_run || !crate::tools::auto_download_allowed() {
        return false;
    }
    if crate::tools::may_auto_provision(ytdlp.bin(), true) {
        return true;
    }
    crate::tools::provisioned_path(
        crate::tools::Tool::YtDlp,
        &crate::tools::default_tools_dir(),
    )
    .is_some_and(|path| path.to_string_lossy() == ytdlp.bin())
}

/// Whether an outdated-extractor `detail` on `ytdlp`'s current binary
/// should be healed once: the marker is present and
/// [`outdated_heal_allowed`] permits force-provisioning (never in
/// dry-run, never for an explicit custom binary).
fn should_heal_outdated(cli: &Cli, ytdlp: &YtDlp, detail: &str) -> bool {
    crate::ytdlp::is_outdated(detail) && outdated_heal_allowed(cli, ytdlp)
}

/// Heal an outdated-extractor failure once: when
/// [`should_heal_outdated`] holds, force-provision the pinned managed
/// yt-dlp and swap it into `ytdlp`, returning `true` so the caller
/// retries its operation exactly once. Returns `false` (no download,
/// `ytdlp` untouched) when healing is not allowed. Shared by the
/// merged-fetch, `--download`, `--list-formats` and `--pipe` paths.
///
/// # Errors
///
/// Propagates a provisioning failure from
/// [`crate::tools::provision_force`].
fn heal_outdated(cli: &Cli, ytdlp: &mut YtDlp, detail: &str) -> Result<bool> {
    if !should_heal_outdated(cli, ytdlp, detail) {
        return Ok(false);
    }
    let path = crate::tools::provision_force(crate::tools::Tool::YtDlp)?;
    *ytdlp = ytdlp.with_bin(path.to_string_lossy().into_owned());
    Ok(true)
}

fn build_ytdlp(cli: &Cli) -> YtDlp {
    let mut args = cli.ytdlp_args.clone();
    if let Some(browser) = &cli.cookies {
        args.push("--cookies-from-browser".to_string());
        args.push(browser.clone());
    }
    // Point yt-dlp at a managed ffmpeg (it accepts a directory via
    // --ffmpeg-location) when no system ffmpeg is on PATH. Resolution
    // only: nothing is downloaded here, and an explicit user-supplied
    // --ffmpeg-location always wins.
    let user_set_location = args
        .iter()
        .any(|arg| arg == "--ffmpeg-location" || arg.starts_with("--ffmpeg-location="));
    if !user_set_location && !crate::util::command_exists("ffmpeg") {
        let tools_dir = crate::tools::default_tools_dir();
        if crate::tools::provisioned_path(crate::tools::Tool::Ffmpeg, &tools_dir).is_some() {
            args.push("--ffmpeg-location".to_string());
            args.push(tools_dir.to_string_lossy().into_owned());
        }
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
#[allow(
    clippy::too_many_arguments,
    reason = "playback choices threaded from the CLI alongside the player and target"
)]
fn magnet(
    cli: &Cli,
    player: &Player,
    target: &str,
    season: Option<u32>,
    episode: Option<u32>,
    file_hint: Option<&str>,
    sub_lang: Option<&str>,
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
        let hint_suffix =
            file_hint.map_or_else(String::new, |hint| format!(" file matching \"{hint}\""));
        let sub_suffix = sub_lang.map_or_else(String::new, |lang| format!(" subtitles: {lang}"));
        println!("embedded torrent (librqbit): magnet \"{name}\"{hint_suffix}{sub_suffix}");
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
            file_hint,
            sub_lang,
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
    // Own a clone so auto-heal can swap in a provisioned yt-dlp (see
    // `ensure_ytdlp`) while this pipeline holds only a shared reference.
    let mut ytdlp = ytdlp.clone();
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
        // Best-effort TVMaze episode-title enrichment: one show search
        // per distinct clean title and one episode fetch per show,
        // cached for the length of this listing. Any failure leaves
        // the line exactly as it was (see `list_line`).
        let mut shows: std::collections::HashMap<String, Option<crate::tvmaze::ShowRef>> =
            std::collections::HashMap::new();
        let mut episodes_by_id: std::collections::HashMap<u64, Vec<crate::tvmaze::EpisodeInfo>> =
            std::collections::HashMap::new();
        for (index, hit) in hits.iter().enumerate() {
            let episode_title = episode_title_for_hit(hit, &mut shows, &mut episodes_by_id);
            println!("{}", list_line(index + 1, hit, episode_title.as_deref()));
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
            let result = play_inner(cli, player, &mut ytdlp, spec, &source.url, start_secs);
            record_if_played(cli, hit, &result);
            return result.map(|_position| ());
        }
        match magnet(
            cli,
            player,
            &source.url,
            season,
            episode,
            cli.torrent_file.as_deref(),
            cli.sub_lang.as_deref(),
            start_secs,
        ) {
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
            let result = play_inner(cli, player, &mut ytdlp, spec, &source.url, start_secs);
            record_if_played(cli, hit, &result);
            return result.map(|_position| ());
        }
    }

    Err(last_error.unwrap_or_else(|| Error::NoMatch(query.to_string())))
}

/// One `--list` line: the hit's description, plus its TVMaze episode
/// title in quotes when one resolved. Unresolved hits (movies, packs,
/// TVMaze misses or failures) keep the plain format unchanged.
fn list_line(index: usize, hit: &Hit, episode_title: Option<&str>) -> String {
    episode_title.map_or_else(
        || format!("{index:>2}. {}", hit.describe()),
        |title| format!("{index:>2}. {} — \"{title}\"", hit.describe()),
    )
}

/// The clean series title for a hit, for TVMaze lookups: the release
/// name's parsed clean title, falling back to the raw hit title.
fn clean_title_from_hit(hit: &Hit) -> String {
    let parsed = crate::release::parse(&hit.title);
    if parsed.clean_title.is_empty() {
        hit.title.clone()
    } else {
        parsed.clean_title
    }
}

/// Resolve a hit's episode title via TVMaze, best-effort: only hits
/// carrying both a season and an episode are looked up. `shows` caches
/// one search per distinct clean title and `episodes_by_id` one fetch
/// per show id (failures are cached as misses, logged at `debug!`, so
/// a listing never fails or stalls on TVMaze).
fn episode_title_for_hit(
    hit: &Hit,
    shows: &mut std::collections::HashMap<String, Option<crate::tvmaze::ShowRef>>,
    episodes_by_id: &mut std::collections::HashMap<u64, Vec<crate::tvmaze::EpisodeInfo>>,
) -> Option<String> {
    let (season, episode) = (hit.season?, hit.episode?);
    let clean = clean_title_from_hit(hit);
    if clean.trim().is_empty() {
        return None;
    }
    let show = shows
        .entry(clean.clone())
        .or_insert_with(|| match crate::tvmaze::search_show(&clean) {
            Ok(found) => found,
            Err(error) => {
                debug!(%error, title = %clean, "tvmaze lookup failed; listing without episode title");
                None
            }
        })
        .clone()?;
    let episodes = episodes_by_id.entry(show.id).or_insert_with(|| {
        match crate::tvmaze::episodes(show.id) {
            Ok(fetched) => fetched,
            Err(error) => {
                debug!(%error, show_id = show.id, "tvmaze episode list failed; listing without episode title");
                Vec::new()
            }
        }
    });
    crate::tvmaze::episode_title(episodes, season, episode).map(str::to_string)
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

/// The most recently played episode: clean title plus its (season,
/// episode). The *next* episode is derived by [`resolve_next`].
fn last_watched_from_history(history: &crate::history::History) -> Option<(String, u32, u32)> {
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

/// The episode after `(season, episode)` for `title`: TVMaze metadata
/// when it answers (correct season rollover, and a definitive
/// end-of-series), otherwise the same-season heuristic.
fn resolve_next(title: &str, season: u32, episode: u32) -> Result<(u32, u32)> {
    let heuristic = (season, episode.saturating_add(1));
    let show = match crate::tvmaze::search_show(title) {
        Ok(show) => show,
        Err(error) => {
            debug!(%error, title, "tvmaze lookup failed; using same-season next episode");
            return Ok(heuristic);
        }
    };
    let Some(show) = show else {
        debug!(
            title,
            "tvmaze has no such show; using same-season next episode"
        );
        return Ok(heuristic);
    };
    let episodes = match crate::tvmaze::episodes(show.id) {
        Ok(episodes) => episodes,
        Err(error) => {
            debug!(%error, title, "tvmaze episode list failed; using same-season next episode");
            return Ok(heuristic);
        }
    };
    if episodes.is_empty() {
        debug!(
            title,
            "tvmaze returned no episodes; using same-season next episode"
        );
        return Ok(heuristic);
    }
    crate::tvmaze::next_after(&episodes, season, episode).ok_or_else(|| Error::SeriesFinished {
        title: title.to_string(),
        season,
        episode,
    })
}

/// `--next`: continue the most recently watched series at its next episode.
fn continue_next(cli: &Cli, player: &Player, ytdlp: &YtDlp, spec: &FormatSpec) -> Result<()> {
    let history = crate::history::load(&crate::history::default_history_path());
    let Some((title, last_season, last_episode)) = last_watched_from_history(&history) else {
        return Err(Error::NoWatchHistory);
    };
    let (season, episode) = resolve_next(&title, last_season, last_episode)?;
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
    // Own a clone so the auto-heal can swap in a provisioned binary
    // (see `ensure_ytdlp`) without changing the shared reference that
    // find/--next thread through their callers.
    let mut ytdlp = ytdlp.clone();
    play_inner(cli, player, &mut ytdlp, spec, target, None).map(|_position| ())
}

/// Play a target, optionally resuming at `start_secs`, returning the
/// player-reported final position when one was captured (mpv IPC /
/// vlc RC polling, in direct and `--pipe` mode alike). Formats/
/// downloads report `None`.
fn play_inner(
    cli: &Cli,
    player: &Player,
    ytdlp: &mut YtDlp,
    spec: &FormatSpec,
    target: &str,
    start_secs: Option<u64>,
) -> Result<Option<u64>> {
    if cli.list_formats {
        ensure_ytdlp(cli, ytdlp)?;
        // Outdated-extractor heal: `formats` classifies that failure
        // as `YtDlpFailed` with the outdated line as detail; heal once
        // (never dry-run / custom bin — see `heal_outdated`) and retry.
        return match ytdlp.formats(target) {
            Ok(()) => Ok(None),
            Err(Error::YtDlpFailed { detail }) if crate::ytdlp::is_outdated(&detail) => {
                if heal_outdated(cli, ytdlp, &detail)? {
                    ytdlp.formats(target).map(|()| None)
                } else {
                    Err(Error::YtDlpFailed { detail })
                }
            }
            Err(error) => Err(error),
        };
    }

    if cli.download {
        // Dry-run only prints the command; requiring the tools it will not
        // run would make `-n` useless on a machine without them.
        if !cli.dry_run {
            ensure_ytdlp(cli, ytdlp)?;
        }
        let dir = cli.to.clone().unwrap_or_else(|| PathBuf::from("."));
        fs::create_dir_all(&dir).map_err(|source| Error::TempDir {
            path: dir.clone(),
            source,
        })?;
        // Same heal-once pattern as `--list-formats` above: `download`
        // classifies an outdated failure as `YtDlpFailed` (other
        // failures keep the generic `YtDlpDownloadFailed`).
        return match ytdlp.download(target, spec, &dir, cli.dry_run) {
            Ok(()) => Ok(None),
            Err(Error::YtDlpFailed { detail }) if crate::ytdlp::is_outdated(&detail) => {
                if heal_outdated(cli, ytdlp, &detail)? {
                    ytdlp.download(target, spec, &dir, cli.dry_run)
                } else {
                    Err(Error::YtDlpFailed { detail })
                }
            }
            .map(|()| None),
            Err(error) => Err(error),
        };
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
                return pipe(cli, player, ytdlp, spec, target, start_secs);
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

fn decide(cli: &Cli, ytdlp: &mut YtDlp, spec: &FormatSpec, target: &str) -> Result<Source> {
    // An explicit --pipe on a URL target wins over the direct-media
    // shortcut below: the user asked for the stream to be piped
    // through yt-dlp (and `--continue --pipe` catalog hits resolve to
    // direct archive URLs, which would otherwise bypass pipe mode —
    // and its resume/capture plumbing — entirely).
    if cli.pipe && !cli.no_ytdlp && is_url(target) && !is_existing_path(target) {
        ensure_ytdlp(cli, ytdlp)?;
        return Ok(Source::Merge);
    }

    let skip_ytdlp = is_existing_path(target)
        || !is_url(target)
        || cli.no_ytdlp
        || is_direct_media(target)
        || is_local_host(target);

    if skip_ytdlp {
        return Ok(Source::Direct(target.to_string()));
    }

    ensure_ytdlp(cli, ytdlp)?;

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
    ytdlp: &mut YtDlp,
    spec: &FormatSpec,
    target: &str,
    start_secs: Option<u64>,
) -> Result<Option<u64>> {
    let dir = temp_dir();
    fs::create_dir_all(&dir).map_err(|source| Error::TempDir {
        path: dir.clone(),
        source,
    })?;

    // Outdated-extractor heal: when yt-dlp reports its extractor is
    // outdated, force-provision the pinned managed copy, swap it in,
    // and retry the fetch exactly once (see `heal_outdated`, shared
    // with the --download/--list-formats/--pipe paths). Probe failures
    // already fall back to this path.
    let fetched = match ytdlp.fetch(target, spec, &dir) {
        Ok(path) => Ok(path),
        Err(Error::YtDlpFailed { detail }) if crate::ytdlp::is_outdated(&detail) => {
            if heal_outdated(cli, ytdlp, &detail)? {
                ytdlp.fetch(target, spec, &dir)
            } else {
                Err(Error::YtDlpFailed { detail })
            }
        }
        Err(error) => Err(error),
    };
    let media = fetched?;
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

/// Stream `target` through yt-dlp into the player's stdin (`--pipe`),
/// resuming at `start_secs` when given and returning the captured
/// final position when one is available.
///
/// Capture uses each player's own channel, exactly as in direct
/// playback: for an mpv-like player a real (non-dry) run passes
/// `--input-ipc-server=<default socket>` to the consumer and a
/// [`PositionWatcher`] observes `time-pos` while it plays; for a
/// vlc-like player it passes the oldrc RC arguments
/// (`--extraintf oldrc --rc-fake-tty --rc-unix=<default socket>`,
/// Unix only) and the watcher polls `get_time` about once a second.
/// The capture arguments are also included in the printed command
/// for a dry run (harmless and informative: it shows what a real run
/// would do), but no watcher is started there. Other players get the
/// resume argument only and report `None`.
///
/// Outdated-extractor heal: the producer's stderr is captured
/// (capped, see [`pipe_attempt`]) instead of inherited so a stale
/// yt-dlp can be detected. When the consumer (player) succeeded but
/// the producer failed with an outdated-extractor marker and healing
/// is allowed (bare-default or managed bin, never dry-run — dry runs
/// return above), the pinned managed copy is force-provisioned, the
/// bin swapped, and the whole pipe retried exactly once; the failed
/// attempt's stderr is suppressed in that case. Otherwise the
/// captured stderr is replayed to our stderr (preserving the old
/// inherited-stderr visibility) and the existing outcome semantics
/// hold: a consumer success is `Ok` even if the producer then failed
/// (e.g. SIGPIPE when the user quits early), and a consumer failure
/// is the player error (the outdated marker is only debug-logged).
///
/// VLC capture (above) is live-verified on this host's VLC 3.0.24:
/// `--rc-unix=<path>` (not `--rc-host`, which is oldrc's TCP
/// `host:port` input and creates no socket) plus `--rc-fake-tty`
/// — required because stdin is not a TTY here, above all in pipe
/// mode where stdin *is* the media stream — makes `get_time` over
/// the socket answer with plain integer seconds in both direct and
/// pipe playback. It remains best-effort by design: polling-only,
/// tied to the VLC 3 `oldrc` interface (gone in VLC 4), so any
/// failure simply reports no position rather than guessing one
/// from the wall clock. See `capture_args` in `player.rs`.
fn pipe(
    cli: &Cli,
    player: &Player,
    ytdlp: &mut YtDlp,
    spec: &FormatSpec,
    target: &str,
    start_secs: Option<u64>,
) -> Result<Option<u64>> {
    if cli.dry_run {
        let producer = ytdlp.stream_command(target, spec);
        // Capturable consumers get the capture socket argument even
        // in dry-run prints (see above); the watcher itself only
        // starts on a real run.
        let ipc_socket = (player.is_mpv() || player.is_vlc()).then(Player::default_ipc_socket_path);
        let consumer = player.build_stdin_from(
            &cli.player_args,
            cli.audio,
            start_secs,
            ipc_socket.as_deref(),
        );
        println!("{} | {}", describe(&producer), describe(&consumer));
        return Ok(None);
    }

    let attempt = pipe_attempt(cli, player, ytdlp, spec, target, start_secs);

    // Heal-and-retry-once (see the doc above): only a consumer success
    // whose producer failed outdated retries; the failed attempt's
    // stderr is suppressed then, and the retry's own stderr is replayed.
    if attempt.result.is_ok() && attempt.producer_failed {
        let detail = String::from_utf8_lossy(&attempt.stderr).into_owned();
        if heal_outdated(cli, ytdlp, &detail)? {
            debug!("retrying --pipe once with a freshly provisioned yt-dlp");
            let retry = pipe_attempt(cli, player, ytdlp, spec, target, start_secs);
            replay_pipe_stderr(&retry.stderr);
            return retry.result;
        }
    }

    if attempt.result.is_err()
        && crate::ytdlp::is_outdated(&String::from_utf8_lossy(&attempt.stderr))
    {
        // Consumer failure wins (unchanged): the marker is logged only.
        debug!("yt-dlp stream failed outdated after the player failed; not retrying");
    }
    replay_pipe_stderr(&attempt.stderr);
    attempt.result
}

/// Outcome of one `--pipe` attempt: the consumer's result, whether the
/// producer exited non-successfully, and its captured stderr (capped).
struct PipeAttempt {
    result: Result<Option<u64>>,
    producer_failed: bool,
    stderr: Vec<u8>,
}

/// Replay a pipe attempt's captured producer stderr verbatim (lossy).
fn replay_pipe_stderr(stderr: &[u8]) {
    if !stderr.is_empty() {
        eprint!("{}", String::from_utf8_lossy(stderr));
    }
}

/// One non-dry-run `--pipe` attempt (see [`pipe`]'s doc for the retry
/// wrapper). The producer's stderr is piped and drained by a reader
/// thread that keeps at most ~64 KiB (discarding the rest while still
/// draining, so the producer never blocks on a full pipe) and ends at
/// EOF when the producer exits; the thread is joined on every path
/// after the producer is waited for, so it can neither leak nor hang
/// the return. Only the first ~64 KiB is kept for replay/outdated
/// detection — enough for yt-dlp's warning/error lines, which precede
/// any bulk progress spam.
#[allow(
    clippy::too_many_lines,
    reason = "single producer/consumer attempt: spawn, stderr drain, watcher and cleanup must stay sequenced together"
)]
fn pipe_attempt(
    cli: &Cli,
    player: &Player,
    ytdlp: &YtDlp,
    spec: &FormatSpec,
    target: &str,
    start_secs: Option<u64>,
) -> PipeAttempt {
    const STDERR_CAP: usize = 64 * 1024;

    let mut producer = ytdlp.stream_command(target, spec);
    let ipc_socket = (player.is_mpv() || player.is_vlc()).then(Player::default_ipc_socket_path);
    let mut consumer = player.build_stdin_from(
        &cli.player_args,
        cli.audio,
        start_secs,
        ipc_socket.as_deref(),
    );

    let mut child = match producer
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            return PipeAttempt {
                result: Err(error.into()),
                producer_failed: false,
                stderr: Vec::new(),
            };
        }
    };
    let stderr_thread = child.stderr.take().map(|mut pipe| {
        std::thread::spawn(move || {
            let mut captured: Vec<u8> = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                match pipe.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(read) => {
                        let keep = read.min(STDERR_CAP.saturating_sub(captured.len()));
                        captured.extend_from_slice(&chunk[..keep]);
                    }
                }
            }
            captured
        })
    });
    let join_stderr = |thread: Option<std::thread::JoinHandle<Vec<u8>>>| -> Vec<u8> {
        thread
            .and_then(|handle| handle.join().ok())
            .unwrap_or_default()
    };

    let Some(stream) = child.stdout.take() else {
        let producer_failed = child.wait().is_ok_and(|status| !status.success());
        return PipeAttempt {
            result: Err(Error::YtDlpStreamCapture),
            producer_failed,
            stderr: join_stderr(stderr_thread),
        };
    };

    // Start the watcher just before the consumer launches, so
    // spawn-failure paths above never leave a watcher thread behind.
    let watcher = ipc_socket
        .as_deref()
        .map(|path| PositionWatcher::start(player, path));

    consumer.stdin(Stdio::from(stream));
    let (result, producer_status) = match consumer.status() {
        Ok(status) => {
            let producer_status = match child.wait() {
                Ok(producer) if producer.success() => Some(producer),
                Ok(producer) => {
                    // Logged only here: a player the user quits early also
                    // makes the producer fail (SIGPIPE), which must not turn
                    // into an error; `pipe` decides on heal/replay from it.
                    debug!(status = %producer, "yt-dlp stream ended after the player");
                    Some(producer)
                }
                Err(error) => {
                    debug!(%error, "could not wait for the yt-dlp stream");
                    None
                }
            };

            // Finish (stop + join) the watcher even on consumer failure, so
            // its thread never outlives this call; the position is discarded
            // when playback failed, mirroring `play_from`.
            let position = watcher.map(PositionWatcher::finish);
            if let Some(socket) = ipc_socket.as_deref() {
                let _ = fs::remove_file(socket);
            }

            let result = if status.success() {
                Ok(position.flatten())
            } else {
                Err(Error::PlayerFailed {
                    player: player.bin().to_string(),
                    status: status.to_string(),
                })
            };
            (result, producer_status)
        }
        Err(error) => {
            let _ = watcher.map(PositionWatcher::finish);
            if let Some(socket) = ipc_socket.as_deref() {
                let _ = fs::remove_file(socket);
            }
            let producer_status = child.wait().ok();
            (Err(error.into()), producer_status)
        }
    };

    PipeAttempt {
        result,
        producer_failed: producer_status.is_some_and(|status| !status.success()),
        stderr: join_stderr(stderr_thread),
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
        let mut ytdlp = YtDlp::new("definitely-not-installed", Vec::new());
        let spec = FormatSpec::default();

        let source = decide(
            &cli("https://cdn.example.com/a.mp4"),
            &mut ytdlp,
            &spec,
            "https://cdn.example.com/a.mp4",
        )
        .unwrap();
        assert!(matches!(source, Source::Direct(url) if url.ends_with("a.mp4")));

        let source = decide(
            &cli("./some/local/file.mkv"),
            &mut ytdlp,
            &spec,
            "./some/local/file.mkv",
        )
        .unwrap();
        assert!(matches!(source, Source::Direct(_)));
    }

    #[test]
    fn web_pages_need_ytdlp() {
        // A non-default binary name: auto-heal must not provision over
        // an explicitly configured wrapper (see `should_provision`).
        let mut ytdlp = YtDlp::new("definitely-not-installed", Vec::new());
        let spec = FormatSpec::default();
        let error = decide(
            &cli("https://example.com/watch/1"),
            &mut ytdlp,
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

    #[test]
    fn list_line_appends_episode_title_only_when_resolved() {
        use crate::search::HitSource;
        let hit = |title: &str, season: Option<u32>, episode: Option<u32>| Hit {
            title: title.to_string(),
            year: None,
            downloads: 0,
            seeds: 42,
            quality: Some(1080),
            season,
            episode,
            episode_end: None,
            is_pack: false,
            source: HitSource::Archive {
                identifier: "x".to_string(),
            },
        };
        let episode_hit = hit("Breaking Bad S01E02 1080p WEBRip", Some(1), Some(2));
        // Resolved: title suffix after the unchanged description.
        assert_eq!(
            list_line(1, &episode_hit, Some("Cat's in the Bag…")),
            " 1. Breaking Bad S01E02 1080p WEBRip — \"Cat's in the Bag…\""
        );
        // Unresolved episode hit and movie hit: exact plain format.
        assert_eq!(
            list_line(1, &episode_hit, None),
            " 1. Breaking Bad S01E02 1080p WEBRip"
        );
        let movie = hit("Sintel (2010)", None, None);
        assert_eq!(list_line(2, &movie, None), " 2. Sintel (2010)");
        // TVMaze lookups key on the clean series title.
        assert_eq!(clean_title_from_hit(&episode_hit), "Breaking Bad");
        assert_eq!(clean_title_from_hit(&movie), "Sintel");
    }

    #[test]
    fn heal_decision_requires_outdated_and_a_healable_bin() {
        // Non-outdated detail: never heal, whatever the bin.
        let bare = YtDlp::new("yt-dlp", Vec::new());
        assert!(!should_heal_outdated(
            &cli("https://example.com/watch/1"),
            &bare,
            "ERROR: HTTP Error 403"
        ));
        // Dry-run never heals (the caller in `play_inner` also prints
        // rather than runs, but the decision itself must hold).
        let mut dry = cli("https://example.com/watch/1");
        dry.dry_run = true;
        assert!(!should_heal_outdated(
            &dry,
            &bare,
            "WARNING: You are using an outdated version of yt-dlp"
        ));
        // An explicit custom binary is the user's choice, never replaced.
        let custom = YtDlp::new("/opt/custom/yt-dlp", Vec::new());
        assert!(!should_heal_outdated(
            &cli("https://example.com/watch/1"),
            &custom,
            "WARNING: You are using an outdated version of yt-dlp"
        ));
    }

    #[test]
    fn temp_dir_is_per_process() {
        let dir = temp_dir();
        assert!(dir
            .to_string_lossy()
            .contains(&std::process::id().to_string()));
    }
}
