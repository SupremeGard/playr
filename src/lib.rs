//! playr — play any media URL or file in VLC (or any other player).
//!
//! The crate is split so the command line stays a thin shell around testable
//! logic:
//!
//! - [`cli`] parses arguments with `clap` and owns nothing else.
//! - [`media`] classifies targets and builds yt-dlp format selectors.
//! - [`player`] wraps the player subprocess: build the command, run it, pipe.
//! - [`error`] holds one typed error enum with documented exit codes.
//! - [`util`] holds the small shared helpers (quoting, normalisation, error lines).
//!
//! The `ytdlp`, `torrent`, `search` and `library` modules are
//! crate-private: they are the binary's wiring (yt-dlp subprocess, YTS /
//! 1337x / Internet Archive search, local film folders), not a supported
//! external API.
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
pub mod media;
pub mod player;
pub mod util;

// Search engines, the local-library walk and the yt-dlp wrapper are part of
// the binary's wiring, not a supported external API.
pub(crate) mod library;
pub(crate) mod search;
pub(crate) mod torrent;
pub(crate) mod ytdlp;

mod run;

pub use error::{Error, Result};
pub use run::run;

/// Exit code returned when the player or a download fails.
pub(crate) const EXIT_FAILURE: u8 = 1;
/// Exit code returned for usage errors; matches `clap`'s own convention.
pub(crate) const EXIT_USAGE: u8 = 2;
/// Exit code returned when the target has no yt-dlp extractor or no media.
pub(crate) const EXIT_UNSUPPORTED: u8 = 3;
