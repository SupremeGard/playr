//! Binary entry point.
//!
//! Deliberately tiny: parse the command line, install logging, run the library,
//! and translate the typed error into a documented exit code.

use std::io::IsTerminal;
use std::process::ExitCode;

use clap::Parser;
use playr::cli::Cli;
use tracing_subscriber::EnvFilter;

#[expect(
    deprecated,
    reason = "ring provider chosen deliberately to unify with librqbit's reqwest and avoid a second crypto backend; PQ suites are aws-lc-only in rustls 0.23"
)]
fn main() -> ExitCode {
    // ureq is built with rustls-no-provider: it needs a process-wide
    // crypto provider. Install ring (the same backend librqbit's
    // reqwest uses) before anything does TLS; an already-installed
    // provider is fine to keep.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let cli = Cli::parse();
    init_logging(cli.verbose);

    match playr::run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("playr: {error}");
            error.exit_code()
        }
    }
}

/// Install the global `tracing` subscriber on stderr.
///
/// Quiet (warn) unless `-v`/`-vv` is given or `PLAYR_LOG` sets a filter.
/// This lives in the binary, not the library, so embedding the library
/// never fights over the process-global subscriber (`obs-library-facade`).
fn init_logging(verbose: u8) {
    let level = match verbose {
        0 => "warn",
        1 => "debug",
        _ => "trace",
    };

    let filter = EnvFilter::try_from_env("PLAYR_LOG")
        .unwrap_or_else(|_| EnvFilter::new(format!("playr={level}")));

    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_target(false)
        .with_ansi(std::io::stderr().is_terminal())
        .with_writer(std::io::stderr)
        .try_init();
}
