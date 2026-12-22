# playr + VISTORA

playr resolves a web page, stream URL, magnet link, local media file, or film title to something a player can open. It ships as a small command-line tool and Rust library, with an embedded torrent engine behind a fail-closed VPN gate.

VISTORA is the optional GPUI desktop media center in the `playr-vistora` workspace member. It provides a library, discovery and metadata, profiles with optional PINs, and integrated playback with WebView or an opt-in Linux native libmpv backend.

```console
$ playr "https://www.youtube.com/watch?v=aqz-KE-bpKQ"
$ playr ~/Videos/film.mkv
$ playr "night of the living dead"
$ playr "magnet:?xt=urn:btih:..."
$ playr -p "mpv --fs" https://youtu.be/aqz-KE-bpKQ

$ cargo run -p playr-vistora --bin vistora
```

Version 1.9.0. Rust edition 2024, MSRV 1.100. MIT licensed.

## Features

- **Resolution:** `yt-dlp` for web pages, direct media URLs, local files, bare-title search across local folders, Knaben (including 1337x and other trackers), YTS, and the Internet Archive.
- **Playback:** VLC by default or any compatible player (`mpv`, custom command), URL/pipe/serve modes, resume positions, next verified episode via TVMaze, and VLC Lua extension support.
- **Embedded torrents:** `librqbit` playback and serve modes, metadata-only size probing, subtitle selection, and a fail-closed VPN gate. BEP-52 v2-only magnets are not supported.
- **Safety:** always-on adult-content moderation, fixed 30 GiB per-file remote video limit, loopback capability tokens, profile containment, secret stripping in backups, and no telemetry or accounts.
- **VISTORA:** responsive GPUI shell, Home/Movies/TV shows/Search/My list/History/Statistics/Local library/Settings/Player pages, TMDB and TVMaze metadata, artwork cache, collections, ratings, watchlist, library scanning and duplicate grouping.
- **VISTORA playback:** embedded WebView player with complete remux and progressive fragmented-MP4 streaming (NVENC when available, CPU fallback), local sidecar subtitles, chapters, A-B loop, speed, audio tracks, and explicit external-player fallback. An opt-in Linux `native-player` feature uses libmpv with hardware decode and a true GPU zero-copy Wayland subsurface, plus GPU-written texture and CPU software fallbacks on X11 or when disabled.
- **Profiles and state:** multiple profiles with optional Argon2id PINs, durable owner-only writes, corrupt-state quarantine, and versioned backup export/import.

## Requirements

| Requirement | Used for |
| --- | --- |
| Rust 1.100+ | Building `playr` and `playr-vistora`. |
| `yt-dlp` | Resolving web pages. `playr setup` can provision a pinned, checksum-verified copy when allowed. |
| `ffmpeg` and `ffprobe` | Merging streams, probes, VISTORA remux/progressive streaming, fixture tests. `playr setup` can provision a managed copy where supported. |
| `vlc` (default) or `mpv` | External playback. VLC position capture uses VLC 3 oldrc; mpv uses IPC. |
| Linux GUI libraries | Building VISTORA on Linux: `libfontconfig-dev`, `libwayland-dev`, `libwebkit2gtk-4.1-dev`, `libxkbcommon-x11-dev`, `libx11-xcb-dev`, `libvulkan1`. Add `xvfb` for headless tests. |
| `libmpv-dev` | Building VISTORA with `--features native-player` on Linux. Runtime needs `libmpv2` on Debian/Ubuntu or `mpv-libs` on Fedora. |
| NVIDIA driver and `nvidia-smi` (optional) | NVENC H.264 encoding in VISTORA progressive streaming. Without it, VISTORA uses CPU `libx264`. |

VISTORA uses pinned `gpui-kit =0.13.0`, `gpui-webview =0.13.0`, and `wry =0.57.4`. On Linux the WebView player requires an X11 window, so a Wayland session uses XWayland when `DISPLAY` is available. Setting `PLAYR_VISTORA_WAYLAND=1` selects native Wayland and disables the integrated WebView player. Native-player launches use platform-default windowing when `PLAYR_VISTORA_NATIVE_PLAYER` is truthy, so they prefer Wayland and fall back to X11.

## Installation

### CLI and library

```bash
cargo install --path .
```

