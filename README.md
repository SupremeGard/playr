# playr + VISTORA

playr turns a web page, stream URL, magnet link, local media file, or film title
into something your player can open. It ships as a small CLI and Rust library in
`crates/playr`. VISTORA is the GPUI desktop media center in `crates/vistora`.

Version 2.0.0 · Rust 2024 (MSRV 1.100) · MIT licensed

```console
$ playr "https://www.youtube.com/watch?v=aqz-KE-bpKQ"
$ playr ~/Videos/film.mkv
$ playr "night of the living dead"
$ playr "magnet:?xt=urn:btih:..."

$ cargo run -p vistora --bin vistora
```

## Screenshots

Real Linux captures from an isolated profile using synthetic test-pattern media
(no user data, file paths, or accounts). The player captures come from the Stage 4
native-player run ([features.md](docs/maintainability/evidence/stage4/features.md));
the Downloads capture comes from Stage 3b-1
([verification.md](docs/maintainability/evidence/stage3b-1/verification.md)).
The no-VPN captures are 1400x900 real-window captures of the setting, its
confirmation dialog, and the header indicator.

| Downloads | Playback and subtitles |
| --- | --- |
| <img src="docs/screenshots/vistora-downloads.png" width="330" alt="VISTORA Downloads page with an empty list"> | <img src="docs/screenshots/vistora-playback-subtitles.png" width="330" alt="VISTORA playing a test-pattern video with a subtitle cue and player controls"> |
| **Seeking** | **4K playback** |
| <img src="docs/screenshots/vistora-seeking.png" width="330" alt="VISTORA after a 10 second forward seek with a subtitle cue"> | <img src="docs/screenshots/vistora-4k.png" width="330" alt="VISTORA playing a 4K test-pattern video"> |

<img src="docs/screenshots/vistora-fullscreen.png" width="680" alt="VISTORA fullscreen playback with controls auto-hidden">

| Allow torrents without VPN | Confirmation dialog | No VPN indicator |
| --- | --- | --- |
| <img src="docs/screenshots/vistora-no-vpn-setting.png" width="220" alt="VISTORA Settings Network row for Allow torrents without VPN turned On with IP-exposure detail and No VPN badge"> | <img src="docs/screenshots/vistora-no-vpn-dialog.png" width="220" alt="VISTORA confirmation dialog titled Allow torrents without VPN? with Cancel and Allow without VPN actions"> | <img src="docs/screenshots/vistora-no-vpn-indicator.png" width="220" alt="VISTORA Downloads page with a No VPN badge in the header while the setting is On and no VPN is detected"> |

## Overview

- **playr CLI and core library** (`crates/playr`): resolves web pages and direct
  streams with `yt-dlp`, plays local files, searches titles and torrent catalogs,
  serves and downloads media, and keeps profile-scoped watch history. The library
  exposes a narrow public facade (`playr::backend`) for frontends.
- **VISTORA desktop app** (`crates/vistora`, binary `vistora`): a GPUI media
  center over the same `playr` core, with a local library, metadata, discovery,
  profiles, downloads, and an integrated WebView or native libmpv player.
- The CLI never depends on GPUI, VISTORA, or any GUI crate. VISTORA depends on
  `playr` and accesses core functionality only through `playr::backend`.

## Features

- **Resolve and play:** web pages, direct streams, local files, title search,
  VLC (default) or mpv playback, resume positions, `--next`/`--continue`,
  `--print-url`, `--serve`, `--pipe`, `--download`, `--dry-run`, and
  `--list-formats`.
- **Torrents:** embedded `librqbit` playback and serving behind a fail-closed
  active-route VPN gate, subtitle selection, seeding controls, and share plans,
  with an optional manual no-VPN mode when you opt in on the CLI or per profile
  in VISTORA. Automatic torrent starts still require a VPN. BEP-52 v2-only
  magnets are unsupported.
