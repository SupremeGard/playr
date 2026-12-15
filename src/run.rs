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

use tracing::{debug, info};

use crate::cli::{
    BackupAction, BackupArgs, Cli, Command as CliCommand, DoctorArgs, FindArgs, HistoryArgs,
};
use crate::engine::SearchContext;
use crate::error::{Error, Result};
use crate::history::SubtitlePref;
use crate::library;
use crate::media::{
    is_direct_media, is_existing_path, is_local_host, is_magnet, is_url, FormatSpec,
};
use crate::player::Player;
use crate::search::{self, Hit};
use crate::util::describe;
use crate::ytdlp::{Probe, YtDlp};

mod pipe;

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
    // Setup/doctor/history/backup run before player parsing etc.: all are
    // diagnostics/inspection about the environment, not playback, so an
    // empty --player must not keep `doctor` from reporting (it is meant
    // to exit 0 always) or `history` from printing.
    match &cli.command {
        Some(CliCommand::Setup) => return setup(cli),
        Some(CliCommand::Doctor(args)) => {
            doctor(cli, args);
            return Ok(());
        }
        Some(CliCommand::History(args)) => {
            history(args);
            return Ok(());
        }
        Some(CliCommand::Backup(args)) => return backup(args),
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
        ensure_target_allowed(cli, target)?;
    }

    let player = Player::parse(&cli.player)?;
    let ytdlp = build_ytdlp(cli);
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
        if cli.serve {
            return serve_magnet_run(
                cli,
                target,
                cli.season,
                cli.episode,
                cli.torrent_file.as_deref(),
                cli.sub_lang.as_deref(),
                cli.sub_pick,
                &mut SignalWait::new()?,
            );
        }
        return magnet(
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
                eprintln!("playr: matched \"{}\" (library)", display_name(&path));
                // A bare title skipped the early gate; the matched
                // local file must pass it before any play/serve.
                let path_text = path.to_string_lossy().into_owned();
                ensure_target_allowed(cli, &path_text)?;
                if cli.serve {
                    return serve_direct_run(cli, &ytdlp, &spec, &path_text);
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
        return find(cli, &player, &ytdlp, &spec, &args);
    }

    if cli.serve {
        return serve_direct_run(cli, &ytdlp, &spec, target);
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
fn doctor(cli: &Cli, args: &DoctorArgs) {
    // Collect every check once, then render: `--json` and the legacy
    // text lines are two views of the same [`DoctorReport`], so they
    // can never disagree (and no probe runs twice). Failures degrade
    // to `found: false` / `null` exactly as the text lines degrade to
    // `not found` / `MISSING` — never an error out of doctor.
    let report = collect_doctor(cli);
    if args.json {
        println!("{}", doctor_json(&report));
    } else {
        print!("{}", doctor_text(&report));
    }
}

/// The collected `playr doctor` checks, before rendering. Text
/// ([`doctor_text`]) and JSON ([`doctor_json`]) are pure views of
/// this, so the schema is testable without system probes.
#[derive(Debug)]
struct DoctorReport {
    playr_version: &'static str,
    player: DoctorPlayer,
    ytdlp: DoctorYtDlp,
    ffmpeg: DoctorFfmpeg,
    vpn: DoctorVpn,
    history: DoctorHistory,
    embedded_torrent: bool,
}

#[derive(Debug)]
struct DoctorPlayer {
    bin: String,
    found: bool,
}

#[derive(Debug)]
struct DoctorYtDlp {
    /// Resolved bin; `Some` exactly when found (the version probe
    /// succeeded — see [`collect_doctor`]).
    bin: Option<String>,
    kind: Option<&'static str>,
    version: Option<String>,
}

#[derive(Debug)]
struct DoctorFfmpeg {
    /// Bin/path string; `Some` exactly when found (system or managed).
    bin: Option<String>,
    kind: Option<&'static str>,
    /// Raw first-line probe string, unparsed.
    version: Option<String>,
}

#[derive(Debug)]
struct DoctorVpn {
    present: bool,
    /// Configured-or-first-match interface name. `None` both when
    /// absent and when present-but-unnamed (the text renderer keeps
    /// the legacy `present` literal for the latter — see
    /// [`doctor_text`]).
    interface: Option<String>,
    /// `cli.vpn_iface` verbatim.
    configured: Option<String>,
    /// Every interface `list_interfaces` returned (Up adapters on
    /// Windows), so users can pick an exact `--vpn-iface` name for
    /// desktop VPNs whose adapter names the defaults do not cover.
    interfaces: Vec<String>,
}

#[derive(Debug)]
struct DoctorHistory {
    path: String,
    exists: bool,
}

/// Probe every doctor check once. Each tool's `found` semantics are
/// exactly the legacy text lines': the player needs only a parseable
/// command plus PATH presence, while yt-dlp counts as present only
/// when its `--version` probe answers (a bare existence check would
/// report a broken binary as healthy).
///
/// Note: `list_interfaces` enumerates up interfaces under
/// `/sys/class/net` on Linux and Up adapters via PowerShell on
/// Windows; other platforms return an empty list, which JSON
/// exposes honestly (`present: false`).
fn collect_doctor(cli: &Cli) -> DoctorReport {
    // Player: the parsed bin plus PATH presence (no version probe).
    // Probing `player --version` is deliberately not done: players
    // take many unrelated flags (`mpv --fs`, VLC's GUI switches), so
    // there is no safe universal version invocation — hence the JSON
    // `version` is always null in v1.
    let player = Player::parse(&cli.player).map_or_else(
        |_| DoctorPlayer {
            bin: cli.player.clone(),
            found: false,
        },
        |player| DoctorPlayer {
            bin: player.bin().to_string(),
            found: crate::util::command_exists(player.bin()),
        },
    );

    // yt-dlp: found keys off the version probe, not existence.
    let resolved = crate::tools::resolve_ytdlp_bin(&cli.ytdlp_bin);
    let ytdlp = crate::tools::probe_version(&resolved).map_or_else(
        || DoctorYtDlp {
            bin: None,
            kind: None,
            version: None,
        },
        |version| DoctorYtDlp {
            kind: Some(ytdlp_kind(&resolved, &cli.ytdlp_bin)),
            bin: Some(resolved),
            version: Some(version),
        },
    );

    let ffmpeg = if crate::util::command_exists("ffmpeg") {
        DoctorFfmpeg {
            bin: Some("ffmpeg".to_string()),
            kind: Some("system"),
            version: crate::tools::probe_version("ffmpeg"),
        }
    } else if let Some(managed) = crate::tools::provisioned_path(
        crate::tools::Tool::Ffmpeg,
        &crate::tools::default_tools_dir(),
    ) {
        DoctorFfmpeg {
            version: crate::tools::probe_version(&managed.to_string_lossy()),
            bin: Some(managed.display().to_string()),
            kind: Some("managed"),
        }
    } else {
        DoctorFfmpeg {
            bin: None,
            kind: None,
            version: None,
        }
    };

    let ifaces = crate::embedded::list_interfaces();
    let vpn_present = crate::embedded::vpn_present(&ifaces, cli.vpn_iface.as_deref());
    let vpn_interface = vpn_present
        .then(|| {
            ifaces
                .iter()
                .find(|iface| {
                    crate::embedded::vpn_present(
                        std::slice::from_ref(*iface),
                        cli.vpn_iface.as_deref(),
                    )
                })
                .cloned()
        })
        .flatten();

    let history_path = crate::history::default_history_path();

    DoctorReport {
        playr_version: env!("CARGO_PKG_VERSION"),
        player,
        ytdlp,
        ffmpeg,
        vpn: DoctorVpn {
            present: vpn_present,
            interface: vpn_interface,
            configured: cli.vpn_iface.clone(),
            interfaces: ifaces,
        },
        history: DoctorHistory {
            exists: history_path.is_file(),
            path: history_path.display().to_string(),
        },
        embedded_torrent: cfg!(feature = "embedded-torrent"),
    }
}

/// The legacy five-line text rendering of a [`DoctorReport`], byte
/// for byte what doctor printed before `--json` existed. Pure: no
/// probing (collected versions are reused, including ffmpeg's —
/// [`version_suffix`] remains for `setup`).
fn doctor_text(report: &DoctorReport) -> String {
    let mut lines = Vec::with_capacity(5);

    lines.push(format!(
        "player: {} ({})",
        report.player.bin,
        if report.player.found {
            "found"
        } else {
            "not found"
        }
    ));

    match (&report.ytdlp.bin, &report.ytdlp.kind, &report.ytdlp.version) {
        (Some(bin), Some(kind), Some(version)) => {
            lines.push(format!("yt-dlp: {bin} ({kind}) {version}"));
        }
        _ => lines.push("yt-dlp: MISSING (run `playr setup` to install one)".to_string()),
    }

    match (
        &report.ffmpeg.bin,
        &report.ffmpeg.kind,
        &report.ffmpeg.version,
    ) {
        (Some(bin), Some(kind), version) => {
            let suffix = version
                .as_ref()
                .map_or_else(String::new, |version| format!(" {version}"));
            lines.push(format!("ffmpeg: {bin} ({kind}){suffix}"));
        }
        _ => lines.push("ffmpeg: MISSING (run `playr setup` to install one)".to_string()),
    }

    if report.vpn.present {
        // Legacy quirk preserved: present-but-unnamed renders the
        // literal `present` as the name (`present (present)`),
        // while JSON reports `interface: null` for the same state.
        let name = report.vpn.interface.as_deref().unwrap_or("present");
        lines.push(format!("vpn interface: present ({name})"));
    } else {
        lines.push("vpn interface: not present".to_string());
    }

    lines.push(format!("history: {}", report.history.path));

    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// One compact JSON object for `playr doctor --json`, mirroring
/// [`history_json`]'s style: absent values are explicit `null`s (not
/// omitted keys) for a stable schema. `player.version` is always
/// null in v1 (see [`collect_doctor`]).
fn doctor_json(report: &DoctorReport) -> String {
    serde_json::json!({
        "playr_version": report.playr_version,
        "player": {
            "bin": report.player.bin,
            "found": report.player.found,
            "version": None::<String>,
        },
        "ytdlp": {
            "bin": report.ytdlp.bin,
            "kind": report.ytdlp.kind,
            "found": report.ytdlp.bin.is_some(),
            "version": report.ytdlp.version,
        },
        "ffmpeg": {
            "bin": report.ffmpeg.bin,
            "kind": report.ffmpeg.kind,
            "found": report.ffmpeg.bin.is_some(),
            "version": report.ffmpeg.version,
        },
        "vpn": {
            "present": report.vpn.present,
            "interface": report.vpn.interface,
            "configured": report.vpn.configured,
            "interfaces": report.vpn.interfaces,
        },
        "history": {
            "path": report.history.path,
            "exists": report.history.exists,
        },
        "features": {
            "embedded_torrent": report.embedded_torrent,
        },
    })
    .to_string()
}

/// `playr history`: print the watch history, most recent first.
///
/// [`crate::history::load`] reads a missing or corrupt file as an empty
/// history, so an empty history prints `{"entries":[]}` (JSON) or
/// `no watch history` (text) rather than failing. Entries failing
/// display moderation are omitted from both forms (see
/// [`visible_history_entries`]); the history file is not modified.
fn history(args: &HistoryArgs) {
    let history = crate::history::load(&crate::history::default_history_path());
    // Display-only moderation: hidden entries stay in the history
    // file untouched; both the text and `--json` paths print only the
    // visible subset (fail-closed, admin override is the only lift).
    let visible = visible_history_entries(&history.entries, crate::moderation::admin_override());
    if args.json {
        println!("{}", history_json(&visible));
    } else if visible.is_empty() {
        println!("no watch history");
    } else {
        for (index, entry) in sorted_history_entries(&visible).iter().enumerate() {
            println!("{}", history_line(index + 1, entry));
        }
    }
}

/// `playr backup export|import`: back up (or restore) the state files
/// next to the history file — history, watchlist, settings (API keys
/// stripped), and search recents — via [`crate::backup`]. The state
/// directory is the history file's parent, exactly where the VISTORA
/// services resolve their files, so this works in the default CLI
/// build without the `vistora` feature.
fn backup(args: &BackupArgs) -> Result<()> {
    let state_dir = crate::backup::default_state_dir();
    match &args.action {
        BackupAction::Export(export) => {
            let summary = crate::backup::export_backup(&state_dir, &export.path)?;
            println!("backup written to {}", summary.destination.display());
            println!(
                "history: {}",
                count_text(summary.history_entries, "entries")
            );
            println!(
                "watchlist: {}",
                count_text(summary.watchlist_items, "items")
            );
            match summary.settings_fields {
                Some(fields) => {
                    println!("settings: {fields} fields (api keys stripped)");
                }
                None => println!("settings: not included"),
            }
            println!(
                "search_recents: {}",
                count_text(summary.search_recents, "recents")
            );
        }
        BackupAction::Import(import) => {
            let summary = crate::backup::import_backup(&state_dir, &import.path, import.force)?;
            println!(
                "{}",
                restored_line(
                    crate::backup::HISTORY_FILE,
                    summary.history_entries,
                    "entries"
                )
            );
            println!(
                "{}",
                restored_line(
                    crate::backup::WATCHLIST_FILE,
                    summary.watchlist_items,
                    "items"
                )
            );
            println!(
                "{}",
                restored_line(
                    crate::backup::SETTINGS_FILE,
                    summary.settings_fields,
                    "fields"
                )
            );
            println!(
                "{}",
                restored_line(
                    crate::backup::SEARCH_RECENTS_FILE,
                    summary.search_recents,
                    "recents"
                )
            );
        }
    }
    Ok(())
}

/// `{n} {noun}` for a present section count, `not included` otherwise.
fn count_text(count: Option<usize>, noun: &str) -> String {
    count.map_or_else(|| "not included".to_string(), |n| format!("{n} {noun}"))
}

/// One import summary line: `restored <file> ({n} {noun})` for a
/// restored section, `skipped <file> (not in backup)` otherwise.
fn restored_line(file: &str, count: Option<usize>, noun: &str) -> String {
    count.map_or_else(
        || format!("skipped {file} (not in backup)"),
        |n| format!("restored {file} ({n} {noun})"),
    )
}

/// The [`crate::history::HistoryEntry`] rows `playr history` may show:
/// those passing [`crate::moderation::is_visible_with_override`] for
/// their title alone (history stores no source or extra texts).
/// `allow_override` must already be [`crate::moderation::admin_override`]-gated
/// by the caller.
fn visible_history_entries(
    entries: &[crate::history::HistoryEntry],
    allow_override: bool,
) -> Vec<crate::history::HistoryEntry> {
    entries
        .iter()
        .filter(|entry| {
            crate::moderation::is_visible_with_override(&entry.title, &[], None, allow_override)
        })
        .cloned()
        .collect()
}

/// History entries in display order: `played_at` descending, with ties
/// broken by later on-disk order first (the order `entries` is stored in).
fn sorted_history_entries(
    entries: &[crate::history::HistoryEntry],
) -> Vec<&crate::history::HistoryEntry> {
    let mut indexed: Vec<(usize, &crate::history::HistoryEntry)> =
        entries.iter().enumerate().collect();
    indexed.sort_by(|left, right| {
        right
            .1
            .played_at
            .cmp(&left.1.played_at)
            .then_with(|| right.0.cmp(&left.0))
    });
    indexed.into_iter().map(|(_, entry)| entry).collect()
}

/// One text line for `playr history`:
/// `{n}. {title}[ S{season:02}E{episode:02}] · resume {h:mm:ss|none} · played {played_at}`.
fn history_line(n: usize, entry: &crate::history::HistoryEntry) -> String {
    use crate::history::HistoryKind;

    let episode_suffix = if entry.kind == HistoryKind::Episode {
        match (entry.season, entry.episode) {
            (Some(season), Some(episode)) => format!(" S{season:02}E{episode:02}"),
            _ => String::new(),
        }
    } else {
        String::new()
    };
    format!(
        "{n}. {}{episode_suffix} · resume {} · played {}",
        entry.title,
        format_resume(entry.position_secs),
        entry.played_at
    )
}

/// A resume position as `h:mm:ss`, or `none` when none was recorded.
fn format_resume(position_secs: Option<u64>) -> String {
    position_secs.map_or_else(
        || "none".to_string(),
        |secs| format!("{}:{:02}:{:02}", secs / 3600, (secs % 3600) / 60, secs % 60),
    )
}

/// One compact JSON object for `playr history --json`:
/// `{"entries":[...]}` most recent first (see [`sorted_history_entries`]).
/// Unlike the on-disk format, absent season/episode/position are explicit
/// `null`s here for parser simplicity.
fn history_json(entries: &[crate::history::HistoryEntry]) -> String {
    use crate::history::HistoryKind;

    let values: Vec<serde_json::Value> = sorted_history_entries(entries)
        .iter()
        .map(|entry| {
            let kind = match entry.kind {
                HistoryKind::Movie => "movie",
                HistoryKind::Episode => "episode",
            };
            serde_json::json!({
                "title": entry.title,
                "kind": kind,
                "season": entry.season,
                "episode": entry.episode,
                "played_at": entry.played_at,
                "position_secs": entry.position_secs,
            })
        })
        .collect();
    serde_json::json!({ "entries": values }).to_string()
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
pub(super) fn heal_outdated(cli: &Cli, ytdlp: &mut YtDlp, detail: &str) -> Result<bool> {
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
    sub_pick: Option<usize>,
    start_secs: Option<u64>,
) -> Result<crate::embedded::EmbeddedOutcome> {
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
            describe(&player.build_from(&url, &cli.player_args, cli.audio, None, start_secs))
        );
        return Ok(crate::embedded::EmbeddedOutcome {
            position_secs: None,
            subtitle_pref: None,
        });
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
            sub_pick,
            keep: cli.keep,
            start_secs,
            initial_peers: None,
            disable_dht: false,
            vpn_iface: cli.vpn_iface.as_deref(),
            allow_no_vpn: cli.allow_no_vpn,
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
        use std::sync::atomic::AtomicBool;
        use std::sync::Arc;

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
#[allow(
    clippy::too_many_arguments,
    reason = "playback choices threaded from the CLI alongside the signal wait"
)]
fn serve_magnet_run(
    cli: &Cli,
    target: &str,
    season: Option<u32>,
    episode: Option<u32>,
    file_hint: Option<&str>,
    sub_lang: Option<&str>,
    sub_pick: Option<usize>,
    signals: &mut SignalWait,
) -> Result<()> {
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
    crate::embedded::ensure_vpn(cli.vpn_iface.as_deref(), cli.allow_no_vpn)?;
    let served = crate::embedded::serve_magnet(
        target,
        &parsed.infohash,
        &crate::embedded::MagnetServeOptions {
            season,
            episode,
            file_hint,
            keep: cli.keep,
            vpn_iface: cli.vpn_iface.as_deref(),
            allow_no_vpn: cli.allow_no_vpn,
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

/// Resolve the effective subtitle request for a catalog play: an
/// explicit CLI `--sub-lang` or `--sub-pick` (either one given) wins
/// unchanged; only when both are absent does the remembered
/// preference for the title apply — a remembered language becomes
/// `sub_lang`, a remembered explicit no-subtitles choice becomes
/// `sub_pick = Some(0)`, and no memory leaves both unset.
fn effective_subtitle(
    cli_sub_lang: Option<&str>,
    cli_sub_pick: Option<usize>,
    remembered: Option<&SubtitlePref>,
) -> (Option<String>, Option<usize>) {
    if cli_sub_lang.is_some() || cli_sub_pick.is_some() {
        return (cli_sub_lang.map(ToOwned::to_owned), cli_sub_pick);
    }
    match remembered {
        Some(SubtitlePref::Lang(lang)) => (Some(lang.clone()), None),
        Some(SubtitlePref::None) => (None, Some(0)),
        None => (None, None),
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "shared search/play pipeline for find and --next; splitting the state would obscure the flow"
)]
#[expect(
    clippy::too_many_lines,
    reason = "serve delegation plus one linear search/play/fall-through pipeline (see serve_find_with_episode)"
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
    // Serve resolution is a sibling pipeline (same search, same
    // fall-through, but the chosen source is served/printed instead
    // of played), entered from either spelling: global --serve with
    // find, or the find-only --serve-find the extension uses.
    if cli.serve || args.serve_find {
        return serve_find_with_episode(
            cli,
            ytdlp,
            spec,
            args,
            query,
            search_query,
            season,
            episode,
        );
    }
    // Own a clone so auto-heal can swap in a provisioned yt-dlp (see
    // `ensure_ytdlp`) while this pipeline holds only a shared reference.
    let mut ytdlp = ytdlp.clone();
    let context = SearchContext {
        quality: cli.quality,
        limit: SEARCH_LIMIT,
        season,
        episode,
        allow_adult: crate::moderation::effective_allow_adult(cli.allow_adult),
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

    if args.list || args.json {
        print_listing(query, season, episode, &hits, args.json);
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
    let resume_history =
        crate::history::load(&crate::history::cli_history_path(cli.profile.as_deref()));
    let allow_adult = crate::moderation::effective_allow_adult(cli.allow_adult);
    let mut last_error: Option<Error> = None;
    for hit in &hits[start..] {
        let start_secs = resume_history
            .last_played(&hit.title)
            .and_then(|entry| entry.position_secs)
            .filter(|secs| *secs > 0);
        // Remembered subtitle preference for this title (same lookup
        // key as the resume position above): applied when the CLI
        // gave neither `--sub-lang` nor `--sub-pick`, and carried
        // forward into the new history entry so the memory survives
        // episodes that make no explicit choice.
        let remembered_pref = resume_history
            .last_played(&hit.title)
            .and_then(|entry| entry.subtitle_pref.clone());
        let source = match search::best_source(hit, cli.quality) {
            Ok(source) => source,
            Err(error) => {
                eprintln!("playr: skipping \"{}\": {error}", hit.describe());
                last_error = Some(error);
                continue;
            }
        };
        // Playback gate for the chosen hit (defense in depth over the
        // engine filter): a blocked/uncertain hit is a failed copy —
        // log it and fall through to the next match, never fatal here.
        if let Some(detail) = hit_moderation_detail(allow_adult, hit, &source.url) {
            eprintln!(
                "playr: skipping \"{}\": blocked by adult-content filter: {detail}",
                hit.describe()
            );
            last_error = Some(Error::ModerationBlocked { detail });
            continue;
        }
        log_chosen_source(hit, &source);
        info!(title = %source.title, magnet = is_magnet(&source.url), "catalog match");

        if !is_magnet(&source.url) {
            let result = play_inner(cli, player, &mut ytdlp, spec, &source.url, start_secs);
            // A non-magnet play makes no subtitle choice: carry the
            // remembered pref forward unchanged.
            record_if_played(cli, hit, &result, remembered_pref.clone());
            return result.map(|_position| ());
        }
        let (effective_sub_lang, effective_sub_pick) = effective_subtitle(
            cli.sub_lang.as_deref(),
            cli.sub_pick,
            remembered_pref.as_ref(),
        );
        match magnet(
            cli,
            player,
            &source.url,
            season,
            episode,
            cli.torrent_file.as_deref(),
            effective_sub_lang.as_deref(),
            effective_sub_pick,
            start_secs,
        ) {
            Ok(outcome) => {
                if !cli.dry_run {
                    // An explicit choice this play overwrites; when
                    // embedded derived nothing new (e.g. a tagless
                    // automatic play), carry the applied remembered
                    // pref forward so the memory does not die.
                    let stored_pref = outcome.subtitle_pref.or_else(|| remembered_pref.clone());
                    record_history(
                        cli.profile.as_deref(),
                        hit,
                        outcome.position_secs,
                        stored_pref,
                    );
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
            if let Some(detail) = hit_moderation_detail(allow_adult, hit, &source.url) {
                eprintln!(
                    "playr: skipping \"{}\": blocked by adult-content filter: {detail}",
                    hit.describe()
                );
                last_error = Some(Error::ModerationBlocked { detail });
            } else {
                log_chosen_source(hit, &source);
                info!(title = %source.title, magnet = is_magnet(&source.url), "catalog match");
                let start_secs = resume_history
                    .last_played(&hit.title)
                    .and_then(|entry| entry.position_secs)
                    .filter(|secs| *secs > 0);
                let remembered_pref = resume_history
                    .last_played(&hit.title)
                    .and_then(|entry| entry.subtitle_pref.clone());
                let result = play_inner(cli, player, &mut ytdlp, spec, &source.url, start_secs);
                record_if_played(cli, hit, &result, remembered_pref);
                return result.map(|_position| ());
            }
        }
    }

    Err(last_error.unwrap_or_else(|| Error::NoMatch(query.to_string())))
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
#[allow(
    clippy::too_many_arguments,
    reason = "shared search pipeline params mirroring find_with_episode"
)]
fn serve_find_with_episode(
    cli: &Cli,
    ytdlp: &YtDlp,
    spec: &FormatSpec,
    args: &FindArgs,
    query: &str,
    search_query: &str,
    season: Option<u32>,
    episode: Option<u32>,
) -> Result<()> {
    ensure_serve_supported(cli, Some(args))?;

    // Own a clone so auto-heal can swap in a provisioned yt-dlp, as in
    // the play pipeline.
    let mut ytdlp = ytdlp.clone();
    let context = SearchContext {
        quality: cli.quality,
        limit: SEARCH_LIMIT,
        season,
        episode,
        allow_adult: crate::moderation::effective_allow_adult(cli.allow_adult),
    };
    let mut hits = if cli.no_torrent {
        Vec::new()
    } else {
        crate::engine::search_torrent_group(&context, search_query)
    };
    if hits.is_empty() {
        hits = crate::engine::search_archive(&context, search_query)?;
    }
    prefer_episode(&mut hits, season, episode);
    if hits.is_empty() {
        return Err(Error::NoMatch(query.to_string()));
    }

    let start = pick_index(&hits, args.pick)?;
    // Registered before the first serve attempt: SIGTERM during a
    // (possibly long) metadata wait is queued, not lost.
    let mut signals = SignalWait::new()?;
    let allow_adult = crate::moderation::effective_allow_adult(cli.allow_adult);
    let mut last_error: Option<Error> = None;
    for hit in &hits[start..] {
        let source = match search::best_source(hit, cli.quality) {
            Ok(source) => source,
            Err(error) => {
                eprintln!("playr: skipping \"{}\": {error}", hit.describe());
                last_error = Some(error);
                continue;
            }
        };
        // Same chosen-hit gate as the play pipeline: blocked copies
        // fall through to the next match before any URL is printed.
        if let Some(detail) = hit_moderation_detail(allow_adult, hit, &source.url) {
            eprintln!(
                "playr: skipping \"{}\": blocked by adult-content filter: {detail}",
                hit.describe()
            );
            last_error = Some(Error::ModerationBlocked { detail });
            continue;
        }
        log_chosen_source(hit, &source);
        info!(title = %source.title, magnet = is_magnet(&source.url), "catalog match (serve)");

        let result = if is_magnet(&source.url) {
            serve_magnet_run(
                cli,
                &source.url,
                season,
                episode,
                cli.torrent_file.as_deref(),
                cli.sub_lang.as_deref(),
                cli.sub_pick,
                &mut signals,
            )
        } else {
            serve_direct_run_with_signals(cli, &mut ytdlp, spec, &source.url, &mut signals)
        };
        match result {
            Ok(()) => return Ok(()),
            Err(error) if error.is_usage() => return Err(error),
            Err(error) => {
                eprintln!("playr: that copy failed ({error}); trying the next match");
                last_error = Some(error);
            }
        }
    }

    // Archive fallback, mirroring the play pipeline: when every
    // torrent copy failed, serve the Archive's best copy.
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
            if let Some(detail) = hit_moderation_detail(allow_adult, hit, &source.url) {
                eprintln!(
                    "playr: skipping \"{}\": blocked by adult-content filter: {detail}",
                    hit.describe()
                );
                last_error = Some(Error::ModerationBlocked { detail });
            } else {
                log_chosen_source(hit, &source);
                info!(title = %source.title, magnet = is_magnet(&source.url), "catalog match (serve)");
                return serve_direct_run_with_signals(
                    cli,
                    &mut ytdlp,
                    spec,
                    &source.url,
                    &mut signals,
                );
            }
        }
    }

    Err(last_error.unwrap_or_else(|| Error::NoMatch(query.to_string())))
}

/// Print the matches for `--list` (text lines) or `--json` (one
/// compact JSON object). Best-effort TVMaze episode-title enrichment:
/// one show search per distinct clean title and one episode fetch per
/// show, cached for the length of this listing. Any failure leaves
/// the line exactly as it was (see `list_line`).
fn print_listing(query: &str, season: Option<u32>, episode: Option<u32>, hits: &[Hit], json: bool) {
    let mut shows: std::collections::HashMap<String, Option<crate::tvmaze::ShowRef>> =
        std::collections::HashMap::new();
    let mut episodes_by_id: std::collections::HashMap<u64, Vec<crate::tvmaze::EpisodeInfo>> =
        std::collections::HashMap::new();
    if json {
        let enriched: Vec<(Hit, Option<String>)> = hits
            .iter()
            .map(|hit| {
                let episode_title = episode_title_for_hit(hit, &mut shows, &mut episodes_by_id);
                (hit.clone(), episode_title)
            })
            .collect();
        println!("{}", hits_json(query, season, episode, &enriched));
        return;
    }
    for (index, hit) in hits.iter().enumerate() {
        let episode_title = episode_title_for_hit(hit, &mut shows, &mut episodes_by_id);
        println!("{}", list_line(index + 1, hit, episode_title.as_deref()));
    }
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

/// One compact JSON object for `find --list --json`: the effective
/// query/season/episode plus every match in ranked order. `hits`
/// pairs each hit with its already-resolved TVMaze episode title, so
/// this stays a pure builder with no I/O. Unused source fields are
/// null; archive hits report the engine as `Archive`.
fn hits_json(
    query: &str,
    season: Option<u32>,
    episode: Option<u32>,
    hits: &[(Hit, Option<String>)],
) -> String {
    use crate::search::HitSource;

    let matches: Vec<serde_json::Value> = hits
        .iter()
        .enumerate()
        .map(|(index, (hit, episode_title))| {
            let (source, engine, magnet, page_url, identifier) = match &hit.source {
                HitSource::Magnet { magnet, engine } => (
                    "magnet",
                    engine.to_string(),
                    Some(magnet.clone()),
                    None,
                    None,
                ),
                HitSource::Page { url, engine } => {
                    ("page", engine.to_string(), None, Some(url.clone()), None)
                }
                HitSource::Archive { identifier } => (
                    "archive",
                    "Archive".to_string(),
                    None,
                    None,
                    Some(identifier.clone()),
                ),
            };
            serde_json::json!({
                "index": i64::try_from(index + 1).unwrap_or(i64::MAX),
                "title": hit.title,
                "describe": hit.describe(),
                "episode_title": episode_title,
                "year": hit.year,
                "season": hit.season,
                "episode": hit.episode,
                "episode_end": hit.episode_end,
                "is_pack": hit.is_pack,
                "quality": hit.quality,
                "seeds": hit.seeds,
                "downloads": hit.downloads,
                "source": source,
                "engine": engine,
                "magnet": magnet,
                "page_url": page_url,
                "identifier": identifier,
            })
        })
        .collect();
    serde_json::json!({
        "query": query,
        "season": season,
        "episode": episode,
        "matches": matches,
    })
    .to_string()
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
/// `tmdb_id`/`genres` stay `None`/empty here: a catalog [`Hit`] carries
/// neither (its source is an Archive identifier or a magnet/page URL —
/// neither is a TMDB id, and genre data the engines may report is
/// dropped before a `Hit` exists), so there is no genuine value to
/// record; never derive one from the title.
fn record_if_played(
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

fn record_history(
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

/// The episode after `(season, episode)` for `title`, verified-list
/// only (issue #52): the next episode must come from the TVMaze episode
/// list. A TVMaze failure, an unknown show, or an empty list yields
/// [`Error::NoVerifiedNextEpisode`] — playr never invents
/// `episode + 1`. A non-empty list with nothing after `(season,
/// episode)` is a confident end-of-series ([`Error::SeriesFinished`],
/// via [`verified_next_from_list`]).
fn resolve_next(title: &str, season: u32, episode: u32) -> Result<(u32, u32)> {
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
fn verified_next_from_list(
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
        json: false,
        pick: None,
        serve_find: false,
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
        json: false,
        pick: None,
        serve_find: false,
    };
    find_with_episode(
        cli, player, ytdlp, spec, &args, &title, &title, season, episode,
    )
}

/// Tiered stable ordering for a series request: hits are sorted by
/// tier with a stable sort, so ranking within each tier is preserved
/// exactly. No season requested: order untouched (movie path).
///
/// With an episode requested (`s`/`e`):
/// 0. exact episode: season == s && episode == e (no range end)
/// 1. episode range: season == s && start <= e <= end
/// 2. matching-season pack: is_pack && season == s && episode.is_none()
/// 3. covering pack (see the note in `episode_tier`)
/// 4. rest
///
/// Season only: season == s first (today's behaviour), then covering
/// packs, then rest.
fn prefer_episode(hits: &mut [Hit], season: Option<u32>, episode: Option<u32>) {
    let Some(season) = season else {
        return;
    };
    hits.sort_by_key(|hit| episode_tier(hit, season, episode));
}

/// Tier for one hit under a requested season (and episode, when given);
/// lower sorts first. See [`prefer_episode`].
fn episode_tier(hit: &Hit, season: u32, episode: Option<u32>) -> u8 {
    // Tier 3 (covering pack): a pack whose encoded range covers the
    // wanted season. Ambiguity, accepted: the release parser does not
    // actually store a season range here — `S01-S05` parses as a bare
    // `S01` (season = Some(1), episode = None, episode_end = None,
    // is_pack = true, indistinguishable from a plain S01 pack), and
    // `episode_end` otherwise carries an *episode* range end
    // (`S01E02-E03`) on non-pack hits. So this tier only fires for hits
    // whose `episode_end` was encoded as a season-range end (season =
    // range start, `<=` the wanted season so an `S01-S05` pack counts
    // for season 1 too, end >= wanted season); real `S01-S05` titles
    // land in tier 2 when the wanted season is their start season and
    // in the rest otherwise. Best-effort ordering only.
    let covering_pack = hit.is_pack
        && hit.episode.is_none()
        && matches!(hit.season, Some(start) if start <= season)
        && hit.episode_end.is_some_and(|end| end >= season);
    episode.map_or_else(
        || {
            if hit.season == Some(season) {
                0
            } else if covering_pack {
                1
            } else {
                2
            }
        },
        |wanted| {
            if hit.season == Some(season)
                && hit.episode == Some(wanted)
                && hit.episode_end.is_none()
            {
                0
            } else if hit.season == Some(season)
                && matches!(
                    (hit.episode, hit.episode_end),
                    (Some(start), Some(end)) if (start..=end).contains(&wanted)
                )
            {
                1
            } else if covering_pack {
                // Checked before tier 2 so a covering pack that also
                // starts at the wanted season ranks below a plain
                // matching-season pack regardless of input order.
                3
            } else if hit.is_pack && hit.season == Some(season) && hit.episode.is_none() {
                2
            } else {
                4
            }
        },
    )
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

/// Minimal percent-decoding for moderation texts: `%XX` hex byte
/// sequences decode to that byte, a literal `+` becomes a space only
/// when `plus_as_space` holds (magnet `dn=` values), and invalid `%`
/// sequences pass through unchanged. The result is lossy UTF-8.
fn percent_decode_minimal(input: &str, plus_as_space: bool) -> String {
    let bytes = input.as_bytes();
    let mut decoded: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' if plus_as_space => {
                decoded.push(b' ');
                index += 1;
            }
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    decoded.push(byte);
                    index += 3;
                } else {
                    decoded.push(bytes[index]);
                    index += 1;
                }
            }
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// The percent-decoded `dn=` display name of a magnet link, when it
/// carries one.
fn magnet_dn(magnet: &str) -> Option<String> {
    magnet
        .split('?')
        .nth(1)?
        .split('&')
        .find_map(|param| {
            let (key, value) = param.split_once('=')?;
            key.eq_ignore_ascii_case("dn")
                .then(|| percent_decode_minimal(value, true))
        })
        .filter(|name| !name.trim().is_empty())
}

/// The host of every `tr=` tracker in a magnet link, in order. Tracker
/// values are percent-decoded first (magnets usually encode them), then
/// the host is the substring between `://` and the next `:` or `/`
/// (see [`host_from_url`]).
fn magnet_tracker_hosts(magnet: &str) -> Vec<String> {
    let Some(query) = magnet.split('?').nth(1) else {
        return Vec::new();
    };
    query
        .split('&')
        .filter_map(|param| {
            let (key, value) = param.split_once('=')?;
            key.eq_ignore_ascii_case("tr")
                .then(|| percent_decode_minimal(value, false))
        })
        .filter_map(|tracker| host_from_url(&tracker))
        .collect()
}

/// The host substring of a URL: between `://` and the next `:`, `/`,
/// `?` or `#`, with any `user@` prefix stripped. A bracketed IPv6
/// literal keeps its brackets' contents whole.
fn host_from_url(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let authority = authority.rsplit('@').next().unwrap_or(authority);
    let host = authority.strip_prefix('[').map_or_else(
        || authority.split(':').next().unwrap_or(authority),
        |bracketed| bracketed.split(']').next().unwrap_or(bracketed),
    );
    (!host.is_empty()).then(|| host.to_string())
}

/// The last `count` percent-decoded path segments of a URL (query and
/// fragment dropped). A URL with no path yields no segments.
fn url_path_tail(url: &str, count: usize) -> Vec<String> {
    if count == 0 {
        return Vec::new();
    }
    let after_scheme = url.split_once("://").map_or(url, |(_, rest)| rest);
    let path = after_scheme
        .split_once('/')
        .map_or("", |(_, path)| path)
        .split(['?', '#'])
        .next()
        .unwrap_or("");
    let mut segments: Vec<String> = path
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(|segment| percent_decode_minimal(segment, false))
        .collect();
    let excess = segments.len().saturating_sub(count);
    segments.drain(..excess);
    segments
}

/// Every percent-decoded path segment of a URL, in order (see
/// [`url_path_tail`]).
fn url_path_all(url: &str) -> Vec<String> {
    url_path_tail(url, usize::MAX)
}

/// The moderation texts carried by a URL's query and fragment: each is
/// percent-decoded (`+` as space, as in a query), then split on
/// non-alphanumeric boundaries into one space-joined token text, which
/// is the tokenization the classifier's normalize step expects. A URL
/// with neither yields no texts; a query/fragment of pure punctuation
/// yields none either (no classifiable token).
fn url_query_fragment_texts(url: &str) -> Vec<String> {
    let query = url
        .split_once('?')
        .map(|(_, rest)| rest.split_once('#').map_or(rest, |(query, _)| query));
    let fragment = url.split_once('#').map(|(_, rest)| rest);
    let mut texts = Vec::new();
    for raw in [query, fragment].into_iter().flatten() {
        let decoded = percent_decode_minimal(raw, true);
        let joined = decoded
            .split(|c: char| !c.is_alphanumeric())
            .filter(|token| !token.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        if !joined.is_empty() {
            texts.push(joined);
        }
    }
    texts
}

/// The moderation title texts of a URL: all of its percent-decoded
/// path segments joined into one text (so adult terms and phrases in
/// any segment — not just the last two — are classified, including
/// phrases spanning a segment boundary), plus the query and fragment
/// token texts (see [`url_query_fragment_texts`]). A path whose
/// joined text has no alphanumeric token stays a text, so the
/// classifier's fail-closed `Uncertain` blocks it rather than
/// carrying no evidence at all.
fn url_moderation_texts(url: &str) -> Vec<String> {
    let mut texts = Vec::new();
    let segments = url_path_all(url);
    if !segments.is_empty() {
        texts.push(segments.join(" "));
    }
    texts.extend(url_query_fragment_texts(url));
    texts
}

/// Moderation texts for a local path: the file stem, plus the parent
/// directory name when there is one.
fn local_path_texts(path: &str) -> Vec<String> {
    let path = std::path::Path::new(path);
    let mut texts = Vec::new();
    if let Some(stem) = path
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
    {
        if !stem.is_empty() {
            texts.push(stem);
        }
    }
    if let Some(parent) = path
        .parent()
        .and_then(std::path::Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
    {
        if !parent.is_empty() {
            texts.push(parent);
        }
    }
    texts
}

/// The `(titles, sources)` moderation texts for a direct target, by
/// kind: a magnet checks its decoded `dn=` name and each tracker host;
/// an existing local path checks its file stem plus parent directory
/// name; a URL checks all of its path segments, its query and its
/// fragment (see [`url_moderation_texts`]) and its host. Anything else
/// (a bare title) returns `None`: the caller skips the early gate and
/// the find/serve loop's chosen-hit check is the gate instead.
fn target_moderation_texts(target: &str) -> Option<(Vec<String>, Vec<String>)> {
    if is_magnet(target) {
        return Some((
            magnet_dn(target).into_iter().collect(),
            magnet_tracker_hosts(target),
        ));
    }
    if is_existing_path(target) {
        return Some((local_path_texts(target), Vec::new()));
    }
    if is_url(target) {
        return Some((
            url_moderation_texts(target),
            host_from_url(target).into_iter().collect(),
        ));
    }
    None
}

/// The detail for a [`Error::ModerationBlocked`] when any of `titles`
/// (checked against every source in `sources`, each title seeing the
/// other titles as extra context), or any blocked source host itself,
/// is not [`crate::moderation::Verdict::Allow`]. `None` allows.
fn moderation_detail_for_texts(titles: &[String], sources: &[String]) -> Option<String> {
    use crate::moderation::Verdict;

    for source in sources {
        if crate::moderation::is_source_blocked(source) {
            return Some(format!("source \"{source}\""));
        }
    }
    if titles.is_empty() {
        // No title text to classify (a magnet without `dn=`, a
        // pathless URL): `check("")` is always Uncertain, which would
        // fail-closed-block every such clean target. The source
        // denylist loop above is the gate here — it is exactly the
        // source half of `moderation::check`.
        return None;
    }
    let source_options: Vec<Option<&str>> = if sources.is_empty() {
        vec![None]
    } else {
        sources.iter().map(|source| Some(source.as_str())).collect()
    };
    for (index, title) in titles.iter().enumerate() {
        let extra: Vec<&str> = titles
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .map(|(_, text)| text.as_str())
            .collect();
        for source in &source_options {
            if crate::moderation::check(title, &extra, *source) != Verdict::Allow {
                return Some(source.map_or_else(
                    || format!("\"{title}\""),
                    |source| format!("\"{title}\" from {source}"),
                ));
            }
        }
    }
    None
}

/// The early playback gate for a direct target: unless
/// `--allow-adult` counts (admin env override — see
/// [`crate::moderation::effective_allow_adult`]), the target's
/// moderation texts must all allow, or this returns
/// [`Error::ModerationBlocked`] before any resolution, player launch,
/// VPN check, download, or serve.
///
/// # Errors
///
/// Returns [`Error::ModerationBlocked`] for a blocked/uncertain title
/// or source.
fn ensure_target_allowed(cli: &Cli, target: &str) -> Result<()> {
    if crate::moderation::effective_allow_adult(cli.allow_adult) {
        return Ok(());
    }
    let Some((titles, sources)) = target_moderation_texts(target) else {
        return Ok(());
    };
    moderation_detail_for_texts(&titles, &sources)
        .map_or(Ok(()), |detail| Err(Error::ModerationBlocked { detail }))
}

/// The filename-ish texts of a resolved source URL: the magnet `dn=`
/// for a magnet, otherwise the URL moderation texts (all path
/// segments joined, plus query and fragment — see
/// [`url_moderation_texts`]), or the last path segment for a
/// non-URL spelling.
fn source_url_texts(source_url: &str) -> Vec<String> {
    if is_magnet(source_url) {
        magnet_dn(source_url).into_iter().collect()
    } else if is_url(source_url) {
        url_moderation_texts(source_url)
    } else {
        url_path_tail(source_url, 1)
    }
}

/// The [`Error::ModerationBlocked`] detail for a yt-dlp-*resolved*
/// target — the final stream URL (and its title, when the resolver
/// surfaces one) — or `None` when it allows. `allow_adult` must
/// already be [`crate::moderation::effective_allow_adult`]-gated by
/// the caller. The resolved spelling is classified exactly like a
/// direct target: a magnet by `dn=`/trackers, an existing local path
/// by stem+parent, a URL by all path segments + query + fragment and
/// host; any other resolved string is classified whole. This is the
/// second gate behind [`ensure_target_allowed`]: a benign-looking
/// page URL must not resolve past the filter to an adult stream.
fn resolved_moderation_detail(
    allow_adult: bool,
    resolved_url: &str,
    resolved_title: Option<&str>,
) -> Option<String> {
    if allow_adult {
        return None;
    }
    let mut titles = Vec::new();
    let mut sources = Vec::new();
    if let Some(title) = resolved_title.filter(|title| !title.trim().is_empty()) {
        titles.push(title.to_string());
    }
    if is_magnet(resolved_url) {
        titles.extend(magnet_dn(resolved_url));
        sources.extend(magnet_tracker_hosts(resolved_url));
    } else if is_url(resolved_url) {
        titles.extend(url_moderation_texts(resolved_url));
        sources.extend(host_from_url(resolved_url));
    } else if is_existing_path(resolved_url) {
        titles.extend(local_path_texts(resolved_url));
    } else if !resolved_url.trim().is_empty() {
        titles.push(resolved_url.to_string());
    }
    moderation_detail_for_texts(&titles, &sources)
}

/// Hard-fail gate for a yt-dlp-resolved target (see
/// [`resolved_moderation_detail`]): unless `--allow-adult` counts
/// (admin env override — see
/// [`crate::moderation::effective_allow_adult`]), a blocked/uncertain
/// resolved URL or title is [`Error::ModerationBlocked`] (exit 3),
/// never a fall-through to another resolution of the same target.
///
/// # Errors
///
/// Returns [`Error::ModerationBlocked`] for a blocked/uncertain
/// resolved target.
fn ensure_resolved_allowed(
    cli: &Cli,
    resolved_url: &str,
    resolved_title: Option<&str>,
) -> Result<()> {
    let allow_adult = crate::moderation::effective_allow_adult(cli.allow_adult);
    resolved_moderation_detail(allow_adult, resolved_url, resolved_title)
        .map_or(Ok(()), |detail| Err(Error::ModerationBlocked { detail }))
}

/// Gate every URL of a multi-URL (merge) resolution: each probed URL
/// is untrusted yt-dlp output and must pass the same resolved gate as
/// a [`Probe::Single`] URL before any merge/play/pipe can consume it.
///
/// # Errors
///
/// Returns [`Error::ModerationBlocked`] for the first blocked URL.
fn ensure_resolved_urls_allowed(cli: &Cli, resolved_urls: &[String]) -> Result<()> {
    // Fail closed on an empty resolution: no URL must never sail
    // through as a vacuous pass (unreachable via `probe()` today,
    // which maps zero lines to an error, but the type allows it).
    if resolved_urls.is_empty() {
        return Err(Error::ModerationBlocked {
            detail: "empty merged stream resolution".to_string(),
        });
    }
    for url in resolved_urls {
        ensure_resolved_allowed(cli, url, None)?;
    }
    Ok(())
}

/// Gate all URLs carried by a successful probe result.
///
/// # Errors
///
/// Returns [`Error::ModerationBlocked`] for any blocked URL.
fn ensure_probe_allowed(cli: &Cli, probe: &Probe) -> Result<()> {
    match probe {
        Probe::Single(url) => ensure_resolved_allowed(cli, url, None),
        Probe::Merge(urls) => ensure_resolved_urls_allowed(cli, urls),
    }
}

/// Best-effort hard gate on a pre-probe result for the pipe/download
/// paths, whose real resolution happens inside the producer/download
/// and surfaces no final URL here: an `Ok` probe's URLs are gated
/// exactly like a normal probe, while an `Err` probe falls through
/// untouched so the existing heal-once and live-stderr paths own the
/// real error (a failed probe must never swallow them, nor turn a
/// healable failure into a hard error).
///
/// Residual TOCTOU: the probed URLs are classified as text only and
/// are *not* what the producer/download will necessarily stream —
/// expiring CDN URLs or a format pick can differ between probe and
/// producer. Callers probing for pipe/download pass the `merge()`
/// selector (via `probe_with_selector`), matching what the producer
/// and download actually resolve; the early input gate still applies
/// regardless.
///
/// # Errors
///
/// Returns [`Error::ModerationBlocked`] when an `Ok` probe carries a
/// blocked URL.
fn gate_best_effort_probe(cli: &Cli, probe: Result<Probe>) -> Result<()> {
    probe.map_or(Ok(()), |probe| ensure_probe_allowed(cli, &probe))
}

/// The chosen-hit playback gate for the find/serve loops: unless
/// `allow_adult` (already admin-gated by the caller) holds, the hit
/// itself must allow via [`crate::moderation::check_hit`], and so
/// must its resolved source text (see [`source_url_texts`]) against
/// the hit title and the source host/trackers. Returns the
/// [`Error::ModerationBlocked`] detail when blocked; the loops treat
/// that as a failed copy and try the next hit.
/// Log a chosen catalog hit with its resolved source provenance
/// (which website/engine supplies playback, and the final URL).
fn log_chosen_source(hit: &Hit, source: &crate::search::Source) {
    eprintln!(
        "playr: matched \"{}\" ({})",
        hit.describe(),
        hit.source_log_line(source)
    );
}

fn hit_moderation_detail(allow_adult: bool, hit: &Hit, source_url: &str) -> Option<String> {
    use crate::moderation::Verdict;

    if allow_adult {
        return None;
    }
    if crate::moderation::check_hit(hit) != Verdict::Allow {
        return Some(format!("\"{}\"", hit.title));
    }
    let mut titles = vec![hit.title.clone()];
    titles.extend(source_url_texts(source_url));
    let sources: Vec<String> = if is_magnet(source_url) {
        magnet_tracker_hosts(source_url)
    } else {
        host_from_url(source_url).into_iter().collect()
    };
    moderation_detail_for_texts(&titles, &sources)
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
        // Best-effort pre-probe gate (see `gate_best_effort_probe`):
        // the download resolution runs inside yt-dlp and surfaces no
        // final URL/title to this layer, so probe first and hard-gate
        // an `Ok` result; a probe failure falls through to the real
        // download (and its heal-once/live-stderr handling) untouched.
        // Probe with the merge selector — the one download resolves
        // with. Dry-run downloads nothing, so it skips the (real,
        // network-touching) probe entirely.
        if !cli.dry_run {
            gate_best_effort_probe(cli, ytdlp.probe_with_selector(target, &spec.merge()))?;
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
                    gate_best_effort_probe(cli, ytdlp.probe_with_selector(target, &spec.merge()))?;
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
        ensure_ytdlp(cli, ytdlp)?;
        // Best-effort pre-probe gate (see `gate_best_effort_probe`):
        // the streaming producer surfaces no final URL to gate, and
        // probe-vs-producer TOCTOU remains an accepted residual.
        // Probe with the merge selector — the one the producer
        // streams — not the progressive-first probe selector.
        // Dry-run plays nothing, so it does not pay a real
        // extraction just to gate a printout.
        if !cli.dry_run {
            gate_best_effort_probe(cli, ytdlp.probe_with_selector(target, &spec.merge()))?;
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
        ensure_resolved_allowed(cli, target, None)?;
        return Ok(Source::Direct(target.to_string()));
    }

    ensure_ytdlp(cli, ytdlp)?;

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
            ensure_resolved_allowed(cli, &url, None)?;
            Ok(Source::Direct(url))
        }
        Ok(Probe::Merge(urls)) => {
            ensure_resolved_urls_allowed(cli, &urls)?;
            Ok(Source::Merge)
        }
        Err(error @ Error::Unsupported { .. }) => Err(error),
        Err(error) => {
            debug!(%error, "no single URL; downloading and merging instead");
            Ok(Source::Merge)
        }
    }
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
fn serve_direct_run(cli: &Cli, ytdlp: &YtDlp, spec: &FormatSpec, target: &str) -> Result<()> {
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
            if !cli.keep {
                if let Err(error) = fs::remove_dir_all(&dir) {
                    debug!(path = %dir.display(), %error, "could not remove temporary directory");
                }
            }
            Ok(())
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
        gate_best_effort_probe(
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
                gate_best_effort_probe(cli, ytdlp.probe(target, spec))?;
                if spec.merge() != spec.merge_unconstrained() {
                    gate_best_effort_probe(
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
            source_name: None,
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
    fn episode_preference_surfaces_episode_hits_over_packs_in_tiers() {
        use crate::search::HitSource;
        let hit = |title: &str,
                   season: Option<u32>,
                   episode: Option<u32>,
                   end: Option<u32>,
                   is_pack: bool| Hit {
            title: title.to_string(),
            year: None,
            downloads: 0,
            seeds: 0,
            quality: None,
            season,
            episode,
            episode_end: end,
            is_pack,
            source_name: None,
            source: HitSource::Archive {
                identifier: "x".to_string(),
            },
        };
        // Ranked (wrong-season pack first) as a pack-dominated search
        // returns them. The S01-S05 hit uses the tier-3 encoding
        // (season = range start, episode_end = range end); see the
        // covering-pack note in `episode_tier` for how the release
        // parser actually encodes that title today.
        let fixture = || {
            vec![
                hit("S05 pack", Some(5), None, None, true),
                hit("S01 pack", Some(1), None, None, true),
                hit("S01E02 exact", Some(1), Some(2), None, false),
                hit("S01E02-E03 range", Some(1), Some(2), Some(3), false),
                hit("S01-S05 pack", Some(1), None, Some(5), true),
                hit("movie", None, None, None, false),
            ]
        };
        let titles = |hits: &[Hit]| hits.iter().map(|hit| hit.title.clone()).collect::<Vec<_>>();

        let mut hits = fixture();
        prefer_episode(&mut hits, Some(1), Some(2));
        assert_eq!(
            titles(&hits),
            [
                "S01E02 exact",
                "S01E02-E03 range",
                "S01 pack",
                "S01-S05 pack",
                "S05 pack",
                "movie",
            ]
        );

        // Season only: every season-matching hit first, in original
        // relative order, then the rest as ranked.
        let mut hits = fixture();
        prefer_episode(&mut hits, Some(1), None);
        assert_eq!(
            titles(&hits),
            [
                "S01 pack",
                "S01E02 exact",
                "S01E02-E03 range",
                "S01-S05 pack",
                "S05 pack",
                "movie",
            ]
        );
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

    #[test]
    fn history_json_orders_most_recent_first_ties_later_on_disk_first_and_nulls_are_explicit() {
        use crate::history::HistoryEntry;

        // Arrange: on-disk order is Sintel, Dark, Other, Tie Episode.
        let entries = vec![
            HistoryEntry::movie("Sintel", 100),
            HistoryEntry::episode("Dark", Some(1), Some(2), 300).with_position(Some(3723)),
            HistoryEntry::movie("Other Film", 200).with_position(Some(60)),
            HistoryEntry::episode("Tie Show", Some(2), Some(1), 200),
        ];

        // Act
        let text = history_json(&entries);
        let value: serde_json::Value =
            serde_json::from_str(&text).expect("history_json emits valid JSON");
        let listed = value["entries"].as_array().expect("entries array");

        // Assert: played_at descending; the 200 tie puts the later
        // on-disk entry ("Tie Show") before "Other Film".
        let titles: Vec<&str> = listed
            .iter()
            .map(|entry| entry["title"].as_str().expect("title"))
            .collect();
        assert_eq!(titles, ["Dark", "Tie Show", "Other Film", "Sintel"]);

        let dark = &listed[0];
        assert_eq!(dark["kind"], "episode");
        assert_eq!(dark["season"], 1);
        assert_eq!(dark["episode"], 2);
        assert_eq!(dark["played_at"], 300);
        assert_eq!(dark["position_secs"], 3723);

        let tie_show = &listed[1];
        assert_eq!(tie_show["kind"], "episode");
        assert_eq!(tie_show["season"], 2);
        assert_eq!(tie_show["episode"], 1);
        assert!(tie_show["position_secs"].is_null());

        let sintel = &listed[3];
        assert_eq!(sintel["kind"], "movie");
        assert!(sintel["season"].is_null());
        assert!(sintel["episode"].is_null());
        assert!(sintel["position_secs"].is_null());
        assert_eq!(sintel["played_at"], 100);

        // Empty history is exactly the documented empty shape.
        assert_eq!(history_json(&[]), "{\"entries\":[]}");
    }

    #[test]
    fn visible_history_entries_hides_blank_and_adult_for_both_text_and_json_paths() {
        use crate::history::HistoryEntry;

        let entries = vec![
            HistoryEntry::movie("Sintel", 100),
            HistoryEntry::movie("", 400),
            HistoryEntry::movie("Hot.Porn.Stars.XXX.2023", 300),
            HistoryEntry::episode("Dark", Some(1), Some(2), 200),
        ];

        // The display filter the `history` command applies before both
        // the text loop and `history_json` (history file untouched).
        let visible = visible_history_entries(&entries, false);
        let titles: Vec<&str> = visible.iter().map(|entry| entry.title.as_str()).collect();
        assert_eq!(titles, ["Sintel", "Dark"]);

        // JSON path over the filtered entries excludes hidden rows.
        let text = history_json(&visible);
        let value: serde_json::Value =
            serde_json::from_str(&text).expect("history_json emits valid JSON");
        let listed = value["entries"].as_array().expect("entries array");
        let json_titles: Vec<&str> = listed
            .iter()
            .map(|entry| entry["title"].as_str().expect("title"))
            .collect();
        assert_eq!(json_titles, ["Dark", "Sintel"]);

        // Text path over the filtered entries applies the same filter.
        let text_titles: Vec<&str> = sorted_history_entries(&visible)
            .iter()
            .map(|entry| entry.title.as_str())
            .collect();
        assert_eq!(text_titles, ["Dark", "Sintel"]);

        // Admin override lifts every direction.
        let visible = visible_history_entries(&entries, true);
        assert_eq!(visible.len(), 4);
    }

    /// A report with every tool present, for the pure renderers.
    fn doctor_report() -> DoctorReport {
        DoctorReport {
            playr_version: "1.9.0",
            player: DoctorPlayer {
                bin: "vlc".to_string(),
                found: true,
            },
            ytdlp: DoctorYtDlp {
                bin: Some("yt-dlp".to_string()),
                kind: Some("system"),
                version: Some("2026.12.06".to_string()),
            },
            ffmpeg: DoctorFfmpeg {
                bin: Some("ffmpeg".to_string()),
                kind: Some("system"),
                version: Some("ffmpeg version 7.1".to_string()),
            },
            vpn: DoctorVpn {
                present: true,
                interface: Some("wg0".to_string()),
                configured: Some("wg0".to_string()),
                interfaces: vec!["wg0".to_string(), "eth0".to_string()],
            },
            history: DoctorHistory {
                path: "/tmp/history.json".to_string(),
                exists: true,
            },
            embedded_torrent: cfg!(feature = "embedded-torrent"),
        }
    }

    #[test]
    fn doctor_json_emits_the_full_schema_with_explicit_nulls() {
        let report = doctor_report();
        let value: serde_json::Value =
            serde_json::from_str(&doctor_json(&report)).expect("doctor_json emits valid JSON");

        assert_eq!(value["playr_version"], "1.9.0");
        assert_eq!(value["player"]["bin"], "vlc");
        assert_eq!(value["player"]["found"], true);
        // The player is never version-probed in v1.
        assert!(value["player"]["version"].is_null());
        assert_eq!(value["ytdlp"]["bin"], "yt-dlp");
        assert_eq!(value["ytdlp"]["kind"], "system");
        assert_eq!(value["ytdlp"]["found"], true);
        assert_eq!(value["ytdlp"]["version"], "2026.12.06");
        assert_eq!(value["ffmpeg"]["bin"], "ffmpeg");
        assert_eq!(value["ffmpeg"]["kind"], "system");
        assert_eq!(value["ffmpeg"]["found"], true);
        assert_eq!(value["ffmpeg"]["version"], "ffmpeg version 7.1");
        assert_eq!(value["vpn"]["present"], true);
        assert_eq!(value["vpn"]["interface"], "wg0");
        assert_eq!(value["vpn"]["configured"], "wg0");
        assert_eq!(
            value["vpn"]["interfaces"],
            serde_json::json!(["wg0", "eth0"])
        );
        assert_eq!(value["history"]["path"], "/tmp/history.json");
        assert_eq!(value["history"]["exists"], true);
        assert_eq!(
            value["features"]["embedded_torrent"],
            cfg!(feature = "embedded-torrent")
        );
    }

    #[test]
    fn doctor_json_missing_tools_are_null_and_not_found() {
        let mut report = doctor_report();
        report.ytdlp = DoctorYtDlp {
            bin: None,
            kind: None,
            version: None,
        };
        report.ffmpeg = DoctorFfmpeg {
            bin: None,
            kind: None,
            version: None,
        };
        // Present-but-unnamed VPN: present, but no interface name.
        report.vpn = DoctorVpn {
            present: true,
            interface: None,
            configured: None,
            interfaces: Vec::new(),
        };
        report.history.exists = false;

        let value: serde_json::Value =
            serde_json::from_str(&doctor_json(&report)).expect("doctor_json emits valid JSON");

        for tool in ["ytdlp", "ffmpeg"] {
            assert_eq!(value[tool]["found"], false, "{tool} must be not found");
            assert!(value[tool]["bin"].is_null(), "{tool}.bin must be null");
            assert!(value[tool]["kind"].is_null(), "{tool}.kind must be null");
            assert!(
                value[tool]["version"].is_null(),
                "{tool}.version must be null"
            );
        }
        assert_eq!(value["vpn"]["present"], true);
        assert!(value["vpn"]["interface"].is_null());
        assert!(value["vpn"]["configured"].is_null());
        assert_eq!(value["history"]["exists"], false);
    }

    #[test]
    fn doctor_json_managed_ffmpeg_reports_path_kind_and_raw_version() {
        let mut report = doctor_report();
        report.ffmpeg = DoctorFfmpeg {
            bin: Some("/tools/ffmpeg".to_string()),
            kind: Some("managed"),
            // A system ffmpeg whose probe fails keeps bin/kind with a
            // null version; the managed path carries its raw probe.
            version: None,
        };
        let value: serde_json::Value =
            serde_json::from_str(&doctor_json(&report)).expect("doctor_json emits valid JSON");
        assert_eq!(value["ffmpeg"]["bin"], "/tools/ffmpeg");
        assert_eq!(value["ffmpeg"]["kind"], "managed");
        assert_eq!(value["ffmpeg"]["found"], true);
        assert!(value["ffmpeg"]["version"].is_null());
    }

    #[test]
    fn doctor_text_renders_the_legacy_five_lines() {
        let text = doctor_text(&doctor_report());
        assert_eq!(
            text,
            "player: vlc (found)\n\
             yt-dlp: yt-dlp (system) 2026.12.06\n\
             ffmpeg: ffmpeg (system) ffmpeg version 7.1\n\
             vpn interface: present (wg0)\n\
             history: /tmp/history.json\n"
        );
    }

    #[test]
    fn doctor_text_missing_tools_and_present_but_unnamed_vpn() {
        let mut report = doctor_report();
        report.player.found = false;
        report.ytdlp = DoctorYtDlp {
            bin: None,
            kind: None,
            version: None,
        };
        report.ffmpeg = DoctorFfmpeg {
            bin: Some("ffmpeg".to_string()),
            kind: Some("system"),
            version: None,
        };
        report.vpn = DoctorVpn {
            present: true,
            interface: None,
            configured: None,
            interfaces: Vec::new(),
        };

        // Missing lines keep their legacy wording; a probe-less
        // ffmpeg has no trailing version suffix; the unnamed VPN
        // keeps the legacy `present (present)` literal.
        assert_eq!(
            doctor_text(&report),
            "player: vlc (not found)\n\
             yt-dlp: MISSING (run `playr setup` to install one)\n\
             ffmpeg: ffmpeg (system)\n\
             vpn interface: present (present)\n\
             history: /tmp/history.json\n"
        );

        report.vpn.present = false;
        assert!(doctor_text(&report).contains("vpn interface: not present\n"));
    }

    #[test]
    fn history_line_formats_episode_suffix_resume_and_played_at() {
        use crate::history::HistoryEntry;

        // Arrange / Assert (independently computed expectations).
        let movie = HistoryEntry::movie("Sintel", 100).with_position(Some(3723));
        assert_eq!(
            history_line(1, &movie),
            "1. Sintel · resume 1:02:03 · played 100"
        );

        let episode = HistoryEntry::episode("Dark", Some(1), Some(2), 200);
        assert_eq!(
            history_line(2, &episode),
            "2. Dark S01E02 · resume none · played 200"
        );

        let zero = HistoryEntry::movie("Zero", 0).with_position(Some(0));
        assert_eq!(
            history_line(3, &zero),
            "3. Zero · resume 0:00:00 · played 0"
        );

        let long = HistoryEntry::movie("Long", 5).with_position(Some(90_061));
        assert_eq!(
            history_line(4, &long),
            "4. Long · resume 25:01:01 · played 5"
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
            source_name: None,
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
    fn hits_json_maps_every_hit_source() {
        use crate::error::Engine;
        use crate::search::HitSource;

        let base = |title: &str| Hit {
            title: title.to_string(),
            year: Some(2010),
            downloads: 7,
            seeds: 42,
            quality: Some(1080),
            season: Some(1),
            episode: Some(2),
            episode_end: Some(3),
            is_pack: true,
            source_name: None,
            source: HitSource::Archive {
                identifier: "unused".to_string(),
            },
        };
        let mut magnet_hit = base("Magnet Film");
        magnet_hit.source = HitSource::Magnet {
            magnet: "magnet:?xt=urn:btih:abc".to_string(),
            engine: Engine::Knaben,
        };
        let mut page_hit = base("Page Film");
        page_hit.source = HitSource::Page {
            url: "https://1337x.example/page".to_string(),
            engine: Engine::X1337,
        };
        let mut archive_hit = base("Sintel");
        archive_hit.source = HitSource::Archive {
            identifier: "sintel".to_string(),
        };

        let text = hits_json(
            "sintel",
            Some(2),
            Some(5),
            &[
                (magnet_hit, Some("Episode Title".to_string())),
                (page_hit, None),
                (archive_hit, None),
            ],
        );
        let value: serde_json::Value =
            serde_json::from_str(&text).expect("hits_json emits valid JSON");
        // Effective season/episode pass through untouched (they differ
        // from the per-hit values on purpose).
        assert_eq!(value["query"], "sintel");
        assert_eq!(value["season"], 2);
        assert_eq!(value["episode"], 5);

        let matches = value["matches"].as_array().expect("matches array");
        assert_eq!(matches.len(), 3);

        let magnet = &matches[0];
        assert_eq!(magnet["index"], 1);
        assert_eq!(magnet["title"], "Magnet Film");
        assert_eq!(magnet["episode_title"], "Episode Title");
        assert_eq!(magnet["year"], 2010);
        assert_eq!(magnet["season"], 1);
        assert_eq!(magnet["episode"], 2);
        assert_eq!(magnet["episode_end"], 3);
        assert_eq!(magnet["is_pack"], true);
        assert_eq!(magnet["quality"], 1080);
        assert_eq!(magnet["seeds"], 42);
        assert_eq!(magnet["downloads"], 7);
        assert_eq!(magnet["source"], "magnet");
        assert_eq!(magnet["engine"], "Knaben");
        assert_eq!(magnet["magnet"], "magnet:?xt=urn:btih:abc");
        assert!(magnet["page_url"].is_null());
        assert!(magnet["identifier"].is_null());

        let page = &matches[1];
        assert_eq!(page["index"], 2);
        assert_eq!(page["source"], "page");
        assert_eq!(page["engine"], "1337x");
        assert_eq!(page["page_url"], "https://1337x.example/page");
        assert!(page["magnet"].is_null());
        assert!(page["identifier"].is_null());
        assert!(page["episode_title"].is_null());

        let archive = &matches[2];
        assert_eq!(archive["index"], 3);
        assert_eq!(archive["source"], "archive");
        assert_eq!(archive["engine"], "Archive");
        assert_eq!(archive["identifier"], "sintel");
        assert!(archive["magnet"].is_null());
        assert!(archive["page_url"].is_null());
    }

    #[test]
    fn hits_json_emits_nulls_for_absent_optionals() {
        use crate::search::HitSource;

        let hit = Hit {
            title: "Sintel".to_string(),
            year: None,
            downloads: 0,
            seeds: 0,
            quality: None,
            season: None,
            episode: None,
            episode_end: None,
            is_pack: false,
            source_name: None,
            source: HitSource::Archive {
                identifier: "sintel".to_string(),
            },
        };
        let text = hits_json("Sintel", None, None, &[(hit, None)]);
        let value: serde_json::Value =
            serde_json::from_str(&text).expect("hits_json emits valid JSON");
        assert!(value["season"].is_null());
        assert!(value["episode"].is_null());
        let match_value = &value["matches"][0];
        assert!(match_value["episode_title"].is_null());
        assert!(match_value["year"].is_null());
        assert!(match_value["season"].is_null());
        assert!(match_value["episode"].is_null());
        assert!(match_value["episode_end"].is_null());
        assert!(match_value["quality"].is_null());
        assert_eq!(match_value["is_pack"], false);
        assert_eq!(match_value["seeds"], 0);
        assert_eq!(match_value["downloads"], 0);
        assert_eq!(
            match_value["describe"], match_value["title"],
            "an archive hit's describe carries no engine tags"
        );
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
    fn magnet_moderation_texts_decode_dn_and_tracker_hosts() {
        let magnet = "magnet:?xt=urn:btih:ABC123\
                      &dn=Hot+Room%20Remix%20%282024%29\
                      &tr=udp%3A%2F%2Ftracker.example.com%3A1337%2Fannounce\
                      &tr=https://bad.example.org:443/announce";
        assert_eq!(magnet_dn(magnet).as_deref(), Some("Hot Room Remix (2024)"));
        assert_eq!(
            magnet_tracker_hosts(magnet),
            ["tracker.example.com", "bad.example.org"]
        );
        // No dn / no trackers: empty texts, still a gated magnet kind.
        let bare = "magnet:?xt=urn:btih:ABC123";
        assert_eq!(magnet_dn(bare), None);
        assert_eq!(magnet_tracker_hosts(bare), Vec::<String>::new());
        assert_eq!(
            target_moderation_texts(bare),
            Some((Vec::new(), Vec::new()))
        );
    }

    #[test]
    fn url_moderation_texts_use_all_path_segments_query_fragment_and_host() {
        let url = "https://cdn.example.com/films/Some%20Film%20%282024%29/movie.mp4?token=x#t=1";
        // The tail helper itself is unchanged (last `count` segments).
        assert_eq!(url_path_tail(url, 2), ["Some Film (2024)", "movie.mp4"]);
        assert_eq!(url_path_tail(url, 1), ["movie.mp4"]);
        assert_eq!(
            url_path_all(url),
            ["films", "Some Film (2024)", "movie.mp4"]
        );
        // Query and fragment tokenize on non-alphanumeric boundaries.
        assert_eq!(url_query_fragment_texts(url), ["token x", "t 1"]);
        assert_eq!(host_from_url(url).as_deref(), Some("cdn.example.com"));
        assert_eq!(
            host_from_url("https://user:pw@example.com:8443/a"),
            Some("example.com".to_string())
        );
        // Gate texts: every path segment joined, then query, then
        // fragment; the host is the only source.
        assert_eq!(
            target_moderation_texts(url),
            Some((
                vec![
                    "films Some Film (2024) movie.mp4".to_string(),
                    "token x".to_string(),
                    "t 1".to_string(),
                ],
                vec!["cdn.example.com".to_string()],
            ))
        );
        // Pathless URLs yield no path segments (but a query still
        // yields its token text).
        assert_eq!(
            url_path_tail("https://example.com", 2),
            Vec::<String>::new()
        );
        assert_eq!(
            url_path_tail("https://example.com/?v=abc", 2),
            Vec::<String>::new()
        );
        assert_eq!(
            target_moderation_texts("https://example.com/?v=abc"),
            Some((vec!["v abc".to_string()], vec!["example.com".to_string()]))
        );
    }

    #[test]
    fn adult_terms_in_early_path_segments_query_and_fragment_block() {
        // GAP 1: an adult term outside the last two path segments, or
        // only in the query/fragment, must block the early gate.
        for target in [
            "https://cdn.example.com/x/porn/2024/file.mp4",
            "https://cdn.example.com/porn/films/Sintel.mp4",
            // A phrase spanning a segment boundary (joined path).
            "https://cdn.example.com/sex/tape/file.mp4",
            "https://cdn.example.com/films/Sintel.mp4?q=porn",
            "https://example.com/watch?v=123&title=Hot.Porn.Stars",
            "https://cdn.example.com/films/Sintel.mp4#porn",
            "https://cdn.example.com/films/Sintel.mp4?next=/x/hentai/y.mp4",
        ] {
            let error = ensure_target_allowed(&cli(target), target)
                .expect_err("adult term anywhere in the URL must block");
            assert!(
                matches!(error, Error::ModerationBlocked { .. }),
                "{target}: {error:?}"
            );
            assert!(!error.is_usage(), "{target} must not be a usage error");
            assert_eq!(error.exit_code(), std::process::ExitCode::from(3));
        }
        // Fail-closed: a path with no classifiable token is
        // `Uncertain`, never silently allowed.
        let punct_only = "https://example.com/---";
        let error = ensure_target_allowed(&cli(punct_only), punct_only)
            .expect_err("punctuation-only path must fail closed");
        assert!(matches!(error, Error::ModerationBlocked { .. }));
    }

    #[test]
    fn benign_urls_with_numbers_and_queries_pass_the_early_gate() {
        for target in [
            "https://example.com/docs/v1/guide?version=2&page=10#section-3",
            "https://cdn.example.com/films/Sintel%202010.mp4?token=abc123&expires=1893456000",
            "https://example.com/?v=abc123",
            "https://example.com/watch?v=dQw4w9WgXcQ",
            "http://127.0.0.1:3347/api/v1/torrent/abc/stream/5",
        ] {
            ensure_target_allowed(&cli(target), target).expect("benign URL must pass the gate");
        }
    }

    #[test]
    fn resolved_moderation_detail_gates_resolved_url_and_title() {
        // An adult term anywhere in the resolved URL blocks, even
        // when the input page URL was benign.
        for url in [
            "https://cdn.example.com/media/porn/clip.mp4",
            "https://cdn.example.com/clip.mp4?title=porn",
            "https://cdn.example.com/clip.mp4#hentai",
            "https://pornhub.example.com/clip.mp4",
        ] {
            assert!(
                resolved_moderation_detail(false, url, None).is_some(),
                "resolved URL must block: {url}"
            );
        }
        // A resolved title blocks even behind a benign URL (the
        // helper accepts a title when a resolver surfaces one; the
        // current probe API passes `None`).
        assert!(resolved_moderation_detail(
            false,
            "https://cdn.example.com/clip.mp4",
            Some("Hot Porn Stars"),
        )
        .is_some());
        // Benign resolved URL + title allow; the admin-gated
        // `allow_adult` (already effective-gated by the caller)
        // allows anything.
        assert_eq!(
            resolved_moderation_detail(
                false,
                "https://cdn.example.com/films/Sintel.mp4?token=abc123",
                Some("Sintel 2010"),
            ),
            None
        );
        assert_eq!(
            resolved_moderation_detail(
                true,
                "https://cdn.example.com/media/porn/clip.mp4",
                Some("Hot Porn Stars"),
            ),
            None
        );
        // The CLI-facing wrapper hard-fails blocked resolutions with
        // ModerationBlocked (exit 3) and passes benign ones.
        let blocked = "https://cdn.example.com/media/porn/clip.mp4";
        let error = ensure_resolved_allowed(&cli(blocked), blocked, None)
            .expect_err("blocked resolved URL must hard-fail");
        assert!(matches!(error, Error::ModerationBlocked { .. }));
        assert!(!error.is_usage());
        assert_eq!(error.exit_code(), std::process::ExitCode::from(3));
        let benign = "https://cdn.example.com/films/Sintel.mp4";
        ensure_resolved_allowed(&cli(benign), benign, None).expect("benign resolved URL passes");
    }

    #[test]
    fn merge_url_list_gates_every_url() {
        let benign_video = "https://cdn.example.com/films/Sintel-video.mp4".to_string();
        let benign_audio = "https://cdn.example.com/films/Sintel-audio.m4a".to_string();
        let adult_audio = "https://cdn.example.com/media/porn/audio.m4a".to_string();

        // All-benign merge URLs pass.
        ensure_resolved_urls_allowed(
            &cli("https://example.com/watch/1"),
            &[benign_video.clone(), benign_audio.clone()],
        )
        .expect("benign merge URLs pass");

        // An adult URL anywhere in the merge list blocks (exit 3,
        // non-usage), even when the first URL is benign.
        let error = ensure_resolved_urls_allowed(
            &cli("https://example.com/watch/1"),
            &[benign_video, adult_audio],
        )
        .expect_err("adult merge URL must hard-fail");
        assert!(matches!(error, Error::ModerationBlocked { .. }));
        assert!(!error.is_usage());
        assert_eq!(error.exit_code(), std::process::ExitCode::from(3));

        // And when it is first, too (no ordering shortcut).
        let error = ensure_resolved_urls_allowed(
            &cli("https://example.com/watch/1"),
            &[
                "https://cdn.example.com/media/porn/audio.m4a".to_string(),
                benign_audio,
            ],
        )
        .expect_err("adult first merge URL must hard-fail");
        assert!(matches!(error, Error::ModerationBlocked { .. }));
    }

    #[test]
    fn best_effort_probe_gate_blocks_adult_and_swallows_probe_errors() {
        let cli = cli("https://example.com/watch/1");
        // Ok probe carrying an adult URL (single or among merge URLs)
        // hard-blocks with exit 3.
        for probe in [
            Probe::Single("https://cdn.example.com/media/porn/clip.mp4".to_string()),
            Probe::Merge(vec![
                "https://cdn.example.com/films/Sintel-video.mp4".to_string(),
                "https://cdn.example.com/media/porn/audio.m4a".to_string(),
            ]),
        ] {
            let error = gate_best_effort_probe(&cli, Ok(probe))
                .expect_err("adult probed URL must hard-fail");
            assert!(matches!(error, Error::ModerationBlocked { .. }));
            assert!(!error.is_usage());
            assert_eq!(error.exit_code(), std::process::ExitCode::from(3));
        }
        // Ok benign probe passes.
        gate_best_effort_probe(
            &cli,
            Ok(Probe::Merge(vec![
                "https://cdn.example.com/films/Sintel-video.mp4".to_string(),
                "https://cdn.example.com/films/Sintel-audio.m4a".to_string(),
            ])),
        )
        .expect("benign probe passes");
        // Err probe falls through (heal/live paths own the real error).
        gate_best_effort_probe(&cli, Err(Error::YtDlpNoUrl))
            .expect("probe failure must fall through");
        gate_best_effort_probe(
            &cli,
            Err(Error::YtDlpFailed {
                detail: "outdated".to_string(),
            }),
        )
        .expect("outdated probe failure must fall through to heal path");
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

    #[test]
    fn empty_merge_resolution_fails_closed() {
        let error = ensure_probe_allowed(
            &cli("https://example.com/watch/1"),
            &Probe::Merge(Vec::new()),
        )
        .expect_err("empty merge resolution must fail closed");
        assert!(matches!(error, Error::ModerationBlocked { .. }));
        assert_eq!(error.exit_code(), std::process::ExitCode::from(3));
    }

    #[test]
    fn allow_adult_flag_without_admin_env_still_blocks_probes() {
        // `--allow-adult` alone never counts: only
        // PLAYR_MODERATION_ADMIN=1 lifts the gate (tests must not
        // mutate that env var; the allow direction is proven at the
        // `resolved_moderation_detail` level above).
        let mut adult_cli = cli("https://example.com/watch/1");
        adult_cli.allow_adult = true;
        let error = ensure_probe_allowed(
            &adult_cli,
            &Probe::Single("https://cdn.example.com/media/porn/clip.mp4".to_string()),
        )
        .expect_err("user flag alone must not lift the resolved gate");
        assert!(matches!(error, Error::ModerationBlocked { .. }));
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
    fn local_moderation_texts_use_stem_and_parent_dir() {
        assert_eq!(
            local_path_texts("/home/user/Videos/Some.Film.2024.mkv"),
            ["Some.Film.2024", "Videos"]
        );
        assert_eq!(local_path_texts("movie.mp4"), ["movie"]);
        // Existing path kind: the texts are the local ones.
        let dir = std::env::temp_dir();
        let file = dir.join("PlayrGateProbe.mkv");
        std::fs::write(&file, b"").expect("probe file");
        let texts = target_moderation_texts(&file.to_string_lossy());
        let _ = std::fs::remove_file(&file);
        assert_eq!(
            texts,
            Some((
                vec![
                    "PlayrGateProbe".to_string(),
                    dir.file_name()
                        .expect("temp dir name")
                        .to_string_lossy()
                        .into_owned(),
                ],
                Vec::new(),
            ))
        );
    }

    #[test]
    fn bare_titles_skip_the_early_gate_and_clean_targets_pass_it() {
        // A bare title is not a direct target: no early texts.
        assert_eq!(target_moderation_texts("Sintel"), None);
        assert_eq!(target_moderation_texts("some.words.here"), None);
        // Clean direct targets pass the gate (no admin env in tests is
        // fine: Allow verdicts pass regardless).
        for target in [
            "https://cdn.example.com/films/Sintel%20%282010%29.mkv",
            "magnet:?xt=urn:btih:ABC123&dn=Sintel&tr=udp://tracker.example.com:1337/announce",
            // No dn and a clean tracker: the source denylist alone gates.
            "magnet:?xt=urn:btih:ABC123&tr=udp://tracker.example.com:1337/announce",
        ] {
            ensure_target_allowed(&cli(target), target).expect("clean target passes");
        }
        // Blocked direct targets fail fatal with ModerationBlocked,
        // for every spelling that reaches play/download/serve.
        for target in [
            "https://cdn.example.com/films/Hot.Porn.Stars.XXX.2023.mkv",
            "magnet:?xt=urn:btih:ABC123&dn=Hot.Porn.Stars.XXX.2023",
            "magnet:?xt=urn:btih:ABC123&dn=Sintel&tr=udp://pornhub.example.com:1337/announce",
        ] {
            let error = ensure_target_allowed(&cli(target), target).expect_err("blocked target");
            assert!(
                matches!(error, Error::ModerationBlocked { .. }),
                "{target}: {error:?}"
            );
            assert!(!error.is_usage(), "{target} must not be a usage error");
        }
    }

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

    #[test]
    fn effective_subtitle_prefers_explicit_cli_lang_over_memory() {
        let remembered = SubtitlePref::Lang("en".to_string());
        assert_eq!(
            effective_subtitle(Some("fr"), None, Some(&remembered)),
            (Some("fr".to_string()), None)
        );
    }

    #[test]
    fn effective_subtitle_prefers_explicit_cli_pick_over_memory() {
        let remembered = SubtitlePref::Lang("en".to_string());
        assert_eq!(
            effective_subtitle(None, Some(2), Some(&remembered)),
            (None, Some(2))
        );
        // An explicit pick of 0 (no subtitles) also beats a
        // remembered language.
        assert_eq!(
            effective_subtitle(None, Some(0), Some(&remembered)),
            (None, Some(0))
        );
    }

    #[test]
    fn effective_subtitle_applies_remembered_lang_only_when_cli_is_silent() {
        let remembered = SubtitlePref::Lang("en".to_string());
        assert_eq!(
            effective_subtitle(None, None, Some(&remembered)),
            (Some("en".to_string()), None)
        );
    }

    #[test]
    fn effective_subtitle_applies_remembered_none_as_pick_zero() {
        assert_eq!(
            effective_subtitle(None, None, Some(&SubtitlePref::None)),
            (None, Some(0))
        );
    }

    #[test]
    fn effective_subtitle_without_memory_or_cli_is_unchanged() {
        assert_eq!(effective_subtitle(None, None, None), (None, None));
    }

    #[test]
    fn effective_subtitle_explicit_lang_wins_over_remembered_none() {
        assert_eq!(
            effective_subtitle(Some("fr"), None, Some(&SubtitlePref::None)),
            (Some("fr".to_string()), None)
        );
        // Both CLI values given: returned unchanged, memory ignored.
        assert_eq!(
            effective_subtitle(Some("fr"), Some(2), Some(&SubtitlePref::None)),
            (Some("fr".to_string()), Some(2))
        );
    }
}
