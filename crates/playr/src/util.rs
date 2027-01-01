//! Small helpers shared by the subprocess wrappers.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::subprocess::{self, Bounds, Capture};

const COMMAND_EXISTS_TIMEOUT: Duration = Duration::from_secs(5);

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Sibling temp path for `target` with pid/nanos/seq uniqueness:
/// `<file_name>.<pid>.<nanos>.<seq>.tmp`. Unique names prevent truncating
/// a pre-planted symlink at a predictable fixed path.
#[must_use]
pub(crate) fn unique_temp_path(target: &Path, pid: u32, nanos: u128, seq: usize) -> PathBuf {
    let file_name = target.file_name().map_or_else(
        || "state.json".to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    target.with_file_name(format!("{file_name}.{pid}.{nanos}.{seq}.tmp"))
}

/// Creation permissions for [`atomic_write_unique`]: [`FileMode::User`] is
/// the default; [`FileMode::OwnerOnly`] creates the temp file `0600` on unix
/// (settings, which hold the TMDB key).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FileMode {
    /// Normal creation permissions.
    #[default]
    User,
    /// Owner-only (`0600` on unix) from creation.
    OwnerOnly,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum PreviewPolicy {
    #[default]
    Allow,
    Reject,
}

/// Write `contents` to `target` atomically and durably: a unique sibling
/// temp file opened with `create_new` (O_EXCL, so a pre-existing entry —
/// symlink included — at a guessed name fails/retries instead of being
/// followed or truncated) is written, flushed, and synced with
/// `std::fs::File::sync_all()` before being renamed over `target`, and
/// removed best-effort on any failure. After a successful rename the
/// containing parent directory is synced on unix so the new directory entry
/// is durable; on non-unix that parent sync is a documented no-op returning
/// `Ok(())` because directories are not opened as files. An empty parent path
/// resolves to `.`. Parent directory creation is the caller's job.
///
/// When `mode` is [`FileMode::OwnerOnly`] (settings, which hold the TMDB key), the
/// temp file is created `0600` on unix via
/// [`OpenOptionsExt::mode`](std::os::unix::fs::OpenOptionsExt::mode) —
/// applied at creation, i.e. *before* any content is written — and the
/// rename carries that mode onto `target`. Because every attempt uses
/// a fresh name, no stale temp can carry looser permissions through.
///
/// Retries a bounded number of times on name collision
/// (`AlreadyExists`); other errors return immediately.
///
/// # Errors
///
/// Returns the underlying I/O error when creating, writing, flushing,
/// syncing, or renaming the temporary file fails, or when syncing the
/// parent directory fails on unix.
pub fn atomic_write_unique(target: &Path, contents: &[u8], mode: FileMode) -> std::io::Result<()> {
    let mut last_error: Option<std::io::Error> = None;
    for _ in 0..16 {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let temp = unique_temp_path(target, std::process::id(), nanos, seq);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(not(unix))]
        let _ = mode;
        #[cfg(unix)]
        if matches!(mode, FileMode::OwnerOnly) {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        let mut file = match options.open(&temp) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                last_error = Some(error);
                continue;
            }
            Err(error) => return Err(error),
        };
        if let Err(error) = file
            .write_all(contents)
            .and_then(|()| file.flush())
            .and_then(|()| file.sync_all())
        {
            drop(file);
            let _ = std::fs::remove_file(&temp);
            return Err(error);
        }
        drop(file);
        if let Err(error) = std::fs::rename(&temp, target) {
            let _ = std::fs::remove_file(&temp);
            return Err(error);
        }
        sync_parent_dir(target)?;
        return Ok(());
    }
    Err(last_error.unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "could not allocate a unique temp file name",
        )
    }))
}

#[cfg_attr(
    not(unix),
    expect(
        clippy::missing_const_for_fn,
        clippy::unnecessary_wraps,
        reason = "non-Unix parent sync keeps the Unix fallible signature as a no-op for shared callers"
    )
)]
pub(crate) fn sync_parent_dir(target: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        let parent = target
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::File::open(parent)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = target;
        Ok(())
    }
}

/// Quote a string for display in a shell-like command line.
///
/// # Examples
///
/// ```
/// use playr::util::shell_quote;
///
/// assert_eq!(shell_quote("mp4"), "mp4");
/// assert_eq!(shell_quote("a b"), "'a b'");
/// ```
#[must_use]
pub fn shell_quote(value: &str) -> String {
    let safe = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=@%+,~".contains(c));
    if safe {
        value.to_string()
    } else {
        format!("'{}'", value.replace('\'', "'\\''"))
    }
}

