# Cross-platform verification checklist

Reproducible manual and scripted checks for playr and VISTORA on Linux, macOS, and Windows.
Use this checklist with `scripts/verify_runtime.py` (safe CLI probes) and
`scripts/runtime_benchmark.py` (startup, idle, playback, and download resource measurements).
Record only runs that actually happened. Stage 4 Linux evidence is in
`docs/maintainability/evidence/stage4/`; macOS and Windows remain UNTESTED until someone runs
these steps there and records the environment and results.

## Status definitions

| Status | Meaning |
| --- | --- |
| PASS | The stated steps were actually run on that platform and met the pass criteria. |
| FAIL | The steps were run and did not meet the pass criteria; include the exact failure and evidence. |
| UNTESTED | Not run on that platform yet. |
| BLOCKED | The environment prevents the check (missing hardware, tool, session, or permission); state exactly what is missing and what was still verified. |

Recording rules:

- Record the date, OS/version, CPU/GPU, display server, audio server/sink, tool versions, and
  the commit or working tree for every result.
- Isolated state only: set temporary `HOME`, `XDG_STATE_HOME`, `XDG_DATA_HOME`,
  `XDG_CACHE_HOME`, `XDG_CONFIG_HOME` (and on Windows `USERPROFILE`/`APPDATA`/`LOCALAPPDATA`)
  before launching. Never point tests at real profiles, history, downloads, or private media.
- Use only generated fixtures and loopback peers (`127.0.0.1:0`). Do not use public trackers,
  DHT, or real network services in automated checks.
- Keep file paths, account details, PINs, and private media out of screenshots. Prefer library
  titles or short controlled names in fixtures; crop or recapture rather than edit a screenshot.
- A build or compile is not playback proof. Real-window, compositor, audio, 4K, and hardware
  claims require a real-window run and its screenshot/log. Never reuse an older screenshot or
  invent a number.

## Environment capture

Save the command output in the stage evidence directory (for example
`docs/maintainability/evidence/stage4/environment.txt`).

Linux:

```bash
uname -a
cat /etc/os-release
rustc --version; cargo --version; python3 --version
ffmpeg -version | head -2; ffprobe -version | head -1
mpv --version | head -2; vlc --version | head -2; yt-dlp --version
command -v hyprctl xdotool wmctrl xvfb-run grim gdbus pw-play pactl
nvidia-smi 2>/dev/null | head -15; ls /dev/dri 2>/dev/null
ldconfig -p 2>/dev/null | grep -i mpv
pactl info; pactl list short sinks
ip -brief addr; ip route get 1.1.1.1
```

macOS:

```bash
sw_vers; uname -m
rustc --version; cargo --version; python3 --version
ffmpeg -version | head -2; ffprobe -version | head -1
command -v mpv vlc yt-dlp osascript
system_profiler SPDisplaysDataType SPHardwareDataType SPAudioDataType
```

Windows PowerShell:

```powershell
Get-ComputerInfo | Select-Object WindowsProductName,WindowsVersion,OsBuildNumber
rustc --version; cargo --version; python --version
ffmpeg -version | Select-Object -First 2; ffprobe -version | Select-Object -First 1
Get-Command mpv, vlc, yt-dlp -ErrorAction SilentlyContinue
Get-CimInstance Win32_VideoController | Select-Object Name,DriverVersion
Get-CimInstance Win32_SoundDevice | Select-Object Name,Status
```

Record whether a display server, GPU/decoder, audio sink, and VPN interface are present. A
present sink does not prove audible output; an absent sink blocks audio-dependent checks.

## Prerequisites

Common:

- Rust 1.100+ and Python 3.11+.
- `ffmpeg` and `ffprobe` for generated fixtures and remux/probe paths.
- `yt-dlp` for link downloads and web resolution (`PLAYR_NO_AUTO_DOWNLOAD=1` prevents managed
  tool provisioning during isolated checks).
- A VISTORA-capable desktop session and either `mpv` or VLC for external playback checks.
- Release binaries built from the tree under test:

```bash
cargo build --release --locked
cargo build --release -p vistora --locked
cargo build --release -p vistora --features native-player --locked
```

- A disposable state root. Example (Linux/macOS; adapt paths on Windows):

```bash
export VISTORA_VERIFY_ROOT=/tmp/opencode/playr-verify
rm -rf "$VISTORA_VERIFY_ROOT"
mkdir -p "$VISTORA_VERIFY_ROOT"/{home,state,data,cache,config,media}
export HOME="$VISTORA_VERIFY_ROOT/home"
export XDG_STATE_HOME="$VISTORA_VERIFY_ROOT/state"
export XDG_DATA_HOME="$VISTORA_VERIFY_ROOT/data"
export XDG_CACHE_HOME="$VISTORA_VERIFY_ROOT/cache"
export XDG_CONFIG_HOME="$VISTORA_VERIFY_ROOT/config"
export PLAYR_NO_AUTO_DOWNLOAD=1
```

