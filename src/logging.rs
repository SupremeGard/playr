//! Diagnostic logging for the binary.
//!
//! Logging goes to stderr and stays quiet unless `-v`/`-vv` is given or
//! `PLAYR_LOG` sets an explicit filter. Nothing here is user-facing output;
//! that stays on stdout so it can be piped.

use std::io::IsTerminal;

use tracing_subscriber::EnvFilter;

/// Install the global subscriber. Safe to call once per process.
pub fn init(verbose: u8) {
    let level = match verbose {
        0 => "warn",
        1 => "debug",
        _ => "trace",
    };

    let filter = EnvFilter::try_from_env("PLAYR_LOG")
        .unwrap_or_else(|_| EnvFilter::new(format!("playr={level}")));

    // Intentional discard: a second init in the same process (library use)
    // keeps the first subscriber; there is nothing useful to do about it.
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_ansi(std::io::stderr().is_terminal())
        .with_writer(std::io::stderr)
        .try_init();
}

/// Current verbosity of the crate, for tests and callers that need it.
#[must_use]
pub const fn is_verbose(verbose: u8) -> bool {
    verbose > 0
}
