//! Small helpers shared by the subprocess wrappers.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::subprocess::{self, Bounds, Capture};

/// Deadline for the PATH lookup helper subprocess.
const COMMAND_EXISTS_TIMEOUT: Duration = Duration::from_secs(5);

/// Process-wide sequence for unique sibling temp files (issue #51):
/// every atomic write claims the next value, so successive/concurrent
/// saves in this process never share a temp path.
static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Sibling temp path for `target` with pid/nanos/seq uniqueness:
/// `<file_name>.<pid>.<nanos>.<seq>.tmp`. Mirrors the embedded-player
/// HTML naming in `vistora::app` (`create_new` there); predictable
/// fixed names opened with truncate would follow a pre-planted symlink.
#[must_use]
pub(crate) fn unique_temp_path(target: &Path, pid: u32, nanos: u128, seq: usize) -> PathBuf {
    let file_name = target.file_name().map_or_else(
        || "state.json".to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    target.with_file_name(format!("{file_name}.{pid}.{nanos}.{seq}.tmp"))
}

/// Creation permissions for [`atomic_write_unique`]: the semantic
/// replacement for an `owner_only` boolean. [`FileMode::User`] is
/// the default; [`FileMode::OwnerOnly`] creates the temp file `0600`
/// on unix (settings, which hold the TMDB key).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum FileMode {
    /// Normal creation permissions.
    #[default]
    User,
    /// Owner-only (`0600` on unix) from creation.
    OwnerOnly,
}

/// How [`title_score`] treats titles advertising a trailer, teaser,
/// or sample: the semantic replacement for a `reject_previews`
/// boolean. [`PreviewPolicy::Allow`] is the default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum PreviewPolicy {
    /// Score preview titles normally (archive/catalog searches).
    #[default]
    Allow,
    /// Preview titles score 0 unless the query asks for one.
    Reject,
}

/// Write `contents` to `target` atomically: a unique sibling temp file
/// opened with `create_new` (O_EXCL, so a pre-existing entry — symlink
/// included — at a guessed name fails/retries instead of being
/// followed or truncated), renamed over `target` on success, and
/// removed best-effort on any failure. Parent directory creation is
/// the caller's job.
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
pub(crate) fn atomic_write_unique(
    target: &Path,
    contents: &[u8],
    mode: FileMode,
) -> std::io::Result<()> {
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
        if let Err(error) = file.write_all(contents).and_then(|()| file.flush()) {
            let _ = std::fs::remove_file(&temp);
            return Err(error);
        }
        drop(file);
        if let Err(error) = std::fs::rename(&temp, target) {
            let _ = std::fs::remove_file(&temp);
            return Err(error);
        }
        return Ok(());
    }
    Err(last_error.unwrap_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "could not allocate a unique temp file name",
        )
    }))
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

/// Title-match score shared by the catalog and torrent ranking: exact
/// normalised title 3, prefix 2, substring 1, else 0.
///
/// With [`PreviewPolicy::Reject`], titles advertising a trailer/teaser/sample
/// score 0 unless the query itself asks for one (release names advertise
/// previews as readily as films; archive titles do not, so that search
/// passes [`PreviewPolicy::Allow`]).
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