On Linux keep the real `XDG_RUNTIME_DIR`/`WAYLAND_DISPLAY`/`DISPLAY` when launching a real
VISTORA window; isolate only user state/config/cache. On Windows set `USERPROFILE`, `APPDATA`,
and `LOCALAPPDATA` to disposable directories instead of `HOME`/XDG.

- Generated fixtures (safe, synthetic; no private media):

```bash
ffmpeg -y -hide_banner -loglevel error \
  -f lavfi -i "testsrc2=size=1280x720:rate=30:duration=30" \
  -f lavfi -i "sine=frequency=440:duration=30" \
  -c:v libx264 -preset ultrafast -crf 30 -pix_fmt yuv420p \
  -c:a aac -b:a 64k -shortest -movflags +faststart \
  "$VISTORA_VERIFY_ROOT/media/Probe Film (2026).mp4"

printf '1\n00:00:00,500 --> 00:00:12,000\nVistora subtitle probe\n\n2\n00:00:14,000 --> 00:00:20,000\nSecond subtitle probe\n' \
  > "$VISTORA_VERIFY_ROOT/media/Probe Film (2026).srt"

ffmpeg -y -hide_banner -loglevel error \
  -f lavfi -i "testsrc2=size=3840x2160:rate=30:duration=10" \
  -f lavfi -i "sine=frequency=440:duration=10" \
  -c:v libx264 -preset ultrafast -crf 32 -pix_fmt yuv420p \
  -c:a aac -b:a 64k -shortest -movflags +faststart \
  "$VISTORA_VERIFY_ROOT/media/FourK Film (2026).mp4"
```

`testsrc2` burns an elapsed-time counter into the picture, which helps verify decoding and
seeking in screenshots. `scripts/make_playback_fixture.py --out-dir <dir>` generates the older
120-second viewport/orientation fixtures when a longer file is needed.

Platform notes:

- Linux: real Wayland/X11 session (Hyprland or another compositor), system `libmpv.so.2` (or
  `mpv-libs`) for `native-player`, PipeWire/PulseAudio for audio, `hyprctl` or `xdotool`/`wmctrl`
  for window queries. `xvfb-run -a` supports headless automated suites but not real-window proof.
- macOS: Xcode command-line tools, a logged-in GUI session, audio output, libmpv runtime for
  native builds, and Accessibility permission for the terminal if OS-level window queries are
  used. Archives are unsigned and not notarized.
- Windows: MSVC build tools, WebView2 runtime for the WebView channel, libmpv DLLs beside the
  executable for native archives, an audio device, and PowerShell/CIM (or `tasklist`) for process
  metrics.

## Feature matrix

Statuses below are filled only from runs recorded in this stage. Linux results come from the
Linux host described in `docs/maintainability/evidence/stage4/environment.txt`; macOS and
Windows were not run here and stay UNTESTED. Linux cells name the exercised scope and mark
untested or blocked required subchecks as UNTESTED or BLOCKED; see
`docs/maintainability/evidence/stage4/matrix-correction.md`.

| Feature | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Playback | PASS, native libmpv video playback only. WebView live playback UNTESTED. Audible audio UNTESTED. | UNTESTED | UNTESTED |
| 4K playback | PASS, native 3840x2160 decode and scale on a 1920x1080 display only. Native 4K display UNTESTED. WebView 4K UNTESTED. | UNTESTED | UNTESTED |
| Subtitles | PASS, sidecar SRT rendering only. Subtitle menu toggle and file-picker UNTESTED. | UNTESTED | UNTESTED |
| Seeking | PASS, keyboard Left/Right 10 s seek only. Pointer/drag seek UNTESTED. | UNTESTED | UNTESTED |
| Sleep/resume | BLOCKED, OS suspend/resume not attempted. App-level display-sleep inhibit, sleep timer tests, and resume-position subchecks PASS. | UNTESTED | UNTESTED |
| Torrents | BLOCKED, no VPN interface. Live VISTORA torrent UI, public DHT/tracker, and real VPN-gated playback UNTESTED. Loopback tests and CLI VPN refusal PASS. | UNTESTED | UNTESTED |
| Downloads | UNTESTED, live VISTORA GUI download/progress/pause/cancel and embedded torrent downloads not exercised. CLI loopback link download SHA-256 check PASS. | UNTESTED | UNTESTED |
| Profiles | UNTESTED, live VISTORA profile picker/PIN interaction not exercised. CLI profile scoping/backup probes and automated tests PASS. | UNTESTED | UNTESTED |
| Fullscreen | PASS, live `f`/Escape toggle and Hyprland window state verified. | UNTESTED | UNTESTED |

Detailed scope/notes for every Linux status live in `docs/maintainability/evidence/stage4/features.md`,
`matrix.md`, and `matrix-correction.md`.

## Feature checks

