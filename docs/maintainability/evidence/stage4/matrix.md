# Stage 4 feature matrix (Linux verified; macOS/Windows untested)

Date: 2026-12-28
Branch: `chore/maintainability-pass` at `478abb5` plus the uncommitted Stage 4 docs/scripts/evidence.
Linux environment: see `environment.txt`. macOS and Windows were not available on this host and
were not run.

| Feature | Linux | macOS | Windows |
| --- | --- | --- | --- |
| Playback | PASS | UNTESTED | UNTESTED |
| 4K playback | PASS | UNTESTED | UNTESTED |
| Subtitles | PASS | UNTESTED | UNTESTED |
| Seeking | PASS | UNTESTED | UNTESTED |
| Sleep/resume | PASS | UNTESTED | UNTESTED |
| Torrents | PASS | UNTESTED | UNTESTED |
| Downloads | PASS | UNTESTED | UNTESTED |
| Profiles | PASS | UNTESTED | UNTESTED |
| Fullscreen | PASS | UNTESTED | UNTESTED |

## Linux scope notes

Every Linux PASS comes from commands, tests, or a real-window run performed in this session on
the host recorded in `environment.txt`; scope limits are explicit here and in `features.md`.

| Feature | What was verified on Linux | Not verified / limits |
| --- | --- | --- |
| Playback | Real-window native libmpv playback through Wayland EGL/VAAPI of a generated local fixture (1920x1080@1.5 display), screenshot `playback-subtitles.png`, log `logs/vistora-session1.log`; CLI local handoff (stub and real mpv) PASS; mpv/VLC/playr-mpv/playr-vlc null-output decode benchmark PASS. | WebView real-window playback not exercised; audible output not confirmed (PipeWire sink input existed, but the host sink volume was 0.00/muted). |
| 4K playback | Generated 3840x2160 H.264/AAC fixture verified by `ffprobe`; real-window native playback log shows `wayland-gpu` + `hardware decode: vaapi`; screenshot `4k.png` at 0:01/0:10; steady-state attach 0.037 cores / 328.5 MiB after startup transient. | Host display is 1920x1080 (scaled); no native 4K display was used. WebView 4K path not exercised. |
| Subtitles | Sidecar `Probe Film (2026).srt` auto-discovered; cue rendered live in `playback-subtitles.png`, after seek in `seeking.png`, and fullscreen in `fullscreen.png`; 117 VISTORA library tests with `subtitle` in the name passed. | Live subtitle menu toggle/file-picker interaction was not driven by keyboard automation; covered by library/UI tests. |
| Seeking | Live MPRIS positions: 25.200 s -> Left 15.200 s -> Right 25.633 s; `seeking.png` shows 0:25/0:30 and "Forward 10 seconds"; history saved `position_secs: 10`; 39 library tests with `seek` in the name passed; `vistora_ui` passed. | None beyond the shared host/audio limits. |
| Sleep/resume | Display-sleep inhibit log cookies during native playback with matching release lines at playback end; 14 library tests with `sleep` in the name passed (sleep timer schedule/cancel/fire/countdown); resume position saved at 10 s and a relaunched session began at 10.6 s. | OS suspend/resume not attempted (would disrupt the desktop session) — BLOCKED on this host; manual steps are in the checklist. |
| Torrents | `playr` library 663 passed including 42 torrent-named tests such as `local_mode_downloads_via_loopback_tracker_and_seeder`, `shared_file_downloads_verified_over_local_peer_and_keeps_source_unmodified`, `verified_completion_gating_rejects_missing_truncated_and_unreported_files`; VISTORA torrent-named tests 17 passed; CLI synthetic magnet with missing VPN interface failed closed exit 2 in `verify_runtime.py`. | Live VISTORA torrent UI and public DHT/tracker/UPnP behavior were not exercised; no public trackers were used. |
| Downloads | `verify_runtime.py` loopback CLI download matched SHA-256; 5-run benchmark matched 16 MiB payload SHA-256 every run (wall 8.208 s, CPU 0.745 cores, peak RSS 82.8 MiB, effective 1.950 MiB/s); 52 VISTORA library tests with `download` in the name and 50 `playr` tests passed. | Live VISTORA Download page progress/pause/cancel UI was not driven in this session; embedded torrent download performance was not benchmarked. |
| Profiles | `verify_runtime.py` isolated profile history scoping (default/alpha/beta) and backup export/import roundtrip PASS; VISTORA 186 profile-named and 64 pin-named library tests passed; `vistora_ui` passed. | Live profile picker/PIN gate interaction was not driven by keyboard automation; PIN security findings in STATUS remain open and unfixed. |
| Fullscreen | Live `f` key: Hyprland client `fullscreen=2`, geometry `0,0 1280x720` logical (1920x1080 captured), screenshot `fullscreen.png`; Escape restored `fullscreen=0` and `658,12 592x696`; 5 library tests with `fullscreen` in the name passed; `vistora_ui` passed. | None beyond the shared host/audio limits. |

## Platform status

- Linux: PASS rows above only for the scoped checks in `features.md`.
- macOS: UNTESTED. Use `docs/maintainability/verification-checklist.md`; record environment and
  evidence before marking any row.
- Windows: UNTESTED. Use `docs/maintainability/verification-checklist.md`; record environment and
  evidence before marking any row.
