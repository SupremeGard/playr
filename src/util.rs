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

/// Whether a program is resolvable on `PATH`.
#[must_use]
pub(crate) fn command_exists(program: &str) -> bool {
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
}
