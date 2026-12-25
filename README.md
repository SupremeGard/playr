# playr + VISTORA

playr turns a web page, stream URL, magnet link, local media file, or film
title into something your player can open. It ships as a small CLI and Rust
library. VISTORA is the optional GPUI desktop media center in the same
workspace.

```console
$ playr "https://www.youtube.com/watch?v=aqz-KE-bpKQ"
$ playr ~/Videos/film.mkv
$ playr "night of the living dead"
$ playr "magnet:?xt=urn:btih:..."

$ cargo run -p playr-vistora --bin vistora
```

Version 1.9.0 · Rust 2024 (MSRV 1.100) · MIT licensed

## Quick start

You need Rust 1.100+, `yt-dlp`, `ffmpeg`/`ffprobe`, and `vlc` (default) or
`mpv`. VISTORA also needs platform GUI dependencies; on Linux these include
`libfontconfig-dev`, `libwayland-dev`, `libwebkit2gtk-4.1-dev`,
`libxkbcommon-x11-dev`, `libx11-xcb-dev`, and `libvulkan1`. See
`docs/REFERENCE.md` for the complete list.

**CLI and library**

```bash
cargo install --path .
# or the release installer (Linux musl, macOS arm64):
curl -fsSL https://github.com/SupremeGard/playr/releases/latest/download/install.sh | sh
```

**VISTORA**

```bash
cargo run -p playr-vistora --bin vistora
cargo install --path crates/playr-vistora
```

Native libmpv player (Linux/macOS/Windows):

```bash
cargo build --release -p playr-vistora --features native-player --locked
target/release/vistora
```

Native playback is selected by default when a libmpv runtime library is available; set `PLAYR_VISTORA_NATIVE_PLAYER=0` to force the WebView backend. On Linux install `libmpv2` (Debian/Ubuntu) or `mpv-libs` (Fedora) to run; native macOS and Windows release archives bundle libmpv and its runtime libraries. See `docs/PACKAGING.md`.

Release archives and packaging notes are in `docs/PACKAGING.md` and
`packaging/README.md`.

## Usage

```bash
playr https://example.com/live.m3u8
playr ~/Videos/film.mkv
playr "sintel" -q 720
playr "magnet:?xt=urn:btih:..."
playr find "sintel" --list --json
playr --next
playr --continue
playr --serve URL
```

A bare argument that is not a URL, existing file, or recognized media
extension is treated as a title. Run `playr --help` for the summary, or
`docs/REFERENCE.md` for all options, subcommands, exit codes, and environment
variables.

## Features

- **Resolve and play:** web pages, direct streams, local files, title search, VLC/mpv playback, resume positions, and verified next episodes.
- **Torrents:** embedded `librqbit` playback and serving behind a fail-closed active-route VPN gate, with subtitle selection. BEP-52 v2-only magnets are unsupported.
- **Safety:** always-on adult-content moderation, a fixed 30 GiB per-file remote video limit, loopback capability tokens, profile containment, and secret-free backups. No telemetry or accounts.
- **VISTORA:** library scanning, discovery/metadata, profiles with optional PINs, watchlist, collections, ratings, and an integrated WebView or native GPUI + libmpv playback experience (Linux/macOS/Windows) with external-player fallback.

## Documentation

- `docs/REFERENCE.md`: full CLI, VISTORA, configuration, architecture, packaging, and known-limitations reference.
- `docs/vistora-architecture.md`: architecture, module ownership, and invariants.
- `docs/VALIDATION.md`: check matrix and dated validation log.
- `docs/PACKAGING.md` and `packaging/README.md`: release archives and install notes.
- `docs/dependencies.md`: pinned dependencies and supply-chain policy.
- `CHANGELOG.md`: release history.

## Development

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --quiet
cargo clippy -p playr-vistora --locked --all-targets -- -D warnings
cargo test -p playr-vistora --locked --lib --quiet
python3 scripts/check_architecture.py
python3 scripts/size-budget.py
```

See `CONTRIBUTING.md` for contributor rules and `docs/VALIDATION.md` for the
full verification matrix.

## License

MIT licensed. See `LICENSE`, `THIRD_PARTY_NOTICES.md`, and `licenses/` for
third-party notices. Native-player builds load libmpv dynamically at runtime
and may carry GPL or LGPL obligations depending on the libmpv and FFmpeg
build; see `docs/PACKAGING.md`.
