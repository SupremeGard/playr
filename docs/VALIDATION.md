# Validation

This page records validation prerequisites, automated checks, reproducible
media and probe helpers, and dated entries for checks that were actually
run. Do not record a check you did not run.

## Prerequisites

- Rust 1.100 or newer (workspace `rust-version = "1.100"`, edition 2024)
  with the `rustfmt` and `clippy` components.
- Python 3.11 or newer for the repository scripts (stdlib `tomllib`).
- `ffmpeg` and `ffprobe` for remux and playback fixture tests.
- `yt-dlp` for live web resolution, and `vlc` (VLC 3 oldrc) or `mpv` for
  external playback.
- Lua 5.4 for the VLC extension tests in CI.
- Linux GUI build libraries: `libfontconfig-dev`, `libwayland-dev`,
  `libwebkit2gtk-4.1-dev`, `libxkbcommon-x11-dev`, `libx11-xcb-dev`, and
  `libvulkan1`; add `xvfb` for headless UI suites. The `native-player`
  feature loads libmpv dynamically at runtime; Linux test hosts need a libmpv
  runtime library (`libmpv2` on Debian/Ubuntu or `mpv-libs` on Fedora), with
  matching macOS/Windows runtime libraries for platform smoke tests.
- Optional dependency gates: `cargo install cargo-deny cargo-machete`.
- A real Linux X11/XWayland or Wayland session, audio sink, and GPU when
  collecting real-window evidence. Headless CI does not replace those runs.

## Automated checks

Standard checks from `README.md` (Development and verification):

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
python3 scripts/stage_macos_libmpv.py --help >/dev/null
python3 scripts/test_installers.py
python3 scripts/test_playback_tools.py
```

Packaging, supply-chain, and installer checks from `docs/PACKAGING.md`,
`docs/dependencies.md`, and the workflows:

```bash
python3 scripts/generate_third_party_notices.py --check
cargo deny --workspace --all-features check
cargo machete
cargo tree --duplicates
! cargo tree --locked --workspace --exclude vistora --edges all --prefix none --format '{p}' \
  | grep -E '^(gpui|wry|webkit2gtk|gtk|gdk|javascriptcore-rs|soup3|wayland|raw-window-handle|winit|tao|x11|xkbcommon|wgpu|naga|ash|glow|glutin|blade|metal|objc|cocoa|core-foundation|core-graphics|core-text|quartz|accesskit|ashpd)'
