# Stage 4 features and checks evidence (Linux)

Date: 2026-12-28
Repository: `/home/playground/Projects/playr`, branch `chore/maintainability-pass`, HEAD
`478abb5` plus uncommitted Stage 4 docs/scripts/evidence.
Host/toolchain: see `environment.txt` (Linux 7.3.10-6-omarchy x86_64, Hyprland 0.57.2 Wayland
with `DISPLAY=:0`, rustc/cargo 1.100.1, Python 3.14.10, ffmpeg/ffprobe n9.1, mpv 0.42.0,
VLC 3.0.24, yt-dlp 2026.12.14.235905, Intel UHD 630 + NVIDIA GTX 1650, PipeWire/PulseAudio
sink `alsa_output.pci-0000_00_1f.3.analog-stereo` at volume 0.00, no VPN interface, `lua5.4`
missing, `xdotool`/`wmctrl` missing).

Status correction, 2026-12-28: the first version of this file labeled each Linux feature row
PASS when any subcheck passed. That overclaimed rows with untested or blocked subchecks.
Statuses and section headings now name only the exercised scope. Rows with unexercised required
subchecks are UNTESTED or BLOCKED, and partial subchecks that passed stay noted separately.
Factual observations and raw logs, screenshots, JSON, and test output were not changed. See
`matrix.md` for the corrected matrix and `matrix-correction.md` for the rationale and evidence
list.

Release binaries rebuilt from the working tree for this stage (no source changes):

```bash
cargo build --release -p playr --locked
cargo build --release -p vistora --features native-player --locked
# target/release/playr  sha256 8ba6be64a83aecda9a29babd3bb97d81972a712ad8fd6b7249fc00b7c00c8058
# target/release/vistora sha256 51b5e4874fa6b3d1effcf6d8518b2356948c5d1cca69468fbcfc4746ab324452
```

## Automated CLI probes (`verify_runtime.py`)

Command: `TMPDIR=/tmp/opencode python3 scripts/verify_runtime.py --json docs/maintainability/evidence/stage4/verify-runtime.json --markdown docs/maintainability/evidence/stage4/verify-runtime.md`

All 16 probes PASS (exit 0), using temporary HOME/XDG state, generated fixtures, and loopback
HTTP only:

- `fixture-generation`: generated 640x360 2 s + 3840x2160 1 s H.264/AAC fixtures, sidecar SRT,
  ffprobe dimensions matched.
- `cli-help`, `cli-version`, `cli-doctor-json`, `cli-history-empty`, `cli-continue-empty`,
  `cli-next-empty`, `cli-torrent-vpn-gate` (exit 2, VPN refusal), `cli-local-print-url`,
  `cli-serve-direct`, `cli-download-dry-run` (destination absent), `cli-local-playback-handoff`
  (stub player received fixture path), `cli-local-external-player` (real mpv, exit 0),
  `cli-profile-scoping` (default=`Probe Default`, alpha=`Probe Alpha`, beta empty),
  `cli-backup-roundtrip` (v2 export + fresh-state import restored history), and
  `cli-download-loopback` (SHA-256 matched served fixture).
- Full output is in `verify-runtime.md` / `verify-runtime.json`; no private user paths or
  private media were used.

