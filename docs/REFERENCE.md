# Reference

Detailed CLI, VISTORA, configuration, architecture, and limitation notes for
playr and VISTORA. The main README covers the quick start and core usage.

## CLI reference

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

A bare argument that is not a URL, existing file, or recognized media
extension is treated as a title. Prefix a path with `./` or pass
`--no-search` when a word is a filename.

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
| `-F, --list-formats` | Show `yt-dlp` formats for the target. Probed remote URLs use the same moderation gate as play; local files, direct media URLs, and `--no-ytdlp` skip probing and are checked by name and URL only. |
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
| `--vpn-iface <NAME>` | Require this VPN interface for torrent traffic; env `PLAYR_VPN_IFACE`. |
| `--allow-no-vpn` | Allow direct manual torrent starts without a VPN detected; prints an IP-exposure warning to stderr. `--next` and `--continue` require a VPN and ignore this flag. |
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

### Moderation

Strict adult-content moderation checks target names and URLs. Local files, direct
media URLs, local-host URLs, and targets passed with `--no-ytdlp` are checked by
name and URL only and are not probed or content-inspected on any command. For
probed remote URLs, `--download`, `--pipe`, normal play, and `--serve` probe and
check the resolved URL before acting (dry-run paths that intentionally skip
probes remain dry-run). `--list-formats` uses the same probe and moderation gate
for probed remote URLs before listing formats; probe failures and blocked
resolved URLs stop the command. The skipped-probe targets keep working when
their name and URL pass moderation, but their contents are not inspected.

## Torrent VPN and no-VPN mode

Torrents require a VPN detected by the active-route gate by default. Other
features work without a VPN.

The gate checks fixed public probe destinations in the main route table: IPv4
`1.1.1.1` and `151.101.1.69`, and IPv6 `2606:4700:4700::1111` and
`2001:4860:4860::8888`. Linux reads `/proc/net/route` and
`/proc/net/ipv6_route`; Windows queries adapters and active routes; other
platforms fail closed. Route selection uses longest-prefix match and metric
tie-breaks and requires every evaluated active route to use the same up
interface that matches the pinned or default VPN name. Unreadable or malformed
probes fail closed, absent IPv6 is allowed, and an IPv6 route through a non-VPN
interface fails. Tailscale counts only when the active default route exits
through `tailscale0` or the Windows `Tailscale` adapter (exit node). A
split-tunnel WireGuard tunnel with the physical interface as default fails
detection. The fixed probes and main table do not verify every destination or
policy-routing rules. DNS lookup and resolver traffic is not checked and can leak
to a physical DNS or ISP resolver even when route probes pass.

A VPN detected at session start is rechecked every 2 seconds and the session
stops when the VPN is lost. The session never switches to no-VPN mode
automatically. A session started without a VPN under the manual opt-in does not
recheck or upgrade later. A failed route probe resolves as manual no-VPN only
under the opt-in; otherwise it fails closed.

### CLI opt-in

- `--allow-no-vpn` allows direct manual torrent starts without a VPN detected and
  prints this warning to stderr:

  ```text
  playr: warning: --allow-no-vpn allows torrent traffic without a VPN detected. Other people in the torrent can see your IP address.
  ```

- If a VPN is detected at start, the session uses it and stops if the VPN drops,
  even with `--allow-no-vpn`.
- `--next` and `--continue` require a VPN and ignore `--allow-no-vpn`; playr
  prints a warning that the flag does not apply.

### Manual and automatic starts

Torrent starts without a VPN are allowed only from direct manual user action and
only when the opt-in is enabled. Automatic paths always require a VPN even when
the opt-in is on: auto-resume on load, auto-seeding on load, after completion,
and seed-after-complete, next episode, up-next and autoplay, and CLI `--next` and
`--continue`.

### Socket and DNS binding feasibility

Binding torrent sockets and DNS lookups to the VPN interface was assessed and is
not implemented. The locked `librqbit` 9.0.1 already exposes
`SessionOptions::bind_device_name` with no new dependency or vendor edit to bind
torrent TCP and uTP, HTTP and HTTPS tracker, DHT, LSD, and UPnP discovery
sockets. Linux uses `SO_BINDTODEVICE`. hyper-util documents root or
`CAP_NET_RAW` as a requirement,
though an unprivileged run worked on the tested host. Windows is unsupported.
The UPnP SOAP HTTP client remains unbound. DNS cannot be bound in-process with
the current `librqbit` API and existing direct dependencies: tracker and DHT
hostnames use unbound `getaddrinfo` or `tokio::net::lookup_host`. Only OS-level
namespaces, firewall rules, or a system resolver can constrain DNS, or patching
`librqbit` and adding and implementing a DNS client. No new dependencies or
vendor edits were made.

