# Reusability/fix plan: Stage 0 baseline

- Commit: `e1da4b866bda195ae82c8f123efd8f253d36608c` (`e1da4b8`)
- Date: 2026-12-31 (UTC)
- Scope: baseline only. No Rust source or test code changed, no commit, no push.
- Raw audit report copies were pruned under the approved evidence-retention pass. This folder retains `baseline.md` and `command-results.tsv`.

## Environment

| Item | Value |
| --- | --- |
| OS / kernel | Linux dev 7.3.10-6-omarchy #1 SMP PREEMPT_DYNAMIC Wed, 23 Dec 2026 09:56:18 +0000 x86_64 |
| Rust | rustc 1.101.0 (4fe83d837 2026-12-22) |
| Cargo | cargo 1.101.0 (6b5fa4792 2026-12-16) |
| rustfmt / clippy | rustfmt 1.12.0-stable, clippy 0.1.101 |
| cargo-deny | 0.22.3 |
| Python | 3.14.10 |
| ffmpeg | n9.1 |
| Display | Xvfb, isolated display `:121`, 1440x960x24 for screenshots; `xvfb-run -a` for Vistora suites |
| CI env mirrored | `CARGO_TERM_COLOR=never`, `CARGO_BUILD_WARNINGS=deny`; `INSTA_UPDATE=no` on test commands |

Raw logs: `/tmp/opencode/reusability-baseline/logs/`. Machine-readable command summary: `command-results.tsv` here and `/tmp/opencode/reusability-baseline/summary.tsv`. Environment capture: `/tmp/opencode/reusability-baseline/environment.txt`.

## Command results

All commands ran from `/home/playground/Projects/playr` sequentially. Total command wall time was 814.71s. No flakes, retries or reruns were needed.

| # | Command | Exit | Wall (s) | Result |
| --- | --- | --- | --- | --- |
| 01 | `cargo fmt --all -- --check` | 0 | 2.30 | clean, no output |
| 02 | `cargo clippy -p playr --all-targets --locked -- -D warnings` | 0 | 0.33 | pass |
| 03 | `cargo clippy -p playr --no-default-features --lib --locked -- -D warnings` | 0 | 0.21 | pass |
| 04 | `cargo clippy -p playr --all-targets --locked --features frontend-api -- -D warnings` | 0 | 0.29 | pass |
| 05 | `cargo clippy -p playr --no-default-features --features frontend-api --all-targets --locked -- -D warnings` | 0 | 0.24 | pass |
| 06 | `cargo clippy -p vistora --all-targets --locked -- -D warnings` | 0 | 0.93 | pass |
| 07 | `cargo clippy -p vistora --features vistora-tests --all-targets --locked -- -D warnings` | 0 | 0.95 | pass |
| 08 | `cargo clippy -p vistora --features native-player --all-targets --locked -- -D warnings` | 0 | 0.94 | pass |
| 09 | `cargo clippy -p vistora --features native-player,vistora-tests --all-targets --locked -- -D warnings` | 0 | 0.93 | pass |
| 10 | `INSTA_UPDATE=no cargo test -p playr --locked` | 0 | 63.09 | 832 passed (708 lib + 0 main + 117 cli + 7 doctests), 0 failed, 0 ignored |
| 11 | `INSTA_UPDATE=no cargo test -p playr --no-default-features --lib --locked` | 0 | 1.68 | 650 passed, 0 failed, 0 ignored |
| 12 | `INSTA_UPDATE=no cargo test -p playr --locked --features frontend-api --lib` | 0 | 58.01 | 708 passed, 0 failed, 0 ignored |
| 13 | `INSTA_UPDATE=no cargo test -p playr --no-default-features --features frontend-api --locked --lib` | 0 | 1.67 | 650 passed, 0 failed, 0 ignored |
| 14 | `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --locked --lib` | 0 | 20.95 | 1659 passed, 0 failed, 1 ignored |
| 15 | `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked` | 0 | 50.87 | 1971 passed, 0 failed, 1 ignored |
| 16 | `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features native-player --lib --locked` | 0 | 24.16 | 1789 passed, 0 failed, 1 ignored |
| 17 | `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features native-player,vistora-tests --lib --locked` | 0 | 76.75 | 2102 passed, 0 failed, 1 ignored |
| 18 | `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked` | 0 | 344.43 | 106 passed, 0 failed, 0 ignored |
| 19 | `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_player_fallback --locked` | 0 | 26.50 | 1 passed, 0 failed |
| 20 | `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_embedded_open --locked` | 0 | 21.98 | 1 passed, 0 failed |
| 21 | `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features native-player,vistora-tests --test vistora_embedded_open --locked` | 0 | 71.36 | 1 passed, 0 failed |
| 22 | `RUSTDOCFLAGS='-D warnings' cargo doc -p vistora --no-deps --locked` | 0 | 3.80 | generated, no warnings |
| 23 | `RUSTDOCFLAGS='-D warnings' cargo doc -p vistora --no-deps --locked --features native-player` | 0 | 3.80 | generated, no warnings |
| 24 | `cargo deny check` | 0 | 1.86 | advisories ok, bans ok, licenses ok, sources ok; 91 non-fatal `warning[duplicate]` entries |
| 25 | `python3 scripts/generate_third_party_notices.py --check` | 0 | 0.65 | `generate_third_party_notices: OK THIRD_PARTY_NOTICES.md` |
| 26 | Dependency-isolation snippet from `.github/workflows/ci.yml` | 0 | 0.26 | 2245 package lines, 0 leaked GUI/window/webview crates |
| 27 | `python3 scripts/check_architecture.py` | 0 | 8.63 | architecture OK: 762 files checked, 0 violations |
| 28 | `python3 scripts/test_check_architecture.py` | 0 | 2.68 | 40 tests OK |
| 29 | `python3 scripts/size-budget.py` | 0 | 5.74 | size-budget OK: 869 files, 6339 functions measured; baseline 0 files, 3 function arg-cap entries; limits file <=1000, function <=100 lines, args <=5 |
| 30 | `python3 scripts/test_size_budget.py` | 0 | 0.43 | 27 tests OK |
| 31 | `python3 scripts/test_installers.py` | 0 | 0.73 | 19 tests OK |
| 32 | `python3 scripts/test_packaging.py` | 0 | 1.78 | 56 tests OK |
| 33 | `python3 scripts/test_playback_tools.py` | 0 | 0.10 | 16 tests OK |
| 34 | `python3 scripts/test_runtime_scripts.py` | 0 | 0.10 | 15 tests OK |
| 35 | `git diff --check` | 0 | 0.00 | clean, no output |
| 36 | `cargo build -p vistora --locked` | 0 | 15.58 | compiled `vistora v1.9.0`, no warnings |

