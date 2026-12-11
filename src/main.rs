//! Binary entry point.
//!
//! Deliberately tiny: parse the command line, install logging, run the library,
//! and translate the typed error into a documented exit code.

use std::process::ExitCode;

use clap::Parser;

use playr::cli::Cli;

fn main() -> ExitCode {
    let cli = Cli::parse();
    playr::logging::init(cli.verbose);

    match playr::run(&cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("playr: {error}");
            error.exit_code()
        }
    }
}
