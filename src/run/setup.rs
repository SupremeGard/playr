//! `playr setup` and managed yt-dlp provisioning/healing.

use crate::cli::Cli;
use crate::error::{Error, Result};
use crate::ytdlp::YtDlp;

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
pub(super) fn setup(cli: &Cli) -> Result<()> {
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
pub(super) fn setup_ffmpeg() {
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
pub(super) fn version_suffix(bin: &str) -> String {
    crate::tools::probe_version(bin).map_or_else(String::new, |version| format!(" {version}"))
}
/// Label for a resolved yt-dlp binary in setup/doctor output.
pub(super) fn ytdlp_kind(resolved: &str, requested: &str) -> &'static str {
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
pub(super) fn ensure_ytdlp(cli: &Cli, ytdlp: &mut YtDlp) -> Result<()> {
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
pub(super) fn outdated_heal_allowed(cli: &Cli, ytdlp: &YtDlp) -> bool {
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
pub(super) fn should_heal_outdated(cli: &Cli, ytdlp: &YtDlp, detail: &str) -> bool {
    crate::ytdlp::is_outdated(detail) && outdated_heal_allowed(cli, ytdlp)
}
pub(super) fn build_ytdlp(cli: &Cli) -> YtDlp {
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
pub(super) fn display_name(path: &std::path::Path) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn cli(target: &str) -> Cli {
        use clap::Parser;
        Cli::parse_from(["playr", target])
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
}
