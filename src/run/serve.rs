//! `--serve` modes: magnet serving, direct/merged serving, and the
//! two-line extension protocol.

use std::fs;

use tracing::{debug, info};

use super::find;
use super::moderation::hit_moderation_detail;
use super::moderation::log_chosen_source;
use super::playback::Source;
use super::playback::decide;
use super::playback::fetch_merged;
use super::temp::create_temp_dir;
use super::temp::temp_dir;
use crate::cli::{Cli, FindArgs};
use crate::engine::SearchContext;
use crate::error::{Error, Result};
use crate::media::{FormatSpec, is_magnet};
use crate::player::{Audio, BuildOptions, Player};
use crate::search::{self, Hit};
use crate::util::describe;
use crate::ytdlp::YtDlp;

/// Play a magnet link through the embedded torrent engine, behind the
/// fail-closed VPN gate. Dry-run prints what would happen without
/// touching the network or requiring a VPN (or a parseable magnet).
/// Inputs for [`magnet`], bundled so the magnet-play entry point stays
/// within the argument budget: CLI/player wiring, target, episode and
/// subtitle choices, and optional resume position.
pub(super) struct MagnetRequest<'a> {
    /// Parsed CLI options.
    pub(super) cli: &'a Cli,
    /// Selected player wrapper.
    pub(super) player: &'a Player,
    /// Magnet URI.
    pub(super) target: &'a str,
    /// Requested season, if any.
    pub(super) season: Option<u32>,
    /// Requested episode, if any.
    pub(super) episode: Option<u32>,
    /// Torrent-file hint, if any.
    pub(super) file_hint: Option<&'a str>,
    /// Requested subtitle language, if any.
    pub(super) sub_lang: Option<&'a str>,
    /// Requested subtitle pick, if any.
    pub(super) sub_pick: Option<usize>,
    /// Resume position in seconds, if any.
    pub(super) start_secs: Option<u64>,
}

pub(super) fn magnet(request: &MagnetRequest<'_>) -> Result<crate::embedded::EmbeddedOutcome> {
    let cli = request.cli;
    let player = request.player;
    let target = request.target;
    let season = request.season;
    let episode = request.episode;
    let file_hint = request.file_hint;
    let sub_lang = request.sub_lang;
    let sub_pick = request.sub_pick;
    let start_secs = request.start_secs;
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
        let sub_pick_suffix = match sub_pick {
            Some(0) => " no subtitles".to_string(),
            Some(n) => format!(" subtitle #{n}"),
            None => String::new(),
        };
        println!(
            "embedded torrent (librqbit): magnet \"{name}\"{hint_suffix}{sub_suffix}{sub_pick_suffix}"
        );
        let url = format!("http://127.0.0.1:0/{file}");
        println!(
            "{}",
            describe(&player.build_from(BuildOptions {
                target: &url,
                extra: &cli.player_args,
                audio: if cli.audio {
                    Audio::Only
                } else {
                    Audio::WithVideo
                },
                subtitle: None,
                start_secs,
                ipc_socket: None,
            }))
        );
        return Ok(crate::embedded::EmbeddedOutcome {
            position_secs: None,
            subtitle_pref: None,
        });
    }

    let parsed = crate::embedded::parse_magnet(target)?;
    crate::embedded::ensure_vpn(
        cli.vpn_iface.as_deref(),
        if cli.allow_no_vpn {
            crate::embedded::VpnPolicy::AllowAbsent
        } else {
            crate::embedded::VpnPolicy::Required
        },
    )?;
    crate::embedded::play_magnet(
        player,
        target,
        &parsed.infohash,
        &crate::embedded::MagnetPlayOptions {
            player_args: &cli.player_args,
            audio: if cli.audio {
                Audio::Only
            } else {
                Audio::WithVideo
            },
            season,
            episode,
            file_hint,
            sub_lang,
            sub_pick,
            keep: cli.keep,
            start_secs,
            initial_peers: None,
            disable_dht: false,
            vpn_iface: cli.vpn_iface.as_deref(),
            vpn_policy: if cli.allow_no_vpn {
                crate::embedded::VpnPolicy::AllowAbsent
            } else {
                crate::embedded::VpnPolicy::Required
            },
        },
    )
}