sh -n scripts/install.sh
sh -n packaging/vlc/install.sh
lua5.4 packaging/vlc/test_json.lua
lua5.4 packaging/vlc/test_extension.lua
```

The `! ... | grep` check fails CI if a GUI, window, or webview crate appears
anywhere in the `playr` package graph, including dev and build edges. Plain
`cargo tree` always exits 0, so it only lists the graph and is not the gate by
itself.

## Reproducible media and probe helpers

Playback benchmark helpers from `README.md` are local evidence tools, not
CI gates:

```bash
python3 scripts/make_playback_fixture.py --out-dir /tmp/vistora-fixtures
python3 scripts/av_sync_probe.py --x 296 --y 300 --duration 8 --out probe.json
python3 scripts/thread_sample.py --pid <app-pid> --duration 5 --out threads.json
python3 scripts/verify_runtime.py --json verify.json --markdown verify.md
python3 scripts/runtime_benchmark.py --runs 5 --json bench.json --markdown bench.md
```

`verify_runtime.py` runs safe CLI probes with temporary HOME/XDG state, generated
fixtures, and a loopback-only download server; `runtime_benchmark.py` measures
startup, idle, playback, and download resource use, reporting BLOCKED/UNTESTED
instead of fabricating values when prerequisites are missing. The complete
cross-platform feature matrix and manual steps are in
`docs/maintainability/verification-checklist.md`.

`python3 scripts/test_playback_tools.py` unit-tests these helpers. See
`docs/libmpv-gpui-spike.md` for methodology and historical measurements;
its `/tmp/opencode/...` paths are ephemeral session artifacts, while
durable summaries live in that document.
Automated tests generate local fixtures in temporary directories and use
loopback peers only; they never use public trackers or DHT.

## Validation log

### 2026-12-22 - live VISTORA E2E pass and local episode navigation fix

Branch `chore/maintainability-pass` after `7ceb25d`, covering the real-window
VISTORA E2E pass and the local TV episode navigation fix it found:

- Real-window Hyprland 0.57.2 pass with the default WebView build and an
  isolated library/profile state covered Home, Movies, TV shows (grouped
  local series), Search, Details, watchlist toggle, collection create/view,
  ratings, Profiles create/switch/switch-back, Settings quality save,
  History, Statistics, Continue watching, Local library rescan, Filters,
  Notifications, command palette, responsive compact bottom navigation,
  windowed/fullscreen/mini player chrome auto-hide, seek, speed, volume,
  A/B loop, and Back. Screenshots are under `/tmp/opencode/e2e/shots/`
  (ephemeral session artifacts).
- Found: local TV **Next episode** in the player sent the next title query
  (`Signal Lost s01e02`) instead of the local episode file and failed with
  “No playable source found”. Fixed local-library series resolution for
  player Next/Prev, seeded nav flags, Up-Next/autoplay, and Details
  episode-row/next-up Play targets (`library_service::local_episode_neighbors`
  and `local_series_episode_map`); catalogue/TVMaze series keep the existing
  verified-list flow.
- Live retest passed: Next from `Signal.Lost.S01E01.mp4` opened
  `Signal.Lost.S01E02.mp4` and recorded episode 2 in history; Details row
  Play for S01E02 with mocked TVMaze metadata also played the local file
  and recorded episode 2.
- Automated checks after the fix: `cargo fmt --all -- --check` and
  `git diff --check` passed; clippy `-D warnings` passed for root default,
  no-default, frontend-api, and combined variants and for VISTORA default,
  `vistora-tests`, `native-player`, and combined variants. Root tests:
  600 library, 110 CLI, 7 doctests; no-default 586; frontend-api 600;
  combined 586. VISTORA library tests: 1,246 default, 1,363 `vistora-tests`,
  1,278 `native-player`, and 1,395 combined (1 ignored each). Headless UI
  suites `vistora_ui`, `vistora_redesign_ui`, `vistora_player_fallback`,
  `vistora_embedded_open`, and native-player `vistora_embedded_open` passed.
- Rustdoc `-D warnings` (root and VISTORA), architecture guard (625 files,
  0 violations; 40 self-tests), size budget (721 files, 3,851 functions;
  27 self-tests), packaging (39), installer (19), playback tools (16),
  notices, shell syntax, Lua tests, `cargo machete`, and dependency
  isolation all passed.
- Not launched in this live pass: native libmpv player window, VLC/mpv
  external handoff, or a clean installed release archive; those paths are
  covered by the automated suites above only.

### 2026-12-22 - maintainability pass slice 2 (documentation and cleanup)

Working tree on branch `chore/maintainability-pass`, after commit
`5ba656a` plus the slice-2 documentation and dead-material cleanup:

- `cargo fmt --all -- --check` - pass.
- `python3 scripts/check_architecture.py` - pass, 621 files, 0 violations.
- `python3 scripts/size-budget.py` - pass, baseline 0 files / 3 functions; measured 715 files / 3,812 functions.
- `cargo machete` - pass, no unused dependencies (after the slice-1 fix).
- `python3 scripts/generate_third_party_notices.py --check` - pass (`THIRD_PARTY_NOTICES.md`).
- `python3 scripts/test_packaging.py` - 33 tests pass.

Pending/not yet recorded in this pass: the full cargo clippy/test/rustdoc
matrix and the headless UI suites. No real-window, compositor, audio, GPU,
or hardware proof was captured for this entry.

### 2026-12-22 - maintainability pass final matrix

Branch `chore/maintainability-pass` after `cc500fd`, plus final documentation
and guard fixes:

- `cargo fmt --all -- --check` - pass.
- Root clippy `-D warnings` - pass for default, no-default library,
  frontend-api, and no-default plus frontend-api configurations.
- Root tests - 593 library, 110 CLI, and 7 doctest tests pass; no-default
  library, frontend-api library, and combined no-default plus frontend-api
  library runs also pass.
- VISTORA clippy `-D warnings` - pass for default, `vistora-tests`,
  `native-player`, and `native-player,vistora-tests`; corresponding library
  runs pass with 1,239 / 1,355 / 1,271 / 1,387 tests and 1 ignored each.
- Headless UI integration suites `vistora_ui`, `vistora_redesign_ui`,
  `vistora_player_fallback`, `vistora_embedded_open`, and the native-player
  `vistora_embedded_open` run all pass.
- Rustdoc with `-D warnings` - pass for root and playr-vistora.
- `python3 scripts/check_architecture.py` - 623 files, 0 violations;
  guard self-tests 34 pass.
- `python3 scripts/size-budget.py` - 717 files, 3,813 functions; self-tests
  27 pass.
- `python3 scripts/test_packaging.py` - 33 pass;
  `python3 scripts/generate_third_party_notices.py --check` - pass;
  `python3 scripts/test_playback_tools.py` - 16 pass; `cargo machete` - pass.
- Root dependency-isolation `cargo tree --edges all` check - no forbidden GUI
  crates.

Not performed in this local matrix: GitHub Actions macOS runner execution of
the new `macos` job and Linux `native-player,vistora-tests` UI step, a clean
machine package install and playback smoke, and real-window, compositor,
audio, GPU, or hardware capture. No claim is made for those runs.

### 2026-12-22 - VISTORA follow-up refactors

Branch `chore/maintainability-pass` after `2fe184b`, covering slices 5d
through 5g:

- `cargo fmt --all -- --check` - pass.
- VISTORA clippy `-D warnings` - pass for default, `vistora-tests`,
  `native-player`, and `native-player,vistora-tests`.
- VISTORA library tests - 1,239 default, 1,355 `vistora-tests`, 1,271
  `native-player`, and 1,387 combined pass with 1 ignored each.
- Headless UI integration suites `vistora_ui`, `vistora_redesign_ui`,
  `vistora_player_fallback`, `vistora_embedded_open`, and the native-player
  `vistora_embedded_open` run pass.
- Rustdoc with `-D warnings` - pass for playr-vistora.
- `python3 scripts/check_architecture.py` - 623 files, 0 violations.
- `python3 scripts/size-budget.py` - 717 files, 3,818 functions; budget OK.
- `python3 scripts/test_packaging.py` - 33 pass;
  `python3 scripts/generate_third_party_notices.py --check` - pass;
  `cargo machete` - pass.

No real-window, compositor, audio, GPU, or hardware proof was captured for
this entry.

### 2026-12-22 - maintainability pass final matrix

Branch `chore/maintainability-pass` at `2427fb3`, covering slices 5h and
6a through 6d (profile snapshot loading, installer fixture tests, Lua
decoder parity tests, implicit workspace-member guard, and VISTORA packager
extraction):

- `cargo fmt --all -- --check`, `cargo metadata --locked --format-version 1`,
  and `git diff --check` - pass; workflow YAML parses for `ci.yml`,
  `vistora-package.yml`, `release.yml`, and `supply-chain.yml`.
- Root clippy `-D warnings` - pass for default, no-default library,
  frontend-api, and no-default plus frontend-api.
- Root tests - 593 library, 110 CLI, and 7 doctest pass; no-default library
  575, frontend-api library 593, and combined no-default/frontend-api library
  575 pass.
- VISTORA clippy `-D warnings` - pass for default, `vistora-tests`,
  `native-player`, and `native-player,vistora-tests`.
- VISTORA library tests - 1,239 default, 1,355 `vistora-tests`, 1,271
  `native-player`, and 1,387 combined pass with 1 ignored each.
- Headless UI integration suites `vistora_ui`, `vistora_redesign_ui`,
  `vistora_player_fallback`, `vistora_embedded_open`, and the native-player
  `vistora_embedded_open` run all pass.
- Rustdoc with `-D warnings` - pass for root and playr-vistora.
- `python3 scripts/check_architecture.py` - 624 files, 0 violations; guard
  self-tests 40 pass.
- `python3 scripts/size-budget.py` - 718 files, 3,819 functions, 3 baseline
  function overrides; self-tests 27 pass.
- `python3 scripts/test_packaging.py` - 39 pass, covering the archive
  verifier, notices generator, and `scripts/package-vistora.py`;
  `python3 scripts/test_installers.py` - 19 pass; Lua tests - 198 JSON
  decoder assertions (99 for `json.lua` and 99 for embedded `M.json`) and
  170 extension assertions; `python3 scripts/test_playback_tools.py` -
  16 pass; `python3 scripts/generate_third_party_notices.py --check` - pass.
- Shell syntax checks for both installers, `verify-vistora-archive.py --help`,
  `cargo machete`, and root dependency-isolation `cargo tree --edges all`
  check - pass.
- After the comment-only cleanup in `1535b23`: `cargo fmt --all -- --check`,
  VISTORA clippy default and `vistora-tests`, VISTORA library tests (1,239
  default, 1,355 `vistora-tests`, 1 ignored each), Lua decoder tests (198
  assertions) and extension tests (170 assertions), and `git diff --check`
  pass.

Not performed in this local matrix: GitHub Actions runner execution of the
updated `vistora-package` workflow, release workflow, or macOS/Windows jobs;
a clean-machine package install and playback smoke; and real-window,
compositor, audio, GPU, or hardware capture. No claim is made for those runs.

### 2026-12-22 - VISTORA integration test support dedup

Branch `chore/maintainability-pass` at `38c12c1`, covering slices 7a
(shared redesign UI HTTP mock server) and 7b (shared integration-test
GPUI init, window creation, and env mutation helpers). Full 42-step local
matrix repeated on this tree:

- `cargo fmt --all -- --check`, `cargo metadata --locked --format-version 1`,
  `git diff --check`, and workflow YAML parse for all four workflows - pass.
- Root clippy `-D warnings` - pass in all four configurations; root tests -
  593 library, 110 CLI, 7 doctests; no-default library 575, frontend-api
  library 593, and combined no-default/frontend-api library 575 pass.
- VISTORA clippy `-D warnings` - pass in all four feature configurations;
  library tests - 1,239 default, 1,355 `vistora-tests`, 1,271
  `native-player`, and 1,387 combined pass with 1 ignored each.
- Headless UI suites `vistora_ui` (17.32s), `vistora_redesign_ui`
  (175.93s), `vistora_player_fallback` (11.45s), `vistora_embedded_open`
  (10.73s), and native-player `vistora_embedded_open` (11.12s) pass.
- Root and playr-vistora rustdoc with `-D warnings` - pass.
- `python3 scripts/check_architecture.py` - 624 files, 0 violations; guard
  self-tests 40 pass.
- `python3 scripts/size-budget.py` - 720 files, 3,817 functions, 3 baseline
  function overrides; self-tests 27 pass.
- `python3 scripts/test_packaging.py` - 39 pass;
  `python3 scripts/test_installers.py` - 19 pass; Lua tests - 198 JSON
  decoder assertions and 170 extension assertions;
  `python3 scripts/test_playback_tools.py` - 16 pass;
  `python3 scripts/generate_third_party_notices.py --check` - pass;
  shell syntax checks, `verify-vistora-archive.py --help`, `cargo machete`,
  and dependency-isolation check - pass.

No real-window, compositor, audio, GPU, hardware, or GitHub Actions runner
proof was captured for this entry; a clean-machine package install and
playback smoke remain unrun.

### 2026-12-22 - maintainability slices 8-9 and audit bug fixes

Branch `chore/maintainability-pass` at `087dcdf`, covering the remaining
behavior-preserving slices (shared subprocess runner mechanics in
`d448e52`; magnet fallback parser parity in `403ac97`) and the audit bug
fixes that followed: native subtitle/session teardown, history containment
and symlink-safe reads, bounded moderation verdict cache, checked subtitle
timestamp arithmetic, refusal of hidden watchlist adds, range and
progressive server accept/read/cleanup hardening, Wayland protocol teardown,
bounded `--pipe` child/stderr cleanup, `Error::Directory` for non-temp
directories, and Explore profile-context guarding. Full 42-step local matrix
on this tree:

- `cargo fmt --all -- --check`, `cargo metadata --locked --format-version 1`,
  `git diff --check`, and workflow YAML parse for all four workflows - pass.
- Root clippy `-D warnings` - pass in all four configurations; root tests -
  600 library, 110 CLI, 7 doctests; no-default library 586, frontend-api
  library 600, and combined no-default/frontend-api library 586 pass.
- VISTORA clippy `-D warnings` - pass in all four feature configurations;
  library tests - 1,243 default, 1,360 `vistora-tests`, 1,275
  `native-player`, and 1,392 combined pass with 1 ignored each.
- Headless UI suites `vistora_ui` (17.06s), `vistora_redesign_ui`
  (175.79s), `vistora_player_fallback` (12.16s), `vistora_embedded_open`
  (10.81s), and native-player `vistora_embedded_open` (11.11s) pass.
- Root and playr-vistora rustdoc with `-D warnings` - pass.
- `python3 scripts/check_architecture.py` - 625 files, 0 violations; guard
  self-tests 40 pass.
- `python3 scripts/size-budget.py` - 721 files, 3,846 functions, 3 baseline
  function overrides; self-tests 27 pass.
- `python3 scripts/test_packaging.py` - 39 pass;
  `python3 scripts/test_installers.py` - 19 pass; Lua tests - 198 JSON
  decoder assertions and 170 extension assertions;
  `python3 scripts/test_playback_tools.py` - 16 pass;
  `python3 scripts/generate_third_party_notices.py --check` - pass;
  shell syntax checks, `verify-vistora-archive.py --help`, `cargo machete`,
  and dependency-isolation check - pass.

No real-window, compositor, audio, GPU, hardware, or GitHub Actions runner
proof was captured for this entry; a clean-machine package install and
playback smoke remain unrun. The Windows-only history reparse-point branch
was review-checked against std APIs but not cross-compiled (the local
Windows cross toolchain lacks `x86_64-w64-mingw32-gcc`).

### 2026-12-25 - cross-platform native GPUI + libmpv migration (PR1-PR3)

Branch `chore/maintainability-pass`, starting from `1dfe5dd`: PR1 native
backend parity/dynamic libmpv loading (`0c98c69`), PR2 native GPUI player
menu (`f4c9052`), and the PR3 working tree adding cross-platform native
selection and native package channels.

- `cargo fmt --all -- --check`, `cargo metadata --locked --format-version 1`,
  and `git diff --check` - pass.
- VISTORA clippy `-D warnings` - pass for `vistora-tests`, `native-player`,
  and `native-player,vistora-tests`; library tests - 1,384 default, 1,514
  `vistora-tests`, 1,429 `native-player`, and 1,559 combined pass with 1
  ignored each.
- Headless `vistora_redesign_ui` (292.47s), `vistora_embedded_open`, and
  native-player `vistora_embedded_open` (13.25s) - pass.
- `python3 scripts/check_architecture.py` - 650 files, 0 violations;
  `python3 scripts/size-budget.py` - 749 files, 4,345 functions, 3 baseline
  overrides; guard self-tests (40 and 27) - pass.
- `python3 scripts/test_packaging.py` - 56 pass, including native Linux,
  macOS app-bundle, and Windows runtime-DLL archive layouts and the macOS
  runtime staging helper; `scripts/test_installers.py` - 19 pass;
  `scripts/generate_third_party_notices.py --check` and
  `scripts/verify-vistora-archive.py --help` - pass.
- Live Linux Wayland release (`--features native-player`, no env selection):
  default native selection logged `native libmpv player selected`, Wayland
  EGL/OpenGL 3.2 presentation, VAAPI decode, one `vistora` window, and the
  native GPUI menu/controls; explicit `PLAYR_VISTORA_NATIVE_PLAYER=0` selected
  WebView with no libmpv mapped. Live menu actions, Escape/outside click,
  chapter seek, A-B loop, subtitle toggle/delay, and mini-player transition
  passed. Release perf on fullscreen geometry: 1080p60 `0.058` cores /
  `301,888` kB RSS with A/V offset median `4.878` ms; 4K30 `0.040` cores /
  `360,840` kB RSS with A/V offset median `6.234` ms (thresholds `<= 0.80`
  and `<= 0.60` cores, `<= 450 MB`, within one source frame). Clean UI close
  left 0 Vistora processes and 0 sink inputs.
- Not performed in this local pass: macOS/Windows runtime or cross-target
  compile on real runners (the local Windows GNU target lacks its C
  toolchain), native macOS/Windows package execution, a live subtitle file
  picker interaction, torrent/network-stream live fixture playback, tiled
  (non-fullscreen) release perf, and a long soak. The Windows/macOS package
  jobs are CI-unverified until a runner executes them.

### 2026-12-25 - native menu polish and cleanup (PR4)

Branch `chore/maintainability-pass` after `72f6935`: native menu action rows
and close/step buttons now use focusable GPUI `Button` controls with
Enter/Space activation and reduced-motion-aware entrance fade; panel styles
were split into `pages/player_menu_panel/style.rs`, and the player render
computes the active menu model once.

- `cargo fmt --all -- --check`, `git diff --check`, `cargo metadata` - pass.
- `cargo test --workspace --locked`: 617 root library, 110 CLI, 1,384
  VISTORA library, 7 doctests - pass.
- VISTORA feature libraries: 1,384 default, 1,429 `native-player`, 1,515
  `vistora-tests`, and 1,560 combined pass with 1 ignored each.
- Workspace and VISTORA clippy `-D warnings` across default,
  `vistora-tests`, `native-player`, and combined - pass.
- Rustdoc `-D warnings` for playr-vistora default and `native-player` - pass.
- UI integration suites `vistora_ui` (11.83s), `vistora_embedded_open`
  (14.29s), `vistora_redesign_ui` (256.00s), `vistora_player_fallback`
  (17.52s), and native-player `vistora_embedded_open` - pass.
- `python3 scripts/test_packaging.py` - 56 pass;
  `scripts/test_installers.py` - 19 pass; guard self-tests - 40 and 27 pass;
  `scripts/test_playback_tools.py` - 16 pass; notices/architecture/size
  checks - pass.
- Release native live re-check (default selection, isolated fixture): no
  missing-row clipping after row-height adjustment; subtitle toggle, delay,
  size, loop A/B/clear, and chapters menu actions passed; one `vistora`
  window and no extra windows/blur. Paused idle CPU was `0.006` cores with
  the menu closed and `0.004` cores with it open (delta `-0.002`, under the
  `0.01` regression gate); RSS stayed at `307,592` kB, and 20 menu
  open/close toggles added `56` kB (under the `20` MB gate). Clean UI close
  left 0 processes and 0 sink inputs. Narrow layout remains covered by the
  headless 390px render test; live desktop capture used the full window.

### 2026-12-26 - native player live fixture matrix and subtitle picker

Follow-up live verification on the release native-player build (isolated
`/tmp/opencode` media/state, default selection with no env override):

- Remux MKV: `remux_h264` fixture remuxed to a temp MP4 and played through
  native Wayland EGL with VAAPI hardware decode and sidecar VTT subtitles.
- HEVC MKV: progressive `TranscodeHevc` plan selected NVIDIA NVENC; native
  EGL/VAAPI playback rendered frames.
- HTTP range stream and HLS: served from a localhost byte-range server on
  `127.0.0.1:8766`; `Stream.Sample.2026.mp4` and `index.m3u8` (playlist plus
  `seg_000.ts` range responses) both played through the native backend.
- External subtitle picker: `Load subtitle file…` opened the desktop portal
  `Open File` dialog; selecting `External.Load.srt` loaded it live, displayed
  the cue above the controls, and updated the native menu to On / 0 s / 100%.
- Tiled window: a 604×674 tiled Vistora window opened the native player and
  the Audio & subtitles panel fully within bounds.
- Clean close via the window X left 0 Vistora processes and one `vistora`
  window during the session; no extra windows or blur appeared. Generated
  remux/subtitle temp files are reclaimed by the startup sweep (24 h) rather
  than immediately on window-manager close.
- Still unproven: macOS/Windows runtime and packaging on real runners,
  torrent playback, long soak, and libmpv/FFmpeg release license sign-off.

### 2026-12-26 - native torrent fixture and five-minute release soak

Follow-up on the release native-player build (isolated `/tmp/opencode`
state, default selection with no env override):

- Torrent live fixture: a local HTTP tracker and librqbit seeder on
  `127.0.0.1:46000`/`46001` served `Torrent.Film.2026.mp4` through a magnet
  pasted into the header search field. The app streamed from the embedded
  torrent engine, logged the peer transfer and native Wayland EGL/VAAPI
  playback, and rendered frames in the single Vistora window.
- Five-minute soak: 60 x 4.5 s samples (270 s sampled, 10 Audio & subtitles
  menu open/close cycles) during A-B loop playback of `Demo.Film.2026.mp4`.
  Process CPU min/median/max `0.033`/`0.047`/`0.064` cores; RSS `309,240` kB
  start, `309,764` kB end, `310,192` kB peak (end delta `+524` kB); render
  threads max `0.022` cores/s; no warnings or errors beyond the known startup
  font fallback.
- Clear loop live: clearing from the Playback options panel disabled the
  open loop, and seeking into the former A-B window continued past B (`0:58`)
  with the subtitle still above the controls.
- Clean close via window X: 0 Vistora processes, 0 PipeWire sink inputs, the
  host sink returned to IDLE, and 0 Vistora windows. Generated subtitle temp
  files still await the 24 h startup sweep after window-manager close.
- Cross-target checks for Windows GNU still fail locally because `cc-rs`
  cannot find `x86_64-w64-mingw32-gcc`; macOS targets are not installed.
  These stay runner-verified in CI, and X11-only live playback plus
  libmpv/FFmpeg release license sign-off remain open.

### 2026-12-26 - Flick-borrow parity implementation (PR-1 through PR-8)

Incremental local verification on branch `chore/maintainability-pass` using
isolated `/tmp/opencode` HOME/XDG state and generated fixtures only (never real
user media/config). Each PR was reviewed by comment-sicko before commit; full
release UI suites, the complete feature matrix, and final perf runs remain for
the end-of-series validation pass.

- PR-1 `be3ca51` typed player preferences/observed snapshot: combined
  `native-player,vistora-tests` library 1,581 passing, clippy/fmt clean; live
  native run showed enriched audio track label (`Audio track 1/2 · eng · aac`).
- PR-2 `361b2bd` direct native subtitle tracks/sidecars: 1,601 tests; live
  embedded MOV_TEXT MP4 track switch rendered `Deuxieme cue francaise.`;
  styled ASS sidecar rendered yellow/bold/italic and single External track.
- PR-3 `229c10c` subtitle styling/second track: 1,619 tests; live dual
  subtitle screenshot showed secondary French at top and primary English above
  controls without overlap; style rows visible.
- PR-4 `4b9f7cb` OpenSubtitles search/download: 1,643 tests; local mock server
  `/tmp/opencode/os_mock.py` received GET/POST/download requests, UI search,
  results, loaded and cue screenshots captured (`pr4-search-view.png`,
  `pr4-results.png`, `pr4-loaded.png`, `pr4-cue.png`).
- PR-5 `b9ed3ca` dynamic render targets/rotation/decode/freshness: 1,663 tests;
  live Wayland GPU + VAAPI rendered the 270-degree phone fixture upright after
  fixing mpv numeric rotation semantics (`video-rotate=0` lets mpv add
  metadata once); software copy-back path rendered upright via
  `transpose=cclock`; 4K and ultrawide fixtures fit correctly; GPU and
  software fullscreen/restore produced resize target logs (`1739x978` to
  `1616x909` on SW); `PLAYR_VISTORA_HWDEC=no` logged software fallback on both
  paths (`pr5-rotated-final.png`, `pr5-rotated-sw.png`, `pr5-4k-gpu.png`,
  `pr5-4k-sw-nohw.png`, `pr5-ultrawide.png`, `pr5-final.png`). The stale-frame
  generation gating was unit-tested; a live destructive A-to-B same-session
  transition was not scripted.
- PR-6 `c83beb1` video adjustments panel: 1,694 tests; live panel open/scroll,
  rotate 90 with metadata composition, horizontal flip, custom filters
  (`vflip`, `hue=h=90`) with GPU copy-back switch `auto-safe` to `auto-copy`
  and invalid filter fallback, interlaced fixture Yadif deinterlace, aspect
  crop rows, reset restoring `auto-safe`/no filters, and software-path
  rotate+flip all verified (`pr6-panel.png`, `pr6-rotate.png`, `pr6-flip.png`,
  `pr6-custom-vflip2.png`, `pr6-custom-hue.png`, `pr6-deinterlace.png`,
  `pr6-reset2.png`, `pr6-sw-rotate-flip.png`). A malformed known-filter option
  caused an asynchronous mpv warning rather than property-set rejection; valid
  custom filters applied, and rejection fallback was covered by tests.
- PR-7 `d2f0fca` audio I/O/timing/levels: 1,720 tests; live Audio & subtitles
  panel showed rich eng/fra rows, delay +0.10 s, volume ceiling 150%,
  ReplayGain Track, channels Mono, passthrough AC3, and host output-device list
  (selected `Built-in Audio Analog Stereo` persisted in isolated settings);
  external `external.wav` loaded through the file chooser and mpv selected
  `aid=3 ... [external]` (`pr7-audio-panel2.png`, `pr7-audio-changed.png`,
  `pr7-device-picker.png`, `pr7-device-selected.png`, `pr7-external-loaded.png`).
- PR-8 `f51a6d8` audio effects/equalizer/pitch: 1,749 tests; live Audio effects
  panel toggled Equalizer + Rock preset (10-band `equalizer` chain logged),
  pitch +2 st (`rubberband=pitch-scale=1.122462`), pitch correction off,
  stereo mode cycle (`stereotools=mode=lr>l+r`), and Reset restored `af` empty
  and pitch correction on (`pr8-panel.png`, `pr8-eq-rock.png`,
  `pr8-pitch.png`, `pr8-reset.png`). PipeWire monitor spectral/RMS comparison
  and final perf measurements remain for the final validation pass.

- PR-9 `37f7712` timeline hover previews: 1,766 tests; live local 1080p60
  hover showed a silent decoded frame card above the seek bar with timestamp
  `0:05` and left-edge clamped `0:00` card, playback continued, worker disposed
  without extra windows, and clean close left 0 Vistora processes and 0 sink
  inputs (`pr9-hover.png`, `pr9-hover-left.png`). Hover perf/paint timing
  remains for the final validation pass.
- PR-10 `c7f530b` media information inspector: 1,792 tests; live `I` toggled
  the Info panel on `hd1080p60.mp4`. Values matched ffprobe/mpv: container
  mov/mp4, file size 76.6 KB, H.264 1920x1080, 60 fps, 39.4 kbps live bitrate,
  color format `nv12` (VAAPI `hw-pixelformat`), bt.709/bt.1886/limited, video
  decoder `h264`, hardware decode `vaapi`, AAC/2ch/48 kHz, 0 dropped frames,
  0 s buffered, 0 ms A/V sync (`pr10-final-crop.png`,
  `pr10-final-bottom-crop.png`). A live check caught and fixed codec-name and
  missing-decoder mapping bugs before commit.
- PR-11 `81b1478` screenshots/stream recording: 1,837 tests; live PNG and JPEG
  captures saved to isolated `Pictures/Vistora` at source resolution
  1280x720 with collision naming (`Multi Track.png`, `Multi Track (2).png`),
  subtitles included/excluded per setting (`Multi Track.jpg`), and status/toast
  notes; live recording of a 12 s 6.5 MB H.264/AAC fixture produced a 6.148 s
  1280x720 H.264/AAC MKV validated by ffprobe, with REC indicator/status and
  stable control geometry; an unsupported `mov_text` recording failed cleanly
  with REC leaving and the partial file removed; clean UI close left 0
  processes/sink inputs (`pr11-shot-small.png`, `pr11-recording.png`,
  `pr11e-rec.png`, `pr11j-small.png`). Clipboard image bytes passed the GPUI
  headless/test-seam check, but on this Wayland host `wl-paste` saw only GPUI's
  text MIME offers (pinned GPUI Wayland backend does not send image MIME), so
  desktop clipboard image content remains a platform limitation to revisit;
  save remains functional. Wayland GPU fixture with mov_text also required
  recording failure detection/cleanup, now covered.

- PR-12 `51f6438` transport/speed/repeat/go-to-time/seek/status: 1,865 tests
  and the full `vistora_redesign_ui` integration suite (~292s) passed; live
  chaptered fixture verified the go-to-time dialog (length hint, `0:05`
  submit, status `Jumped to 0:05`), L/K shuttle and speed label/reset,
  frame-step command dispatch, Repeat file looping from `0:10` back through
  `0:00`, `NextChapter` jumping to `Chapter Two` with chapter status, wheel
  events reaching player volume/seek, the Options speed-preset list/key hints,
  and WebView fallback playback (`pr12-goto-dialog-small.png`,
  `pr12-goto-done-small.png`, `pr12-speed2-small.png`,
  `pr12-repeat2-small.png`, `pr12-chapter-small.png`,
  `pr12-web-player-small.png`). WebView live options-panel screenshot was not
  captured because GPUI menu belongs to native; range clamping is covered by
  WebView script/unit tests.
- PR-13 `94dd104` sleep timer/bookmarks: 1,900 tests; live native isolated
  run showed Shift+B bookmark save toast/status, persisted
  `bookmarks` entry in `vistora-settings.json`, Bookmarks panel list/count,
  jump-to-bookmark seek (`0:01`) and toast, remove clearing the store, and
  reopening state showing the persisted bookmark; Options sleep-timer rows
  showed Pause/Quit actions, End of video fired with `already paused` status
  and cleared, and Quit action closed the app cleanly at EOF (0 processes,
  0 sink inputs) (`pr13-bookmark-add-small.png`,
  `pr13-bookmarks-panel-small.png`, `pr13-bookmark-jump-small.png`,
  `pr13-sleep-set-small.png`, `pr13-sleep-fired-small.png`,
  `pr13-reopen2-small.png`). Real minute-countdown wakeup and an actual
  episode-sequence boundary remain covered by fake-clock/unit tests.
- PR-14 `6562af9` rebindable shortcuts, overlay, and accessibility: unit and
  headless UI coverage added for GPUI key normalization, reserved-key
  rejection, deterministic conflict handling, presets, unbind/reset and
  persistence; `?` overlay focus, close, and Escape flows; text scale, high
  contrast, reduce motion, 44px hit targets, accessible labels/tooltips, and
  header geometry at desktop, tablet, and phone widths. The cleanup pass added
  and fixed a tablet-width header geometry regression test around the 820px
  breakpoint and restored player shortcuts from focused header controls.
- PR-15 `654d839` public torrent discovery and transfer lifecycle: loopback
  tracker/seeder tests cover persistent DHT/listen-port configuration, tracker
  validation/deduping, UPnP/uTP settings, Local-mode stripping of public
  trackers, metadata deadline handling, verified completion gating, resume
  recheck, and viewing-resume keys. Public DHT, external tracker, UPnP, and uTP
  live behavior is not verified on this host and remains runner/network-gated.
- PR-16 `7f60dbb` torrent sharing, seeding policy, and transfer controls:
  deterministic share-plan/hash/verification tests, magnet export, stored
  `.torrent` validation/atomic export, safe deletion plans, seeding preference
  persistence, pause/resume, and bandwidth-limit tests passed. An isolated live
  Downloads run showed Share…, `Seeding: Ask`, download/upload limit controls,
  and responsive layout. Earlier capture files were removed in the
  `/tmp/opencode` cleanup; the final validation pass captures fresh evidence.
- PR-17 `679b429` display wake inhibition and MPRIS controls: Linux live
  verification used an isolated `/tmp/opencode/pr17-run` state and
  `/tmp/opencode/pr17-media/Test.Film.2026.mp4`. `gdbus` introspection and
  `GetAll` returned `org.mpris.MediaPlayer2.vistora` at
  `/org/mpris/MediaPlayer2`; playback reported `Playing`, title `Test Film`,
  album `Local Library`, track id `/com/vistora/MediaPlayer2/Track/1`, and live
  duration/position. Remote `PlayPause`, `Play`, `Seek`, `SetPosition`, and
  `Stop` produced the expected `PlayerCommand` flow. ScreenSaver `Inhibit`
  returned cookie `170896981/2`, and `UnInhibit` ran on pause, end-of-file, and
  Stop. A clean window close left 0 Vistora processes, removed the MPRIS bus
  name, and left 0 PipeWire sink inputs. Evidence: `/tmp/opencode/pr17.log`,
  `/tmp/opencode/pr17-*.png`. macOS/Windows Now Playing/SMTC adapters and
  runtime testing remain unverified; only Linux MPRIS is functional.

### 2026-12-28 - Flick-borrow parity cleanup and final validation (PR-1 through PR-17)

Final local validation on branch `chore/maintainability-pass` (cleanup code
through `164d343`, dependency update `4570d1c`, plus this validation
record; no remote push). The cleanup pass split size-budget offenders, kept
architecture boundaries, restored player focus/root shortcut behavior
across modals, woke auto-hidden player chrome on keyboard navigation, fixed
tablet header geometry, and refreshed stale UI expectations.

- `cargo fmt --all -- --check` and `git diff --check` - pass.
- `python3 scripts/check_architecture.py` - 736 files, 0 violations;
  `python3 scripts/test_check_architecture.py` - 40 pass.
- `python3 scripts/size-budget.py` - 836 files / 5,974 functions, 0
  violations (`file <= 1000` production lines, `function <= 100` lines,
  `args <= 5`), baseline 0 files / 3 functions;
  `python3 scripts/test_size_budget.py` - 27 pass.
- Clippy `-D warnings` pass across the full matrix: root default,
  no-default `--lib`, no-default `frontend-api`, and `frontend-api`;
  VISTORA default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests`.
