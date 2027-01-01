# Stage 5 verification

Date: 2026-12-28
Repository: `/home/playground/Projects/playr`, branch `chore/maintainability-pass`
(HEAD `52ce7ed`; working tree changes are Stage 5 docs/screenshots only; no commit or push).
Host: Linux 7.3.10-6-omarchy x86_64, Omarchy, Hyprland/Wayland, rustc/cargo 1.100.1,
Python 3.14.10, ffmpeg/ffprobe n9.1, VLC 3.0.24, mpv 0.42.0, yt-dlp 2026.12.14.235905,
libmpv.so.2 present, WebKitGTK 4.1 2.54.3.

## Changed files

- `README.md` (rewritten overview, screenshots, quick start, platforms, installation,
  CLI examples, desktop instructions, architecture, development links).
- `docs/screenshots/{vistora-downloads,vistora-playback-subtitles,vistora-seeking,vistora-4k,vistora-fullscreen}.png`
  (byte-for-byte copies of genuine clean existing captures).
- `docs/maintainability/STATUS.md` (Stage 5 row/section, findings FR-1 to FR-11, open items).
- `docs/maintainability/evidence/stage5/{first-run-review.md,cli-first-run-probes.txt,verification.md,<logs>}`.

No production source, tests, Cargo files, dependencies, `vendor/`, `unsafe`/FFI, `temp/`,
`docs/REFERENCE.md`, or `docs/PACKAGING.md` changed (`docs/REFERENCE.md` and
`docs/PACKAGING.md` were read and their installation/build/archive commands were found
consistent; live release downloads and macOS/Windows remain explicitly untested in README).

## Checks run

| Command | Result |
| --- | --- |
| `git diff --check` | PASS |
| `cargo fmt --all -- --check` | PASS |
| `python3 scripts/test_installers.py` | PASS: 19 tests OK |
| `python3 scripts/test_packaging.py` | PASS: 56 tests OK |
| `python3 scripts/generate_third_party_notices.py --check` | PASS: `THIRD_PARTY_NOTICES.md` OK |
| `python3 scripts/check_architecture.py` | PASS: 744 files, 0 violations |
| `python3 scripts/test_check_architecture.py` | PASS: 40 tests OK |
| `python3 scripts/size-budget.py` | PASS: 0 file / 3 function baseline; 844 files / 6009 functions |
| `python3 scripts/test_size_budget.py` | PASS: 27 tests OK |
| `python3 scripts/test_runtime_scripts.py` | PASS: 15 tests OK |
| `python3 scripts/test_playback_tools.py` | PASS: 16 tests OK |
| `sh -n scripts/install.sh` | PASS (exit 0) |
| `sh -n packaging/vlc/install.sh` | PASS (exit 0) |
| README and Stage 5 Markdown local link/image check | PASS: all local links, image paths, and `#requirements`/`#configuration` anchors exist |
| Screenshot privacy/sha256 review | PASS (below) |

The link checker was an inline Python scan of Markdown links (`[]()`) and HTML
`src`/`href` in `README.md`, `docs/maintainability/evidence/stage5/first-run-review.md`,
and this file; it ignores HTTP(S) links and code fences and verifies relative paths
and heading anchors. Run after this file was created: all local links pass.

## Screenshot review

Copied unmodified from existing evidence (no editing, no new-test reuse):

| README file | Source | Dimensions | SHA-256 | Privacy review |
| --- | --- | --- | --- | --- |
| `docs/screenshots/vistora-downloads.png` | `docs/maintainability/evidence/stage3b-1/downloads.png` | 864x1044 | `3083fa1f6abced200dbf9c522b1114fd04a3f42f4fe506492683cb27f59844b9` | Empty Downloads page, `Saving to ~/Downloads/Vistora`, default `D` avatar, generic search placeholder; no paths beyond generic `~/Downloads/Vistora` label, no account details/PINs/notifications; PNG chunks `IHDR/IDAT/IEND/bKGD/cHRM/tEXt/tIME`; three `tEXt` date fields only (no paths/EXIF). |
| `docs/screenshots/vistora-playback-subtitles.png` | `docs/maintainability/evidence/stage4/playback-subtitles.png` | 888x1044 | `9960a106c75098213c082a04adab986c7eab3c6cf7643f9e7445a2efd7e30bf9` | Synthetic test-pattern video with `Vistora subtitle probe` cue, player controls, default `D` avatar; no private media, paths, accounts, PINs, notifications; PNG chunks `IHDR/IDAT/IEND` only. |
| `docs/screenshots/vistora-seeking.png` | `docs/maintainability/evidence/stage4/seeking.png` | 888x1044 | `db9a4789768e525510ba43ee211679557da656ad3abce8678fe9ea6173c2fbb4` | Synthetic test pattern with `Second subtitle cue`, `Forward 10 seconds` toast, time `0:25 / 0:30`, default `D` avatar; no private data; PNG chunks `IHDR/IDAT/IEND` only. |
| `docs/screenshots/vistora-4k.png` | `docs/maintainability/evidence/stage4/4k.png` | 888x1044 | `db8452219f6548f19c6cfbf655a65a2741d55c155908402dc11fcfc6a926dd44` | Synthetic 4K test pattern in windowed player, default `D` avatar; no private data; PNG chunks `IHDR/IDAT/IEND` only. |
| `docs/screenshots/vistora-fullscreen.png` | `docs/maintainability/evidence/stage4/fullscreen.png` | 1920x1080 | `65296fed55e6ea13814cecd079bd9a6aeb1d9e0ffa96ed48754bd07e6e0399b4` | Fullscreen synthetic test pattern with `Second subtitle cue`, controls hidden; no chrome/paths/private data; PNG chunks `IHDR/IDAT/IEND` only. |