## Release/window tests and checks from this session

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | PASS |
| `git diff --check` | PASS |
| `python3 scripts/check_architecture.py` | PASS: 744 files, 0 violations |
| `python3 scripts/test_check_architecture.py` | PASS: 40 tests |
| `python3 scripts/size-budget.py` | PASS: 844 files / 6009 functions, baseline unchanged |
| `python3 scripts/test_size_budget.py` | PASS: 27 tests |
| `python3 scripts/test_packaging.py` | PASS: 56 tests |
| `python3 scripts/test_installers.py` | PASS: 19 tests |
| `python3 scripts/generate_third_party_notices.py --check` | PASS |
| `python3 scripts/test_runtime_scripts.py` | PASS: 15 tests |
| `python3 -m py_compile scripts/runtime_benchmark.py scripts/verify_runtime.py scripts/test_runtime_scripts.py` | PASS |
| `INSTA_UPDATE=no cargo test -p playr --locked --lib` | PASS: 663 passed (24.21 s) |
| `INSTA_UPDATE=no cargo test -p vistora --features native-player,vistora-tests --locked --lib` | PASS: 1987 passed, 3 ignored (46.29 s) |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_ui --locked --quiet` | PASS: 1 passed (187.05 s) |

Raw logs are `static-checks.log`, `cargo-playr-lib.log`, `cargo-vistora-lib.log`, and
`cargo-vistora-ui.log`; summaries are in `cargo-test-summary.txt`. The three ignored VISTORA
library tests are manual opt-in microbenchmarks/live-network debug tests, not feature failures.

## Packaging/install checks

| Command | Result |
| --- | --- |
| `python3 scripts/package-vistora.py archive --platform linux --channel native --version 1.9.0 --binary target/release/vistora --out-dir /tmp/opencode/stage4-evidence/dist` | PASS: `vistora-native-1.9.0-linux-x86_64.tar.gz` + `.sha256` (sidecar verified OK) |
| `python3 scripts/verify-vistora-archive.py <archive> --channel native --platform linux` | PASS |
| `ldd <extracted vistora>` check via `verify-vistora-archive.py --ldd-file ldd-native.txt` | PASS: 0 `libmpv` lines (`ldd-native.txt` 12K) |
| `cargo install --path crates/playr --locked --root /tmp/opencode/stage4-evidence/install-root` then `install-root/bin/playr --version` | PASS: `playr 1.9.0` (cargo emitted expected unused-workspace-patch warnings for `gpui-fast-linux`/`zed-xim` when installing the playr package alone) |
| `python3 scripts/test_packaging.py`, `scripts/test_installers.py`, notices check | PASS (see table above) |

Not run: WebView-channel archive build/verification, actual Linux desktop-file install into a
real home, macOS/Windows archives or installer smoke tests. `lua5.4` is absent so the Lua VLC
extension tests remain BLOCKED as recorded in Stage 0.

## Real-window VISTORA verification (Linux, native-player release)

Environment for the live runs: isolated `HOME`/`XDG_STATE/DATA/CACHE/CONFIG` under
`/tmp/opencode/stage4-evidence/vistora`, `PLAYR_LIBRARY=/tmp/opencode/stage4-evidence/media`,
`PLAYR_NO_AUTO_DOWNLOAD=1`, `PLAYR_LOG=info`, real `WAYLAND_DISPLAY=wayland-1`/Hyprland session.
Generated fixtures: `Probe Film (2026).mp4` (1280x720, 30 s, H.264/AAC, 17 MiB) with sidecar
`Probe Film (2026).srt`, and `FourK Film (2026).mp4` (3840x2160, 10 s, H.264/AAC, 38 MiB);
`ffprobe` confirmed dimensions, codec `h264`, frame rate 30/1, duration 30.0 s / 10.0 s.

### Playback and Subtitles — Playback PASS for native libmpv video only; Subtitles PASS for sidecar SRT rendering only

- Launched `target/release/vistora`; after the local library scan (`vistora-library-index.json`
  contained both movies), searched for the fixture through the header search and pressed Return.
  The header search was cleared before screenshots so no filesystem path appears.
- Log (`logs/vistora-session1.log`):
  - `INFO native libmpv player selected`
  - `INFO native libmpv decode mode hwdec="auto-safe" ...`
  - `INFO native video EGL ready egl=1.5 api="OpenGL 3.2 core"`
  - `INFO native video presentation: wayland-gpu (hwdec=auto-safe)`
  - `INFO native video hardware decode: vaapi`
  - `INFO display sleep inhibited for playback cookie=185290991`
- Screenshot `playback-subtitles.png`: 1280x720 fixture video, time 0:01 / 0:30, frame timecode
  00:00:01.967, subtitle cue `Vistora subtitle probe` visible above the control card, no file
  paths, no private data.
- Audio routing check: during playback `pactl list short sink-inputs` showed a PipeWire sink
  input (recorded for the 1080p attach run in `sink-inputs-1080p.txt`). The host sink volume was
  0.00 (muted), so audible output was not verified; do not claim sound was heard.
- 117 VISTORA library tests whose names contain `subtitle` passed in the full library run
  (for example `direct_subtitle_capability_auto_selects_original_sidecar`,
  `online_subtitle_search_download_loads_and_returns_to_tracks`).
- WebView real-window playback was not exercised in this session; only the native-player
  release was launched live.
- Corrected status (2026-12-28): Playback PASS only for native libmpv video playback. WebView
  live playback UNTESTED; audible audio UNTESTED because the host sink was muted at volume
  0.00. Subtitles PASS only for sidecar SRT cue rendering; live subtitle menu toggle and
  file-picker interactions UNTESTED.

### 4K playback — PASS for native 3840x2160 decode and scale on 1920x1080 display only; native 4K display and WebView 4K UNTESTED

- `ffprobe` on `FourK Film (2026).mp4`: `h264`, `3840x2160`, `30/1`, 10 s.
- Real-window playback log (`logs/vistora-session1.log` / `logs/vistora-4k-attach.log`) shows
  `native video presentation: wayland-gpu (hwdec=auto-safe)` and
  `native video hardware decode: vaapi`; `display sleep inhibited` cookie present.
- Screenshot `4k.png` shows the 4K fixture playing at 0:01 / 0:10 in the window; no
  filesystem path appears in it.
- Live-process attach measurement (steady state after 2 s startup, 3 s window at
  1920x1080@1.5 scaled display): `0.037` cores, peak RSS `328.5 MiB` (`attach-4k-steady.json`);
  the first 3 s at playback startup measured `3.646` cores, peak RSS `724.6 MiB`
  (`attach-4k-startup.json`), showing the startup/decode initialization transient. The host
  display is 1920x1080, so this proves 4K decode/scale playback, not native 4K panel output.

### Seeking — PASS for keyboard Left/Right 10 s seek only; pointer/drag seek UNTESTED

- Live MPRIS position polling during `Probe Film` playback: before `25.200` s, after Left
  `15.200` s, after Right `25.633` s (10 s steps plus elapsed playback time).
- Screenshot `seeking.png` shows frame timecode 00:00:25.733, player time `0:25 / 0:30`, toast
  `Forward 10 seconds`, and the second subtitle cue.
- History recorded `position_secs: 10` when leaving the session (see resume below).
- 39 VISTORA library tests with `seek` in the name passed; `vistora_ui` integration suite
  passed.

### Fullscreen — PASS

- Live `f` key during playback: Hyprland client `fullscreen=2`, geometry changed from
  `658,12 592x696` to `0,0 1280x720` logical, captured as 1920x1080.
- Screenshot `fullscreen.png` shows full-screen video with subtitle and auto-hidden controls
  (no path/private data).
- Escape returned `fullscreen=0` and geometry `658,12 592x696` without a crash; closing the
  window left 0 `vistora` processes (`pgrep -x vistora` empty).
- 5 VISTORA library tests with `fullscreen` in the name passed; `vistora_ui` passed.

### Sleep/resume — BLOCKED for OS suspend/resume; app-level display-sleep inhibit, sleep timer tests, and resume-position subchecks PASS

- Display-sleep inhibitor: live log cookies `185290991`, `185290992`, `185290993`, `185290994`,
  and `185291005` show `display sleep inhibited for playback cookie=N`; the matching
  `display sleep inhibition released cookie=N` lines were observed at playback end
  (14:57:18, 14:57:54, 14:58:31, 14:59:22 UTC). The surveyed code also releases on pause and
  exit; this live run did not pause mid-playback to capture a separate pause release line.
- Sleep timer: VISTORA library run included 14 tests with `sleep` in the name (for example
  `sleep_timer_commands_schedule_cancel_fire_and_respect_paused_state`,
  `sleep_timer_countdown_ticks_only_while_options_panel_is_visible`,
  `app_events::tests::source_change_cancels_sleep_timer_unless_autoplay_continues`) — all
  passed. A live options-menu click-through for the sleep timer was not automated.
- Resume position: history file recorded `position_secs: 10` for the synthetic local media after
  switching away at 10 s. After cleanly closing and relaunching VISTORA with the same isolated
  state, playing the same media started at `10.6` s (MPRIS transition `Stopped -> Paused ->
  Playing` at 10.6 s; log shows playback start after relaunch).
- OS suspend/resume was not attempted on this desktop host; it is BLOCKED here and remains a
  manual check in the checklist for a disposable machine.

### Torrents — BLOCKED for live VISTORA torrent UI, public DHT/tracker, and real VPN-gated playback; loopback engine and CLI tests PASS

- `cargo test -p playr --locked --lib`: 663 passed, including 42 torrent-named tests and loopback
  fixture tests such as `download::tests::torrent_tests::local_mode_downloads_via_loopback_tracker_and_seeder`,
  `shared_file_downloads_verified_over_local_peer_and_keeps_source_unmodified`,
  `verified_completion_gating_rejects_missing_truncated_and_unreported_files`, and
  `download::share::tests::plan_hashes_single_file_deterministically_without_writing_source`.
- VISTORA library run: 17 torrent-named tests passed (for example downloads/share state,
  export/validation, seeded policy). `verify_runtime.py` verified CLI VPN gate refusal for a
  synthetic magnet with an absent `--vpn-iface` (exit 2, `VPN is not connected`).
- Limits: no public tracker/DHT/UPnP network test was performed; the host has no VPN interface,
  public tracker/DHT checks are disallowed by the checklist rules, and the live VISTORA
  Downloads torrent UI with a local seeder was not driven in this session. Manual steps are in
  the checklist; the embedded engine behavior above is from the repository's loopback fixtures.
  Row status is BLOCKED for the live torrent scope; loopback and CLI subchecks PASS separately.

### Downloads — UNTESTED for live VISTORA GUI and embedded torrent downloads; CLI loopback link download PASS

- `verify_runtime.py` `cli-download-loopback`: `playr --download --to <tmp>
  http://127.0.0.1:<port>/Probe%20Film%20%282026%29.mp4` exit 0, SHA-256 matched the served
  fixture (6.2 s including yt-dlp startup).