## VISTORA reference

VISTORA is the GPUI desktop application over the same `playr` backend. Its
architecture and design notes live in `docs/vistora-architecture.md`.

- **Shell:** header navigation, inline search with instant local matches, command palette (`Ctrl/Cmd+K`), avatar menu, responsive phone/tablet/desktop layouts, bundled Fraunces and Manrope fonts, and theme tokens in `theme.rs`.
- **Pages:** Home, Movies, TV shows, Search, My list, Continue Watching, History, Statistics, Local Library, Downloads, Settings, Details, Collection, and Player.
- **Metadata:** local NFO and sibling artwork, TMDB metadata and artwork cache, TVMaze episode metadata, and optional API keys.
- **Library:** incremental profile-scoped index, missing-folder reporting, series grouping, sidecar subtitle indexing, collections, and opt-in in-memory duplicate hashing. Duplicate grouping never moves or deletes files.
- **Downloads:** magnet, video-link, and title-search downloads render as a responsive poster-card grid with artwork/placeholders, status badges, progress bars, peer/upload telemetry, and compact actions. They run through `playr::backend::download` with live progress, torrent pause/resume, link cancellation, retry, and per-profile persistence. Torrent discovery defaults to Public (fallback public trackers, DHT, LSD, UPnP, and TCP+uTP); Local only binds loopback, drops public trackers/DHT/UPnP, and uses explicit loopback peers or trackers. Completed torrents follow the Ask, Always, or Off seeding policy; the Downloads page shares files or folders in place with a magnet, exports stored `.torrent` files, deletes through confirmed safe plans, and applies 256 KB/s-step transfer limits live. Each download gets a dedicated folder under `~/Downloads/Vistora`; completed videos are added to Local library. Torrent downloads and shares active without a VPN show a `No VPN` badge on their card.
- **Settings:** profile-scoped playback, audio, subtitle, video, capture, network, storage, profile, and accessibility preferences. Network preferences include the VPN interface, torrent discovery mode, transfer limits, and **Allow torrents without VPN** (off by default; see [Optional no-VPN torrents](#optional-no-vpn-torrents)). Accessibility offers text scale from 85% to 150%, high contrast, and reduce motion; shortcuts support Vistora, mpv-inspired, and VLC-inspired presets with per-action rebind, conflict reassignment, unbind, and reset.
- **Profiles:** multiple profiles with optional PINs hashed with Argon2id, profile-scoped state, and profile switching. **Allow torrents without VPN** persists per profile as `allow_torrents_without_vpn`. A profile with damaged PIN metadata stays locked at startup; the boot gate can switch to another profile, and the damaged PIN can be reset from Settings → Profiles after confirmation or by fixing profile.json.
- **Player:** floating rounded icon-first control card with back, circular play/pause (hold-to-2x updates the speed button), seek, captions, options, mute/volume slider (also in compact layouts), external handoff, fullscreen, short time/speed labels, and no transient OSD banner. Floating 300px menu panels anchor above the control bar at the bottom-right with their own dark surface, shadow, icon badge, title, dividers, and selected rows: Audio & subtitles (audio tracks, subtitle On/Off, offset, size, and a Load subtitle file picker that converts and attaches a subtitle live), Playback options (A-B loop markers), and Chapters (scrolling rows with host-derived current chapter). Native `native-player` sessions render this menu directly in GPUI from the typed `PlayerMenuModel` through normal player commands; rows use native focusable buttons with Enter/Space activation and a short reduced-motion-aware entrance fade, while WebView fallback sessions use the cached `setMenu` bridge and bounded polled `state().me` action queue. No extra windows, blur, or video resize. Sidecar subtitles are auto-discovered beside local videos and in `Subs`/`Subtitles` folders, embedded/native cues lift above visible controls, and the mini-player, up-next/autoplay, and explicit fallback remain. Player and mini-player chrome show `No VPN` while active torrent playback runs without a VPN.

### Optional no-VPN torrents

- **Setting:** Settings → Network → **Allow torrents without VPN** is off by
  default and persists per profile (`allow_torrents_without_vpn`). Turning it on
  opens a confirmation dialog titled `Allow torrents without VPN?` with the body:
  `Other people in the torrent can see your IP address and associate it with
  torrents you play, download, seed, or share. If the VPN drops during a torrent
  where a VPN was detected, Vistora stops it instead of continuing without a
  VPN.` The actions are **Cancel** and **Allow without VPN**.
- **Turning it off:** turning the setting off takes effect immediately with no
  confirmation, persists the setting, stops active torrent downloads, seeds,
  shares, and served playback that run without a VPN while keeping downloaded
  files, and leaves sessions with a detected VPN running.
- **Indicators:** the header shows a `No VPN` badge when the setting is on and
  diagnostics report VPN not detected, or while torrent work without a VPN is
  active. Download and share cards and player and mini-player chrome show
  `No VPN` for active work without a VPN. The badge accessible copy says torrent
  traffic is not using a VPN and warns that other people can see your IP
  address.
- **Manual starts only:** starting torrents without a VPN requires a direct
  manual user action and the opt-in. Auto-resume on load, auto-seeding on load,
  after completion, and seed-after-complete, next episode, up-next, autoplay, and
  CLI `--next` and `--continue` always require a VPN.
- **External player:** VISTORA cannot cancel an already-running external player
  process when the setting is turned off. Later manual and automatic starts
  require a VPN.
- **Detection limits:** the active-route gate uses fixed probes in the main route
  table. Split-tunnel VPNs with a physical default route fail detection, and DNS
  resolver traffic is not checked and can leak. See
  [Torrent VPN and no-VPN mode](#torrent-vpn-and-no-vpn-mode) and
  [Socket and DNS binding feasibility](#socket-and-dns-binding-feasibility).

### Playback backends

- **WebView fallback:** generated local HTML page with a host-owned transport UI. Direct playable media plays in the WebView; `.m3u8` uses the bundled `hls.js 1.5.13` asset (Apache-2.0). MKV, TS, and M2TS go through complete faststart remux or progressive fragmented-MP4 streaming. Remote and torrent H.264 uses progressive copy; AV1, VP9, and HEVC use CPU decode with optional NVENC H.264 encode. Unsupported codecs fall back to bounded complete transcode or explicit external-player offer.
- **Native player (Linux, macOS, Windows):** `--features native-player` loads libmpv at runtime through hand-written FFI and `libloading`; it has no compile-time libmpv link dependency. In a `native-player` build, native playback is selected by default on all three platforms when a libmpv runtime library is found; set `PLAYR_VISTORA_NATIVE_PLAYER=0` to keep the WebView backend. A missing or unloadable library warns once and falls back to WebView. Linux looks for `libmpv.so.2`/`.so.1`/`.so`; macOS checks bundled/executable `libmpv.dylib`/`libmpv.2.dylib`, `vistora.app/Contents/Frameworks`, and Homebrew paths; Windows checks `mpv-2.dll`/`libmpv-2.dll`/`libmpv.dll` beside the executable and in `mpv/`. On Linux Wayland the default `auto` presentation uses libmpv's OpenGL renderer through EGL into a desynchronized sub-surface below the GPUI window, with hardware decode (`hwdec=auto-safe`, usually VAAPI or NVDEC) and no CPU frame copies. On Linux X11, macOS, and Windows the baseline is SW `bgr0` rendering, Vec-backed aligned buffers, and a `WgpuDynamicTexture` staging/blit path; software presentation requests copy-back `hwdec=auto-copy` on Linux (and `hwdec=auto-safe` on non-Linux) so hardware decoders with CPU frame transfer can be used while libmpv still falls back to software decoding on unsupported hosts. Both render paths size their target from the fitted video area's physical pixels (logical video bounds multiplied by the window scale factor, with checked dimension and allocation fallback) and resize buffers, textures, and the Wayland EGL viewport when window size, fullscreen, or DPI changes. Native sessions start libmpv with `video-rotate=no`, read track `demux-rotation` (falling back to `rotate`), and apply rotation per presentation path. On Wayland GPU presentation, session setup sets the numeric `video-rotate` property to the user rotation only (`0` by default), so libmpv adds the container's rotation metadata once while VAAPI/GPU frames remain on the native path without CPU filter conversion. Software presentation keeps automatic rotation disabled and applies transpose filters over copy-back frames, composing metadata and user rotation explicitly. Rotated videos render upright on both paths without libmpv's SW crop abort; source changes reset rotation state, advance a generation fence, and clear the mailbox/display so a newly loaded video never inherits the previous video's rotation or last frame. `PLAYR_VISTORA_PRESENTATION=auto|software|gpu` overrides Linux Wayland selection, and `PLAYR_VISTORA_HWDEC=no|auto-copy|auto-safe` (aliases `software`, `copy`, `safe`) overrides hardware decode negotiation for software and GPU presentation probes. Native playback also holds a display-sleep inhibitor while playing (releasing on pause, end, error, or exit) and exposes playback metadata and remote transport controls through the Linux session-bus MPRIS service, with cfg-target display-awake hooks for macOS IOKit and Windows SetThreadExecutionState; native GPUI controls and menus render above the video while unsupported sources use the explicit fallback/external-player path. (macOS/Windows Now Playing/SMTC runtime adapters remain runner-gated.)

Playback modes are `Integrated only`, `Integrated + fallback` (default, never
auto-launches an external player except external-only web targets), and
`Always external`. Local direct and remuxed files select a matching or
untagged same-stem `.srt` sidecar and materialize it as a managed WebVTT temp
that is cleaned on close.

### VISTORA security and persistence

- Moderation is always on; blocked and uncertain verdicts refuse.
- Torrent traffic requires a VPN detected by the active-route gate by default; the gate fails closed. Sessions where a VPN is detected recheck every 2 seconds and stop when the VPN is lost. Optional manual no-VPN torrents follow [Torrent VPN and no-VPN mode](#torrent-vpn-and-no-vpn-mode).
- The fixed remote video limit is 30 GiB per selected file with no override. Local files and loopback torrent streams are exempt.
- Artwork downloads use an SSRF guard. Loopback proxy servers use 256-bit capability tokens.
- State writes are atomic and durable where supported. Corrupt JSON is quarantined as `.corrupt-<unix>.bak`. Settings are owner-only `0600` on Unix.
- Profile PINs are a UI lock only. Profile files are not encrypted, and anyone with filesystem access can bypass, remove, or change a PIN, or corrupt profile metadata. Damaged PIN metadata fails closed at startup and can be reset via a confirmed action in Settings → Profiles or by fixing profile.json manually. PIN throttling is in memory.

### Platform notes

VISTORA uses pinned `gpui-kit =0.13.0`, `gpui-webview =0.13.0`, and
`wry =0.57.4`. On Linux the WebView player requires an X11 window, so a
Wayland session uses XWayland when `DISPLAY` is available. Setting
`PLAYR_VISTORA_WAYLAND=1` selects native Wayland and disables the integrated
WebView player. Native-player builds default to platform-default windowing
when native playback is selected (or requested with a truthy
`PLAYR_VISTORA_NATIVE_PLAYER`), so on Linux they prefer Wayland and fall back
to X11.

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
| `PLAYR_VISTORA_NATIVE_PLAYER` | In `native-player` builds targeting Linux, macOS, or Windows, native libmpv is selected by default when the runtime library is available. Explicit truthy values (`1`/`true`/`yes`) request it; any explicit non-truthy value (for example `0`) keeps the WebView backend. |
| `PLAYR_VISTORA_PRESENTATION` | Native-player presentation mode: `auto` (default, Wayland GPU when available), `software` (force SW render path), or `gpu` (request Wayland GPU presentation; falls back if unavailable). |
| `PLAYR_VISTORA_WAYLAND` | Forces platform-default native Wayland windowing for VISTORA; WebView integrated playback then falls back to external offer. |
| `PLAYR_VISTORA_DOWNLOAD_DIR` | Folder for VISTORA torrent and link downloads instead of `~/Downloads/Vistora`. |
| `TMDB_API_KEY`, `PLAYR_TMDB_API_KEY` | TMDB API key fallback. Saved Settings take precedence. |
| `VISTORA_REDUCE_MOTION` | Truthy value disables rotating hero motion. |
| `PLAYR_BIN` | VLC Lua extension selects this `playr` binary instead of `playr` on `PATH`. |

State lives under `$XDG_STATE_HOME/playr/` or `~/.local/state/playr/`, with
named profiles under `profiles/<slug>/`:

- `history.json`: shared CLI and VISTORA watch history, resume positions, subtitle preferences.
- `vistora-settings.json`: VISTORA settings, owner-only on Unix.
- `profile.json`: profile metadata and optional PIN hash.
- `vistora-watchlist.json`, `vistora-collections.json`, `vistora-ratings.json`, `vistora-search-recents.json`, `vistora-command-recents.json`, `vistora-library-index.json`, `vistora-downloads.json`: profile state.
- `blocked-sources.txt`, `moderation-reports.txt`: global moderation state.
- Managed tools live under `$XDG_DATA_HOME/playr/tools/`; artwork cache under `$XDG_CACHE_HOME/playr/artwork/`; temporary remux, torrent, and embed assets live under the system temp directory and are cleaned on close or superseded sessions.

Internal and test-only environment overrides are implementation seams, not
end-user API. See the source and tests for those names.

## Requirements

| Requirement | Used for |
| --- | --- |
| Rust 1.100+ | Building `playr` and `vistora`. |
| `yt-dlp` | Resolving web pages. `playr setup` can provision a pinned, checksum-verified copy when allowed. |
| `ffmpeg` and `ffprobe` | Merging streams, probes, VISTORA remux/progressive streaming, fixture tests. `playr setup` can provision a managed copy where supported. |
| `vlc` (default) or `mpv` | External playback. VLC position capture uses VLC 3 oldrc; mpv uses IPC. |
| Linux GUI libraries | Building VISTORA on Linux: `libfontconfig-dev`, `libwayland-dev`, `libwebkit2gtk-4.1-dev`, `libxkbcommon-x11-dev`, `libx11-xcb-dev`, and `libvulkan1`. Add `xvfb` for headless tests. |
| `libmpv` runtime | Native-player builds on Linux/macOS/Windows load libmpv at runtime. Linux needs `libmpv2` (Debian/Ubuntu) or `mpv-libs` (Fedora); macOS/Windows native release archives bundle libmpv and staged runtime libraries. Build-time libmpv headers or linker libraries are not required. |
| NVIDIA driver and `nvidia-smi` (optional) | NVENC H.264 encoding in VISTORA progressive streaming. Without it, VISTORA uses CPU `libx264`. |

### Installation details

The release installer supports Linux `x86_64` and `aarch64` musl and macOS
`aarch64`. Windows builds `x86_64-pc-windows-msvc`; download the `.exe` or
build with Cargo. See `scripts/install.sh` for `PLAYR_VERSION`,
`PLAYR_INSTALL_BASE_URL`, and `PLAYR_INSTALL_DIR`.

VISTORA build options:

```bash
cargo run -p vistora --bin vistora
cargo install --path crates/vistora
cargo build --release -p vistora --locked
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

Native-player build (Linux/macOS/Windows; native is selected by default when libmpv is available):

```bash
cargo build --release -p vistora --features native-player --locked
PLAYR_VISTORA_NATIVE_PLAYER=0 target/release/vistora
```

See `packaging/README.md` and `docs/PACKAGING.md` for release archives,
system package names, and license notes.

## Architecture and repository layout

`playr` is the default workspace member (`crates/playr`). It exposes a narrow
library surface (`cli`, `error`, `media`, `player`, `util`, `backend`, `run`)
and keeps engine modules private under `crates/playr/src/`. `vistora` is an
opt-in workspace member (`crates/vistora`) that links the `playr` library
in-process through `playr::backend` and owns all GPUI, WebView, and profile UI
code under `crates/vistora/src/`.

```text
crates/playr/               playr library and CLI
  src/                       engine modules, library surface, and CLI
    embedded/                torrent sessions, range serving, VPN gate, subtitles
    run/                     command orchestration, record, find, serve, playback
    search/                  Knaben, YTS, Archive, HTTP helpers
    moderation*.rs           strict content moderation and provider
    history/, state_lock.rs  watch history and cross-process state lock
  tests/                     CLI integration suites and snapshots
crates/vistora/              VISTORA GPUI application
  src/player_backend/        WebView and native libmpv backends (Linux/macOS/Windows)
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
- `docs/best-of-two-plan.md`: forward roadmap and open decisions.

## Development and verification

Run the standard checks from the repository root:

```bash
cargo fmt --all -- --check
cargo clippy -p playr --locked --all-targets -- -D warnings
cargo clippy -p playr --locked --no-default-features --lib -- -D warnings
cargo clippy -p playr --locked --no-default-features --features frontend-api --all-targets -- -D warnings
cargo clippy -p playr --locked --features frontend-api --all-targets -- -D warnings
cargo clippy -p vistora --locked --all-targets -- -D warnings
cargo clippy -p vistora --features vistora-tests --all-targets --locked -- -D warnings
cargo clippy -p vistora --features native-player --all-targets --locked -- -D warnings
cargo clippy -p vistora --features native-player,vistora-tests --all-targets --locked -- -D warnings

cargo test -p playr --locked --quiet
cargo test -p playr --locked --no-default-features --lib --quiet
cargo test -p playr --locked --features frontend-api --lib --quiet
cargo test -p playr --no-default-features --features frontend-api --locked --lib --quiet
cargo test -p vistora --locked --lib --quiet
cargo test -p vistora --features vistora-tests --lib --locked --quiet
cargo test -p vistora --features native-player --locked --lib --quiet
cargo test -p vistora --features native-player,vistora-tests --lib --locked --quiet
DISPLAY=:0 cargo test -p vistora --features vistora-tests --test vistora_e2e --locked --quiet
DISPLAY=:0 cargo test -p vistora --features vistora-tests --test vistora_player_fallback --locked --quiet
DISPLAY=:0 cargo test -p vistora --features vistora-tests --test vistora_embedded_open --locked --quiet
DISPLAY=:0 cargo test -p vistora --features native-player,vistora-tests --test vistora_embedded_open --locked --quiet

RUSTDOCFLAGS="-D warnings" cargo doc -p playr --no-deps --locked
RUSTDOCFLAGS="-D warnings" cargo doc -p vistora --no-deps --locked

python3 scripts/check_architecture.py
python3 scripts/test_check_architecture.py
python3 scripts/size-budget.py
python3 scripts/test_size_budget.py
python3 scripts/test_packaging.py
python3 scripts/test_installers.py
python3 scripts/test_playback_tools.py
```

CI rejects GUI, window, or webview crates anywhere in the `playr` dependency
graph, including dev and build edges. The rejection check starts from
`cargo tree --locked --workspace --exclude vistora --edges all --prefix none --format '{p}'`
and fails if any layer matches a forbidden crate prefix.

CI runs Linux checks (including root dependency isolation), MSRV checks, Windows/macOS library checks and VISTORA feature combinations including `native-player,vistora-tests`, Linux VISTORA feature combinations, and headless UI suites under Xvfb. The separate `vistora-package` workflow builds WebView and native release archives for Linux, macOS, and Windows. Current validation counts and recording rules live in `docs/VALIDATION.md`. See `CONTRIBUTING.md` for contributor ground rules.

Playback benchmark helpers:

```bash
python3 scripts/make_playback_fixture.py --out-dir /tmp/vistora-fixtures
python3 scripts/av_sync_probe.py --x 296 --y 300 --duration 8 --out probe.json
python3 scripts/thread_sample.py --pid <app-pid> --duration 5 --out threads.json
python3 scripts/verify_runtime.py --json verify.json --markdown verify.md
python3 scripts/runtime_benchmark.py --runs 5 --json bench.json --markdown bench.md
```

The runtime scripts are safe local evidence tools: `verify_runtime.py` uses temporary
HOME/XDG state, generated fixtures, and a loopback-only download server;
`runtime_benchmark.py` records startup, idle, playback, and download resource measurements
with explicit BLOCKED/UNTESTED results when prerequisites are missing. The cross-platform
manual and scripted matrix is in `docs/maintainability/verification-checklist.md`.

## Packaging and releases

- **playr CLI:** `.github/workflows/release.yml` builds Linux x86_64/aarch64 musl, macOS arm64, and Windows x86_64 binaries with SHA-256 sidecars. Tag pushes publish a GitHub Release; manual runs default to dry run.
- **VISTORA:** `.github/workflows/vistora-package.yml` builds WebView and native archives for Linux x86_64, macOS arm64, and Windows x86_64. Native builds load libmpv dynamically and select it by default when available; Linux native archives use system libmpv, macOS native archives bundle an unsigned `vistora.app` with libmpv and staged runtime dylibs, and Windows native archives bundle runtime DLLs beside `vistora.exe`. Every archive includes `LICENSE`, `THIRD_PARTY_NOTICES.md`, and `licenses/` texts and is checked by `scripts/verify-vistora-archive.py`; Linux archive checks verify that neither channel links libmpv at process start.

Known packaging limits: VISTORA artifacts are unsigned bare `.tar.gz` or `.zip` files with no `.deb`, `.rpm`, `.app`, `.dmg`, installer, or MSIX yet. `THIRD_PARTY_NOTICES.md` includes a generated transitive crate notice table checked by CI. Full license text files for every transitive SPDX family and release-specific libmpv/FFmpeg license review remain open. See `docs/PACKAGING.md` and `licenses/`.

## Known limitations

- **No DRM support.** Only sources `yt-dlp` supports, direct media URLs, local files, and catalog matches.
- **VPN gate scope:** the gate probes fixed destinations in the main IPv4/IPv6
  route table and does not verify every destination or policy-routing rules;
  split-tunnel WireGuard with the physical default route fails detection,
  Tailscale counts only with an active default route through `tailscale0`, and
  DNS lookup and resolver traffic is not checked and can leak to a physical DNS
  or ISP resolver even when route probes pass. Torrent starts without a VPN are
  manual opt-in only; automatic starts always require a VPN, and VISTORA cannot
  cancel an already-running external player process when the setting is turned
  off. Socket and DNS binding was assessed but not implemented: locked `librqbit`
  9.0.1 exposes `SessionOptions::bind_device_name` with no new dependency or
  vendor edit for torrent sockets, Linux uses `SO_BINDTODEVICE`, Windows is
  unsupported, the UPnP SOAP HTTP client remains unbound, and DNS cannot be bound
  in-process with the current `librqbit` API and existing direct dependencies.
  See [Torrent VPN and no-VPN mode](#torrent-vpn-and-no-vpn-mode) and
  [Socket and DNS binding feasibility](#socket-and-dns-binding-feasibility).
  BEP-52 v2-only magnets are unsupported.
- **Remote size policy:** the 30 GiB cap is enforced from advertised sizes and metadata probes; unknown-size direct `.mp4` playback and remote length changes after preflight remain edge cases.
- **Moderation coverage:** moderation checks names and URLs, not media contents. Local files, direct media URLs, local-host URLs, and targets passed with `--no-ytdlp` are checked by name and URL only and are not probed or content-inspected. `--list-formats` goes through the same probe and resolved-URL moderation gate as play for probed remote URLs; the skipped-probe targets remain name/URL-only checked.
- **VISTORA WebView:** Linux requires X11/XWayland for the WebView player; unsupported containers and codecs rely on explicit external-player fallback. Progressive HDR and 4K software decode can be CPU-heavy and may start with a brief black frame while first fragments arrive. Some pages outside the redesigned shell keep legacy styling.
- **VISTORA native player:** Linux, macOS, and Windows builds exist. On Linux Wayland uses EGL/libmpv OpenGL zero-copy surface presentation with hardware decode; EGL/libwayland-egl must be installed and full GPU setup failures fall back to software at creation. X11-only Linux, macOS, and Windows use the GPUI dynamic-texture software presentation baseline; macOS/Windows runtime smoke, hardware decode behavior, and performance remain unverified on this Linux host and await real runner proof. Linux X11-only desktops still show the large-window latency residual.
- **Profiles:** PINs lock the UI only; JSON state is not encrypted and filesystem access can bypass, remove, or change a PIN or corrupt profile metadata. Damaged PIN metadata fails closed and can be reset via the confirmed Settings → Profiles action or by fixing profile.json manually. Throttling is in memory. TMDB keys are stored in owner-only settings.
- **Playback pipeline:** VLC position capture uses VLC 3 oldrc and is Unix-only; `--pipe` cannot seek; remux seeks restart ffmpeg; only dedicated NVIDIA GPU 0 is probed for NVENC.
- **QA scope:** headless UI tests mock WebViews and backends. Real compositor, audio, and hardware behavior is verified through local evidence logs referenced from `docs/libmpv-gpui-spike.md`, not all as CI gates; current recording rules are in `docs/VALIDATION.md`.