/// Render a `Command` as a copy-pasteable line for `--dry-run`.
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
    // A report of exactly "ERROR:" would otherwise produce an empty detail.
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
pub(crate) fn command_exists(program: &str) -> bool {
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

/// Whether `program` (a bare name or a path) is found by searching the
/// Windows `PATH` with `PATHEXT` extensions. Pure apart from `is_file`
/// probes; factored over explicit dirs/exts for tests.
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

/// Windows `PATH` search for `program` using the process environment.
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
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn quotes_only_when_needed() {
        assert_eq!(shell_quote("mp4"), "mp4");
        assert_eq!(
            shell_quote("https://a.b/c?d=1&e=2"),
            "'https://a.b/c?d=1&e=2'"
        );
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn picks_the_error_line() {
        let report = "WARNING: noise\nERROR: Unsupported URL: https://x\n";
        assert_eq!(error_line(report), "Unsupported URL: https://x");

        let report = "ERROR: [generic] Unable to extract data\nsee docs\nDO NOT open issues for it";
        assert_eq!(error_line(report), "[generic] Unable to extract data");
    }

    #[test]
    fn classifies_unsupported_reports() {
        assert!(is_unsupported("ERROR: Unsupported URL: https://x/y"));
        assert!(is_unsupported("ERROR: [generic] no video formats found"));
        assert!(is_unsupported("... DO NOT open issues for it"));
        assert!(!is_unsupported(
            "ERROR: unable to download video data: HTTP Error 403"
        ));
    }

    #[test]
    fn scores_titles_exact_prefix_substring() {
        assert_eq!(title_score("Sintel", "sintel", PreviewPolicy::Allow), 3);
        assert_eq!(
            title_score("Sintel 2010", "sintel", PreviewPolicy::Allow),
            2
        );
        assert_eq!(
            title_score("The Sintel Cut", "sintel", PreviewPolicy::Allow),
            1
        );
        assert_eq!(title_score("Other Film", "sintel", PreviewPolicy::Allow), 0);
        // Previews score 0 only when the caller rejects them, and never
        // when the query itself asks for one.
        assert_eq!(
            title_score("Sintel Trailer", "sintel", PreviewPolicy::Reject),
            0
        );
        assert_eq!(
            title_score("Sintel Trailer", "sintel", PreviewPolicy::Allow),
            2
        );
        assert_eq!(
            title_score("Sintel Trailer", "sintel trailer", PreviewPolicy::Reject),
            3
        );
    }

    #[test]
    fn finds_programs_on_path() {
        assert!(command_exists("sh"));
        assert!(!command_exists("definitely-not-a-real-program-xyz"));
    }

    proptest::proptest! {
        #[test]
        fn normalize_is_idempotent_and_canonical(text in ".*") {
            let normalized = normalize(&text);
            prop_assert_eq!(&normalized, &normalize(&normalized));
            prop_assert!(!normalized.starts_with(' '));
            prop_assert!(!normalized.ends_with(' '));
            prop_assert!(!normalized.contains("  "));
            prop_assert!(
                normalized.chars().all(|c| c == ' ' || c.is_alphanumeric())
            );
        }

        #[test]
        fn shell_quote_always_roundtrips(value in ".*") {
            let quoted = shell_quote(&value);
            if let Some(inner) = quoted.strip_prefix('\'').and_then(|q| q.strip_suffix('\'')) {
                let unescaped = inner.replace("'\\''", "'");
                prop_assert_eq!(unescaped, value);
            } else {
                prop_assert_eq!(&quoted, &value);
                prop_assert!(!value.is_empty());
            }
        }

        #[test]
        fn error_line_is_never_empty(text in ".*") {
            prop_assert!(!error_line(&text).is_empty());
        }

        #[test]
        fn title_score_is_bounded(title in ".*", needle in ".*", reject in any::<bool>()) {
            let normalized_needle = normalize(&needle);
            let previews = if reject {
                PreviewPolicy::Reject
            } else {
                PreviewPolicy::Allow
            };
            prop_assert!(title_score(&title, &normalized_needle, previews) <= 3);
        }
    }

    #[test]
    fn unique_temp_path_varies_with_seq_and_nanos() {
        // Issue #51: successive saves must not share a predictable temp
        // name (pid+nanos+seq), unlike the former fixed sibling names.
        let target = std::path::Path::new("/state/playr/history.json");
        let first = unique_temp_path(target, 42, 100, 0);
        let second = unique_temp_path(target, 42, 100, 1);
        let third = unique_temp_path(target, 42, 101, 0);
        assert_ne!(first, second);
        assert_ne!(first, third);
        assert_eq!(
            first.parent(),
            target.parent(),
            "temp stays a sibling of the target"
        );
    }

    #[test]
    fn atomic_write_unique_roundtrips_and_replaces() {
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("state.json");
        atomic_write_unique(&target, b"one", FileMode::User).expect("first write");
        atomic_write_unique(&target, b"two", FileMode::User).expect("second write");
        assert_eq!(std::fs::read(&target).expect("read"), b"two");
        // No temp files are left behind on success.
        let leftovers: Vec<_> = std::fs::read_dir(dir.path())
            .expect("read dir")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "temp leftovers: {leftovers:?}");
    }

    #[cfg(unix)]
    #[test]
    fn atomic_write_unique_owner_only_is_0600_from_creation() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().expect("tempdir");
        let target = dir.path().join("vistora-settings.json");
        atomic_write_unique(&target, b"{}", FileMode::OwnerOnly).expect("write");
        let mode = std::fs::metadata(&target)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    #[cfg(windows)]
    #[test]
    fn windows_path_search_finds_pathexe_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("vlc.exe"), b"").expect("fake exe");
        std::fs::write(dir.path().join("tool.cmd"), b"").expect("fake cmd");
        let dirs = vec![dir.path().to_path_buf()];
        let exts = vec![".exe".to_string(), ".cmd".to_string()];
        assert!(path_has_command(&dirs, &exts, "vlc"));
        assert!(path_has_command(&dirs, &exts, "tool"));
        assert!(!path_has_command(&dirs, &exts, "missing"));
        // Explicit paths check the file directly.
        assert!(path_has_command(
            &[],
            &exts,
            &dir.path().join("vlc.exe").to_string_lossy()
        ));
    }
}
