// Crate docs are the README, so GitHub, crates.io and docs.rs cannot drift
// apart (doc-crate-readme). Module-level //! docs in each file still apply.
#![doc = include_str!("../README.md")]
#![expect(
    clippy::doc_markdown,
    reason = "crate docs are the README: user-facing prose (tool proper nouns), not API doc comments"
)]
// deny (not forbid) so edition 2024's unsafe env mutation gets narrow,
// reasoned `#[expect(unsafe_code)]` exceptions at the few audited sites;
// every other unsafe block still fails the build.
#![deny(unsafe_code)]
#![warn(missing_docs)]

// Intended public surface (issue #104): `cli`, `error`, `media`,
// `player`, `util`, the `run` and `Error`/`Result` re-exports below,
// and — only with `--features vistora` — `vistora::run` (plus the
// `#[doc(hidden)]` `vistora::test_api` under `vistora-tests`).
// Everything else is crate-internal wiring; do not widen a module
// without reviewing `cargo doc --no-deps --features vistora`.
pub mod cli;
pub mod error;
pub mod media;
pub mod player;
pub mod util;

// Search engines, the local-library walk and the yt-dlp wrapper are part of
// the binary's wiring, not a supported external API.
pub(crate) mod backup;
pub(crate) mod content_filter;
pub(crate) mod embedded;
pub(crate) mod engine;
pub(crate) mod history;
pub(crate) mod knaben;
pub(crate) mod library;
pub(crate) mod moderation;
pub(crate) mod moderation_provider;
pub(crate) mod release;
pub(crate) mod search;
pub(crate) mod subprocess;
pub(crate) mod tools;
pub(crate) mod torrent;
pub(crate) mod tvmaze;
pub(crate) mod ytdlp;

mod run;

/// VISTORA desktop application (GPUI): an opt-in front-end over the modules
/// above. Only compiled with `--features vistora` (see `docs/vistora-architecture.md`);
/// default and MSRV builds never see GPUI.
#[cfg(feature = "vistora")]
// Handler `Rc`s are cloned into element closures by design; reference
// signatures would fight the `RenderOnce` builders' lifetimes.
#[expect(
    clippy::needless_pass_by_value,
    reason = "vistora handlers are Rc<dyn Fn(..)> values cloned into GPUI element closures (e.g. the on_click move closures in sidebar/filter_bar), so they are taken by value into 'static captures; a borrowed &Rc would tie those closures to the shell's lifetime"
)]
pub mod vistora;

pub use error::{Error, Result};
pub use run::run;

/// Exit code returned when the player or a download fails.
pub(crate) const EXIT_FAILURE: u8 = 1;
/// Exit code returned for usage errors; matches `clap`'s own convention.
pub(crate) const EXIT_USAGE: u8 = 2;
/// Exit code returned when the target has no yt-dlp extractor or no media.
pub(crate) const EXIT_UNSUPPORTED: u8 = 3;