- Library test matrix - pass: root default 661 lib + 110 CLI + 7 doctests,
  no-default `--lib` 620, `frontend-api` 661, no-default `frontend-api` 620;
  VISTORA 1,627 passed / 1 ignored default, 1,848 passed / 1 ignored
  `vistora-tests`, 1,756 passed / 1 ignored `native-player`, and 1,978
  passed / 1 ignored `native-player,vistora-tests`.
- Headless UI integration suites - pass: `vistora_ui` (133.83s),
  `vistora_player_fallback` (23.83s), default `vistora_embedded_open`
  (20.27s), native-player `vistora_embedded_open` (19.42s), and
  `vistora_redesign_ui` (615.43s).
- `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked` and the same for
  `-p playr-vistora` - pass. `cargo deny --workspace --all-features check`
  passes after targeted lock updates: `cargo update -p zbus@6.6.0 --precise
  6.9.0` moved the `notify-rust` `zbus` 6.x path to the patched 6.9.0
  release, and `cargo update -p field-offset --precise 0.3.8` replaced the
  yanked 0.3.6 required by `gtk 0.18.2`. The remaining narrow dated
  exceptions are the existing `RUSTSEC-2026-0293` `ringbuf 0.4.8` exception
  via `librqbit-utp`, and the newly disclosed `RUSTSEC-2026-0724`
  malformed-D-Bus-header DoS exception for `zbus 5.19.0` (forced by the
  direct pin and pinned `gpui-kit 0.13.0` transitive crates requiring
  `^5.5`; fixed only in `zbus >=6.9.0`, exception expiry 2027-03-31).
  `cargo machete` and the root dependency-tree isolation check - pass.
  `scripts/generate_third_party_notices.py --check` - pass.