Run the shared prerequisites above first. Steps that mention VISTORA use the release binary
(`target/release/vistora` on Linux/macOS, `target\release\vistora.exe` on Windows). Start it
from the isolated environment with `PLAYR_LIBRARY="$VISTORA_VERIFY_ROOT/media"` and
`PLAYR_LOG=playr=info` so backend, decode, and sleep-inhibitor logs are captured.

### Playback

Prerequisites: shared prerequisites; generated `Probe Film (2026).mp4`; `mpv` and/or VLC for
the CLI handoff; native or WebView VISTORA build.

Steps:

1. CLI handoff (every platform):
   - Linux/macOS:
     `target/release/playr --no-ytdlp -p "mpv --no-config --really-quiet --no-terminal --vo=null --ao=null --length=2" "$VISTORA_VERIFY_ROOT/media/Probe Film (2026).mp4"`
   - Windows:
     `target\release\playr.exe --no-ytdlp -p "mpv --no-config --really-quiet --no-terminal --vo=null --ao=null --length=2" "%VISTORA_VERIFY_ROOT%\media\Probe Film (2026).mp4"`
   - Repeat with VLC (`-p "vlc -I dummy --no-video-title-show --avcodec-hw=none --vout=dummy --aout=dummy"`) to
     exercise the VLC wrapper path. Expect exit code 0.
2. VISTORA real window: start `target/release/vistora` (or `--features native-player` build)
   with the isolated environment. Search `/` for `Probe Film` (or Home → Details → Play), press
   Enter/Play, and let it play for at least 5 seconds. Do not use a path in screenshots.
3. Capture a screenshot while playing and keep the log. Check the process list for lingering
   `vistora` processes after closing the window.
4. WebView check (when the platform session supports it): set `PLAYR_VISTORA_NATIVE_PLAYER=0`
   and repeat; expect an X11/XWayland WebView session on Linux or the platform WebView runtime
   on macOS/Windows.

Pass criteria: CLI exits 0; VISTORA renders moving video for at least 5 seconds without a crash
or hang; an audio stream reaches the output sink where one exists (note if muted/absent; never
claim audible output unless actually heard); log shows the selected backend without errors;
closing leaves no VISTORA process.

Expected evidence: copy of the CLI command and exit code in `features.md`; VISTORA log excerpt
with backend selection; real-window screenshot with controlled fixture name/title only;
process-list check after close.

| Platform | Status | Environment / notes |
| --- | --- | --- |
| Linux | PASS, native libmpv video only | 2026-12-28 Hyprland/Wayland native libmpv + VAAPI real-window playback; CLI handoff (stub/mpv) passed; see `evidence/stage4/features.md` and `playback-subtitles.png`. WebView live playback UNTESTED. Audible audio UNTESTED because the sink was muted at volume 0.00. |
| macOS | UNTESTED | Run the steps on a macOS GUI session; record display/compositor/audio and whether native or WebView was used. |
| Windows | UNTESTED | Run the steps in PowerShell; record GPU, WebView2 or bundled libmpv, and audio device. |

### 4K playback

Prerequisites: shared prerequisites; generated 4K fixture `FourK Film (2026).mp4` (3840x2160);
real-window VISTORA; GPU/VAAPI/NVDEC or software decode capability noted; a display or capture
path that can show the scaled result.

Steps:

1. Confirm the fixture with `ffprobe -v error -select_streams v:0 -show_entries stream=width,height,codec_name -of json "$VISTORA_VERIFY_ROOT/media/FourK Film (2026).mp4"`.
2. Play `FourK Film` in VISTORA through search (`/` → `FourK Film` → Enter) or Home/Details.
3. Play for at least 10 seconds; capture a screenshot and note the log lines for presentation
   path and decode mode (`native video presentation`, `native video hardware decode`,
   software/WebView fallback). Do not edit the screenshot.
4. While it plays, measure the real process tree:
   `python3 scripts/runtime_benchmark.py --scenario attach --attach-pid <vistora-pid> --attach-seconds 10`
5. Stop playback and close the window; verify no leftover processes.

Pass criteria: 4K frame content renders and advances (timecode visible in testsrc2 changes),
no crash/hang, playback is not unplayably stuck on the host, and CPU/memory numbers are only
reported from the attach run when it succeeds. Record hardware vs software decode honestly;
the 4K software path is expected to be CPU-heavy.

Expected evidence: `ffprobe` output, real-window screenshot with the 4K fixture, log excerpt
with decode/presentation lines, attach benchmark JSON/markdown, process cleanup check.

| Platform | Status | Environment / notes |
| --- | --- | --- |
| Linux | PASS, native 3840x2160 decode and scale only | 2026-12-28 3840x2160 fixture played real-window native (Wayland GPU, VAAPI, `4k.png`); display is 1920x1080 scaled; steady attach 0.037 cores / 328.5 MiB; see `evidence/stage4/features.md`. Native 4K display UNTESTED. WebView 4K UNTESTED. |
| macOS | UNTESTED | Run on real macOS hardware/display; record whether bundled libmpv uses VideoToolbox or software decode. |
| Windows | UNTESTED | Run on real Windows hardware; record whether bundled libmpv uses hardware decode and check WebView2 vs native. |