/// The two stdout lines of the serve protocol (consumed by external
/// players such as the VLC Lua extension): line 1 is the playable URL
/// (or, for a merged stream, the local file path), line 2 is
/// `PID <pid>` of this process — the pid to SIGTERM for cleanup.
/// Nothing else is ever written to stdout in serve mode, and the
/// lines are printed only once the URL is actually live, so a reader
/// never receives a dead URL.
fn serve_lines(target: &str, pid: u32) -> String {
    format!("{target}\nPID {pid}\n")
}

/// Print [`serve_lines`] for this process and flush, so a reader on a
/// pipe (`io.popen` in the extension) sees them immediately.
///
/// # Errors
///
/// [`Error::Io`] when writing/flushing stdout fails.
fn print_serve_lines(target: &str) -> Result<()> {
    use std::io::Write as _;

    let mut stdout = std::io::stdout().lock();
    stdout
        .write_all(serve_lines(target, std::process::id()).as_bytes())
        .map_err(Error::Io)?;
    stdout.flush().map_err(Error::Io)
}

/// Blocking SIGTERM/SIGINT wait for serve modes, via signal-hook's
/// iterator API (a blocking read on a self-pipe). This runs on the
/// caller's ordinary thread — never `block_on` — so the embedded
/// engine's multi-threaded runtime (whose workers are independent of
/// this thread) is unaffected while we wait. Registered before the
/// serve attempt starts, so a signal arriving during setup is queued
/// by the pipe and honoured as soon as the wait begins instead of
/// killing the process without cleanup.
///
/// Windows: signal-hook's `iterator` module is Unix-only
/// (`#[cfg(all(not(windows), feature = "iterator"))]`), so the
/// Windows variant instead registers the same signals via
/// `signal_hook::flag` into a shared `AtomicBool` and `wait()`
/// polls that flag. The flag is still set during setup, so a signal
/// arriving early is honoured as soon as the wait begins; the only
/// trade-off is up to one poll interval of shutdown latency.
struct SignalWait {
    #[cfg(not(windows))]
    signals: signal_hook::iterator::Signals,
    #[cfg(windows)]
    terminated: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(not(windows))]
impl SignalWait {
    fn new() -> Result<Self> {
        signal_hook::iterator::Signals::new([
            signal_hook::consts::SIGTERM,
            signal_hook::consts::SIGINT,
        ])
        .map(|signals| Self { signals })
        .map_err(Error::Io)
    }

    fn wait(&mut self) {
        // `forever()` blocks until the next registered signal arrives.
        if let Some(_signal) = self.signals.forever().next() {}
    }
}

#[cfg(windows)]
impl SignalWait {
    fn new() -> Result<Self> {
        use std::sync::Arc;
        use std::sync::atomic::AtomicBool;

        let terminated = Arc::new(AtomicBool::new(false));
        signal_hook::flag::register(signal_hook::consts::SIGTERM, Arc::clone(&terminated))
            .map_err(Error::Io)?;
        signal_hook::flag::register(signal_hook::consts::SIGINT, Arc::clone(&terminated))
            .map_err(Error::Io)?;
        Ok(Self { terminated })
    }