- **Safety:** strict adult-content moderation by default (operator override only
  with `PLAYR_MODERATION_ADMIN=1` plus `--allow-adult`), a fixed 30 GiB per-file
  remote video limit, loopback capability tokens, profile containment, and
  backups with secrets stripped. Torrents require a VPN detected by the default
  active-route gate; manual torrent starts without a VPN need an explicit opt-in
  with an IP-exposure warning or confirmation, and automatic starts always
  require a VPN. Moderation checks names and URLs only: local files, direct
  media URLs, local-host URLs, and `--no-ytdlp` targets are not
  content-inspected, and `--list-formats` uses the same probe and moderation
  gate as play for probed remote URLs. No telemetry or accounts.
- **VISTORA:** Home, Movies, TV shows, Search, My list, Continue Watching,
  History, Statistics, Local Library, Downloads, Settings, Details, Collection,
  and Player pages; NFO/artwork and optional TMDB/TVMaze metadata; profile-scoped
  state with optional Argon2id PINs; per-profile **Allow torrents without VPN**
  setting with an IP-exposure confirmation, immediate opt-out, and `No VPN`
  indicators; magnet, link,
  and title downloads with pause/resume, seeding policies, sharing, `.torrent`
  export, and transfer limits; accessible controls, shortcut presets, capture,
  bookmarks, sleep timer, display wake inhibition, and Linux MPRIS controls.
- **Playback backends in VISTORA:** WebView fallback (direct media, `hls.js`,
  faststart remux, progressive streaming, external-player fallback) and native
  GPUI + libmpv playback (Linux, macOS, Windows; dynamically loaded libmpv,
  hardware decode where available).

## Quick start

### Requirements

- Rust 1.100+ to build `playr` and `vistora`.
- Python 3.11+ for repository scripts and local verification helpers.
- `yt-dlp` for web-page resolution and link downloads. `playr setup` can
  provision a pinned, checksum-verified managed copy when allowed.
- `ffmpeg` and `ffprobe` for merging, probes, remuxing, and progressive
  streaming. `playr setup` can provision a managed copy on supported platforms.
- `vlc` (VLC 3 oldrc for position capture; Unix-only for VLC capture) or `mpv`
  for external playback.
- Linux VISTORA builds need the GUI development libraries listed in
  [docs/REFERENCE.md](docs/REFERENCE.md#requirements) (`libfontconfig-dev`,
  `libwayland-dev`, `libwebkit2gtk-4.1-dev`, `libxkbcommon-x11-dev`,
  `libx11-xcb-dev`, `libvulkan1`, plus `xvfb` for headless tests).
- `native-player` builds load libmpv at runtime: on Linux install `libmpv2`
  (Debian/Ubuntu) or `mpv-libs` (Fedora); macOS and Windows native release
  archives bundle libmpv and its runtime libraries.

### CLI and library

```bash
cargo install --path crates/playr --locked
playr --version
playr doctor
playr setup
```

`playr doctor` prints player, `yt-dlp`, `ffmpeg`, VPN route, and history status;
`playr doctor --json` emits the full machine-readable report. `playr setup`
reports existing tools or provisions managed copies into the tools cache and
prints any `MISSING` lines.

### VISTORA desktop

Development run:

```bash
cargo run -p vistora --bin vistora
```

Release native-player build (libmpv):

```bash
cargo build --release -p vistora --features native-player --locked
target/release/vistora
```

In a `native-player` build, native playback is selected by default when a libmpv
runtime library is found; set `PLAYR_VISTORA_NATIVE_PLAYER=0` to force the WebView
backend. A missing or unloadable libmpv warns once and falls back to WebView.
Linux WebView playback requires an X11 window (XWayland counts); native-player
builds prefer Wayland when available.

### First run

- VISTORA opens on the default profile with an empty library until media is
  found. Add folders in Settings → Library folders, or set `PLAYR_LIBRARY`;
  existing `~/Videos`, `~/Movies`, and `~/Downloads` folders are scanned by
  default.
- Downloads land in `~/Downloads/Vistora` unless `PLAYR_VISTORA_DOWNLOAD_DIR` is
  set. Completed downloads join the local library.
- A TMDB API key in Settings enables trending, popular, and metadata search; an
  OpenSubtitles API key enables online subtitle search. Local library use does
  not require either key.
