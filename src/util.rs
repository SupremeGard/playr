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

/// Render a `Command` as a copy-pasteable line for `--dry-run`.
#[must_use]
pub fn describe(command: &Command) -> String {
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
pub fn error_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| line.contains("ERROR:"))
        .or_else(|| text.lines().map(str::trim).find(|line| !line.is_empty()))
        .unwrap_or("yt-dlp failed")
        .trim_start_matches("ERROR:")
        .trim()
        .to_string()
}

/// Whether a yt-dlp failure means "there is nothing here to play at all".
///
/// These are permanent for the target, so retrying with another format
/// selector only wastes time.
#[must_use]
pub fn is_unsupported(text: &str) -> bool {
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

/// Whether a program is resolvable on `PATH`.
#[must_use]
pub fn command_exists(program: &str) -> bool {
    Command::new("sh")
        .arg("-c")
        .arg(format!("command -v -- {}", shell_quote(program)))
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(test)]
mod tests {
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
    fn finds_programs_on_path() {
        assert!(command_exists("sh"));
        assert!(!command_exists("definitely-not-a-real-program-xyz"));
    }
}
