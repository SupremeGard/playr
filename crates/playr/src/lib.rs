#![doc = include_str!("../README.md")]
#![expect(
    clippy::doc_markdown,
    reason = "crate docs are the README: user-facing prose (tool proper nouns), not API doc comments"
)]
#![deny(unsafe_code)]
#![warn(missing_docs)]

pub mod backend;
pub mod cli;
pub mod error;
pub mod media;
pub mod player;
pub mod util;

pub(crate) mod backup;
pub(crate) mod content_filter;
#[cfg(any(feature = "embedded-torrent", feature = "frontend-api", test))]
pub(crate) mod disk_space;
#[cfg(any(feature = "frontend-api", test))]
pub(crate) mod download;
pub(crate) mod embedded;
pub(crate) mod engine;
pub(crate) mod history;
pub(crate) mod knaben;
pub(crate) mod library;
pub(crate) mod media_limit;
pub(crate) mod moderation;
pub(crate) mod moderation_provider;
pub(crate) mod release;
pub(crate) mod search;
pub(crate) mod state_lock;
pub(crate) mod subprocess;
pub(crate) mod temp_names;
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