- Script guards - pass: packaging 56, installers 19, playback tools 16,
  notices check, `sh -n` for `scripts/install.sh` and
  `packaging/vlc/install.sh`, and Lua tests 198 + 170 (`lua` 5.5.1; `lua5.4`
  was unavailable on this host).
- `cargo build --release -p playr-vistora --features native-player --locked`
  - pass.
- Live final release smoke in isolated `/tmp/opencode/final-run` state with
  `/tmp/opencode/final-media/Test.Film.2026.mp4` and default native selection
  (no player env override): keyboard navigation opened Home -> Details ->
  Play and logged `native libmpv player selected`, native EGL/OpenGL 3.2
  Wayland GPU presentation, VAAPI h264 1280x720 hardware decode, and
  PipeWire AAC output. Display sleep inhibition logged cookie `170896988`
  during playback and released on remote pause, then cookie `170896989` on
  `Play` and released by `Stop`. MPRIS at
  `org.mpris.MediaPlayer2.vistora` / `/org/mpris/MediaPlayer2` reported title
  `Test Film`, album `Local Library`, track id
  `/com/vistora/MediaPlayer2/Track/1`, length `12000000` us, `Playing` then
  `Paused`; remote `Play`, `Pause`, `PlayPause`, `SetPosition` (5 s), `Seek`
  (+2 s to 7 s), and `Stop` produced the expected `TogglePlay` / `SeekTo` /
  `SeekBy` commands and positions. `Fullscreen` and `Escape` toggled the
  player chrome live, and clean window close left 0 Vistora processes, no
  MPRIS name owner, and 0 Vistora PipeWire nodes/sink inputs. Evidence:
  `/tmp/opencode/final-live.log` and `/tmp/opencode/final-{home,details,playing,paused,fullscreen}.png`.
