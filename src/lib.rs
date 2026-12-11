//! playr — play any media URL or file in VLC (or any other player).
//!
//! The crate is split so the command line stays a thin shell around testable
//! logic:
//!
//! - [`cli`] parses arguments with `clap` and owns nothing else.
//! - [`media`] classifies targets and builds yt-dlp format selectors.
//! - [`ytdlp`] wraps the `yt-dlp` subprocess: probe, download, list formats.
//! - [`player`] wraps the player subprocess: build the command, run it, pipe.
//! - [`torrent`] is the main title search: YTS, then 1337x Movies, as magnet links for bitplay.
//! - [`search`] turns a title into a playable file (the Internet Archive fallback) and resolves hits.
//! - [`library`] finds a title among files the user already owns.
//! - [`error`] holds one typed error enum with documented exit codes.
//! - [`util`] holds the small shared helpers (quoting, normalisation, error lines).
//!
//! The library only emits `tracing` events; installing the subscriber is the
//! binary's job (`src/main.rs` turns `-v`/`-vv` into stderr diagnostics).
//!
//! [`run`] wires those pieces together; `src/main.rs` only maps a result to an
//! [`std::process::ExitCode`].

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod cli;
pub mod error;
pub mod library;
pub mod media;
pub mod player;
pub mod search;
pub mod torrent;
pub mod util;
pub mod ytdlp;

mod run;

pub use error::{Error, Result};
pub use run::run;

/// Exit code returned when the player or a download fails.
pub(crate) const EXIT_FAILURE: u8 = 1;
/// Exit code returned for usage errors; matches `clap`'s own convention.
pub(crate) const EXIT_USAGE: u8 = 2;
/// Exit code returned when the target has no yt-dlp extractor or no media.
pub(crate) const EXIT_UNSUPPORTED: u8 = 3;
