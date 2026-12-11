# Changelog

All notable changes to this project are documented here, following
[Keep a Changelog](https://keepachangelog.com/) loosely. Versions follow
Cargo's 0.x semantics: a minor bump may break the library API.

## [0.6.0] - 2026-12-11

### Breaking changes

- `--quality` is now a validated `media::Height` newtype (144..=4320)
  instead of a raw `u32`, in both `Cli::quality` and `FormatSpec::quality`.
  Invalid values return `Error::InvalidHeight` (exit code 2) from the
  clap value parser.
- The `Error::Usage(String)`, `Error::YtDlp(String)`, `Error::Search(String)`
  and `Error::BitPlay(String)` variants are replaced by structured,
  matchable variants with named fields (`PickOutOfRange { pick, available }`,
  `NoMagnetOnPage { engine, url }`, `CurlMissing { bin }`, `YtDlpFailed { detail }`,
  `BitPlayPlayFailed { status }`, and unit variants for the fixed-message
  cases). `error::Engine` is now public. Error messages and exit codes
  are unchanged.

### Fixed

- Dry-run (`-n`) no longer requires the player/yt-dlp to be installed.

## [0.5.0] - 2026-12-11

### Breaking changes

- The library now only *emits* `tracing` events; installing the subscriber
  moved from `playr::logging::init` (removed, with `is_verbose`) into the
  binary's `main.rs`. Embedders install their own subscriber.
- Public API shrunk to `cli`, `error`, `media`, `player`, `util`.
  `library`, `search`, `torrent` and `ytdlp` are now `pub(crate)`, as are
  their public items (`Hit`, `YtDlp`, `search_all`, `magnet_from_hash`, …)
  and the `util` helpers `describe`, `error_line`, `is_unsupported`,
  `command_exists`. `Hit::identifier` was removed.
- `Probe`, `HitSource` and `FormatSpec` are now `#[non_exhaustive]`.
- Torrent hits carry an `Engine` enum (`Yts` / `X1337`) instead of an
  `&'static str` engine name.

Binary behaviour, CLI surface, exit codes and error messages are unchanged.

### Added

- `FromStr` for `player::Player` (`Player::parse` delegates to it).
- `ytdlp::YtDlp::with_args` accepting any `IntoIterator<Item = String>`.
- `error::Error::SearchJson`, preserving the `serde_json` error as a
  `#[source]` instead of stringifying it.

### Internal

- Crate docs are the README (`#![doc = include_str!("../README.md")]`).
- `# Errors` doc sections and doctests on public functions; proptest
  properties and insta snapshots for CLI output.
- CI: rustdoc (`-D warnings`), MSRV 1.85 check, `INSTA_UPDATE=no`,
  `CARGO_BUILD_WARNINGS=deny` instead of `RUSTFLAGS=-D warnings`.
- Discarded errors are logged (`debug!`) instead of silently dropped, and
  magnet URIs no longer appear in log events.

## [0.4.0]

Initial tracked release.
