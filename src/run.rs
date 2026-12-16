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
use crate::media::{is_magnet, FormatSpec};
use crate::player::Player;
use crate::ytdlp::YtDlp;

mod doctor;
mod find;
mod history_cmd;
mod moderation;
mod pipe;
mod playback;
mod record;
mod serve;
mod setup;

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

    if !cli.no_search && playback::looks_like_title(target) {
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
                return playback::play(cli, &player, &ytdlp, &spec, &path_text);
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

    playback::play(cli, &player, &ytdlp, &spec, target)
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