    fn wait(&mut self) {
        use std::sync::atomic::Ordering;
        use std::time::Duration;

        // Poll the flag the signal handlers set; a short sleep
        // between loads keeps this off the CPU while still
        // honouring a signal promptly.
        while !self.terminated.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Flags that cannot be combined with a serve mode. Choices (all
/// [`Error::MagnetFlagsUnsupported`], the existing usage variant):
/// `--download`/`--print-url`/`--list-formats`/`--pipe` contradict
/// "serve a live URL instead"; `find --list`/`--json` contradict
/// "resolve one pick". `--audio`/`--player` are simply ignored in
/// serve mode (no player launches), as are `--sub-lang`/`--sub-pick`
/// for magnets (no subtitle is downloaded without a player).
///
/// # Errors
///
/// [`Error::MagnetFlagsUnsupported`] on any conflict above.
fn ensure_serve_supported(cli: &Cli, find_args: Option<&FindArgs>) -> Result<()> {
    let listing = find_args.is_some_and(|args| args.list || args.json);
    if cli.download || cli.print_url || cli.list_formats || cli.pipe || listing {
        return Err(Error::MagnetFlagsUnsupported);
    }
    Ok(())
}

/// Serve a magnet (`playr --serve <magnet>` and the magnet arm of
/// serve-find): same parsing and fail-closed VPN gate as [`magnet`],
/// then start the embedded range server *without* launching a player
/// or downloading subtitles, print the URL + PID lines, block until
/// SIGTERM/SIGINT, and run the session cleanup (directory purge
/// unless --keep). Dry-run prints the would-be serve plan and exits
/// without touching the network or requiring a VPN (mirroring the
/// magnet play dry-run), including the hint/subtitle-choice suffixes
/// for parity — subtitles themselves are skipped in real serve mode.
/// Inputs for [`serve_magnet_run`] and [`serve_magnet`], bundled so
/// the serve-magnet helpers stay within the argument budget.
pub(super) struct ServeMagnetRequest<'a> {
    /// Parsed CLI options.
    pub(super) cli: &'a Cli,
    /// Magnet URI.
    pub(super) target: &'a str,
    /// Requested season, if any.
    pub(super) season: Option<u32>,
    /// Requested episode, if any.
    pub(super) episode: Option<u32>,
    /// Torrent-file hint, if any.
    pub(super) file_hint: Option<&'a str>,
    /// Requested subtitle language, if any.
    pub(super) sub_lang: Option<&'a str>,
    /// Requested subtitle pick, if any.
    pub(super) sub_pick: Option<usize>,
}

fn serve_magnet_run(request: &ServeMagnetRequest<'_>, signals: &mut SignalWait) -> Result<()> {
    let cli = request.cli;
    let target = request.target;
    let season = request.season;
    let episode = request.episode;
    let file_hint = request.file_hint;
    let sub_lang = request.sub_lang;
    let sub_pick = request.sub_pick;
    ensure_serve_supported(cli, None)?;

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
        let sub_pick_suffix = match sub_pick {
            Some(0) => " no subtitles".to_string(),
            Some(n) => format!(" subtitle #{n}"),
            None => String::new(),
        };
        println!(
            "embedded torrent (librqbit): magnet \"{name}\"{hint_suffix}{sub_suffix}{sub_pick_suffix} (serve mode: subtitle download skipped)"
        );
        println!("serve http://127.0.0.1:0/{file} and wait for SIGTERM/SIGINT");
        return Ok(());
    }

    let parsed = crate::embedded::parse_magnet(target)?;
    crate::embedded::ensure_vpn(
        cli.vpn_iface.as_deref(),
        if cli.allow_no_vpn {
            crate::embedded::VpnPolicy::AllowAbsent
        } else {
            crate::embedded::VpnPolicy::Required
        },
    )?;
    let served = crate::embedded::serve_magnet(
        target,
        &parsed.infohash,
        &crate::embedded::MagnetServeOptions {
            season,
            episode,
            file_hint,
            keep: cli.keep,
            vpn_iface: cli.vpn_iface.as_deref(),
            vpn_policy: if cli.allow_no_vpn {
                crate::embedded::VpnPolicy::AllowAbsent
            } else {
                crate::embedded::VpnPolicy::Required
            },
        },
    )?;
    // The server is live before anything reaches stdout: a caller
    // (serve-find) that gets an error above never printed a URL, so
    // it can fall through to the next match.
    print_serve_lines(served.url())?;
    signals.wait();
    served.close();
    Ok(())
}

/// Serve resolution for `--serve-find` (and global `--serve` with
/// `find`): search exactly like [`find_with_episode`], then serve the
/// picked match instead of playing it. Dead-copy fall-through mirrors
/// the play pipeline and happens *before* any URL reaches stdout —
/// [`serve_magnet_run`] prints only once its server is live, and a
/// failed merged fetch prints nothing — so the extension never
/// receives a dead URL. Direct/archive hits print URL + PID and exit
/// immediately (nothing is served); merged-needed web hits download
/// to a temp file, print its path + PID, and block until signal;
/// magnet/page hits serve via the embedded engine (see
/// [`serve_magnet_run`], subtitle download skipped). Usage errors
/// (conflicting flags, VPN down) are fatal, never fall-through.
/// Inputs for [`serve_find_with_episode`], bundled so the shared
/// serve-find pipeline stays within the argument budget.
pub(super) struct ServeFindJob<'a> {
    /// Parsed CLI options.
    pub(super) cli: &'a Cli,
    /// Configured yt-dlp wrapper.
    pub(super) ytdlp: &'a YtDlp,
    /// Format selector spec.
    pub(super) spec: &'a FormatSpec,
    /// Find subcommand arguments.
    pub(super) args: &'a FindArgs,
    /// Original display/error query text.
    pub(super) query: &'a str,
    /// Query text sent to the engines.
    pub(super) search_query: &'a str,
    /// Requested season, if any.
    pub(super) season: Option<u32>,
    /// Requested episode, if any.
    pub(super) episode: Option<u32>,
}