- Remaining limitations unchanged: macOS/Windows cross-target compilation and
  Now Playing/SMTC runtime are unverified locally; public DHT/tracker/UPnP/uTP
  behavior is not live-verified on this host; Wayland GPUI clipboard image MIME
  remains a platform limitation; the dated `ringbuf` and `zbus` advisory
  exceptions remain in `deny.toml`. One intermediate live close attempt hit an
  intermittent pinned `gpui-fast-linux 0.1.22` Wayland teardown panic
  (`RefCell already borrowed`, `composition/wayland.rs:181`) after repeated
  seek-drag cancel events; the final evidence run and two other closes exited
  cleanly without a panic.

### 2026-12-28 - Wayland close, zbus 5.19.1, profile-menu focus, offline local search

Local work on branch `chore/maintainability-pass` in four commits (no push):

- Wayland close repro and backport (`vendor/gpui-fast-linux` 0.1.22 with
  upstream commit `4fa7df6f51`, PR #307): on Hyprland 0.57.2 Wayland with
  `/tmp/opencode/vistora-unpatched`, hovering the header avatar until the
  "Profile menu" tooltip popup opened and closing the active window through
  the compositor panicked at
  `gpui-fast-linux-0.1.22/src/fast/composition/wayland.rs:181` with
  `RefCell already borrowed` (exit 134) in 3/3 runs. The patched 0.1.22
  release exited 0 with no panic in 5/5 runs with the same steps; the final
  release artifact was re-run with the tooltip screenshot verified and also
  exited 0. Evidence: `/tmp/opencode/close-repro-before-{1,2,3}.log`,
  `/tmp/opencode/close-repro-after-{1..5}.log`, and
  `/tmp/opencode/close-repro/tooltip.png`.
- zbus 5.19.0 to 5.19.1: reviewed the upstream `src/` diff and changelog
  (`fields.rs` unknown header-field skipping, `header.rs` unknown-flag
  handling, object-server node fixes) and updated the direct `zbus` pin and
  `zbus_macros` to 5.19.1. With a temporary deny config dropping the
  RUSTSEC-2026-0724 ignore, `cargo deny --workspace --all-features check`
  failed on `zbus v5.19.1` because advisory metadata still lists only
  `>=6.9.0` as patched; with the updated dated exception (expiry
  2027-03-31), `cargo deny --workspace --all-features check` passed.
- Profile menu focus: opening from the avatar or keyboard Enter now focuses
  `Activity and stats`; Tab reaches `Local library` in 3 tabs; closing or
  Escape restores focus to the avatar trigger. The redesign Shell flow was
  updated to assert both paths.
- `local_enter_flow` now points catalog providers at a loopback
  `MockServer`, routes empty/error responses, asserts Knaben and Archive mock
  requests were hit, and clears the environment after the flow.

Measurements (single run each, same host, `DISPLAY=:0`,
`cargo test -p playr-vistora --features vistora-tests --test
vistora_redesign_ui --locked --quiet`):

- Baseline HEAD `c797d52`: test 611.65s (command 613s; prior recorded
  validation 615.43s).
- After profile-menu focus only: test 569.98s (command 693s including test
  rebuild).
- After all four changes: test 497.52s (command 514s including test link),
  114.13s (18.7%) below the measured baseline. Run-to-run spread was not
  measured; removed work was grounded in the earlier gdb timing: the Shell
  escape flow's 248-tab traversal and the `local_enter_flow` catalog timeout.

Checks run on the final tree:

- `cargo fmt --all -- --check` - pass.
- `cargo clippy -p playr-vistora --features vistora-tests --all-targets
  --locked -- -D warnings` and `--features native-player,vistora-tests` -
  pass.
- `cargo test -p playr-vistora --features vistora-tests --lib --locked
  --quiet` - 1,848 passed, 1 ignored.
- `cargo metadata --locked`, `cargo deny --workspace --all-features check`
  (with the dated zbus exception), `cargo machete`,
  `scripts/generate_third_party_notices.py --check` - pass.
- `scripts/check_architecture.py` (736 files, 0 violations), `size-budget.py`
  (836 files / 5,974 functions, 0 violations), `test_check_architecture.py`
  (40 pass), `test_size_budget.py` (27 pass) - pass.
- `cargo build --release -p playr-vistora --features native-player --locked`
  - pass.

Not verified: only the avatar tooltip popup was exercised in the live close
repro; other popup types, X11, and non-Linux platforms were not live-tested,
and the GPUI Kit upgrade path was not evaluated. The final redesign time is a
single run and not a repeated median.

### 2026-12-29 - VISTORA UI suites consolidated into vistora_e2e

Merged `vistora_ui` and `vistora_redesign_ui` into one feature-organized
`vistora_e2e` target with 97 isolated flows, fresh per-flow fixtures, serialized
GPUI/env access, panic-safe environment restore, and flow-naming test paths.
Test-only change; no production behavior, dependency, or vendor edits.

Baseline three-run times on the old suites (all pass, no flakes):
`vistora_ui` 126.07 / 130.23 / 128.20 s; `vistora_redesign_ui` 467.69 /
475.55 / 481.13 s. Final `vistora_e2e` five consecutive runs: 97 passed each at
442.27 / 438.62 / 443.53 / 433.39 / 437.28 s, median 438.62 s. Temporary
break checks for `settings::pin::pin_gate_flow`,
`shell::chrome::desktop_shell_navigation_flow`, and
`player::player_fullscreen::fullscreen_layout_flow` failed with the flow names
and were restored byte-for-byte.

Final checks: fmt, all Playr/VISTORA Clippy variants, all Playr/VISTORA library
and focused UI tests, `cargo deny check`, the GPUI dependency leak check,
architecture and size-budget guards passed. Native-player lib reruns passed
after an isolated pass of the timing-sensitive preview worker test. Full
coverage mapping, run times, and commands are in
`docs/maintainability/evidence/vistora-e2e/verification.md`. Commits:
`3840174` consolidation, `1d69f0e` isolated fixtures, `1e149e0` size-budget
test splits, plus the final docs/CI integration commit.
