//! One typed error enum for the whole crate, with documented exit codes.
//!
//! Variants are matchable, structured, and carry exit-code semantics;
//! where an underlying error exists it is preserved with `#[source]`
//! ([`Error::SearchJson`], [`Error::TempDir`], [`Error::Io`]). The few
//! `String` fields that remain hold genuinely dynamic external text
//! (a subprocess's stderr line), with the failure kind in the variant name.

use std::path::PathBuf;
use std::process::ExitCode;

use thiserror::Error;

use crate::{EXIT_FAILURE, EXIT_UNSUPPORTED, EXIT_USAGE};

/// Crate-wide result type.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A torrent search engine that produced a hit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Engine {
    /// YTS.
    Yts,
    /// 1337x Movies.
    X1337,
    /// Knaben meta-search (aggregates many trackers).
    Knaben,
}

impl std::fmt::Display for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Engine::Yts => "YTS",
            Engine::X1337 => "1337x",
            Engine::Knaben => "Knaben",
        })
    }
}

/// Everything that can go wrong, in terms a caller can match on.
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum Error {
    /// The `--player` value contained no executable name.
    #[error("--player is empty")]
    EmptyPlayer,

    /// No target was given on the command line.
    #[error("nothing to play\n  give a URL, a file, or a title: playr \"film title\"")]
    NothingToPlay,

    /// `--print-url`, `--list-formats` or `--download` for a magnet link.
    #[error(
        "--print-url, --list-formats and --download are not supported for magnet links\n  \
         play the magnet instead, or use find --list to browse torrent matches"
    )]
    MagnetFlagsUnsupported,

    /// `--pick` named a match number that cannot be an index.
    #[error("--pick {pick} is not a valid match number")]
    InvalidPick {
        /// The invalid match number supplied.
        pick: u32,
    },

    /// `--pick` named a match beyond the number found.
    #[error("--pick {pick}: only {available} match(es) found; try --list")]
    PickOutOfRange {
        /// The match number supplied (1-based).
        pick: u32,
        /// How many matches were found.
        available: usize,
    },

    /// `--sub-pick` named a subtitle beyond the number found in the
    /// torrent.
    #[error("--sub-pick {pick}: only {available} subtitle(s) found")]
    SubtitlePickOutOfRange {
        /// The subtitle number supplied (1-based).
        pick: u32,
        /// How many subtitle candidates were found.
        available: u32,
    },

    /// `--print-url` for a stream that has no single URL.
    #[error("this stream needs video+audio merging, so it has no single URL")]
    StreamNeedsMerge,

    /// `--next`/`--continue` was given but no episode has been watched yet.
    #[error(
        "no watched episode to continue from\n  play a series episode first (e.g. playr \"show s01e01\")"
    )]
    NoWatchHistory,

    /// `--next` reached the end of a series (per episode metadata).
    #[error("no next episode after \"{title}\" S{season:02}E{episode:02} (the series has ended)")]
    SeriesFinished {
        /// Show title, cleaned.
        title: String,
        /// Last watched season.
        season: u32,
        /// Last watched episode.
        episode: u32,
    },

    /// `--next` could not verify a next episode: TVMaze was unreachable,
    /// does not know the show, or returned no episodes (issue #52).
    /// Unlike [`Error::SeriesFinished`], nothing confident is known, so
    /// playr refuses to guess `episode + 1`. Like `SeriesFinished` and
    /// `NoMatch`, there is nothing verified to play, so it exits with
    /// the unsupported-target code.
    #[error(
        "no verified next episode for \"{title}\" after S{season:02}E{episode:02}\n  \
         TVMaze did not provide a verified episode list for this series; \
         playr does not guess episode numbers"
    )]
    NoVerifiedNextEpisode {
        /// Show title, cleaned.
        title: String,
        /// Last watched season.
        season: u32,
        /// Last watched episode.
        episode: u32,
    },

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
    /// `detail` is yt-dlp's own error line.
    #[error("yt-dlp failed: {detail}")]
    YtDlpFailed {
        /// yt-dlp's error line.
        detail: String,
    },

    /// yt-dlp reported success but returned no URL.
    #[error("yt-dlp failed: yt-dlp returned no URL")]
    YtDlpNoUrl,

    /// Listing formats with yt-dlp failed.
    #[error("yt-dlp failed: format listing failed")]
    YtDlpFormatsFailed,

    /// Downloading with yt-dlp failed.
    #[error("yt-dlp failed: download failed")]
    YtDlpDownloadFailed,

    /// yt-dlp's stdout could not be captured for `--pipe`.
    #[error("yt-dlp failed: cannot capture yt-dlp output")]
    YtDlpStreamCapture,

    /// archive.org answered, but with no result list.
    #[error("search failed: archive.org returned no result list")]
    SearchNoResultList,

    /// A torrent detail page carried no magnet link.
    #[error("search failed: no magnet link found on the {engine} page {url}")]
    NoMagnetOnPage {
        /// Engine whose page was fetched.
        engine: Engine,
        /// Detail page URL.
        url: String,
    },

    /// An archive.org entry has no file list in its metadata.
    #[error("search failed: no file list for {identifier}")]
    SearchNoFileList {
        /// archive.org identifier.
        identifier: String,
    },

    /// A search request failed; `detail` names the URL and the HTTP or
    /// transport failure (for example an HTTP status code).
    #[error("search failed: {detail}")]
    SearchRequestFailed {
        /// Failure detail.
        detail: String,
    },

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
        "no playable match for \"{0}\" in the local library, Knaben, YTS, 1337x Movies, or the Internet Archive film collection\n  \
         try different words, or pass a URL or a file directly"
    )]
    NoMatch(String),

    /// The target was blocked by the strict adult-content filter at
    /// playback time: no player was launched, no torrent traffic was
    /// started, and nothing was downloaded or served. `detail` names
    /// the blocked title or source.
    #[error(
        "blocked by adult-content filter: {detail}\n  \
         strict family-safe mode does not allow this title"
    )]
    ModerationBlocked {
        /// The blocked title or source that triggered the filter.
        detail: String,
    },

    /// A magnet link could not be parsed (offline, before any torrent
    /// traffic). `detail` is the parser's own message.
    #[error("invalid magnet link: {detail}")]
    InvalidMagnet {
        /// Parser failure detail.
        detail: String,
    },

    /// No VPN interface is present, so torrent traffic was refused
    /// before it started (fail-closed). `wanted` describes the
    /// interface(s) that would have satisfied the gate. This is a
    /// usage error: no torrent copy can work without a VPN, so `find`
    /// does not fall through to the next hit.
    #[error(
        "VPN is not connected: no {wanted} interface found\n  \
         connect your VPN, pass --vpn-iface <name>, or pass --allow-no-vpn to proceed without one"
    )]
    TorrentVpnDown {
        /// Wanted interface name, or the accepted default names.
        wanted: String,
    },

    /// No peer served the torrent metadata within the timeout: the
    /// copy is almost certainly dead (stale seed counts are common).
    #[error(
        "torrent failed: timed out waiting for torrent metadata (no peer served it; the copy may be dead)"
    )]
    TorrentMetadataTimeout,

    /// The torrent resolved, but carries no playable video file.
    #[error("torrent failed: no playable video file in this torrent")]
    TorrentNoPlayableFile,

    /// `--torrent-file` matched no playable video file in the torrent
    /// (it matched nothing, or only non-video files). A copy failure,
    /// not a usage error, so `find` falls through to the next hit.
    #[error("torrent failed: no file matching \"{hint}\" in this torrent")]
    TorrentFileNotFound {
        /// The `--torrent-file` hint that matched no video file.
        hint: String,
    },

    /// The embedded torrent engine failed (session, add, stream).
    /// `detail` is the engine's own error text.
    #[error("torrent failed: {detail}")]
    TorrentFailed {
        /// Failure detail from the torrent engine.
        detail: String,
    },

    /// This build was compiled without the `embedded-torrent` feature,
    /// so magnet links cannot be played.
    #[error(
        "torrent failed: this build has no embedded torrent engine (rebuild with the default `embedded-torrent` feature)"
    )]
    EmbeddedTorrentDisabled,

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

    /// Downloading a self-provisioned tool failed.
    /// `detail` is the download error text (HTTP status or transport failure).
    #[error("failed to download {tool}: {detail}")]
    ToolDownloadFailed {
        /// Tool name, e.g. `yt-dlp`.
        tool: &'static str,
        /// Failure detail.
        detail: String,
    },

    /// A downloaded tool's SHA-256 did not match the pinned checksum, so
    /// it was refused rather than installed.
    #[error("checksum mismatch for downloaded {tool}; refusing to install it")]
    ToolChecksumMismatch {
        /// Tool name, e.g. `yt-dlp`.
        tool: &'static str,
    },

    /// A temporary directory could not be created or cleaned up.
    #[error("temporary directory {path}: {source}")]
    TempDir {
        /// Directory involved.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },

    /// A backup file is corrupt, has the wrong app/version, has a
    /// malformed section, or an import would overwrite an existing
    /// state file without `--force`. Nothing was written. This is a
    /// usage error: the caller supplied a bad file or omitted
    /// `--force`.
    #[error("invalid backup file: {detail}")]
    BackupInvalid {
        /// What is wrong with the backup (or why the import refused).
        detail: String,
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
            Self::EmptyPlayer
            | Self::NothingToPlay
            | Self::MagnetFlagsUnsupported
            | Self::InvalidPick { .. }
            | Self::PickOutOfRange { .. }
            | Self::SubtitlePickOutOfRange { .. }
            | Self::StreamNeedsMerge
            | Self::NoWatchHistory
            | Self::TorrentVpnDown { .. }
            | Self::BackupInvalid { .. }
            | Self::InvalidHeight { .. } => EXIT_USAGE,
            Self::Unsupported { .. }
            | Self::NoMatch(_)
            | Self::SeriesFinished { .. }
            | Self::NoVerifiedNextEpisode { .. }
            | Self::ModerationBlocked { .. } => EXIT_UNSUPPORTED,
            _ => EXIT_FAILURE,
        };
        ExitCode::from(code)
    }

    /// Whether this is a usage error (exit code 2): the caller's mistake,
    /// not a failure of the copy/tool being tried.
    #[must_use]
    pub(crate) const fn is_usage(&self) -> bool {
        matches!(
            self,
            Self::EmptyPlayer
                | Self::NothingToPlay
                | Self::MagnetFlagsUnsupported
                | Self::InvalidPick { .. }
                | Self::PickOutOfRange { .. }
                | Self::SubtitlePickOutOfRange { .. }
                | Self::StreamNeedsMerge
                | Self::NoWatchHistory
                | Self::TorrentVpnDown { .. }
                | Self::BackupInvalid { .. }
                | Self::InvalidHeight { .. }
        )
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

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "table-driven Display/exit-code pin covering every structured variant"
    )]
    fn structured_variants_preserve_messages_and_exit_codes() {
        let cases: [(Error, &str, u8); 21] = [
            (Error::EmptyPlayer, "--player is empty", EXIT_USAGE),
            (
                Error::NothingToPlay,
                "nothing to play\n  give a URL, a file, or a title: playr \"film title\"",
                EXIT_USAGE,
            ),
            (
                Error::MagnetFlagsUnsupported,
                "--print-url, --list-formats and --download are not supported for magnet links\n  \
                 play the magnet instead, or use find --list to browse torrent matches",
                EXIT_USAGE,
            ),
            (
                Error::TorrentVpnDown {
                    wanted: "tun0".to_string(),
                },
                "VPN is not connected: no tun0 interface found\n  \
                 connect your VPN, pass --vpn-iface <name>, or pass --allow-no-vpn to proceed without one",
                EXIT_USAGE,
            ),
            (
                Error::InvalidPick { pick: 0 },
                "--pick 0 is not a valid match number",
                EXIT_USAGE,
            ),
            (
                Error::PickOutOfRange {
                    pick: 9,
                    available: 2,
                },
                "--pick 9: only 2 match(es) found; try --list",
                EXIT_USAGE,
            ),
            (
                Error::SubtitlePickOutOfRange {
                    pick: 9,
                    available: 2,
                },
                "--sub-pick 9: only 2 subtitle(s) found",
                EXIT_USAGE,
            ),
            (
                Error::StreamNeedsMerge,
                "this stream needs video+audio merging, so it has no single URL",
                EXIT_USAGE,
            ),
            (
                Error::InvalidHeight {
                    value: "99999".to_string(),
                },
                "invalid quality height \"99999\": expected 144..=4320 (e.g. 720, 1080, 2160)",
                EXIT_USAGE,
            ),
            (
                Error::YtDlpFailed {
                    detail: "boom".to_string(),
                },
                "yt-dlp failed: boom",
                EXIT_FAILURE,
            ),
            (
                Error::YtDlpNoUrl,
                "yt-dlp failed: yt-dlp returned no URL",
                EXIT_FAILURE,
            ),
            (
                Error::YtDlpFormatsFailed,
                "yt-dlp failed: format listing failed",
                EXIT_FAILURE,
            ),
            (
                Error::YtDlpDownloadFailed,
                "yt-dlp failed: download failed",
                EXIT_FAILURE,
            ),
            (
                Error::YtDlpStreamCapture,
                "yt-dlp failed: cannot capture yt-dlp output",
                EXIT_FAILURE,
            ),
            (
                Error::SearchNoResultList,
                "search failed: archive.org returned no result list",
                EXIT_FAILURE,
            ),
            (
                Error::NoMagnetOnPage {
                    engine: Engine::X1337,
                    url: "https://1337x.to/torrent/1/x/".to_string(),
                },
                "search failed: no magnet link found on the 1337x page https://1337x.to/torrent/1/x/",
                EXIT_FAILURE,
            ),
            (
                Error::TorrentFailed {
                    detail: "boom".to_string(),
                },
                "torrent failed: boom",
                EXIT_FAILURE,
            ),
            (
                Error::TorrentFileNotFound {
                    hint: "S01E03".to_string(),
                },
                "torrent failed: no file matching \"S01E03\" in this torrent",
                EXIT_FAILURE,
            ),
            (
                Error::BackupInvalid {
                    detail: "version 2 is not supported (expected 1)".to_string(),
                },
                "invalid backup file: version 2 is not supported (expected 1)",
                EXIT_USAGE,
            ),
            (
                Error::ModerationBlocked {
                    detail: "\"Hot.Porn.Stars.XXX.2023\"".to_string(),
                },
                "blocked by adult-content filter: \"Hot.Porn.Stars.XXX.2023\"\n  \
                 strict family-safe mode does not allow this title",
                EXIT_UNSUPPORTED,
            ),
            (
                Error::NoVerifiedNextEpisode {
                    title: "Dark".to_string(),
                    season: 1,
                    episode: 2,
                },
                "no verified next episode for \"Dark\" after S01E02\n  \
                 TVMaze did not provide a verified episode list for this series; \
                 playr does not guess episode numbers",
                EXIT_UNSUPPORTED,
            ),
        ];
        for (error, message, code) in cases {
            assert_eq!(error.to_string(), message, "{error:?}");
            assert_eq!(error.exit_code(), ExitCode::from(code), "{error:?}");
            assert_eq!(error.is_usage(), code == EXIT_USAGE, "{error:?}");
        }
        assert_eq!(
            Error::TorrentMetadataTimeout.to_string(),
            "torrent failed: timed out waiting for torrent metadata (no peer served it; the copy may be dead)"
        );
        assert!(
            Error::TorrentVpnDown {
                wanted: "wg0".to_string()
            }
            .is_usage()
        );
        assert_eq!(
            Error::NoWatchHistory.to_string(),
            "no watched episode to continue from\n  play a series episode first (e.g. playr \"show s01e01\")"
        );
        assert!(Error::NoWatchHistory.is_usage());
        assert_eq!(
            Error::SeriesFinished {
                title: "Dark".to_string(),
                season: 3,
                episode: 8,
            }
            .to_string(),
            "no next episode after \"Dark\" S03E08 (the series has ended)"
        );
        assert!(
            !Error::SeriesFinished {
                title: "Dark".to_string(),
                season: 3,
                episode: 8,
            }
            .is_usage()
        );
        assert_eq!(
            Error::NoWatchHistory.exit_code(),
            ExitCode::from(EXIT_USAGE)
        );
    }
}