pub(super) fn serve_find_with_episode(job: &ServeFindJob<'_>) -> Result<()> {
    let cli = job.cli;
    let ytdlp = job.ytdlp;
    let spec = job.spec;
    let args = job.args;
    let query = job.query;
    let search_query = job.search_query;
    let season = job.season;
    let episode = job.episode;
    ensure_serve_supported(cli, Some(args))?;

    // Own a clone so auto-heal can swap in a provisioned yt-dlp, as in
    // the play pipeline.
    let mut ytdlp = ytdlp.clone();
    let context = SearchContext {
        quality: cli.quality,
        limit: find::SEARCH_LIMIT,
        season,
        episode,
        allow_adult: crate::moderation::effective_allow_adult(cli.allow_adult),
    };
    let hits = find::search_hits(
        cli,
        &context,
        &find::CatalogQuery {
            query,
            search_query,
            season,
            episode,
        },
    )?;

    let start = find::pick_index(&hits, args.pick)?;
    // Registered before the first serve attempt: SIGTERM during a
    // (possibly long) metadata wait is queued, not lost.
    let mut signals = SignalWait::new()?;
    let allow_adult = crate::moderation::effective_allow_adult(cli.allow_adult);
    let mut last_error: Option<Error> = None;
    let catalog = ServeFind {
        cli,
        spec,
        season,
        episode,
        allow_adult,
    };
    for hit in &hits[start..] {
        match catalog.try_hit(&mut ytdlp, hit, &mut signals) {
            ServeAttempt::Served => return Ok(()),
            ServeAttempt::Fatal(error) => return Err(error),
            ServeAttempt::Failed(error) => last_error = Some(error),
        }
    }

    // Archive fallback, mirroring the play pipeline: when every
    // torrent copy failed, serve the Archive's best copy.
    match serve_archive_fallback(
        &mut ytdlp,
        &ArchiveServeInputs {
            cli,
            spec,
            context: &context,
            search_query,
            allow_adult,
        },
        &mut signals,
    )? {
        ArchiveServe::Attempted(result) => return result,
        ArchiveServe::Skipped(Some(error)) => last_error = Some(error),
        ArchiveServe::Skipped(None) => {}
    }

    Err(last_error.unwrap_or_else(|| Error::NoMatch(query.to_string())))
}

/// Result of trying one serve-find candidate.
enum ServeAttempt {
    /// The candidate was served; stop searching.
    Served,
    /// This candidate failed; try the next one carrying this error.
    Failed(Error),
    /// A usage error (e.g. VPN down) must abort immediately.
    Fatal(Error),
}

/// Shared serve-find inputs for each candidate attempt.
struct ServeFind<'a> {
    cli: &'a Cli,
    spec: &'a FormatSpec,
    season: Option<u32>,
    episode: Option<u32>,
    allow_adult: bool,
}