Or use the checksum-verified release installer on Linux and macOS:

```bash
curl -fsSL https://github.com/SupremeGard/playr/releases/latest/download/install.sh | sh
```

The installer supports Linux `x86_64` and `aarch64` musl and macOS `aarch64`. Windows builds `x86_64-pc-windows-msvc`; download the `.exe` or build with Cargo. See `scripts/install.sh` for `PLAYR_VERSION`, `PLAYR_INSTALL_BASE_URL`, and `PLAYR_INSTALL_DIR`.

### VISTORA

```bash
cargo run -p playr-vistora --bin vistora
cargo install --path crates/playr-vistora
cargo build --release -p playr-vistora --locked
```

Linux per-user install:

```bash
mkdir -p ~/.local/bin ~/.local/share/applications \
         ~/.local/share/metainfo \
         ~/.local/share/icons/hicolor/scalable/apps
cp target/release/vistora ~/.local/bin/
cp packaging/vistora.desktop ~/.local/share/applications/
cp packaging/vistora.metainfo.xml ~/.local/share/metainfo/
cp packaging/playr.svg ~/.local/share/icons/hicolor/scalable/apps/playr.svg
```

Optional native-player build on Linux:

```bash
cargo build --release -p playr-vistora --features native-player --locked
PLAYR_VISTORA_NATIVE_PLAYER=1 target/release/vistora
```

See `packaging/README.md` and `docs/PACKAGING.md` for release archives, system package names, and license notes.

## CLI usage

```text
playr [OPTIONS] [URL_OR_FILE|TITLE] [-- <player args>...] [COMMAND]
playr find [OPTIONS] <TITLE>... [-- <player args>...]
playr setup
playr doctor [--json]
playr history [--json]
playr backup export <PATH>
playr backup import <PATH> [--force]
```

Common commands:

```bash
playr https://example.com/live.m3u8
playr ~/Videos/film.mkv
playr "sintel" -q 720
playr find "sintel" --list --json
playr find "breaking bad" --season 1 --episode 2 --pick 1
playr --next
playr --continue
playr "magnet:?xt=urn:btih:..."
playr setup
playr doctor --json
playr history --json
playr backup export ~/playr-backup.json
playr --serve URL
playr -n https://example.com/page
```

A bare argument that is not a URL, existing file, or recognized media extension is treated as a title. Prefix a path with `./` or pass `--no-search` when a word is a filename.

### Options

| Option | Meaning |
| --- | --- |
| `-p, --player <CMD>` | Player command, default `vlc`; may include arguments, for example `-p "mpv --fs"`. |
| `-q, --quality <HEIGHT>` | Resolution cap from `144` to `4320`, for example `720` or `1080`. |
| `--season <N>`, `--episode <N>` | Series preference; `--episode` requires `--season`. `S01E02` tokens also work. |
| `--next` | Play the next verified episode from TVMaze; fails closed when unavailable. |
| `--continue` | Resume the most recent title at its saved position. |
| `-a, --audio` | Audio-only playback where supported. |
| `-d, --download` | Download with `yt-dlp` instead of playing. Magnet links are not supported. |
| `--to <DIR>` | Destination directory for `--download`. |
| `--print-url` | Print the resolved stream URL and exit. Exits 2 if separate streams need merging. |
| `--serve` | Serve the target and print the URL on line 1 and `PID <n>` on line 2. |
| `-F, --list-formats` | Show `yt-dlp` formats for the target. |
| `--pipe` | Pipe media to the player's stdin; seeking is unavailable. |
| `--no-ytdlp` | Treat the target as direct media. |
| `--no-search` | Do not treat a bare word as a title. |
| `--no-library` | Skip local film folders. |
| `--no-torrent` | Skip Knaben and YTS; search Internet Archive only. |
| `--allow-adult` | Effective only with operator `PLAYR_MODERATION_ADMIN=1`. Moderation stays strict otherwise. |
| `--library <DIR>` | Scan this folder for local films; repeatable. |
| `--keep` | Keep temporary merged, remux, or torrent session folders. |
| `-n, --dry-run` | Print commands without running them. |
| `-v, --verbose` | Increase log verbosity; `PLAYR_LOG` overrides the filter. |
| `--ytdlp-arg <ARG>` | Repeatable extra argument for every `yt-dlp` call. |
| `--cookies <BROWSER>` | Shortcut for passing browser cookies to `yt-dlp`. |
| `--ytdlp-bin <PATH>` | `yt-dlp` executable path; env `PLAYR_YTDLP`. |
| `--vpn-iface <NAME>` | Require this VPN interface for magnet traffic; env `PLAYR_VPN_IFACE`. |
| `--allow-no-vpn` | Explicit warned bypass for magnet traffic; not exposed in VISTORA. |
| `--torrent-file <TEXT>` | Prefer the torrent video whose relative path contains `TEXT`. |
| `--sub-lang <CODE>` | Preferred torrent subtitle language. |
| `--sub-pick <N>` | Pick the Nth ranked torrent subtitle; `0` disables subtitles. |
| `-- <player args>...` | Extra arguments appended to the player command. |