Verified with `sha256sum` and `cmp` against the originals: all five copies are
byte-identical. Originals in `docs/maintainability/evidence/stage3b-1/` and
`stage4/` were not modified.

## Installation / build / launch probes

| Command | Result |
| --- | --- |
| `cargo install --path crates/playr --locked --root /tmp/opencode/stage5/install-root` | PASS (2 s); installed `playr v1.9.0`; expected unused-workspace-patch warnings for `gpui-fast-linux`/`zed-xim`; log `install-playr.log` |
| `/tmp/opencode/stage5/install-root/bin/playr --version` | PASS: `playr 1.9.0` |
| `cargo build --release -p vistora --features native-player --locked` | PASS (2.9 s, up-to-date; binary sha256 `51b5e4874fa6b3d1effcf6d8518b2356948c5d1cca69468fbcfc4746ab324452`, matches Stage 4 binary). A later redundant rebuild after the aborted `cargo install` attempt was cancelled; the binary sha did not change. |
| `cargo build -p vistora --bin vistora --locked` | PASS (85 s initial debug build; 28 s final rebuild after aborted compile); debug binary built |
| `cargo install --path crates/vistora --locked --root /tmp/opencode/stage5/vistora-install-root` | Partially run then cancelled after ~7 min in single-crate release LTO compile; **not verified in this pass** and not claimed in README. The `cargo build` commands for both profiles are verified. |
| `xvfb-run` release `vistora` launch (isolated HOME/XDG, `timeout -s TERM 5s`, X11) | PASS: exit 124 (stayed alive 5 s), logs include `Selected GPU adapter: "NVIDIA GeForce GTX 1650" (Vulkan)` and `native libmpv player selected`; `state/playr/playr-state.lock` created; 0 leftover `vistora`/`Xvfb` processes; logs `vistora-release-xvfb-launch.{out,err}` |
| `xvfb-run` debug `target/debug/vistora` launch (isolated HOME/XDG, 5 s) | PASS: exit 124 (stayed alive), state lock created, 0 leftover processes; logs in `vistora-debug-xvfb-launch.{out,err}` |
| Linux per-user desktop copy commands into `/tmp/opencode/stage5/desktop-home` | PASS: `.local/bin/vistora` (34736496 bytes), `.local/share/applications/vistora.desktop`, `.local/share/metainfo/vistora.metainfo.xml`, `.local/share/icons/hicolor/scalable/apps/playr.svg` copied; desktop entry starts `Name=VISTORA`, `Exec=vistora %U` |
| `cargo run -p vistora --bin vistora` under Xvfb + isolated HOME/XDG | PASS with `--quiet`: exit 124 after 5 s timeout while running (GPU adapter selected in stderr; 0 leftover processes); logs `vistora-cargo-run-xvfb-launch.{out,err}`. An earlier 5 s attempt hit timeout during the debug compile before launch. |

No live GitHub release installer download was performed (documented untested in README).
macOS and Windows builds/archives/runs were not performed (documented UNTESTED). The
WebView-channel release archive was not built. Full Rust test/clippy matrix was not
re-run for this docs-only change; the corrected Stage 4 matrix remains the reference
(`docs/maintainability/evidence/stage4/matrix.md` and
`docs/maintainability/evidence/stage4/matrix-correction.md`), and the changed files contain no
Rust or Cargo changes.

## First-run CLI probes

Full transcript: `cli-first-run-probes.txt` (20 isolated HOME/XDG cases; target/release/playr
sha256 `8ba6be64a83aecda9a29babd3bb97d81972a712ad8fd6b7249fc00b7c00c8058`, matching Stage 4).
All probes used temporary HOME/XDG paths and loopback-only URL overrides; no real user state,
private media, network services, or VPN were touched. Observed results and approval-gated
proposals are in `first-run-review.md`; key behavior:
- tools present: `playr doctor` exit 0, all tools found, VPN `not present`, JSON valid;
- empty PATH: `doctor` exit 0, `player: vlc (not found)`, `yt-dlp`/`ffmpeg` `MISSING` with
  `playr setup` hint; web URL with missing yt-dlp exits 1; missing player exits 1;
- `playr setup` present tools exit 0; missing ffmpeg with loopback provisioning failure
  printed `ffmpeg: MISSING (...)` but **exit 0** (FR-2); missing yt-dlp provisioning failure
  exit 1; custom missing `--ytdlp-bin` exit 1;
- moderation block exit 3 for URL path, blocked-source env, and `--allow-adult` without
  `PLAYR_MODERATION_ADMIN=1`; VPN gate refusal exit 2;
- `/usr/bin/ffmpeg --version` exit 8 vs `-version` exit 0 (FR-1);
- `PLAYR_PROFILE='../bad slug' playr history --json` exit 0, empty list, no stderr warning
  (FR-11).

## Not verified in this stage

- macOS and Windows installation/build/run (all commands documented as UNTESTED).
- Live GitHub release installer (`scripts/install.sh` downloads) and prebuilt release
  artifacts from GitHub; only local syntax/self-tests and Stage 4 local archive verification
  exist.
- WebView release archive build and live WebView playback (Stage 4 records WebView not
  exercised live).
- Live VISTORA clicking of Settings diagnostics, boot-error toast/panel, permission-denied
  paths, and the first-run empty library/explore pages; these were code-inspected in
  `first-run-review.md` (the clean Downloads empty state is covered by the existing
  screenshot). No FR-1 to FR-11 behavior/message fixes were implemented.
