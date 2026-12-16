//! Orchestration: decide *what* to play, then hand it to the player.
//!
//! Catalog plays record watch history (with the mpv-captured resume
//! position when available). `--next` continues a series at its next
//! episode; `--continue` replays the latest title (movie or episode)
//! and the catalog pipeline resumes it at the position stored for
//! that exact title, when one was recorded.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use tracing::debug;

use crate::cli::{Cli, Command as CliCommand, FindArgs};
use crate::error::{Error, Result};
use crate::library;
use crate::media::{
    is_direct_media, is_existing_path, is_local_host, is_magnet, is_url, FormatSpec,
};
use crate::player::Player;
use crate::ytdlp::{Probe, YtDlp};

mod doctor;
mod find;
mod history_cmd;
mod moderation;
mod pipe;
mod record;
mod serve;
mod setup;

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
    // Setup/doctor/history/backup run before player parsing etc.: all are
    // diagnostics/inspection about the environment, not playback, so an
    // empty --player must not keep `doctor` from reporting (it is meant
    // to exit 0 always) or `history` from printing.
    match &cli.command {
        Some(CliCommand::Setup) => return setup::setup(cli),
        Some(CliCommand::Doctor(args)) => {
            doctor::doctor(cli, args);
            return Ok(());
        }
        Some(CliCommand::History(args)) => {
            history_cmd::history(args);
            return Ok(());
        }
        Some(CliCommand::Backup(args)) => return history_cmd::backup(args),
        _ => {}
    }

    // Strict playback gate for direct targets (file / URL / magnet,
    // including --serve, --download, --print-url and --pipe spellings
    // of those targets): runs before any player launch, yt-dlp
    // resolution, VPN check, or torrent traffic. Bare titles and the
    // find subcommand have no direct target here — the engine filter
    // already ran there and the find/serve loops gate each chosen hit
    // (see `hit_moderation_detail`); a library-matched local path is
    // gated at its call site below. `--allow-adult` only counts when
    // the admin env override is set (`effective_allow_adult`).
    if let Some(target) = cli.target.as_deref() {
        moderation::ensure_target_allowed(cli, target)?;
    }

    let player = Player::parse(&cli.player)?;
    let ytdlp = setup::build_ytdlp(cli);
    let spec = FormatSpec {
        audio: cli.audio,
        quality: cli.quality,
    };

    // Serve mode has no defined interaction with the history-driven
    // --next/--continue flows (the extension drives those by spawning
    // detached play flows itself): refuse rather than guess.
    if cli.serve && (cli.next || cli.continue_playback) {
        return Err(Error::MagnetFlagsUnsupported);
    }

    if cli.next {
        return record::continue_next(cli, &player, &ytdlp, &spec);
    }

    if cli.continue_playback {
        return record::continue_latest(cli, &player, &ytdlp, &spec);
    }

    if let Some(CliCommand::Find(args)) = &cli.command {
        return find::find(cli, &player, &ytdlp, &spec, args);
    }

    let target = cli.target.as_deref().ok_or(Error::NothingToPlay)?;

    if is_magnet(target) {
        if cli.serve {
            return serve::serve_magnet(
                cli,
                target,
                cli.season,
                cli.episode,
                cli.torrent_file.as_deref(),
                cli.sub_lang.as_deref(),
                cli.sub_pick,
            );
        }
        return serve::magnet(
            cli,
            &player,
            target,
            cli.season,
            cli.episode,
            cli.torrent_file.as_deref(),
            cli.sub_lang.as_deref(),
            cli.sub_pick,
            None,
        )
        .map(|_outcome| ());
    }

    if !cli.no_search && looks_like_title(target) {
        debug!(target, "not a URL or an existing file; searching by title");
        if !cli.no_library {
            let dirs = library::directories(&cli.library);
            if let Some(path) = library::search(&dirs, target) {
                eprintln!(
                    "playr: matched \"{}\" (library)",
                    setup::display_name(&path)
                );
                // A bare title skipped the early gate; the matched
                // local file must pass it before any play/serve.
                let path_text = path.to_string_lossy().into_owned();
                moderation::ensure_target_allowed(cli, &path_text)?;
                if cli.serve {
                    return serve::serve_direct_run(cli, &ytdlp, &spec, &path_text);
                }
                return play(cli, &player, &ytdlp, &spec, &path_text);
            }
        }

        let args = FindArgs {
            query: vec![target.to_string()],
            list: false,
            json: false,
            pick: None,
            serve_find: false,
        };
        return find::find(cli, &player, &ytdlp, &spec, &args);
    }

    if cli.serve {
        return serve::serve_direct_run(cli, &ytdlp, &spec, target);
    }

    play(cli, &player, &ytdlp, &spec, target)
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
pub(super) fn heal_outdated(cli: &Cli, ytdlp: &mut YtDlp, detail: &str) -> Result<bool> {
    if !setup::should_heal_outdated(cli, ytdlp, detail) {
        return Ok(false);
    }
    let path = crate::tools::provision_force(crate::tools::Tool::YtDlp)?;
    *ytdlp = ytdlp.with_bin(path.to_string_lossy().into_owned());
    Ok(true)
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
        // No resolved-target gate here, deliberately: a format listing
        // only prints yt-dlp's format table — it launches/plays
        // nothing and exposes no playable stream URL to consume.
        setup::ensure_ytdlp(cli, ytdlp)?;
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
            setup::ensure_ytdlp(cli, ytdlp)?;
        }
        // Best-effort pre-probe gate (see `gate_best_effort_probe`):
        // the download resolution runs inside yt-dlp and surfaces no
        // final URL/title to this layer, so probe first and hard-gate
        // an `Ok` result; a probe failure falls through to the real
        // download (and its heal-once/live-stderr handling) untouched.
        // Probe with the merge selector — the one download resolves
        // with. Dry-run downloads nothing, so it skips the (real,
        // network-touching) probe entirely.
        if !cli.dry_run {
            moderation::gate_best_effort_probe(
                cli,
                ytdlp.probe_with_selector(target, &spec.merge()),
            )?;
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
                    // The healed binary may resolve different URLs
                    // than the (failed) pre-probe saw: re-gate its
                    // merge-selector probe before downloading.
                    moderation::gate_best_effort_probe(
                        cli,
                        ytdlp.probe_with_selector(target, &spec.merge()),
                    )?;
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
                return pipe::pipe(cli, player, ytdlp, spec, target, start_secs);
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
        setup::ensure_ytdlp(cli, ytdlp)?;
        // Best-effort pre-probe gate (see `gate_best_effort_probe`):
        // the streaming producer surfaces no final URL to gate, and
        // probe-vs-producer TOCTOU remains an accepted residual.
        // Probe with the merge selector — the one the producer
        // streams — not the progressive-first probe selector.
        // Dry-run plays nothing, so it does not pay a real
        // extraction just to gate a printout.
        if !cli.dry_run {
            moderation::gate_best_effort_probe(
                cli,
                ytdlp.probe_with_selector(target, &spec.merge()),
            )?;
        }
        return Ok(Source::Merge);
    }

    let skip_ytdlp = is_existing_path(target)
        || !is_url(target)
        || cli.no_ytdlp
        || is_direct_media(target)
        || is_local_host(target);

    if skip_ytdlp {
        // The target reaches the player (or `--print-url`/serve)
        // verbatim; re-run the resolved gate on that spelling so this
        // central point covers the no-probe spellings too (direct
        // media, local host, `--no-ytdlp`, existing files).
        moderation::ensure_resolved_allowed(cli, target, None)?;
        return Ok(Source::Direct(target.to_string()));
    }

    setup::ensure_ytdlp(cli, ytdlp)?;

    // No second `--pipe` arm here: reaching this point with
    // `cli.pipe` set is impossible (the early pipe win above already
    // fired for every URL target that does not skip yt-dlp).

    match ytdlp.probe(target, spec) {
        // Resolutions that surface final URLs to this layer: gate
        // them before play/`--print-url`/serve can consume them (the
        // probe API carries no title). Merge URLs are gated too —
        // every probed URL, since any one of them can be the adult
        // stream. The merged fetch's unconstrained retry and its
        // heal retry are re-gated in `fetch_merged`; pipe/download
        // get a best-effort merge-selector pre-probe gate on their
        // own paths. Probe-vs-producer TOCTOU remains residual.
        Ok(Probe::Single(url)) => {
            moderation::ensure_resolved_allowed(cli, &url, None)?;
            Ok(Source::Direct(url))
        }
        Ok(Probe::Merge(urls)) => {
            moderation::ensure_resolved_urls_allowed(cli, &urls)?;
            Ok(Source::Merge)
        }
        Err(error @ Error::Unsupported { .. }) => Err(error),
        Err(error) => {
            debug!(%error, "no single URL; downloading and merging instead");
            Ok(Source::Merge)
        }
    }
}