/// Lowercase, punctuation folded to spaces, whitespace collapsed.
///
/// Used for both catalog titles and local filenames so "DC League of
/// Super-Pets" and "DC.League.of.Super.Pets.2022.1080p" compare sensibly.
///
/// # Examples
///
/// ```
/// use playr::util::normalize;
///
/// assert_eq!(normalize("DC.League  of Super-Pets!"), "dc league of super pets");
/// ```
#[must_use]
pub fn normalize(text: &str) -> String {
    let folded: String = text
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    folded
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[must_use]
pub(crate) fn title_score(title: &str, needle: &str, previews: PreviewPolicy) -> u8 {
    let title = normalize(title);
    let is_preview = matches!(previews, PreviewPolicy::Reject)
        && title
            .split_whitespace()
            .any(|word| ["trailer", "teaser", "sample"].contains(&word))
        && !needle
            .split_whitespace()
            .any(|word| ["trailer", "teaser", "sample"].contains(&word));
    if is_preview {
        return 0;
    }
    if title == needle {
        3
    } else if title.starts_with(needle) {
        2
    } else {
        u8::from(title.contains(needle))
    }
}

#[must_use]
pub(crate) fn describe(command: &Command) -> String {
    let mut parts = vec![shell_quote(&command.get_program().to_string_lossy())];
    parts.extend(
        command
            .get_args()
            .map(|arg| shell_quote(&arg.to_string_lossy())),
    );
    parts.join(" ")
}

/// Pull the useful line out of a multi-line yt-dlp report.
///
/// yt-dlp often ends with advice ("DO NOT open issues for it") after the real
/// `ERROR:` line, so the last line is frequently the wrong one.
#[must_use]
pub(crate) fn error_line(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| line.contains("ERROR:"))
        .or_else(|| text.lines().map(str::trim).find(|line| !line.is_empty()))
        .unwrap_or("yt-dlp failed")
        .trim_start_matches("ERROR:")
        .trim();
    if line.is_empty() {
        "yt-dlp failed".to_string()
    } else {
        line.to_string()
    }
}

/// Whether a yt-dlp failure means "there is nothing here to play at all".
///
/// These are permanent for the target, so retrying with another format
/// selector only wastes time.
#[must_use]
pub(crate) fn is_unsupported(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    [
        "unsupported url",
        "no suitable",
        "do not open issues",
        "unable to extract",
        "no video formats found",
        "unable to download webpage",
    ]
    .iter()
    .any(|needle| text.contains(needle))
}

/// Whether a program is resolvable on `PATH` (or, on Windows, at a
/// known default install location).
#[must_use]
pub fn command_exists(program: &str) -> bool {
    #[cfg(windows)]
    {
        if windows_program_on_path(program) || known_program_path(program).is_some() {
            return true;
        }
    }
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(format!("command -v -- {}", shell_quote(program)));
    let bounds = Bounds::deadline(COMMAND_EXISTS_TIMEOUT, Capture::Discard, Capture::Discard);
    subprocess::run(&mut command, bounds).is_ok_and(|output| output.status.success())
}

#[cfg(windows)]
fn path_has_command(dirs: &[std::path::PathBuf], exts: &[String], program: &str) -> bool {
    let as_path = std::path::Path::new(program);
    if as_path.components().count() > 1 {
        return as_path.is_file();
    }
    dirs.iter().any(|dir| {
        std::iter::once(String::new())
            .chain(exts.iter().cloned())
            .any(|ext| dir.join(format!("{program}{ext}")).is_file())
    })
}

#[cfg(windows)]
pub(crate) fn windows_program_on_path(program: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    let dirs: Vec<std::path::PathBuf> = std::env::split_paths(&path_var).collect();
    let exts: Vec<String> = std::env::var("PATHEXT").map_or_else(
        |_| vec![".exe".to_string(), ".cmd".to_string(), ".bat".to_string()],
        |value| {
            value
                .split(';')
                .map(|ext| ext.trim().to_ascii_lowercase())
                .filter(|ext| !ext.is_empty())
                .collect()
        },
    );
    path_has_command(&dirs, &exts, program)
}

/// Default install locations for well-known players on Windows whose
/// installers do not add them to `PATH` (VLC is the common case).
#[cfg(windows)]
pub(crate) fn known_program_path(program: &str) -> Option<std::path::PathBuf> {
    let bare = program.rsplit(['\\', '/']).next().unwrap_or(program);
    let stem = bare.strip_suffix(".exe").unwrap_or(bare);
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if stem.eq_ignore_ascii_case("vlc") {
        for var in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(var) {
                candidates.push(
                    std::path::PathBuf::from(base)
                        .join("VideoLAN")
                        .join("VLC")
                        .join("vlc.exe"),
                );
            }
        }
    } else if stem.eq_ignore_ascii_case("mpv") {
        if let Some(base) = std::env::var_os("ProgramFiles") {
            candidates.push(std::path::PathBuf::from(base).join("mpv").join("mpv.exe"));
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            candidates.push(
                std::path::PathBuf::from(profile)
                    .join("scoop")
                    .join("apps")
                    .join("mpv")
                    .join("current")
                    .join("mpv.exe"),
            );
        }
    } else {
        return None;
    }
    candidates.into_iter().find(|path| path.is_file())
}

#[cfg(test)]
mod tests;
