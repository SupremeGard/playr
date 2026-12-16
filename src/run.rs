//! Orchestration: decide *what* to play, then hand it to the player.
//!
//! Catalog plays record watch history (with the mpv-captured resume
//! position when available). `--next` continues a series at its next
//! episode; `--continue` replays the latest title (movie or episode)
//! and the catalog pipeline resumes it at the position stored for
//! that exact title, when one was recorded.

use tracing::debug;

use crate::cli::{Cli, Command as CliCommand, FindArgs};
use crate::error::{Error, Result};
use crate::library;
use crate::media::{FormatSpec, is_magnet};
use crate::player::Player;

mod doctor;
mod find;
mod history_cmd;
mod moderation;
mod pipe;
mod playback;
mod record;
mod serve;
mod setup;
mod temp;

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
            return serve::serve_magnet(&serve::ServeMagnetRequest {
                cli,
                target,
                season: cli.season,
                episode: cli.episode,
                file_hint: cli.torrent_file.as_deref(),
                sub_lang: cli.sub_lang.as_deref(),
                sub_pick: cli.sub_pick,
            });
        }
        return serve::magnet(&serve::MagnetRequest {
            cli,
            player: &player,
            target,
            season: cli.season,
            episode: cli.episode,
            file_hint: cli.torrent_file.as_deref(),
            sub_lang: cli.sub_lang.as_deref(),
            sub_pick: cli.sub_pick,
            start_secs: None,
        })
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