### Subcommands

| Command | Purpose |
| --- | --- |
| `find [--list] [--json] [--pick N] [--serve-find]` | Search Knaben and YTS, then Internet Archive, rank matches, and play or serve the chosen result. |
| `setup` | Ensure `yt-dlp` and report or provision managed tools. |
| `doctor [--json]` | Print player, tool, VPN, history, and feature diagnostics; always exits 0. |
| `history [--json]` | List watch history, newest first. |
| `backup export <PATH>` | Write a versioned v2 backup with secrets stripped. |
| `backup import <PATH> [--force]` | Validate and restore a backup; requires `--force` to overwrite existing files. |

### Exit codes

| Code | Meaning |
| --- | --- |
| `0` | Success, including `doctor` and empty `history`. |
| `1` | Runtime failure: player, download, I/O, torrent, metadata timeout, size limit, disk space, or tool failure. |
| `2` | Usage error: incompatible flags, invalid values, missing history for `--next`/`--continue`, VPN gate down, invalid backup, and similar. |
| `3` | Unsupported target, no playable match, series finished, no verified next episode, or moderation block. |

## VISTORA

VISTORA is the GPUI desktop application over the same `playr` backend. Its architecture and design notes live in `docs/vistora-architecture.md`.

- **Shell:** header navigation, inline search with instant local matches, command palette (`Ctrl/Cmd+K`), avatar menu, responsive phone/tablet/desktop layouts, bundled Fraunces and Manrope fonts, and theme tokens in `theme.rs`.
- **Pages:** Home, Movies, TV shows, Search, My list, Continue Watching, History, Statistics, Local Library, Settings, Details, Collection, and Player.
- **Metadata:** local NFO and sibling artwork, TMDB metadata and artwork cache, TVMaze episode metadata, and optional API keys.
- **Library:** incremental profile-scoped index, missing-folder reporting, series grouping, sidecar subtitle indexing, collections, and opt-in in-memory duplicate hashing. Duplicate grouping never moves or deletes files.
- **Profiles:** multiple profiles with optional PINs hashed with Argon2id, profile-scoped state, and profile switching.
- **Player:** seeks, volume and mute parity with WebView, speed, A-B loop, chapters, audio tracks, subtitles and offset/size, fullscreen, mini-player, up-next/autoplay, and explicit external fallback.

### Playback backends

- **WebView (default everywhere):** generated local HTML page with a host-owned transport UI. Direct playable media plays in the WebView; `.m3u8` uses the bundled `hls.js 1.5.13` asset (Apache-2.0). MKV, TS, and M2TS go through complete faststart remux or progressive fragmented-MP4 streaming. Remote and torrent H.264 uses progressive copy; AV1, VP9, and HEVC use CPU decode with optional NVENC H.264 encode. Unsupported codecs fall back to bounded complete transcode or explicit external-player offer.
- **Linux native player (opt-in):** `--features native-player` links system libmpv through hand-written FFI. `PLAYR_VISTORA_NATIVE_PLAYER=1` selects it. On Wayland the default `auto` presentation uses libmpv's OpenGL renderer through EGL into a desynchronized sub-surface below the GPUI window, with hardware decode (`hwdec=auto-safe`, usually VAAPI or NVDEC) and no CPU frame copies. On X11 or when GPU setup fails it falls back to SW `bgr0` rendering, Vec-backed aligned buffers, and a `WgpuDynamicTexture` staging/blit path. `PLAYR_VISTORA_PRESENTATION=auto|software|gpu` overrides selection. WebView remains the default.