impl ServeFind<'_> {
    /// Try one chosen catalog hit, preserving the serve fall-through
    /// and fatal-usage rules.
    fn try_hit(&self, ytdlp: &mut YtDlp, hit: &Hit, signals: &mut SignalWait) -> ServeAttempt {
        let cli = self.cli;
        let source = match search::best_source(hit, cli.quality) {
            Ok(source) => source,
            Err(error) => {
                eprintln!("playr: skipping \"{}\": {error}", hit.describe());
                return ServeAttempt::Failed(error);
            }
        };
        // Same chosen-hit gate as the play pipeline: blocked copies
        // fall through to the next match before any URL is printed.
        if let Some(detail) = hit_moderation_detail(self.allow_adult, hit, &source.url) {
            eprintln!(
                "playr: skipping \"{}\": blocked by adult-content filter: {detail}",
                hit.describe()
            );
            return ServeAttempt::Failed(Error::ModerationBlocked { detail });
        }
        log_chosen_source(hit, &source);
        info!(title = %source.title, magnet = is_magnet(&source.url), "catalog match (serve)");

        let result = if is_magnet(&source.url) {
            serve_magnet_run(
                &ServeMagnetRequest {
                    cli,
                    target: &source.url,
                    season: self.season,
                    episode: self.episode,
                    file_hint: cli.torrent_file.as_deref(),
                    sub_lang: cli.sub_lang.as_deref(),
                    sub_pick: cli.sub_pick,
                },
                signals,
            )
        } else {
            serve_direct_run_with_signals(cli, ytdlp, self.spec, &source.url, signals)
        };
        match result {
            Ok(()) => ServeAttempt::Served,
            Err(error) if error.is_usage() => ServeAttempt::Fatal(error),
            Err(error) => {
                eprintln!("playr: that copy failed ({error}); trying the next match");
                ServeAttempt::Failed(error)
            }
        }
    }
}

/// Outcome of the Archive fallback in serve-find.
enum ArchiveServe {
    /// The Archive copy was attempted; propagate its result.
    Attempted(Result<()>),
    /// Nothing was served; an optional skip error replaces the last error.
    Skipped(Option<Error>),
}

/// Inputs for [`serve_archive_fallback`], bundled so the fallback
/// helper stays within the argument budget.
pub(super) struct ArchiveServeInputs<'a> {
    /// Parsed CLI options.
    pub(super) cli: &'a Cli,
    /// Format selector spec.
    pub(super) spec: &'a FormatSpec,
    /// Search context for the archive query.
    pub(super) context: &'a SearchContext,
    /// Query text sent to the archive engine.
    pub(super) search_query: &'a str,
    /// Admin-gated adult-filter allowance.
    pub(super) allow_adult: bool,
}

/// Serve the Archive's best copy after every torrent copy failed,
/// preserving the play pipeline's fall-through rules.
fn serve_archive_fallback(
    ytdlp: &mut YtDlp,
    inputs: &ArchiveServeInputs<'_>,
    signals: &mut SignalWait,
) -> Result<ArchiveServe> {
    let cli = inputs.cli;
    let spec = inputs.spec;
    let context = inputs.context;
    let search_query = inputs.search_query;
    let allow_adult = inputs.allow_adult;
    if cli.no_torrent {
        return Ok(ArchiveServe::Skipped(None));
    }
    let archive_hits = match crate::engine::search_archive(context, search_query) {
        Ok(hits) => hits,
        Err(error) => {
            debug!(%error, "archive fallback search failed; reporting last torrent error");
            Vec::new()
        }
    };
    let Some(hit) = archive_hits.first() else {
        return Ok(ArchiveServe::Skipped(None));
    };
    let source = search::best_source(hit, cli.quality)?;
    if let Some(detail) = hit_moderation_detail(allow_adult, hit, &source.url) {
        eprintln!(
            "playr: skipping \"{}\": blocked by adult-content filter: {detail}",
            hit.describe()
        );
        return Ok(ArchiveServe::Skipped(Some(Error::ModerationBlocked {
            detail,
        })));
    }
    log_chosen_source(hit, &source);
    info!(title = %source.title, magnet = is_magnet(&source.url), "catalog match (serve)");
    Ok(ArchiveServe::Attempted(serve_direct_run_with_signals(
        cli,
        ytdlp,
        spec,
        &source.url,
        signals,
    )))
}

/// Serve one magnet target, registering the signal wait before the
/// serve attempt starts.
pub(super) fn serve_magnet(request: &ServeMagnetRequest<'_>) -> Result<()> {
    let mut signals = SignalWait::new()?;
    serve_magnet_run(request, &mut signals)
}