- Benchmark `download` (5 runs, 16 MiB deterministic payload at 8 MiB/s throttle): all SHA-256
  matches; wall median 8.208 s (range 8.064-8.466), avg CPU median 0.745 cores (0.738-0.750),
  peak RSS median 82.8 MiB (82.5-83.5), effective 1.950 MiB/s (1.890-1.980). See
  `benchmarks.md` and `benchmark-results.json`. Payload is synthetic bytes, not playable media.
- VISTORA library run: 52 tests with `download` in the name passed; playr library: 50 passed.
- Limits: live VISTORA Downloads page progress/pause/cancel/export/share was not driven by UI
  automation; embedded torrent download resource use was not benchmarked. Download measurements
  cover the CLI link path (playr + yt-dlp) only. Row status is UNTESTED for the full feature;
  CLI loopback link download subcheck PASS only.

### Profiles — UNTESTED for live VISTORA profile picker/PIN; CLI scoping/backup probes and automated tests PASS

- `verify_runtime.py`: isolated `PLAYR_PROFILE` scoping returned `Probe Default` for default,
  `Probe Alpha` for alpha, and empty for beta; v2 backup export/fresh import roundtrip restored
  the seeded entry.
- VISTORA library run: 186 tests with `profile` in the name and 64 with `pin` passed (for example
  profile isolation, PIN change/remove requiring current PIN, gate/persistence tests); the
  `vistora_ui` suite passed, which includes shell/profile menu/PIN flows.