Playback modes are `Integrated only`, `Integrated + fallback` (default, never auto-launches an external player except external-only web targets), and `Always external`. Local direct and remuxed files select a matching or untagged same-stem `.srt` sidecar and materialize it as a managed WebVTT temp that is cleaned on close.

### Security and persistence

- Moderation is always on; blocked and uncertain verdicts refuse.
- Magnet traffic requires a matching VPN interface by default. The gate is fail-closed, and served torrent sessions recheck periodically.
- The fixed remote video limit is 30 GiB per selected file with no override. Local files and loopback torrent streams are exempt.
- Artwork downloads use an SSRF guard. Loopback proxy servers use 256-bit capability tokens.
- State writes are atomic and durable where supported. Corrupt JSON is quarantined as `.corrupt-<unix>.bak`. Settings are owner-only `0600` on Unix.

## Configuration

User-facing environment variables:

| Variable | Meaning |
| --- | --- |
| `PLAYR_LOG` | Tracing filter, for example `playr=debug`. VISTORA defaults to `playr=warn`. |
| `PLAYR_YTDLP` | Default `yt-dlp` executable. |
| `PLAYR_VPN_IFACE` | Default VPN interface pin. |
| `PLAYR_LIBRARY` | Colon-separated local library folders. VISTORA settings override it when set. |
| `PLAYR_SUB_LANG`, `PLAYR_SUB_PICK` | Default torrent subtitle language and pick. |
| `PLAYR_NO_AUTO_DOWNLOAD` | Non-empty value disables automatic managed tool downloads. |
| `PLAYR_BLOCKED_SOURCES` | Colon-separated extra moderation blocked tokens. |
| `PLAYR_MODERATION_ADMIN` | `1` enables the operator-only `--allow-adult` override. |
| `PLAYR_NSFW_ENDPOINT`, `PLAYR_NSFW_API_KEY`, `PLAYR_NSFW_THRESHOLD` | Optional URL-based image moderation endpoint, key, and threshold. Failures fail closed. |
| `PLAYR_PROFILE` | Profile slug for CLI state and VISTORA boot. |
| `PLAYR_VISTORA_NATIVE_PLAYER` | Truthy `1`/`true`/`yes` selects native libmpv when the Linux `native-player` feature is present. |
| `PLAYR_VISTORA_PRESENTATION` | Native-player presentation mode: `auto` (default, Wayland GPU when available), `software` (force SW render path), or `gpu` (request Wayland GPU presentation; falls back if unavailable). |
| `PLAYR_VISTORA_WAYLAND` | Forces platform-default native Wayland windowing for VISTORA; WebView integrated playback then falls back to external offer. |
| `TMDB_API_KEY`, `PLAYR_TMDB_API_KEY` | TMDB API key fallback. Saved Settings take precedence. |
| `VISTORA_REDUCE_MOTION` | Truthy value disables rotating hero motion. |
| `PLAYR_BIN` | VLC Lua extension selects this `playr` binary instead of `playr` on `PATH`. |

State lives under `$XDG_STATE_HOME/playr/` or `~/.local/state/playr/`, with named profiles under `profiles/<slug>/`:

- `history.json`: shared CLI and VISTORA watch history, resume positions, subtitle preferences.
- `vistora-settings.json`: VISTORA settings, owner-only on Unix.
- `profile.json`: profile metadata and optional PIN hash.
- `vistora-watchlist.json`, `vistora-collections.json`, `vistora-ratings.json`, `vistora-search-recents.json`, `vistora-command-recents.json`, `vistora-library-index.json`: profile state.
- `blocked-sources.txt`, `moderation-reports.txt`: global moderation state.
- Managed tools live under `$XDG_DATA_HOME/playr/tools/`; artwork cache under `$XDG_CACHE_HOME/playr/artwork/`; temporary remux, torrent, and embed assets live under the system temp directory and are cleaned on close or superseded sessions.

Internal and test-only environment overrides are implementation seams, not end-user API. See the source and tests for those names.

## Architecture and repository layout

`playr` is the default root package. It exposes a narrow library surface (`cli`, `error`, `media`, `player`, `util`, `backend`, `run`) and keeps engine modules private under `src/`. `playr-vistora` is an opt-in workspace member that links the root library in-process through `playr::backend` and owns all GPUI, WebView, and profile UI code under `crates/playr-vistora/src/`.