## Test counts and existing failures

- Playr library: 708 default, 650 no-default, 708 frontend-api, 650 no-default+frontend-api; all passed. Playr CLI integration suite: 117 passed; doctests: 7 passed.
- Vistora library: 1659 default, 1971 vistora-tests, 1789 native-player, 2102 native-player+vistora-tests; all passed.
- Vistora UI suites: 106 e2e, 1 player_fallback, 1 embedded_open (default), 1 embedded_open (native-player+vistora-tests); all passed.
- The one ignored Vistora test in every lib run is `services::metadata::metadata_service::poster::tests::wikipedia_live_debug` ("live network: run manually to debug Wikipedia artwork").
- Existing failures: none in format, clippy, tests, rustdoc, dependency isolation, cargo-deny, Python checks/tests, `git diff --check`, or the Vistora build.
- Warnings: no compiler, clippy, rustdoc, build, test or script warnings. `cargo deny check` reports 91 non-fatal `warning[duplicate]` notices for multiple versions of crates in the locked graph; the check itself passes.
- No snapshot files were written or failed (`INSTA_UPDATE=no`).

## Real-window screenshot baseline

Binary: freshly built `target/debug/vistora` from `e1da4b8` (after `cargo build -p vistora --locked`). Setup: isolated `HOME`/`XDG` state under `/tmp/opencode/reusability-baseline/capture-root`, Xvfb `:121` 1440x960x24, no window manager, `PLAYR_VISTORA_NATIVE_PLAYER=0` (default WebView fallback player). Seeded state was all synthetic: library copies of `/tmp/opencode/media/Probe Film (2026).mp4` + `.srt` plus the synthetic poster/NFO fixtures from the item6 harness, synthetic history entries, three synthetic download cards (completed/failed/paused), one synthetic `Sample` profile, and `allow_torrents_without_vpn: true` so the real no-VPN state is visible. No user data, credentials or network used. Narrow captures are the same real window resized to 390x844 and captured by window id.

Screenshots live in `/tmp/opencode/reusability-baseline/screenshots/`. Each image below was inspected after capture.

