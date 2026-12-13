//! Small helpers shared by the subprocess wrappers.

use std::process::Command;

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
/// When `reject_previews` is set, titles advertising a trailer/teaser/sample
/// score 0 unless the query itself asks for one (release names advertise
/// previews as readily as films; archive titles do not, so that search
/// passes `false`).
#[must_use]
pub(crate) fn title_score(title: &str, needle: &str, reject_previews: bool) -> u8 {
    let title = normalize(title);
    let is_preview = reject_previews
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
    Command::new("sh")
        .arg("-c")
        .arg(format!("command -v -- {}", shell_quote(program)))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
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

/// Non-Windows stub: no known install locations. Only the Windows
/// callers reference it, so it is dead code off Windows.
#[cfg(not(windows))]
#[allow(dead_code)]
pub(crate) const fn known_program_path(_program: &str) -> Option<std::path::PathBuf> {
    None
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
        assert_eq!(title_score("Sintel", "sintel", false), 3);
        assert_eq!(title_score("Sintel 2010", "sintel", false), 2);
        assert_eq!(title_score("The Sintel Cut", "sintel", false), 1);
        assert_eq!(title_score("Other Film", "sintel", false), 0);
        // Previews score 0 only when the caller rejects them, and never
        // when the query itself asks for one.
        assert_eq!(title_score("Sintel Trailer", "sintel", true), 0);
        assert_eq!(title_score("Sintel Trailer", "sintel", false), 2);
        assert_eq!(title_score("Sintel Trailer", "sintel trailer", true), 3);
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
            prop_assert!(
                title_score(&title, &normalized_needle, reject) <= 3
            );
        }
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