### Subtitles

Prerequisites: shared prerequisites; `Probe Film (2026).mp4` plus sidecar
`Probe Film (2026).srt` with controlled cue text; VISTORA build that can play the local file.

Steps:

1. Start VISTORA with the fixture directory in `PLAYR_LIBRARY`; play `Probe Film` through the
   library/search flow.
2. Pause around 1–5 seconds and capture a screenshot showing the first cue
   (`Vistora subtitle probe`) above the video/controls. Do not include any real subtitle paths.
3. Open the player's Audio & subtitles menu; toggle subtitles Off/On and adjust delay or size if
   the control is available; verify the cue changes or disappears as expected.
4. With the bundled native player, optionally use Load subtitle file to load a second controlled
   SRT from `$VISTORA_VERIFY_ROOT/media` and confirm it attaches.
5. Stop and close; check the log for subtitle errors.

Pass criteria: sidecar SRT is discovered and its cue renders at the expected time; toggling
Off/On removes and restores it; controls do not crash; no subtitle error in the log. Automated
coverage can supplement but does not replace the real-window rendering check.

Expected evidence: screenshot with controlled cue, log excerpt if available, menu toggle
observation, process cleanup check.

| Platform | Status | Environment / notes |
| --- | --- | --- |
| Linux | PASS, sidecar SRT rendering only | 2026-12-28 sidecar SRT cue rendered real-window in `playback-subtitles.png`, `seeking.png`, and `fullscreen.png`; 117 subtitle-named library tests passed; see `evidence/stage4/features.md`. Live subtitle menu toggle and file-picker UNTESTED. |
| macOS | UNTESTED | Verify sidecar discovery and rendering in the real window; record any font/fallback differences. |
| Windows | UNTESTED | Verify sidecar discovery and rendering in the real window; record any font/fallback differences. |

### Seeking

Prerequisites: shared prerequisites; a long-enough fixture (the 30-second `Probe Film` works);
real-window VISTORA with keyboard focus.

Steps:

1. Play `Probe Film` in VISTORA; note the current timecode/MPRIS position.
2. Press Right (10-second forward step) and then Left; click or drag the seek bar; verify the
   picture and time display jump accordingly. On Linux, `gdbus call --session --dest
   org.mpris.MediaPlayer2.vistora --object-path /org/mpris/MediaPlayer2 --method
   org.freedesktop.DBus.Properties.Get org.mpris.MediaPlayer2.Player Position` reports the
   position objectively.
3. Pause/stop; check that the saved history position reflects the final position (see Sleep/resume).
4. Also run the targeted player-flow tests if compiling locally:
   `cargo test -p vistora --features vistora-tests --test vistora_e2e --locked --quiet`.

Pass criteria: keyboard and pointer seeks move position by the expected amount (roughly 10 s for
Right/Left) and playback continues from the new position without freezing; final position is
saved if the session is stopped normally.

Expected evidence: screenshot showing changed timecode after seek, MPRIS position values before
and after, history entry if stopped, test output if run.

| Platform | Status | Environment / notes |
| --- | --- | --- |
| Linux | PASS, keyboard Left/Right 10 s seek only | 2026-12-28 live MPRIS positions 25.200 s -> Left 15.200 s -> Right 25.633 s; `seeking.png` shows 0:25/0:30; 39 seek-named library tests and `vistora_ui` passed. Pointer/drag seek UNTESTED. |
| macOS | UNTESTED | Run the same keyboard/pointer seek steps; MPRIS is Linux-only, so use screenshots/time display as evidence. |
| Windows | UNTESTED | Run the same keyboard/pointer seek steps; use screenshots/time display as evidence. |

### Sleep/resume

Prerequisites: shared prerequisites; native playback build; a desktop session with an
inhibit-capable screen saver (Linux `org.freedesktop.ScreenSaver` or GNOME session manager;
macOS IOKit; Windows `SetThreadExecutionState`); optional real laptop/VM suspend for the OS-level
sub-check.

Sub-checks and steps:

1. **Sleep timer (VISTORA)**: Play a short fixture; open Options → Sleep timer; choose
   `End of video` or `Pause`/`Quit` per the UI; verify the countdown shows while the menu is
   open, the action fires at the boundary (pause/quit/end of playback), and the timer state
   clears. For automated coverage run the sleep-timer tests:
   `cargo test -p vistora --features native-player,vistora-tests --lib sleep_timer --locked --quiet`.
2. **Display sleep inhibitor (Linux native)**: Play a local file with `PLAYR_LOG=playr=info`;
   look for `display sleep inhibited for playback cookie=` in the log. Pause, stop, or exit and
   look for display sleep inhibition released; confirm no screen-saver inhibit remains.
   macOS/Windows: verify the documented IOKit/SleepThreadExecutionState adapter in the log or
   observe the display staying awake during a long playback test (do not wait for the OS idle
   timeout in a short fixture).
