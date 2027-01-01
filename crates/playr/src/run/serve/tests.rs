use super::magnet::close_after_serving;
use super::*;
use crate::cli::Command as CliCommand;

#[test]
fn serve_lines_are_url_then_pid() {
    assert_eq!(
        serve_lines("http://127.0.0.1:1234/a%20b.mkv", 4242),
        "http://127.0.0.1:1234/a%20b.mkv\nPID 4242\n"
    );
    assert_eq!(
        serve_lines("/tmp/playr-1/merged.mkv", 7),
        "/tmp/playr-1/merged.mkv\nPID 7\n"
    );
}

#[test]
fn serve_conflicts_are_usage_errors() {
    use clap::Parser;

    let plain = Cli::parse_from(["playr", "--serve", "https://cdn.example.com/a.mp4"]);
    assert!(ensure_serve_supported(&plain, None).is_ok());

    for extra in [
        ["--download"],
        ["--print-url"],
        ["--list-formats"],
        ["--pipe"],
    ] {
        let mut argv: Vec<&str> = vec!["playr", "--serve"];
        argv.extend(extra);
        argv.push("https://cdn.example.com/a.mp4");
        let cli = Cli::parse_from(argv);
        let error = ensure_serve_supported(&cli, None).expect_err("conflict must fail");
        assert!(error.is_usage(), "{extra:?} must be usage: {error:?}");
        assert!(matches!(error, Error::MagnetFlagsUnsupported));
    }

    let cli = Cli::parse_from(["playr", "find", "sintel", "--serve-find", "--pick", "2"]);
    let Some(CliCommand::Find(find_args)) = &cli.command else {
        panic!("expected the find subcommand");
    };
    assert!(ensure_serve_supported(&cli, Some(find_args)).is_ok());
    let listing = Cli::parse_from(["playr", "find", "sintel", "--serve-find", "--list"]);
    let Some(CliCommand::Find(list_args)) = &listing.command else {
        panic!("expected the find subcommand");
    };
    let error = ensure_serve_supported(&listing, Some(list_args)).expect_err("must fail");
    assert!(matches!(error, Error::MagnetFlagsUnsupported));
}

#[test]
fn close_after_serving_closes_served_session_when_print_fails() {
    let closed = std::sync::atomic::AtomicBool::new(false);
    let result: Result<()> = close_after_serving(
        "http://127.0.0.1:1/Movie.mkv",
        |url| {
            assert!(url.starts_with("http://127.0.0.1:1/"));
            Err(Error::Io(std::io::Error::other("stdout closed")))
        },
        |_| closed.store(true, std::sync::atomic::Ordering::SeqCst),
    );
    assert!(result.is_err(), "serve-line print error must propagate");
    assert!(
        closed.load(std::sync::atomic::Ordering::SeqCst),
        "served session must close when serving returns an error"
    );
}

#[test]
fn close_after_serving_returns_serving_result_after_closing() {
    let closed = std::sync::atomic::AtomicBool::new(false);
    let result: Result<()> = close_after_serving(
        "http://127.0.0.1:1/Movie.mkv",
        |_| Ok(()),
        |_| closed.store(true, std::sync::atomic::Ordering::SeqCst),
    );
    assert!(result.is_ok());
    assert!(
        closed.load(std::sync::atomic::Ordering::SeqCst),
        "served session must close after successful serving"
    );
}