- Magnet and torrent traffic requires a VPN detected by the active-route gate
  by default; non-torrent features work without a VPN. Configure the interface
  in Settings → VPN interface or `--vpn-iface`. For manual torrent starts without
  a VPN, use CLI `--allow-no-vpn` or turn on Settings → Network → **Allow
  torrents without VPN** per profile; the CLI prints an IP-exposure warning and
  VISTORA asks for confirmation. Automatic torrent starts still require a VPN.
- State lives under `$XDG_STATE_HOME/playr/` or `~/.local/state/playr/`
  (profiles, settings, history, download state). Managed tools live under
  `$XDG_DATA_HOME/playr/tools/`; artwork cache under
  `$XDG_CACHE_HOME/playr/artwork/`. See
  [docs/REFERENCE.md](docs/REFERENCE.md#configuration) for every path and
  environment variable.
- Review notes for first-run messages and diagnostics are in
  [first-run-review.md](docs/maintainability/evidence/stage5/first-run-review.md);
  proposed message/behavior changes are approval-gated in
  [STATUS.md](docs/maintainability/STATUS.md).

## Supported platforms

| Component | Linux | macOS | Windows |
| --- | --- | --- | --- |
| `playr` CLI + library | **Tested** on Linux x86_64 (Stage 4 probes; Stage 5 install, `doctor`, `setup`) | **UNTESTED** | **UNTESTED** |
| VISTORA desktop | **Partially tested** on one Linux Wayland host: Stage 4 native-player video playback, scaled 4K, sidecar subtitles, keyboard seeking, fullscreen, display-sleep inhibitor, and resume position; Stage 5 Xvfb launch smoke. WebView live playback, audible audio, OS suspend/resume, and live torrent/download/profile/PIN flows UNTESTED or BLOCKED. | **UNTESTED** | **UNTESTED** |

- Linux status is limited to the recorded host (x86_64, Omarchy/Hyprland
  Wayland, Intel UHD 630 + NVIDIA GTX 1650, ffmpeg 9.1, VLC 3.0.24, mpv 0.42.0,
  yt-dlp 2026.12.14). Other distributions, architectures, and X11-only desktops
  are not tested here.
- Stage 4 Linux statuses are scoped to exercised checks only; untested or blocked
  components are marked UNTESTED or BLOCKED in
  [matrix.md](docs/maintainability/evidence/stage4/matrix.md) and
  [matrix-correction.md](docs/maintainability/evidence/stage4/matrix-correction.md).
- macOS and Windows builds, archives, and runtime behavior were not built or
  run in this pass. They remain UNTESTED in the evidence and
  [verification-checklist.md](docs/maintainability/verification-checklist.md).
- Linux `lua5.4` tests remain BLOCKED on the test host (`lua` 5.5 was used for
  the Stage 4 validation entry); see [docs/VALIDATION.md](docs/VALIDATION.md).

## Known limitations

- **VPN gate scope:** torrents require a VPN detected by the active-route gate
  by default; non-torrent features work without a VPN. The gate probes fixed
  destinations (IPv4 `1.1.1.1` and `151.101.1.69`, IPv6 `2606:4700:4700::1111`
  and `2001:4860:4860::8888`) in the Linux `/proc/net/route` and
  `/proc/net/ipv6_route` tables or the Windows adapter and active-route query,
  applies longest-prefix and metric selection, and requires the same up matching
  interface. Other platforms fail closed, unreadable or malformed probes fail
  closed, absent IPv6 is allowed, and an IPv6 route through a non-VPN interface
  fails. Tailscale counts only with an active default route through `tailscale0`
  (exit node); a split-tunnel WireGuard tunnel with the physical interface as
  default fails. The fixed probes and main table do not verify every destination
  or policy-routing rules, and DNS lookup and resolver traffic is not checked and
  can leak to a physical DNS or ISP resolver even when route probes pass.
  - **Optional no-VPN torrents:** a direct manual torrent start without a VPN
    detected requires either CLI `--allow-no-vpn` or the per-profile VISTORA
    setting. Automatic starts always require a VPN: auto-resume on load,
    auto-seeding on load, after completion, or seed-after-complete, next
    episode, up-next, autoplay, and CLI `--next` and `--continue`. A session
    with a VPN detected at start rechecks every 2 seconds and stops when the
    VPN is lost rather than switching to no-VPN; a session started without a
    VPN under the opt-in does
    not recheck or upgrade. A failed route probe resolves as manual no-VPN only
    under the opt-in and fails closed otherwise. VISTORA cannot cancel an
    already-running external player process when the setting is turned off;
    later and automatic starts require a VPN.
  - **Socket and DNS binding feasibility:** binding torrent sockets and DNS
    lookups to the VPN interface was assessed but is not implemented. Locked
    `librqbit` 9.0.1 exposes `SessionOptions::bind_device_name` with no new
    dependency or vendor edit to bind torrent TCP and uTP, HTTP and HTTPS
    tracker, DHT, LSD, and UPnP discovery sockets. Linux uses `SO_BINDTODEVICE`
    (root or `CAP_NET_RAW` per hyper-util, though an unprivileged run worked on
    the tested host), Windows is unsupported, and the UPnP SOAP HTTP client
    remains unbound. DNS cannot be bound in-process with the current `librqbit`
    API and existing direct dependencies because tracker and DHT hostnames use
    unbound `getaddrinfo` or `tokio::net::lookup_host`; only OS-level namespaces,
    firewall rules, or a system resolver can constrain DNS, or patching
    `librqbit` and adding and implementing a DNS client.
  - BEP-52 v2-only magnets are unsupported.
- See [docs/REFERENCE.md](docs/REFERENCE.md#known-limitations) for the full
  limitation list.

## Installation

### Linux (tested where marked)

**CLI:**

```bash
cargo install --path crates/playr --locked
# verified with --root /tmp/opencode/stage5/install-root:
#   /tmp/.../bin/playr --version -> playr 2.0.0
```

**VISTORA from source:**

```bash
cargo build --release -p vistora --features native-player --locked
target/release/vistora
```

- `cargo build --release -p vistora --features native-player --locked` and the
  debug build (`cargo build -p vistora --bin vistora --locked`) were verified;
  debug and Release binaries launched under Xvfb with isolated HOME/XDG.
- `cargo run -p vistora --bin vistora` is the development launch command.
- For the WebView channel use `cargo build --release -p vistora --locked`
  (build and live WebView playback not exercised in Stage 4/5).

**Linux per-user desktop install** (copy steps verified into an isolated
temporary HOME; not installed into a real desktop by this pass; uses the
existing `playr.svg` icon and `packaging/` desktop entry and AppStream
metadata):

```bash
mkdir -p ~/.local/bin ~/.local/share/applications \
         ~/.local/share/metainfo \
         ~/.local/share/icons/hicolor/scalable/apps
cp target/release/vistora ~/.local/bin/
cp packaging/vistora.desktop ~/.local/share/applications/
cp packaging/vistora.metainfo.xml ~/.local/share/metainfo/
cp packaging/playr.svg ~/.local/share/icons/hicolor/scalable/apps/playr.svg
```

**Release archives (Linux):** both channels are bare `.tar.gz` files with
`LICENSE`, `THIRD_PARTY_NOTICES.md`, and `licenses/`. The native archive
(`vistora-native-1.9.0-linux-x86_64.tar.gz`) was built and verified in Stage 4
(0 `libmpv` lines in `ldd`; it loads system libmpv at runtime). The WebView
archive build was not run in Stage 4/5. There is no `.deb`, `.rpm`, AppImage,
or signed artifact; each archive has a `.sha256` sidecar.

**`playr` release installer:** `scripts/install.sh` downloads the `playr`
binary for Linux musl (`x86_64`, `aarch64`) or macOS arm64 and verifies its
SHA-256 sidecar. The script syntax and self-tests pass; **the live GitHub
release download/install was not tested in this pass.**

### macOS (UNTESTED)

None of these commands were run on macOS in this pass; they are the exact
candidate steps matching the workspace commands and documented release
channels.

```bash
# UNTESTED on macOS
cargo install --path crates/playr --locked
cargo build --release -p vistora --features native-player --locked
target/release/vistora
```

- Requirements: Xcode command-line tools, Rust 1.100+, `yt-dlp`, `ffmpeg` and
  `ffprobe`, and `vlc` or `mpv` for external playback. Native archives target
  `aarch64-apple-darwin` and bundle libmpv and runtime dylibs; WebView archives
  are flat binaries using the system WebKit.
- macOS archives are unsigned and not notarized, with no `.dmg`; archives are
  produced by `.github/workflows/vistora-package.yml` and not verified locally.
- `scripts/install.sh` lists macOS arm64 support; its live release download
  was not tested.

### Windows (UNTESTED)

None of these commands were run on Windows in this pass.

```powershell
# UNTESTED on Windows
cargo install --path crates/playr --locked
cargo build --release -p vistora --features native-player --locked
target\release\vistora.exe
```

- Requirements: MSVC build tools, Rust 1.100+, `yt-dlp`, `ffmpeg` and
  `ffprobe`, and `vlc` or `mpv` for external playback. WebView archives need
  the WebView2 runtime and include `WebView2Loader.dll` when emitted; native
  archives target `x86_64-pc-windows-msvc` and bundle libmpv DLLs at the
  archive root.
- Windows archives are unsigned zip files with no installer or MSIX. The POSIX
  `scripts/install.sh` explicitly refuses Windows. `playr` release builds
  target `x86_64-pc-windows-msvc`.

## CLI examples

Core usage (see [docs/REFERENCE.md](docs/REFERENCE.md) for every flag,
subcommand, exit code, and environment variable):

```bash
playr "https://example.com/live.m3u8"
playr ~/Videos/film.mkv
playr "sintel" -q 720
playr "magnet:?xt=urn:btih:..."
playr find "sintel" --list --json
playr --next
playr --continue
playr --serve URL
```

Safe local examples actually exercised in Stage 4/5 probes (isolated HOME/XDG
and generated fixtures), plus diagnostics:

```bash
playr --help
playr --version
playr doctor
playr doctor --json
playr setup
playr history --json
playr --no-ytdlp --print-url ~/Videos/film.mkv
playr --no-ytdlp --serve ~/Videos/film.mkv
playr --dry-run --download --to ~/Downloads "https://example.com/video.mp4"
playr backup export ~/playr-backup.json
```

A bare argument that is not a URL, existing file, or recognized media extension
is treated as a title. Prefix a path with `./` or pass `--no-search` when a word
is a filename. Network-dependent commands (catalog search, live web resolution,
magnet playback) require network access and, for torrents, a VPN detected by the
active-route gate unless you opt in to manual no-VPN torrents.

## Architecture and workspace layout

```text
Cargo.toml               workspace manifest only (shared deps/lints/profiles)
crates/playr/            playr CLI + core library
  src/                   engine modules, library surface, CLI
    backend.rs           curated frontend facade (playr::backend)
    embedded/            torrent sessions, range/serve, VPN gate, subtitles
    run/                 playback, find, serve, record, doctor, setup, history
    search/, torrent/    Knaben/YTS/Archive and tracker handling
    moderation*.rs       strict content moderation and provider
    history/, tools/, ytdlp/  state, managed tools, yt-dlp integration
  tests/                 CLI integration suites and snapshots
crates/vistora/          VISTORA GPUI desktop application (binary vistora)
  src/player_backend/    WebView and native libmpv backends
  src/services/          library, metadata, playback, profiles, downloads
  src/pages/, components/ screens and reusable UI
  tests/                 headless UI integration suites
docs/                    reference, architecture, validation, maintainability
docs/screenshots/        README screenshots captured from the real app
scripts/                 install, guards, packaging, runtime verification
packaging/               desktop entry, AppStream, icon, VLC extension, notes
licenses/                bundled license texts
```

- `playr` is the default workspace member (`crates/playr`); root `cargo build`
  builds it without GUI dependencies.
- VISTORA depends on `playr` and accesses core functionality only through
  `playr::backend`. GPUI code stays in `crates/vistora`.
- CI enforces the dependency boundary with
  `cargo tree --locked --workspace --exclude vistora ...` plus
  `scripts/check_architecture.py`, and tracks production source size with
  `scripts/size-budget.py`.

## Development and checks

```bash
cargo fmt --all -- --check
cargo clippy -p playr --locked --all-targets -- -D warnings
cargo test -p playr --locked --quiet
cargo clippy -p vistora --locked --all-targets -- -D warnings
cargo test -p vistora --locked --lib --quiet
python3 scripts/check_architecture.py
python3 scripts/test_check_architecture.py
python3 scripts/size-budget.py
python3 scripts/test_packaging.py
python3 scripts/test_installers.py
python3 scripts/test_runtime_scripts.py
python3 scripts/generate_third_party_notices.py --check
```

- [CONTRIBUTING.md](CONTRIBUTING.md): contributor rules and core checks.
- [docs/VALIDATION.md](docs/VALIDATION.md): prerequisites, full check matrix,
  and dated validation log.
- [docs/vistora-architecture.md](docs/vistora-architecture.md): architecture,
  module ownership, invariants, and async task policy.
- [docs/maintainability/verification-checklist.md](docs/maintainability/verification-checklist.md):
  cross-platform feature matrix and manual verification steps.
- [docs/maintainability/STATUS.md](docs/maintainability/STATUS.md): open
  findings, approvals, and stage evidence index.

## Packaging and releases

- **`playr` CLI:** `.github/workflows/release.yml` builds Linux x86_64/aarch64
  musl, macOS arm64, and Windows x86_64 binaries with SHA-256 sidecars. Tag
  pushes publish a GitHub Release; manual runs default to dry run. Live GitHub
  release artifacts were not downloaded in this pass.
- **VISTORA:** `.github/workflows/vistora-package.yml` defines WebView and
  native archives for Linux x86_64, macOS arm64, and Windows x86_64. Native
  builds load libmpv dynamically; Linux native uses system libmpv, macOS native
  bundles an unsigned `vistora.app` with libmpv and staged dylibs, and Windows
  native bundles runtime DLLs beside `vistora.exe`. Archives include `LICENSE`,
  `THIRD_PARTY_NOTICES.md`, and `licenses/`, and are checked by
  `scripts/verify-vistora-archive.py`.
- **Limits:** archives are unsigned bare `.tar.gz`/`.zip` files with no
  `.deb`/`.rpm`/`.dmg`/installer/MSIX; only SHA-256 sidecars are provided.
  See [docs/PACKAGING.md](docs/PACKAGING.md) and
  [packaging/README.md](packaging/README.md).

## Documentation

- [docs/REFERENCE.md](docs/REFERENCE.md): CLI, VISTORA, configuration,
  requirements, architecture, packaging, and known limitations.
- [docs/vistora-architecture.md](docs/vistora-architecture.md): VISTORA
  architecture and invariants.
- [docs/PACKAGING.md](docs/PACKAGING.md) and
  [packaging/README.md](packaging/README.md): release channels, archive layout,
  licenses, and local install notes.
- [docs/dependencies.md](docs/dependencies.md): pinned dependencies and
  supply-chain policy.
- [docs/maintainability/evidence/stage5/verification.md](docs/maintainability/evidence/stage5/verification.md):
  Stage 5 README, installation, and screenshot verification commands/results.
- [docs/maintainability/evidence/stage5/first-run-review.md](docs/maintainability/evidence/stage5/first-run-review.md):
  first-run experience review with approval-gated proposals.
- [CHANGELOG.md](CHANGELOG.md): release history.

## License

MIT licensed. See [LICENSE](./LICENSE),
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md), and `licenses/` for
third-party notices. Native-player builds load libmpv dynamically at runtime
and may carry GPL or LGPL obligations depending on the libmpv and FFmpeg build;
see [docs/PACKAGING.md](docs/PACKAGING.md).