- Limits: live profile picker/PIN entry was not driven with keyboard automation in the real
  window; the PIN security findings recorded in `STATUS.md` (H4, 3f-1 to 3f-4) remain
  unimplemented and approval-gated, and this functional probe makes no security-fix claim. Row
  status is UNTESTED for live VISTORA Profiles; CLI isolated and backup probes and automated
  tests PASS separately.

## Benchmark details and limits

See `benchmarks.md`, `benchmark-results.json`, `attach-1080p.md`, `attach-4k-steady.md`, and
`attach-4k-startup.md`.

- Host load during the benchmark run (2026-12-28, 15:07-15:10 UTC): load average 4.35/8.39/6.40
  at start, 3.62/5.99/5.81 at end on 12 CPUs; other processes were using the shared host.
  Comparisons were interleaved across players. Treat small gaps as noise and use the reported
  ranges.
- Dedicated decode comparison (null/dummy outputs, software decode forced with
  `--hwdec=no` / `--avcodec-hw=none`; same generated 5 s 1280x720 fixture):
  - mpv: median 5.297 s wall, 0.138 cores, 122.5 MiB RSS (5 runs, ranges in `benchmarks.md`)
  - VLC: median 5.176 s wall, 0.091 cores, 101.4 MiB RSS
  - playr+mpv: median 5.298 s wall, 0.137 cores, 130.4 MiB RSS
  - playr+VLC: median 5.224 s wall, 0.097 cores, 109.0 MiB RSS
  - Limits: dummy outputs skip display/audio presentation; mpv/VLC defaults and internal
    pipelines differ despite identical fixture/args; the report does not crown a winner.
- Real-window native VISTORA playback (steady state after startup, 5 s attach window):
  - 1080p fixture: 0.066 cores, peak RSS 299.4 MiB (`attach-1080p.md`)
  - 4K fixture: 0.037 cores, peak RSS 328.5 MiB (`attach-4k-steady.md`); startup transient over
    first 3 s was 3.646 cores / 724.6 MiB (`attach-4k-startup.md`).
  - These are short local-file windows with hardware decode (VAAPI) and Wayland GPU
    presentation; attach numbers include whatever the app did during the window and are not a
    long-soak or fullscreen 4K measurement.
- Startup/idle: CLI `playr --version` median 4.22 ms (n=5); VISTORA isolated empty-profile
  window startup median 1.603 s (n=5, range 1.564-1.655 s), idle CPU rounded 0.000 cores over
  5 s (below the 0.001-core rounding floor; sampled at 0.1 s), idle peak RSS median 200.4 MiB.
  Startup includes window-manager polling latency (~50 ms plus `hyprctl` query).
- No fabricated numbers: every scenario reported PASS with raw runs in `benchmark-results.json`;
  blocked/unavailable scenarios in the checklist remain explicitly marked for macOS/Windows.

## Remaining user checks

- Run macOS and Windows checklist sections; record results in a new dated evidence file (do not
  copy Linux statuses).
- Verify audible audio on an unmuted sink/device and WebView real-window playback on each
  platform (and Linux if desired).
- Run OS suspend/resume on a disposable machine/session.
- Run a live VISTORA GUI torrent/download/profile/PIN click-through with a local seeder or legal
  fixture and no private media.
- Build/verify WebView archives on each packaging runner if needed; Lua VLC tests still need
  `lua5.4`.
