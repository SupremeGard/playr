// Crate docs are the README, so GitHub, crates.io and docs.rs cannot drift
// apart (doc-crate-readme). Module-level //! docs in each file still apply.
#![doc = include_str!("../README.md")]
#![expect(
    clippy::doc_markdown,
    reason = "crate docs are the README: user-facing prose (tool proper nouns), not API doc comments"
)]
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod cli;
pub mod error;
pub mod media;
pub mod player;
pub mod util;

// Search engines, the local-library walk and the yt-dlp wrapper are part of
// the binary's wiring, not a supported external API.
pub(crate) mod embedded;
pub(crate) mod engine;
pub(crate) mod history;
pub(crate) mod knaben;
pub(crate) mod library;
pub(crate) mod release;
pub(crate) mod search;
pub(crate) mod tools;
pub(crate) mod torrent;
pub(crate) mod tvmaze;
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
