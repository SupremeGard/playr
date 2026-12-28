use crate::cli::Cli;
use crate::error::{Error, Result};
use crate::ytdlp::YtDlp;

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
pub(super) fn version_suffix(bin: &str) -> String {
    crate::tools::probe_version(bin).map_or_else(String::new, |version| format!(" {version}"))
}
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
pub(crate) fn ensure_ytdlp(cli: &Cli, ytdlp: &mut YtDlp) -> Result<()> {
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
pub(super) fn should_heal_outdated(cli: &Cli, ytdlp: &YtDlp, detail: &str) -> bool {
    crate::ytdlp::is_outdated(detail) && outdated_heal_allowed(cli, ytdlp)
}
pub(crate) fn build_ytdlp(cli: &Cli) -> YtDlp {
    let mut args = cli.ytdlp_args.clone();
    if let Some(browser) = &cli.cookies {
        args.push("--cookies-from-browser".to_string());
        args.push(browser.clone());
    }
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
    let bin = crate::tools::resolve_ytdlp_bin(&cli.ytdlp_bin);
    YtDlp::new(bin, args)
}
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
    if generic && let Some(parent) = path.parent().and_then(std::path::Path::file_name) {
        return format!("{}/{}", parent.to_string_lossy(), file);
    }
    file
}

pub(crate) fn heal_outdated(cli: &Cli, ytdlp: &mut YtDlp, detail: &str) -> Result<bool> {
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
        let bare = YtDlp::new("yt-dlp", Vec::new());
        assert!(!should_heal_outdated(
            &cli("https://example.com/watch/1"),
            &bare,
            "ERROR: HTTP Error 403"
        ));
        let mut dry = cli("https://example.com/watch/1");
        dry.dry_run = true;
        assert!(!should_heal_outdated(
            &dry,
            &bare,
            "WARNING: You are using an outdated version of yt-dlp"
        ));
        let custom = YtDlp::new("/opt/custom/yt-dlp", Vec::new());
        assert!(!should_heal_outdated(
            &cli("https://example.com/watch/1"),
            &custom,
            "WARNING: You are using an outdated version of yt-dlp"
        ));
    }
}