```text
src/                         root playr library and CLI
  embedded/                  torrent sessions, range serving, VPN gate, subtitles
  run/                       command orchestration, record, find, serve, playback
  search/                    Knaben, YTS, Archive, HTTP helpers
  moderation*.rs             strict content moderation and provider
  history/, state_lock.rs    watch history and cross-process state lock
crates/playr-vistora/        VISTORA GPUI application
  src/player_backend/        WebView and Linux native libmpv backends
  src/services/              library, metadata, playback, profiles, storage
  src/pages/, components/    screens and reusable UI
  tests/                     headless UI integration suites
scripts/                     install, architecture, size budget, packaging, playback probes
packaging/                   desktop entry, metainfo, icon, VLC extension, release docs
licenses/, docs/             license texts and reference documentation
```

Key references:

- `CONTRIBUTING.md`: contributor ground rules and core check commands.
- `docs/VALIDATION.md`: prerequisites, check matrix, playback helpers, and dated validation log.
- `docs/vistora-architecture.md`: architecture, module ownership, invariants.
- `docs/libmpv-gpui-spike.md`: native-player design, GPU texture path, proof history (dated evidence notes).
- `docs/PACKAGING.md` and `packaging/README.md`: release channels, archives, verification.
- `docs/dependencies.md`: pinned dependencies and supply-chain policy.
- `docs/sync-design.md`: proposed state sync design.
- `docs/maintainability-plan.md`: dated historical loop log and measured-state evidence (old `src/vistora/**` paths and README section numbers describe the layout at the time).
- `docs/best-of-two-plan.md`: forward roadmap and open decisions.

## Development and verification

Run the standard checks from the repository root:

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --no-default-features --lib -- -D warnings
cargo clippy --locked --no-default-features --features frontend-api --all-targets -- -D warnings
cargo clippy --locked --features frontend-api --all-targets -- -D warnings
cargo clippy -p playr-vistora --locked --all-targets -- -D warnings
cargo clippy -p playr-vistora --features vistora-tests --all-targets --locked -- -D warnings
cargo clippy -p playr-vistora --features native-player --all-targets --locked -- -D warnings
cargo clippy -p playr-vistora --features native-player,vistora-tests --all-targets --locked -- -D warnings

cargo test --locked --quiet
cargo test --locked --no-default-features --lib --quiet
cargo test --locked --features frontend-api --lib --quiet
cargo test --no-default-features --features frontend-api --locked --lib --quiet
cargo test -p playr-vistora --locked --lib --quiet
cargo test -p playr-vistora --features vistora-tests --lib --locked --quiet
cargo test -p playr-vistora --features native-player --locked --lib --quiet
cargo test -p playr-vistora --features native-player,vistora-tests --lib --locked --quiet
DISPLAY=:0 cargo test -p playr-vistora --features vistora-tests --test vistora_ui --locked --quiet
DISPLAY=:0 cargo test -p playr-vistora --features vistora-tests --test vistora_redesign_ui --locked --quiet
DISPLAY=:0 cargo test -p playr-vistora --features vistora-tests --test vistora_player_fallback --locked --quiet
DISPLAY=:0 cargo test -p playr-vistora --features vistora-tests --test vistora_embedded_open --locked --quiet
DISPLAY=:0 cargo test -p playr-vistora --features native-player,vistora-tests --test vistora_embedded_open --locked --quiet

RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked
RUSTDOCFLAGS="-D warnings" cargo doc -p playr-vistora --no-deps --locked