/// Serve a non-magnet target (`playr --serve <direct-or-web>` and
/// the direct/archive arm of serve-find): resolve exactly like the
/// play path's [`decide`] (direct media/local files skip yt-dlp; a
/// web page may probe to a direct URL or fall back to merging), then
/// print the URL + PID lines and exit immediately for a direct
/// source, or fetch the merged temp file, print its path + PID,
/// block until SIGTERM/SIGINT, and remove the temp dir (unless
/// --keep) for a merge source. No player is launched (or even
/// required) in either case. Dry-run prints what would be served
/// and exits without fetching or waiting.
pub(super) fn serve_direct_run(
    cli: &Cli,
    ytdlp: &YtDlp,
    spec: &FormatSpec,
    target: &str,
) -> Result<()> {
    let mut ytdlp = ytdlp.clone();
    let mut signals = SignalWait::new()?;
    serve_direct_run_with_signals(cli, &mut ytdlp, spec, target, &mut signals)
}

fn serve_direct_run_with_signals(
    cli: &Cli,
    ytdlp: &mut YtDlp,
    spec: &FormatSpec,
    target: &str,
    signals: &mut SignalWait,
) -> Result<()> {
    ensure_serve_supported(cli, None)?;

    if cli.dry_run {
        return match decide(cli, ytdlp, spec, target)? {
            Source::Direct(url) => {
                println!("serve {url} (nothing to serve; would print URL + PID and exit)");
                Ok(())
            }
            Source::Merge => {
                println!(
                    "serve merged download of {target} (would fetch to a temp file, print its path + PID, and wait for SIGTERM/SIGINT)"
                );
                Ok(())
            }
        };
    }

    match decide(cli, ytdlp, spec, target)? {
        Source::Direct(url) => print_serve_lines(&url),
        Source::Merge => {
            let dir = temp_dir();
            create_temp_dir(&dir)?;
            let media = fetch_merged(cli, ytdlp, spec, target, &dir)?;
            print_serve_lines(&media.to_string_lossy())?;
            signals.wait();
            if !cli.keep
                && let Err(error) = fs::remove_dir_all(&dir)
            {
                debug!(path = %dir.display(), %error, "could not remove temporary directory");
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::Command as CliCommand;

    #[test]
    fn serve_lines_are_url_then_pid() {
        // The extension's line protocol, byte for byte.
        assert_eq!(
            serve_lines("http://127.0.0.1:1234/a%20b.mkv", 4242),
            "http://127.0.0.1:1234/a%20b.mkv\nPID 4242\n"
        );
        assert_eq!(
            serve_lines("/tmp/playr-1/merged.mkv", 7),
            "/tmp/playr-1/merged.mkv\nPID 7\n"
        );
    }

    #[test]
    fn serve_conflicts_are_usage_errors() {
        use clap::Parser;

        // Plain --serve: supported.
        let plain = Cli::parse_from(["playr", "--serve", "https://cdn.example.com/a.mp4"]);
        assert!(ensure_serve_supported(&plain, None).is_ok());

        // Each contradicting global flag is a usage error.
        for extra in [
            ["--download"],
            ["--print-url"],
            ["--list-formats"],
            ["--pipe"],
        ] {
            let mut argv: Vec<&str> = vec!["playr", "--serve"];
            argv.extend(extra);
            argv.push("https://cdn.example.com/a.mp4");
            let cli = Cli::parse_from(argv);
            let error = ensure_serve_supported(&cli, None).expect_err("conflict must fail");
            assert!(error.is_usage(), "{extra:?} must be usage: {error:?}");
            assert!(matches!(error, Error::MagnetFlagsUnsupported));
        }

        // find --list/--json conflict with serve-find; a bare pick does not.
        let cli = Cli::parse_from(["playr", "find", "sintel", "--serve-find", "--pick", "2"]);
        let Some(CliCommand::Find(find_args)) = &cli.command else {
            panic!("expected the find subcommand");
        };
        assert!(ensure_serve_supported(&cli, Some(find_args)).is_ok());
        let listing = Cli::parse_from(["playr", "find", "sintel", "--serve-find", "--list"]);
        let Some(CliCommand::Find(list_args)) = &listing.command else {
            panic!("expected the find subcommand");
        };
        let error = ensure_serve_supported(&listing, Some(list_args)).expect_err("must fail");
        assert!(matches!(error, Error::MagnetFlagsUnsupported));
    }
}
