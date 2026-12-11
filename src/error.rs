//! One typed error enum for the whole crate, with documented exit codes.
//!
//! Variants are matchable and carry exit-code semantics; where an underlying
//! error exists it is preserved with `#[source]` ([`Error::SearchJson`],
//! [`Error::TempDir`], [`Error::Io`]). The remaining `String` payloads are
//! context (subprocess stderr lines, "no magnet on this page") — splitting
//! each into its own variant would churn every call site without changing
//! any behaviour, since callers branch on the variant, not the text.

use std::path::PathBuf;
use std::process::ExitCode;

use thiserror::Error;

use crate::{EXIT_FAILURE, EXIT_UNSUPPORTED, EXIT_USAGE};

/// Crate-wide result type.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Everything that can go wrong, in terms a caller can match on.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum Error {
    /// The player command line was empty or malformed.
    #[error("{0}")]
    Usage(String),

    /// A `--quality` value outside the supported resolution range.
    #[error("invalid quality height \"{value}\": expected 144..=4320 (e.g. 720, 1080, 2160)")]
    InvalidHeight {
        /// The offending input, as supplied.
        value: String,
    },

    /// The player executable is not on `PATH`.
    #[error("player not found: {0} (try --player mpv)")]
    PlayerMissing(String),

    /// yt-dlp is needed for this target but is not installed.
    #[error(
        "yt-dlp is not installed; needed to resolve web pages (try --no-ytdlp for direct URLs)"
    )]
    YtDlpMissing,

    /// No yt-dlp extractor matches the target, or the page has no media.
    #[error(
        "could not resolve a stream at {target}\n  \
         yt-dlp: {detail}\n  \
         yt-dlp plays sites it has an extractor for, or direct media URLs\n  \
         (.mp4, .m3u8, .mpd). A page whose player is plain JavaScript has\n  \
         nothing for playr to hand to VLC."
    )]
    Unsupported {
        /// The URL that could not be resolved.
        target: String,
        /// The last meaningful line yt-dlp printed.
        detail: String,
    },

    /// yt-dlp ran but failed for a reason other than an unsupported URL.
    #[error("yt-dlp failed: {0}")]
    YtDlp(String),

    /// A title search or a catalog metadata request failed.
    #[error("search failed: {0}")]
    Search(String),

    /// A search service answered, but its response was not readable JSON.
    /// The underlying parse error stays available via `Error::source`.
    #[error("search failed: unreadable response from {service}: {source}")]
    SearchJson {
        /// Short service name used in the message (e.g. `archive.org`, `YTS`).
        service: &'static str,
        /// Underlying JSON parse failure.
        #[source]
        source: serde_json::Error,
    },

    /// A title search found nothing playable.
    #[error(
        "no playable match for \"{0}\" in the local library, YTS, 1337x Movies, or the Internet Archive film collection\n  \
         try different words, or pass a URL or a file directly"
    )]
    NoMatch(String),

    /// The bitplay executable needed for magnet links is not installed.
    #[error("bitplay not found: {0}\n  magnet links are played through bitplay; install it or pass --bitplay-bin")]
    BitPlayMissing(String),

    /// bitplay rejected the magnet or its player failed.
    #[error("bitplay failed: {0}")]
    BitPlay(String),

    /// The player exited with a non-zero status.
    #[error("{player} exited with status {status}")]
    PlayerFailed {
        /// Player executable name.
        player: String,
        /// Raw exit status as reported by the OS.
        status: String,
    },

    /// A download reported success but produced no file.
    #[error("yt-dlp did not report an output file")]
    MissingOutput,

    /// A temporary directory could not be created or cleaned up.
    #[error("temporary directory {path}: {source}")]
    TempDir {
        /// Directory involved.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// Wrapper for I/O failures around subprocesses and files.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl Error {
    /// Process exit code for this error.
    ///
    /// `0` is success, `1` a runtime failure, `2` bad usage, and `3` a target
    /// yt-dlp has no extractor for. Scripts can branch on these without
    /// parsing messages.
    pub fn exit_code(&self) -> ExitCode {
        let code = match self {
            Self::Usage(_) | Self::InvalidHeight { .. } => EXIT_USAGE,
            Self::Unsupported { .. } | Self::NoMatch(_) => EXIT_UNSUPPORTED,
            _ => EXIT_FAILURE,
        };
        ExitCode::from(code)
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error as _;

    use super::*;

    #[test]
    fn search_json_keeps_the_parse_error_as_source() {
        let source: serde_json::Error =
            serde_json::from_str::<serde_json::Value>("{").expect_err("invalid JSON");
        let error = Error::SearchJson {
            service: "archive.org",
            source,
        };
        // Same message and exit code the old stringified Search carried.
        assert!(
            error
                .to_string()
                .starts_with("search failed: unreadable response from archive.org: "),
            "{error}"
        );
        assert!(error.source().is_some());
        assert_eq!(error.exit_code(), ExitCode::from(EXIT_FAILURE));
    }
}
