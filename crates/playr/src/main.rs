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
    reason = "ring provider chosen deliberately to unify with librqbit's reqwest and avoid a second TLS provider; PQ suites are aws-lc-only in rustls 0.23"
)]
fn main() -> ExitCode {
    reset_sigpipe();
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

#[expect(
    unsafe_code,
    reason = "signal() disposition reset is the standard SIGPIPE remedy; SIG_DFL is a trivially safe handler"
)]
fn reset_sigpipe() {
    #[cfg(unix)]
    // SAFETY: `SIG_DFL` is a constant signal disposition, not a handler function
    // pointer, and this runs at the start of `main` before any other thread exists.
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
}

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
