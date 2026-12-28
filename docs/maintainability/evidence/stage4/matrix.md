# Stage 4 feature matrix (Linux scoped evidence; macOS/Windows untested)

Date: 2026-12-28
Branch: `chore/maintainability-pass` at `478abb5` plus the uncommitted Stage 4 docs/scripts/evidence.
Linux environment: see `environment.txt`. macOS and Windows were not available on this host and
were not run.

Correction note, 2026-12-28: the Linux cells below name only the scope that was exercised.
Components that were not exercised are UNTESTED or BLOCKED, not PASS. The first version of this
table marked a row PASS when any subcheck passed. Raw logs, screenshots, JSON, and test output
were not changed. See `matrix-correction.md` for the rationale and the evidence list.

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

## Linux scope notes

Every Linux PASS is limited to the exercised scope named in the matrix and below. Rows with
untested or blocked required subchecks are UNTESTED or BLOCKED even when partial subchecks
passed.

| Feature | What was verified on Linux | Not verified / limits |
| --- | --- | --- |
| Playback | Real-window native libmpv playback through Wayland EGL/VAAPI of a generated local fixture (1920x1080@1.5 display), screenshot `playback-subtitles.png`, log `logs/vistora-session1.log`; CLI local handoff (stub and real mpv) PASS; mpv/VLC/playr-mpv/playr-vlc null-output decode benchmark PASS. | WebView real-window playback UNTESTED; audible output UNTESTED (PipeWire sink input existed, but the host sink volume was 0.00/muted). Status PASS only for native libmpv video playback. |
| 4K playback | Generated 3840x2160 H.264/AAC fixture verified by `ffprobe`; real-window native playback log shows `wayland-gpu` + `hardware decode: vaapi`; screenshot `4k.png` at 0:01/0:10; steady-state attach 0.037 cores / 328.5 MiB after startup transient. | Host display is 1920x1080 (scaled); native 4K display UNTESTED. WebView 4K path UNTESTED. Status PASS only for native 4K decode/scale on the 1080p display. |
| Subtitles | Sidecar `Probe Film (2026).srt` auto-discovered; cue rendered live in `playback-subtitles.png`, after seek in `seeking.png`, and fullscreen in `fullscreen.png`; 117 VISTORA library tests with `subtitle` in the name passed. | Live subtitle menu toggle and Load subtitle file picker UNTESTED; covered by library/UI tests only. Status PASS only for sidecar SRT rendering. |
| Seeking | Live MPRIS positions: 25.200 s -> Left 15.200 s -> Right 25.633 s; `seeking.png` shows 0:25/0:30 and "Forward 10 seconds"; history saved `position_secs: 10`; 39 library tests with `seek` in the name passed; `vistora_ui` passed. | Pointer click/drag seek UNTESTED live. Status PASS only for keyboard Left/Right 10 s seek. |
| Sleep/resume | Display-sleep inhibit log cookies during native playback with matching release lines at playback end; 14 library tests with `sleep` in the name passed for sleep timer schedule/cancel/fire/countdown; resume position saved at 10 s and a relaunched session began at 10.6 s. | OS suspend/resume not attempted (would disrupt the desktop session), so the row is BLOCKED. Manual steps are in the checklist. App-level subchecks PASS. |
| Torrents | `playr` library 663 passed including 42 torrent-named tests such as `local_mode_downloads_via_loopback_tracker_and_seeder`, `shared_file_downloads_verified_over_local_peer_and_keeps_source_unmodified`, `verified_completion_gating_rejects_missing_truncated_and_unreported_files`; VISTORA torrent-named tests 17 passed; CLI synthetic magnet with missing VPN interface failed closed exit 2 in `verify_runtime.py`. | Live VISTORA torrent UI, public DHT/tracker/UPnP behavior, and real VPN-gated torrent playback were NOT exercised; no VPN interface on the host, public tracker/DHT checks are disallowed by the checklist rules, and live VISTORA torrent UI was not driven. Status BLOCKED for the live torrent scope. |
| Downloads | `verify_runtime.py` loopback CLI download matched SHA-256; 5-run benchmark matched 16 MiB payload SHA-256 every run (wall 8.208 s, CPU 0.745 cores, peak RSS 82.8 MiB, effective 1.950 MiB/s); 52 VISTORA library tests with `download` in the name and 50 `playr` tests passed. | Live VISTORA Download page progress/pause/cancel/export/share UI and embedded torrent downloads were NOT exercised. Status UNTESTED for the full feature; CLI loopback link download subcheck PASS only. |
| Profiles | `verify_runtime.py` isolated profile history scoping (default/alpha/beta) and backup export/import roundtrip PASS; VISTORA 186 profile-named and 64 pin-named library tests passed; `vistora_ui` passed. | Live profile picker/PIN gate interaction was NOT exercised; PIN security findings in STATUS remain open and unfixed. Status UNTESTED for live VISTORA Profiles; CLI probes and tests PASS separately. |
| Fullscreen | Live `f` key: Hyprland client `fullscreen=2`, geometry `0,0 1280x720` logical (1920x1080 captured), screenshot `fullscreen.png`; Escape restored `fullscreen=0` and `658,12 592x696`; 5 library tests with `fullscreen` in the name passed; `vistora_ui` passed; 0 leftover processes. | None for the exercised keyboard toggle path. |

## Platform status

- Linux: statuses above are scoped to exercised checks. Rows with untested or blocked required
  subchecks are UNTESTED or BLOCKED, with partial PASS subchecks noted separately. See
  `features.md` and `matrix-correction.md`.
- macOS: UNTESTED. Use `docs/maintainability/verification-checklist.md`; record environment and
  evidence before marking any row.
- Windows: UNTESTED. Use `docs/maintainability/verification-checklist.md`; record environment and
  evidence before marking any row.