3. **Resume position**: Start `Probe Film`, seek to a position (for example 12 s), stop/close
   playback cleanly, inspect the isolated profile's `history.json` for `position_secs`, then
   replay the same title and verify playback resumes near that position (mpv `--start=` / VLC
   `--start-time=` for CLI; player resume for VISTORA). Check the log/MPRIS/time display.
4. **OS suspend/resume (manual)**: Only on a disposable machine/session: play a local media file,
   suspend the OS for 30–60 s, wake it, and verify the app is responsive, playback either
   resumes or can be restarted, display inhibitor is reasserted while playing, and no orphaned
   player process remains. This step is BLOCKED on hosts where suspend would disrupt the
   session; record that explicitly.

Pass criteria: sleep timer fires the chosen action once and clears; display-sleep inhibition is
held while playing and released on pause/end/exit; a saved position resumes within a few seconds
of the saved time; OS suspend/resume does not crash or lose state (when testable).

Expected evidence: log lines for inhibit/release, timer test output and/or live observation,
history JSON excerpt (no private titles), resume playback position/screenshot, and OS suspend
note or BLOCKED reason.

| Platform | Status | Environment / notes |
| --- | --- | --- |
| Linux | BLOCKED | App-level subchecks PASS: 2026-12-28 display-sleep inhibit/release live logs, 14 sleep-timer-named library tests passed, resume from saved `position_secs: 10` started at 10.6 s after relaunch. OS suspend/resume NOT attempted on this desktop host, so the row is BLOCKED; see `evidence/stage4/features.md`. |
| macOS | UNTESTED | Verify sleep timer/resume in real window and IOKit display assertion; OS suspend only on a disposable machine. |
| Windows | UNTESTED | Verify sleep timer/resume in real window and `SetThreadExecutionState`; OS suspend only on a disposable machine. |

### Torrents

Prerequisites: shared prerequisites; embedded torrent engine enabled (default); for live UI
checks, a matching active VPN interface (or the documented `AllowAbsent`/local test setup) and a
safe local seeder/tracker fixture; for automated checks, loopback-only tests (no public trackers
or DHT).

Steps:

1. Automated engine/CLI safety checks:
   - `playr --vpn-iface verify-no-such-vpn0 "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567"`
     must fail closed with exit code 2 and the VPN-not-connected message before any transfer.
   - Run the repository's loopback torrent fixture tests (no public trackers/DHT):
     `cargo test -p playr --locked --lib` (or targeted `embedded::`/`download::` filters) and
     `cargo test -p vistora --features native-player,vistora-tests --locked --lib` for the
     downloads/share state machine.
2. Live VISTORA check (Linux/macOS/Windows with a real desktop): connect the required VPN
   interface; launch VISTORA with isolated settings; open Downloads; paste a legal
   `magnet:` URI (prefer a loopback tracker/seeder fixture on `127.0.0.1`); add it; observe
   metadata resolution, progress, peers, pause/resume, and completion; verify the downloaded
   file's size/hash and that the torrent folder is under the configured download directory.
3. Stop/pause/delete checks: pause and resume seeding, stop at completion according to the
   seeding policy, and delete through the confirmed safe plan while verifying the source is not
   touched. Never point at private media.

Pass criteria: malformed/untrusted inputs refuse safely; VPN gate refuses before traffic when
unconfigured; a legal local/fixture torrent resolves metadata, transfers bytes matching the
expected content, supports pause/resume, and cleans up/preserves files per policy; no orphaned
processes or temp dirs.

Expected evidence: CLI refusal exit/output; targeted test summaries; live window screenshot of
Downloads progress (no private title/path), completion/hash check, process cleanup check, and
VPN interface state.

| Platform | Status | Environment / notes |
| --- | --- | --- |
| Linux | BLOCKED | Loopback/synthetic checks PASS: 2026-12-28 `playr` library 663 passed (42 torrent-named incl. loopback tracker/seeder transfer tests); VISTORA 17 torrent-named tests passed; CLI VPN gate refusal PASS. Live VISTORA torrent UI, public DHT/tracker, and real VPN-gated playback NOT exercised; host had no VPN interface and checklist rules disallow public trackers/DHT in automated checks; see `evidence/stage4/features.md`. |
| macOS | UNTESTED | Record VPN interface and run a loopback/legal torrent fixture; verify native/WebView playback path if used. |
| Windows | UNTESTED | Record VPN interface (including PowerShell VPN probe behavior) and run a loopback/legal torrent fixture. |

### Downloads

Prerequisites: shared prerequisites; `yt-dlp` for link downloads; a loopback HTTP server serving
a generated fixture; isolated download directory.

Steps:

