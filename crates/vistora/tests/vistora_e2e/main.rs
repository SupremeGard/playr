#![expect(
    clippy::significant_drop_tightening,
    reason = "each Fixture owns the serialization guard, temp dirs, and env snapshot until the test body ends"
)]

//! Isolated headless VISTORA UI integration coverage grouped by feature.
//!
//! Every flow acquires the serialized fixture guard, uses a fresh state root,
//! library, download directory, and mocks, and restores process environment on
//! normal return and panic.

mod downloads;
mod harness;
mod library;
mod player;
mod search;
mod settings;
mod shell;