python3 scripts/check_architecture.py
python3 scripts/test_check_architecture.py
python3 scripts/size-budget.py
python3 scripts/test_size_budget.py
python3 scripts/test_packaging.py
python3 scripts/test_installers.py
python3 scripts/test_playback_tools.py
```

CI rejects GUI, window, or webview crates anywhere in the root package dependency
graph, including dev and build edges. The rejection check starts from
`cargo tree --locked --workspace --exclude playr-vistora --edges all --prefix none --format '{p}'`
and fails if any layer matches a forbidden crate prefix.

CI runs Linux checks (including root dependency isolation), MSRV checks, Windows library tests, a root-package macOS clippy and library-test job, Linux VISTORA feature combinations including `native-player,vistora-tests`, and headless UI suites under Xvfb. The separate `vistora-package` workflow builds release archives. Loop 30's full matrix counts and real-window evidence (dated 2026-12-22) are recorded in `docs/maintainability-plan.md`; the current validation baseline and recording rules live in `docs/VALIDATION.md`. See `CONTRIBUTING.md` for contributor ground rules.

Playback benchmark helpers:

```bash
python3 scripts/make_playback_fixture.py --out-dir /tmp/vistora-fixtures
python3 scripts/av_sync_probe.py --x 296 --y 300 --duration 8 --out probe.json
python3 scripts/thread_sample.py --pid <app-pid> --duration 5 --out threads.json
```

## Packaging and releases

- **playr CLI:** `.github/workflows/release.yml` builds Linux x86_64/aarch64 musl, macOS arm64, and Windows x86_64 binaries with SHA-256 sidecars. Tag pushes publish a GitHub Release; manual runs default to dry run.
- **VISTORA:** `.github/workflows/vistora-package.yml` builds default WebView archives for Linux x86_64, macOS arm64, and Windows x86_64, plus an optional `vistora-native-<version>-linux-x86_64.tar.gz` linked against system libmpv. Every archive includes `LICENSE`, `THIRD_PARTY_NOTICES.md`, and `licenses/` texts and is checked by `scripts/verify-vistora-archive.py`.
- Default WebView archives do not link or bundle libmpv. Linux packages use system libmpv for the native channel. macOS and Windows native-player builds are not available; WebView remains their default.

Known packaging limits: VISTORA artifacts are unsigned bare `.tar.gz` or `.zip` files with no `.deb`, `.rpm`, `.app`, `.dmg`, installer, or MSIX yet. `THIRD_PARTY_NOTICES.md` includes a generated transitive crate notice table checked by CI. Full license text files for every transitive SPDX family and release-specific libmpv/FFmpeg license review remain open. See `docs/PACKAGING.md` and `licenses/`.

## Known limitations

- **No DRM support.** Only sources `yt-dlp` supports, direct media URLs, local files, and catalog matches.
- **VPN gate scope:** the gate checks interface names and active routes, but player sessions are checked at startup, and `--allow-no-vpn` leaves magnet traffic unprotected. BEP-52 v2-only magnets are unsupported.
- **Remote size policy:** the 30 GiB cap is enforced from advertised sizes and metadata probes; unknown-size direct `.mp4` playback and remote length changes after preflight remain edge cases.
- **VISTORA WebView:** Linux requires X11/XWayland for the WebView player; unsupported containers and codecs rely on explicit external-player fallback. Progressive HDR and 4K software decode can be CPU-heavy and may start with a brief black frame while first fragments arrive. Some pages outside the redesigned shell keep legacy styling.
- **VISTORA native player:** Linux only and opt-in. Wayland uses EGL/libmpv OpenGL zero-copy surface presentation with hardware decode; EGL/libwayland-egl must be installed and full GPU setup failures fall back to software at creation. X11-only desktops still use the SW texture path and show the large-window latency residual. macOS and Windows native backends need platform-specific presentation work and real hardware proof.
- **Profiles:** PINs lock the UI only; JSON state is not encrypted and filesystem access can bypass the lock. Throttling is in memory. TMDB keys are stored in owner-only settings.
- **Playback pipeline:** VLC position capture uses VLC 3 oldrc and is Unix-only; `--pipe` cannot seek; remux seeks restart ffmpeg; only dedicated NVIDIA GPU 0 is probed for NVENC.
- **QA scope:** headless UI tests mock WebViews and backends. Real compositor, audio, and hardware behavior is verified through local evidence logs referenced from `docs/libmpv-gpui-spike.md` and the historical `docs/maintainability-plan.md`, not all as CI gates; current recording rules are in `docs/VALIDATION.md`.

## License

playr and VISTORA are licensed under the MIT License. See `LICENSE`, `THIRD_PARTY_NOTICES.md`, and `licenses/` for third-party notices and license texts. Optional native-player builds link system libmpv and may carry GPL or LGPL obligations depending on the distribution's libmpv and FFmpeg build. See `docs/PACKAGING.md`.