1. CLI link download on a loopback server:
   - Start a local server in a terminal from the fixture directory:
     `python3 -m http.server 8765 --bind 127.0.0.1 --directory "$VISTORA_VERIFY_ROOT/media"`
   - In another isolated terminal:
     `target/release/playr --download --to "$VISTORA_VERIFY_ROOT/downloads" "http://127.0.0.1:8765/Probe%20Film%20%282026%29.mp4"`
   - Verify exit 0, a completed file under the destination, and matching SHA-256:
     `sha256sum` on Linux, `shasum -a 256` on macOS, `Get-FileHash -Algorithm SHA256` on Windows.
2. Automated safe probes:
   `python3 scripts/verify_runtime.py --markdown <out.md> --json <out.json>` runs local
   `--download --dry-run`, loopback download with SHA-256 verification, and download-resource
   sampling via `scripts/runtime_benchmark.py --scenario download`.
3. VISTORA Downloads UI (real desktop): start VISTORA with isolated state and
   `PLAYR_VISTORA_DOWNLOAD_DIR` pointing to a disposable folder; open Downloads; paste the
   loopback video URL (or a legal local magnet per Torrents); start the download; observe
   progress/status, pause/resume, cancel/retry, export/share where applicable; verify the file and
   folder cleanup; measure the live process tree with
   `python3 scripts/runtime_benchmark.py --scenario attach --attach-pid <vistora-pid> --attach-seconds 10`.
4. Confirm no writes to the real HOME/Downloads and clean up temporary server files.

Pass criteria: CLI download completes with matching bytes and no dry-run destination creation;
VISTORA progress/status updates, pause/cancel/retry behave without UI freeze, completed files land
in the configured directory, and cleanup leaves no temp leftovers. Report resource numbers only
from successful metric runs.

Expected evidence: loopback command + sha256, verify_runtime JSON/markdown, benchmark
JSON/markdown or attach output, VISTORA screenshot/log (no private paths), directory listing
and process cleanup.

| Platform | Status | Environment / notes |
| --- | --- | --- |
| Linux | UNTESTED | CLI loopback link download PASS: 2026-12-28 loopback CLI download SHA-256 matched in `verify_runtime.py` and 5 benchmark runs (16 MiB synthetic payload; wall 8.208 s, CPU 0.745 cores, RSS 82.8 MiB); 52 VISTORA/50 playr download-named tests passed. Live VISTORA GUI download/progress/pause/cancel and embedded torrent downloads NOT exercised; full feature UNTESTED; see `evidence/stage4/features.md`. |
| macOS | UNTESTED | Run the loopback CLI/GUI steps with `shasum -a 256`; check `PLAYR_VISTORA_DOWNLOAD_DIR` under disposable HOME. |
| Windows | UNTESTED | Run PowerShell equivalents; check `Get-FileHash`, `PLAYR_VISTORA_DOWNLOAD_DIR`, and WebView/native download path. |

### Profiles

Prerequisites: shared prerequisites; isolated state root; optional PIN; for backup checks a
temporary JSON path.

Steps:

1. CLI profile isolation: seed disposable history files for default and named profiles (or run
   `python3 scripts/verify_runtime.py`), then compare
   `PLAYR_PROFILE=alpha target/release/playr history --json` with
   `PLAYR_PROFILE=beta target/release/playr history --json`; each must see only its own state.
2. VISTORA profiles: open the profile menu/profile picker; create a new profile; switch away and
   back; enable a PIN on one profile and verify the gate appears on boot/switch, accepts the
   correct PIN, rejects wrong PINs with throttle/backoff, and keeps the locked profile's state
   unmodified. Verify library/history/settings are profile-scoped.
3. Backup: export a backup from the isolated state and confirm the JSON has `"app": "playr"`,
   `"version": 2`, and no PIN hash (`$argon2`/`pin_phc` absent); import into a fresh state and
   confirm entries restore without overwriting unrelated files.
4. Automated checks:
   `cargo test -p vistora --features vistora-tests --test vistora_e2e --locked --quiet` covers
   profile menu/PIN flows; targeted lib filters (`profile`, `pin`) cover service persistence.

Pass criteria: profiles are isolated in CLI and VISTORA, PIN gate locks/unlocks correctly with
documented behavior, backup round-trips without secrets, and no locked-profile writes occur.

Expected evidence: CLI JSON outputs, `verify_runtime.py` results, backup JSON keys (redact
anything sensitive), UI test output, screenshots of profile menu/PIN gate with controlled names
(no real user names if private), and state file listing.

| Platform | Status | Environment / notes |
| --- | --- | --- |
| Linux | UNTESTED | CLI probes PASS: 2026-12-28 isolated profile history scoping and backup roundtrip PASS in `verify_runtime.py`; 186 profile-named/64 pin-named library tests and `vistora_ui` passed. Live VISTORA profile picker/PIN click-through NOT driven, so live feature UNTESTED; PIN security findings remain open; see `evidence/stage4/features.md`. |
| macOS | UNTESTED | Verify profile picker/PIN gate in a real window; check state paths under disposable HOME. |
| Windows | UNTESTED | Verify profile picker/PIN gate in a real window; check `LOCALAPPDATA`/state paths under disposable USERPROFILE. |