/// Fetch (download + merge) `target` into `dir`, with the
/// outdated-extractor heal-once retry shared by the merged-play and
/// merged-serve paths.
///
/// # Errors
///
/// Propagates the fetch/heal errors from [`YtDlp::fetch`] /
/// [`heal_outdated`].
fn fetch_merged(
    cli: &Cli,
    ytdlp: &mut YtDlp,
    spec: &FormatSpec,
    target: &str,
    dir: &std::path::Path,
) -> Result<PathBuf> {
    // `decide()` gated the capped probe's URLs, but `fetch()` may
    // retry once at the unconstrained selector on a capped failure —
    // different URLs that were never gated. Pre-gate that selector
    // too (best-effort, like the pipe/download gates) whenever it
    // differs from the capped merge selector.
    if spec.merge() != spec.merge_unconstrained() {
        moderation::gate_best_effort_probe(
            cli,
            ytdlp.probe_with_selector(target, &spec.merge_unconstrained()),
        )?;
    }
    // Outdated-extractor heal: when yt-dlp reports its extractor is
    // outdated, force-provision the pinned managed copy, swap it in,
    // and retry the fetch exactly once (see `heal_outdated`, shared
    // with the --download/--list-formats/--pipe paths). Probe failures
    // already fall back to this path.
    match ytdlp.fetch(target, spec, dir) {
        Ok(path) => Ok(path),
        Err(Error::YtDlpFailed { detail }) if crate::ytdlp::is_outdated(&detail) => {
            if heal_outdated(cli, ytdlp, &detail)? {
                // The healed binary may resolve different URLs than
                // any probe before it saw: re-gate both selectors
                // before the retry fetch.
                moderation::gate_best_effort_probe(cli, ytdlp.probe(target, spec))?;
                if spec.merge() != spec.merge_unconstrained() {
                    moderation::gate_best_effort_probe(
                        cli,
                        ytdlp.probe_with_selector(target, &spec.merge_unconstrained()),
                    )?;
                }
                ytdlp.fetch(target, spec, dir)
            } else {
                Err(Error::YtDlpFailed { detail })
            }
        }
        Err(error) => Err(error),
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
    create_temp_dir(&dir)?;

    let media = fetch_merged(cli, ytdlp, spec, target, &dir)?;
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

/// Process-wide sequence for merged-download temp dirs: every call
/// claims the next value (mirrors `artwork_service::TEMP_COUNTER`), so
/// successive calls never share a leaf even within one clock tick.
static TEMP_DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Pure leaf-name construction behind [`temp_dir`]:
/// `playr-<pid>-<nanos>-<seq>`. The `playr-<pid>-` prefix shape is
/// preserved from the former `playr-<pid>` name (issue #17).
fn temp_leaf_name(pid: u32, nanos: u128, seq: usize) -> String {
    format!("playr-{pid}-{nanos}-{seq}")
}

/// Unpredictable merged-download temp dir (issue #17, audit §15):
/// `temp_dir()/playr-<pid>-<nanos>-<seq>`. The pid-only name was
/// predictable on a shared multi-user `/tmp`, letting another local
/// user pre-plant a symlink at the predicted path that `create_dir_all`
/// and the download writes would follow. Pid + `SystemTime` nanos +
/// [`TEMP_DIR_COUNTER`] mirrors the remux output naming
/// (`remux_service::remux_output_path`); callers keep their existing
/// `create_dir_all` + `remove_dir_all` (unless `--keep`) lifecycle.
fn temp_dir() -> PathBuf {
    let seq = TEMP_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    std::env::temp_dir().join(temp_leaf_name(std::process::id(), nanos, seq))
}

/// Create a [`temp_dir`] leaf and best-effort tighten it to `0700` on
/// Unix. `create_dir_all` cannot set the mode atomically, so the chmod
/// runs right after creation: with the unpredictable leaf name the
/// symlink pre-plant window this defends against is negligible (this
/// assumes a sticky-bit `/tmp` as usual, which stops other users
/// deleting/renaming our entries; the mode stops them reading inside).
///
/// # Errors
///
/// Propagates the `create_dir_all` failure as [`Error::TempDir`]; the
/// best-effort chmod failure is ignored.
fn create_temp_dir(dir: &std::path::Path) -> Result<()> {
    fs::create_dir_all(dir).map_err(|source| Error::TempDir {
        path: dir.to_path_buf(),
        source,
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    Ok(())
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

    /// Download-branch gate: a fake yt-dlp whose `-g` probe resolves
    /// to an adult URL must block before the download invocation runs;
    /// a benign probe falls through to the download. Unix-only (the
    /// fake is a shell script).
    #[cfg(unix)]
    #[test]
    fn download_branch_gates_adult_probe_before_downloading() {
        use std::os::unix::fs::PermissionsExt;

        let run_case = |probe_url: &str| -> Result<Option<u64>> {
            use clap::Parser;
            let dir = std::env::temp_dir().join(format!(
                "playr-dl-gate-{}-{}",
                std::process::id(),
                probe_url.contains("porn")
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("case dir");
            let bin = dir.join("fake-ytdlp");
            std::fs::write(
                &bin,
                format!(
                    "#!/bin/sh\n\
                     for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then echo '{probe_url}'; exit 0; fi; done\n\
                     echo 'downloaded-file.mp4'\n\
                     exit 0\n"
                ),
            )
            .expect("fake yt-dlp");
            let mut perms = std::fs::metadata(&bin)
                .expect("fake metadata")
                .permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&bin, perms).expect("chmod fake yt-dlp");

            let out = dir.join("out");
            let cli = Cli::parse_from([
                "playr",
                "--download",
                "--to",
                out.to_string_lossy().as_ref(),
                "https://example.com/watch/1",
            ]);
            let player = Player::parse("mpv").expect("player");
            let mut ytdlp = YtDlp::new(bin.to_string_lossy().into_owned(), Vec::new());
            let spec = FormatSpec::default();
            let result = play_inner(
                &cli,
                &player,
                &mut ytdlp,
                &spec,
                "https://example.com/watch/1",
                None,
            );
            let _ = std::fs::remove_dir_all(&dir);
            result
        };

        // Adult probed URL: blocked (exit 3) before download starts.
        let error = run_case("https://cdn.example.com/media/porn/clip.mp4")
            .expect_err("adult probe must block the download branch");
        assert!(
            matches!(error, Error::ModerationBlocked { .. }),
            "{error:?}"
        );
        assert_eq!(error.exit_code(), std::process::ExitCode::from(3));

        // Benign probed URL: falls through to the real download.
        run_case("https://cdn.example.com/films/Sintel.mp4")
            .expect("benign probe must fall through to download");
    }

    /// Call-site gate proof for `decide()`: a fake yt-dlp whose `-g`
    /// probe returns two URLs (merge) or one adult URL under `--pipe`
    /// must hard-fail in `decide()` itself, before any Source is
    /// returned. Unix-only (shell-script fake).
    #[cfg(unix)]
    #[test]
    fn decide_gates_merge_second_url_and_pipe_adult_probe() {
        use std::os::unix::fs::PermissionsExt;

        let run_case = |label: &str, pipe: bool, probe_lines: &str| -> Result<Source> {
            let dir = std::env::temp_dir()
                .join(format!("playr-decide-gate-{label}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("case dir");
            let bin = dir.join("fake-ytdlp");
            std::fs::write(
                &bin,
                format!(
                    "#!/bin/sh\n\
                     for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then printf '%s\\n' {probe_lines}; exit 0; fi; done\n\
                     exit 0\n"
                ),
            )
            .expect("fake yt-dlp");
            let mut perms = std::fs::metadata(&bin)
                .expect("fake metadata")
                .permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&bin, perms).expect("chmod fake yt-dlp");

            let mut cli = cli("https://example.com/watch/1");
            cli.pipe = pipe;
            let mut ytdlp = YtDlp::new(bin.to_string_lossy().into_owned(), Vec::new());
            let spec = FormatSpec::default();
            let result = decide(&cli, &mut ytdlp, &spec, "https://example.com/watch/1");
            let _ = std::fs::remove_dir_all(&dir);
            result
        };

        // Merge probe whose SECOND URL is adult: decide() blocks.
        let error = run_case(
            "merge-adult-second",
            false,
            "'https://cdn.example.com/films/Sintel-video.mp4' 'https://cdn.example.com/media/porn/audio.m4a'",
        )
        .expect_err("adult second merge URL must block in decide()");
        assert!(
            matches!(error, Error::ModerationBlocked { .. }),
            "{error:?}"
        );
        assert_eq!(error.exit_code(), std::process::ExitCode::from(3));

        // Benign merge probe falls through to a merge source.
        let source = run_case(
            "merge-benign",
            false,
            "'https://cdn.example.com/films/Sintel-video.mp4' 'https://cdn.example.com/films/Sintel-audio.m4a'",
        )
        .expect("benign merge probe must pass decide()");
        assert!(matches!(source, Source::Merge));

        // Pipe probe resolving to an adult URL: decide() blocks
        // before the streaming producer would ever spawn.
        let error = run_case(
            "pipe-adult",
            true,
            "'https://cdn.example.com/media/porn/clip.mp4'",
        )
        .expect_err("adult pipe probe must block in decide()");
        assert!(
            matches!(error, Error::ModerationBlocked { .. }),
            "{error:?}"
        );

        // Benign pipe probe falls through to a merge source.
        let source = run_case(
            "pipe-benign",
            true,
            "'https://cdn.example.com/films/Sintel-video.mp4' 'https://cdn.example.com/films/Sintel-audio.m4a'",
        )
        .expect("benign pipe probe must pass decide()");
        assert!(matches!(source, Source::Merge));
    }

    /// Dry-run downloads nothing, so it must not pay a real `-g`
    /// extraction (and must not block) even when the probe would
    /// resolve to an adult URL. Unix-only (shell-script fake).
    #[cfg(unix)]
    #[test]
    fn download_dry_run_skips_the_probe_gate() {
        use clap::Parser;
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("playr-dl-dryrun-gate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("case dir");
        let bin = dir.join("fake-ytdlp");
        std::fs::write(
            &bin,
            "#!/bin/sh\n\
             for a in \"$@\"; do if [ \"$a\" = \"-g\" ]; then echo 'https://cdn.example.com/media/porn/clip.mp4'; exit 0; fi; done\n\
             echo 'downloaded-file.mp4'\n\
             exit 0\n",
        )
        .expect("fake yt-dlp");
        let mut perms = std::fs::metadata(&bin)
            .expect("fake metadata")
            .permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&bin, perms).expect("chmod fake yt-dlp");

        let out = dir.join("out");
        let cli = Cli::parse_from([
            "playr",
            "--download",
            "--dry-run",
            "--to",
            out.to_string_lossy().as_ref(),
            "https://example.com/watch/1",
        ]);
        let player = Player::parse("mpv").expect("player");
        let mut ytdlp = YtDlp::new(bin.to_string_lossy().into_owned(), Vec::new());
        let spec = FormatSpec::default();
        let result = play_inner(
            &cli,
            &player,
            &mut ytdlp,
            &spec,
            "https://example.com/watch/1",
            None,
        );
        let _ = std::fs::remove_dir_all(&dir);
        result.expect("dry-run download must skip the probe gate");
    }

    #[test]
    fn temp_dir_is_per_process() {
        let dir = temp_dir();
        assert!(dir
            .to_string_lossy()
            .contains(&std::process::id().to_string()));
    }

    #[test]
    fn temp_dir_is_unique_per_call() {
        assert_ne!(temp_dir(), temp_dir());
    }

    #[test]
    fn temp_leaf_name_carries_pid_nanos_and_seq() {
        assert_eq!(temp_leaf_name(7, 42, 3), "playr-7-42-3");
        let leaf = temp_dir()
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        assert!(
            leaf.starts_with(&format!("playr-{}-", std::process::id())),
            "{leaf}"
        );
    }
}