| Surface | Size | Observed | Path |
| --- | --- | --- | --- |
| Home | 1440x960 | Hero (`Harbor Light`), Continue watching rail, header `No VPN` badge | `/tmp/opencode/reusability-baseline/screenshots/01-home-1440.png` |
| Home | 390x844 | Narrow hero, rail, phone header + bottom tabs, `No VPN` badge | `/tmp/opencode/reusability-baseline/screenshots/01b-home-390.png` |
| Downloads | 1440x960 | Seeded Completed/Failed/Paused cards, `Failed · VPN not detected`, header `No VPN` | `/tmp/opencode/reusability-baseline/screenshots/02-downloads-1440.png` |
| Downloads | 390x844 | Narrow card stack and bottom tabs | `/tmp/opencode/reusability-baseline/screenshots/02b-downloads-390.png` |
| History | 1440x960 | Stat cards, Recent activity / Older or external card grids | `/tmp/opencode/reusability-baseline/screenshots/03-history-1440.png` |
| History | 390x844 | Stacked stat cards and narrow card rail | `/tmp/opencode/reusability-baseline/screenshots/03b-history-390.png` |
| Settings, General | 1440x960 | General tab selected; Playback/Library cards, Accessibility, Library | `/tmp/opencode/reusability-baseline/screenshots/04-settings-general-1440.png` |
| Settings, General | 390x844 | Narrow stacked cards and wrapping tab strip | `/tmp/opencode/reusability-baseline/screenshots/04b-settings-general-390.png` |
| Settings, Profiles | 1440x960 | Profiles tab selected; Default + synthetic Sample rows, create form | `/tmp/opencode/reusability-baseline/screenshots/05-settings-profiles-1440.png` |
| Settings, Profiles | 390x844 | Narrow Profiles rows (selected Profiles pill is offscreen in tab strip after resizing from desktop; content is rendered) | `/tmp/opencode/reusability-baseline/screenshots/05b-settings-profiles-390.png` |
| Settings, Network & Safety (No VPN state) | 1440x960 | `Allow torrents without VPN` On with `No VPN` badge and danger copy; header `No VPN` badge | `/tmp/opencode/reusability-baseline/screenshots/08-no-vpn-network-safety-1440.png` |
| Player with video | 1440x960 | `Probe Film` playing in embedded VLC/WebView, subtitle visible, transport controls shown, header `No VPN` | `/tmp/opencode/reusability-baseline/screenshots/06-player-1440.png` |
| Player Audio & subtitles menu | 1440x960 | Menu open anchored above captions button; audio/subtitle/delay/text-size/load rows visible | `/tmp/opencode/reusability-baseline/screenshots/07-player-audio-subtitles-1440.png` |
| Player with video | 390x844 | Narrow player with video frame and controls (clip at 0:30) | `/tmp/opencode/reusability-baseline/screenshots/06b-player-390.png` |
| Player Audio & subtitles menu | 390x844 | Narrow menu anchored above captions control, clamped inside viewport | `/tmp/opencode/reusability-baseline/screenshots/07-player-audio-subtitles-390.png` |
| Details (intermediate) | 1440x960 | `Probe Film` details with Play action | `/tmp/opencode/reusability-baseline/screenshots/06a-details-1440.png` |
| Home scrolled (intermediate) | 1440x960 | Recently added movies rail showing `Probe Film` | `/tmp/opencode/reusability-baseline/screenshots/home-scrolled-1440.png` |

### UNTESTED in real-window screenshots

- Native Wayland `GpuiPanel` player menus/overlays, including fullscreen No VPN overlay: real-window baseline uses the default WebView fallback (`PLAYR_VISTORA_NATIVE_PLAYER=0`); `native-player` suites ran headlessly only.
- OS fullscreen: Xvfb has no window manager; not captured.
- PIN gate and PIN after restart: no protected profile seeded; covered by automated tests only.
- Platform window chrome: Xvfb has no window manager and macOS/Windows were not captured.
- Other player panels (Options, Chapters, Video, AudioEffects, Info, Bookmarks) individually: only Audio & subtitles was requested/captured.
- No VPN confirmation dialog: not opened; No VPN state was captured via header badge, failed download message, and Network & Safety row/badge.
- 820px width and intermediate sizes: narrow baseline is 390x844 only.
- macOS/Windows/MSRV CI jobs and live-network features (TMDB, OpenSubtitles, Wikipedia) were not run; the ignored live-network Wikipedia test stayed ignored.

## Cleanup and repository state

- Stopped only this run's Xvfb and Vistora processes on display `:121`; removed `/tmp/.X121-lock` and `/tmp/.X11-unix/X121`. Existing `:0` was left untouched.
- No Rust source or test changes. Only files added under `docs/maintainability/evidence/reusability-stage0/`: four copied audit reports, `command-results.tsv`, and this `baseline.md`. The approved evidence-retention pass later pruned the four copied audit reports. Pre-existing untracked `temp/` remains untouched.
- `git diff --check` exited 0; no tracked files modified. No commit or push.