### Fullscreen

Prerequisites: shared prerequisites; playing local fixture in VISTORA with keyboard focus;
window manager that can report fullscreen state (Hyprland `hyprctl clients -j`, X11 `xdotool`,
macOS window server, Windows window state).

Steps:

1. Play `Probe Film` in VISTORA; press `F` (or click Fullscreen in the player controls).
2. Verify the window enters fullscreen (no window chrome/other windows covering it; compositor
   reports fullscreen state; screenshot shows the video filling the screen).
3. Press `Escape` (which first closes an open menu/sheet if present) and/or `F` again; verify
   fullscreen exits and normal shell chrome returns.
4. Check that controls remain reachable and no extra window or compositor crash appears; close
   cleanly and check for leftover processes.

Pass criteria: fullscreen toggles in and out reliably via keyboard and controls, escape order is
correct with menus open, video/controls remain interactive, and clean close leaves no lingering
process or fullscreen window.

Expected evidence: screenshots before/after fullscreen, compositor/window-state output if
available, log excerpt with no errors, process cleanup check, and targeted UI test output
(`vistora_e2e` covers fullscreen flow).

| Platform | Status | Environment / notes |
| --- | --- | --- |
| Linux | PASS | 2026-12-28 live `f`/Escape toggle (Hyprland fullscreen=2 -> 0, geometry restored) and `fullscreen.png`; 5 fullscreen-named library tests and `vistora_ui` passed; 0 leftover processes. |
| macOS | UNTESTED | Verify native fullscreen Space behavior, escape order, and clean exit on macOS. |
| Windows | UNTESTED | Verify borderless/fullscreen behavior and restore, escape order, and clean exit on Windows. |

## CLI, library, and script checks

Run these in addition to the feature matrix. Stage 4 only changes docs/scripts/evidence, so a
full Cargo matrix is only required when Rust code changed; record which checks you ran.

```bash
cargo fmt --all -- --check
git diff --check
python3 scripts/check_architecture.py
python3 scripts/test_check_architecture.py
python3 scripts/size-budget.py
python3 scripts/test_size_budget.py
python3 scripts/verify_runtime.py --json <out.json> --markdown <out.md>
python3 scripts/runtime_benchmark.py --runs 5 --json <bench.json> --markdown <bench.md>
```

When Rust code changes, also run the full matrix from `docs/VALIDATION.md` (clippy, tests,
rustdoc, packaging, installers, notices). Stage 4 evidence records the Linux runs performed in
`docs/maintainability/evidence/stage4/features.md`.

| Check | Linux | macOS | Windows |
| --- | --- | --- | --- |
| `cargo fmt --all -- --check` and `git diff --check` | PASS (2026-12-28) | UNTESTED | UNTESTED |
| Architecture guard and size-budget scripts | PASS (744 files/0 violations; 844 files/6009 functions; self-tests 40/27) | UNTESTED | UNTESTED |
| `python3 scripts/verify_runtime.py` safe CLI probes | PASS (16/16 probes) | UNTESTED | UNTESTED |
| `cargo test -p playr --locked --lib` (or targeted) | PASS (663 passed) | UNTESTED | UNTESTED |
| `cargo test -p vistora --features native-player,vistora-tests --locked --lib` | PASS (1987 passed, 3 ignored) | UNTESTED | UNTESTED |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked --quiet` (Linux) | PASS (97 passed, see `docs/maintainability/evidence/vistora-e2e/verification.md`) | n/a (run native UI tests on macOS/Windows) | n/a |

## Packaging and installation checks

Prerequisites: release binaries built; packaging scripts and archive verifier from the repo;
disposable install root; no user installation directories touched.

Steps:

1. Packaging verification tests:
   `python3 scripts/test_packaging.py`, `python3 scripts/test_installers.py`,
   `python3 scripts/generate_third_party_notices.py --check`.
2. CLI install smoke (disposable root):
   `cargo install --path crates/playr --locked --root "$VISTORA_VERIFY_ROOT/install"`
   then `"$VISTORA_VERIFY_ROOT/install/bin/playr" --version` (Windows `playr.exe`).
3. VISTORA archive check (where an archive is built):
   `python3 scripts/package-vistora.py archive --platform <linux|macos|windows> --channel <webview|native> --version 2.0.0 --binary <path> --out-dir <dir>` (native macOS/Windows require `--runtime-lib` per docs/PACKAGING.md), then
   `python3 scripts/verify-vistora-archive.py <archive> --channel <channel> --platform <platform>`.
   On Linux extract and confirm `ldd <binary>` has no `libmpv` line; verify the `.sha256`
   sidecar with the platform hash command.
4. Manual install/launch on each platform only for the documented method:
   - Linux bare archive per `docs/REFERENCE.md`; `scripts/install.sh` if used with
     `PLAYR_INSTALL_DIR` under the disposable root.
   - macOS unsigned `vistora.app` archive from `docs/PACKAGING.md` (record Gatekeeper/quarantine
     behavior honestly; no `.dmg`, not notarized).
   - Windows bare `.zip`/`.exe` from `docs/PACKAGING.md` (record WebView2/bundled DLL status).
   Mark methods not actually tried as UNTESTED; do not claim an installer that does not exist.

Pass criteria: packaging tests pass; installed CLI reports version and runs `--help`/`--doctor`
from the disposable root; archive verifies with the expected channel/platform and no forbidden
linkage; archive launches on the tested platform.

Expected evidence: packaging test output, install root `--version` output, archive verifier
output, ldd/hash output, launch screenshot/log.

| Check | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Packaging and installer tests | PASS (packaging 56, installers 19, notices check) | UNTESTED | UNTESTED |
| CLI `cargo install` into disposable root | PASS (`playr 1.9.0` installed and ran) | UNTESTED | UNTESTED |
| VISTORA archive package + verify | PASS for Linux native archive (verify + sidecar hash + no `libmpv` in ldd); WebView archive not built this run | UNTESTED | UNTESTED |
| Documented install/launch smoke | Partial: extracted native archive verified with ldd/verifier; no real-home desktop install | UNTESTED | UNTESTED |

## Benchmark method

`scripts/runtime_benchmark.py` measures only what the host can actually run and emits
BLOCKED/UNTESTED entries with reasons when prerequisites are missing. It uses Python stdlib and
existing external tools only.

Commands:

```bash
# Linux/macOS
python3 scripts/runtime_benchmark.py --runs 5 \
  --json docs/maintainability/evidence/stage4/benchmark-results.json \
  --markdown docs/maintainability/evidence/stage4/benchmarks.md

