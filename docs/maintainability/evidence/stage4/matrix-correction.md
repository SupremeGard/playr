# Stage 4 Linux matrix correction

Date: 2026-12-28
Scope: status interpretation for `docs/maintainability/evidence/stage4/matrix.md` and
`docs/maintainability/evidence/stage4/features.md`. No code, tests, scripts, Cargo files,
dependencies, vendor, or `temp/` changed. Raw logs, screenshots, JSON, benchmark reports, and
test output under `stage4/` were not edited.

## Why the matrix was corrected

The Stage 4 checklist defines PASS as the stated steps were actually run on that platform and
met the pass criteria. The first matrix version marked a feature row PASS when at least one
subcheck passed. That hid required parts that were never exercised, such as OS suspend/resume,
live VISTORA torrent UI, live VISTORA downloads, live VISTORA profile picker/PIN, WebView
playback, pointer seeking, and subtitle menu interactions.

This correction keeps PASS only for the scope that was actually exercised. Unexercised
components are marked UNTESTED. Checks blocked by the host environment are marked BLOCKED.
Partial subchecks that passed stay named in the scope notes.

## Corrected Linux matrix

| Feature | Corrected Linux status | Rationale |
| --- | --- | --- |
| Playback | PASS for native libmpv video playback only. WebView live playback UNTESTED. Audible audio UNTESTED. | Real-window native libmpv playback of the generated fixture ran on Hyprland Wayland with Wayland EGL/VAAPI and was captured in `playback-subtitles.png`. The log `logs/vistora-session1.log` shows backend selection and VAAPI. Only the native-player build was launched live, and the sink volume was 0.00, so audible output was not confirmed. |
| 4K playback | PASS for native 3840x2160 decode and scale on a 1920x1080 display only. Native 4K display UNTESTED. WebView 4K UNTESTED. | `FourK Film (2026).mp4` was verified at 3840x2160 by `ffprobe` and played in the real window with `wayland-gpu` and VAAPI, captured in `4k.png`. The host display is 1920x1080 scaled. No native 4K display was used and the WebView 4K path was not exercised. |
| Subtitles | PASS for sidecar SRT rendering only. Subtitle menu toggle and file-picker UNTESTED. | The sidecar `Probe Film (2026).srt` was discovered and its cue rendered live in `playback-subtitles.png`, `seeking.png`, and `fullscreen.png`. The live menu toggle and Load subtitle file picker were not driven. |
| Seeking | PASS for keyboard Left/Right 10 s seek only. Pointer/drag seek UNTESTED. | MPRIS positions changed from 25.200 s to 15.200 s after Left and to 25.633 s after Right, and `seeking.png` shows 0:25/0:30. Pointer click and drag seek were not exercised live. |
| Sleep/resume | BLOCKED, OS suspend/resume not attempted. App-level display-sleep inhibit, sleep timer tests, and resume-position subchecks PASS. | Live log lines show display-sleep inhibit cookies and matching releases. Fourteen sleep-named library tests passed. A saved position of 10 s resumed at 10.6 s after relaunch. OS suspend/resume was not attempted because it would disrupt the desktop session, so the row is BLOCKED. |
| Torrents | BLOCKED, no VPN interface on the host. Live VISTORA torrent UI, public DHT/tracker, and real VPN-gated playback UNTESTED. Loopback tests and CLI VPN refusal PASS. | The `playr` library run passed 663 tests including 42 torrent-named tests, the VISTORA run passed 17 torrent-named tests, and the CLI magnet VPN gate refused with exit 2. The host had no VPN interface, public tracker and DHT checks are disallowed by the checklist rules, and the live VISTORA torrent UI was not driven. |
| Downloads | UNTESTED for live VISTORA GUI download, progress, pause/cancel, export/share, and embedded torrent downloads. CLI loopback link download PASS. | The loopback CLI link download matched SHA-256 in `verify_runtime.py` and all five benchmark runs matched the payload hash. Live VISTORA downloads UI and embedded torrent download behavior were not exercised. |
| Profiles | UNTESTED for live VISTORA profile picker and PIN interaction. CLI profile scoping and backup roundtrip probes PASS. Automated tests PASS separately. | `verify_runtime.py` profile scoping for default, alpha, and beta and the v2 backup roundtrip passed. The live VISTORA profile picker and PIN gate were not driven; `vistora_ui` and library tests passed. PIN security findings remain open and approval-gated. |
| Fullscreen | PASS. | Live `f` set Hyprland client `fullscreen=2` with geometry `0,0 1280x720` logical. Escape restored `fullscreen=0` and geometry `658,12 592x696`. `fullscreen.png` shows the fullscreen video, and closing left 0 VISTORA processes. |

## Actual evidence used

All paths are relative to `docs/maintainability/evidence/stage4/`.

- Environment and host limits: `environment.txt`
- CLI probes: `verify-runtime.md`, `verify-runtime.json`
- Live VISTORA playback, subtitles, seeking, resume, and fullscreen logs:
  `logs/vistora-session1.log`, `logs/vistora-session2-resume-fullscreen.log`,
  `logs/vistora-4k-attach.log`, `logs/vistora-4k-attach-first.log`,
  `logs/vistora-1080p-attach.log`
- Screenshots and hashes: `playback-subtitles.png`, `seeking.png`, `4k.png`,
  `fullscreen.png`, `screenshot-sha256.txt`
- Audio routing observation: `sink-inputs-1080p.txt`
- Attach and benchmark reports: `attach-1080p.json`, `attach-1080p.md`,
  `attach-4k-steady.json`, `attach-4k-steady.md`, `attach-4k-startup.json`,
  `attach-4k-startup.md`, `benchmarks.md`, `benchmark-results.json`, `benchmark-timing.txt`
- Test and static check summaries: `cargo-playr-lib.log`, `cargo-vistora-lib.log`,
  `cargo-vistora-ui.log`, `cargo-test-summary.txt`, `static-checks.log`
- Packaging evidence used for packaging checklist status, not for feature rows:
  `package.log`, `archive-verify.log`, `ldd-native.txt`, `cargo-install.log`,
  `archive-sidecar.sha256`

Automated library tests or unit tests alone do not prove real-window interaction for rows
marked UNTESTED or BLOCKED.

## Updated status representations

The corrected statuses appear in:

- `docs/maintainability/evidence/stage4/matrix.md`
- `docs/maintainability/evidence/stage4/features.md`
- `docs/maintainability/verification-checklist.md`
- `docs/maintainability/STATUS.md`
- `README.md`
- `docs/maintainability/evidence/stage5/verification.md` as a reference pointer