# Windows PowerShell equivalents using the same arguments
python scripts/runtime_benchmark.py --runs 5 --json bench.json --markdown bench.md

# Measure an already-running playback process (for example VISTORA playing a fixture)
python3 scripts/runtime_benchmark.py --scenario attach --attach-pid <pid> --attach-seconds 10 \
  --json attach.json --markdown attach.md
```

Scenarios and definitions:

- `cli-startup`: wall time from spawn to exit of `playr --version` with isolated HOME/XDG.
- `vistora-startup-idle`: launch VISTORA with isolated HOME/XDG, wait for the first visible
  window (Linux `hyprctl`/`xdotool`/`wmctrl`, macOS `osascript` with Accessibility, Windows
  Win32 window enumeration), settle 2 s, sample idle CPU/RSS over 5 s, terminate by signal
  (not the UI close path), and remove temporary state.
- `playback`: run mpv, VLC, and playr-wrapped mpv/VLC to completion on the same locally generated
  fixture with null/dummy audio and video outputs and software decoding forced (`--hwdec=no`
  for mpv, `--avcodec-hw=none` for VLC). CPU is process-tree CPU time delta divided by elapsed
  sample time (cores; 1.0 = one pinned core); RSS is peak summed process-tree resident memory.
  Runs are interleaved across players. This is a decode/resource comparison, not a
  window-presentation or audio-output comparison.
- `download`: serve a throttled synthetic payload from a loopback-only HTTP server, run
  `playr --download --to <tmp> <loopback-url>`, sample CPU/RSS of the playr + yt-dlp process
  tree, and verify the downloaded file SHA-256 matches the served payload. The synthetic
  payload is deterministic bytes, not playable media. Embedded torrent/GUI download resource
  measurement is manual via `attach` and the Downloads feature steps.
- `attach`: sample an existing process tree for the requested duration; used for real VISTORA
  playback measurement.

Limits and reporting rules:

- Report every scenario with status, run count, median/range, and any errors; never report a
  value for a blocked/failed run. Check load average and core count before running; if the host
  is busy, interleave comparison sides and note the load.
- Linux metrics use `/proc`; macOS uses `ps`; Windows uses PowerShell/CIM (with `tasklist` RSS
  fallback). If the collector is missing, the scenario is BLOCKED.
- CPU/RSS numbers are sampled (default 0.1 s on Linux/macOS, 0.5 s on Windows), so they exclude
  less than one sample interval at startup/exit and should not be compared as microsecond-precise
  timings. Linux process-tree CPU includes thread-group CPU and reaped-child CPU from /proc stat.
  Repeats and spread matter more than a single run.
- Real-window playback CPU/memory should be recorded with the native-player build and the
  actual fixture; note hardware vs software decode, display resolution, and whether the app was
  fullscreen. mpv/VLC null-output numbers are not directly comparable to real rendered VISTORA
  playback; keep them separate.
- Record any background load, missing audio sink, VPN absence, or unavailable tool in the
  environment/notes fields.
