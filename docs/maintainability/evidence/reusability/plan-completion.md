# Reusability and fix plan completion evidence

- Plan: `temp/files/VISTORA_full_fix_plan.md`
- Base commit: `e1da4b8` (`e1da4b866bda195ae82c8f123efd8f253d36608c`)
- Final commit in the reported range: `4dd756c` (`4dd756cd4f2213a300124eb4f6e30687115770a8`)
- Date: 2026-12-31
- Range: 39 commits in `e1da4b8..4dd756c`
- Report status: new evidence file only. No source or test edits, commits, or pushes were made for this report. The working tree retains the new report and the pre-existing untracked `temp/` directory.

This report covers the completed work through Stage 8 and the release-safety items that do not need an owner decision. It records the final verification results, blocked owner decisions, intentionally skipped work, pre-existing open issues, and untested screens and platforms. Optional Stages 9 to 12 were not started.

## Post-completion audit

Two reverts landed after this report:

- `c2abfeb` reverts `d0df5a3`, titled `refactor(vistora): type video framing rows`. The revert keeps adapted behavior tests for framing-default values and GPUI framing-row labels, values, selection, and commands.
- `5ed5063` reverts `8de9ba5`, titled `refactor(vistora): centralize download status application`. It restores the pre-refactor `poll.rs` status logic, removes `EntryStatusUpdate`, `EntryStatusOutcome`, and `DownloadsState::apply_entry_status_progress`, and keeps the Stage 7 unprotected-registry helpers and callers.

The Stage 2 and Stage 5 rows below mark the reverted items. The commit and line counts cover `e1da4b8..4dd756c`, and the verification results were measured at `9d95128` and `4dd756c`, before the reverts. The evidence retention pass pruned the raw Stage 0 audit copies and the Stage 1 to Stage 6 evidence files. This report records no verification run after the reverts or the retention pass.

## Commit and line counts

Stage totals sum `git show --numstat --format= <commits>` for the commits in each stage group. The range total comes from `git diff --shortstat e1da4b8..4dd756c` and `git diff --numstat e1da4b8..4dd756c`.

The path split follows numstat paths. "Docs" means paths under `docs/`. "Test paths" includes `tests/` directories, `tests.rs`, `test_support.rs`, `_tests.rs`, and `test_*.rs`. "Other source" covers remaining source paths, including inline `#[cfg(test)]` modules added inside production files. It is a path-based count, not an exact production and test line split. Retained Stage 7 and Stage 8 evidence files give exact splits for their items. In Stage 8, rem radii production added 19 and removed 22 for net `-3`, and tests added 173 and removed 5 for net `+168`. Episode skeleton production added 79 and removed 28 for net `+51`, and tests added 429 and removed 10 for net `+419`. Grid pitch production added 133 and removed 31 for net `+102`, including a theme token test block, and test files added 164 and removed 8 for net `+156`. Page padding production added 158 and removed 82 for net `+76`, and test files added 87 and removed 22 for net `+65`.

| Stage | Added | Removed | Net | Docs added | Test paths added, removed | Other source added, removed |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Stage 0 | 2,860 | 0 | +2,860 | 2,860 | +0, -0 | +0, -0 |
| Release safety and format fix | 215 | 9 | +206 | 169 | +20, -5 | +26, -4 |
| Stage 1 | 832 | 1,109 | -277 | 278 | +514, -855 | +40, -254 |
| Stage 2 | 1,116 | 456 | +660 | 370 | +110, -5 | +636, -451 |
| Stage 3 | 2,185 | 1,114 | +1,071 | 639 | +335, -2 | +1,211, -1,112 |
| Stage 4 | 3,247 | 941 | +2,306 | 896 | +899, -10 | +1,452, -931 |
| Stage 5 | 1,228 | 197 | +1,031 | 456 | +89, -0 | +683, -197 |
| Stage 6 | 2,483 | 370 | +2,113 | 463 | +1,227, -89 | +793, -281 |
| Stage 7 | 1,309 | 198 | +1,111 | 365 | +682, -18 | +262, -180 |
| Stage 8 | 2,017 | 236 | +1,781 | 525 | +475, -37 | +1,017, -199 |
| Sum of per-commit numstat | 17,492 | 4,630 | +12,862 | 7,021 | +4,351, -1,021 | +6,120, -3,609 |
| Range diff `e1da4b8..4dd756c` | 17,324 | 4,462 | +12,862 | 7,021 | +4,320, -990 | +5,983, -3,472 |

The range diff covers 218 files. The 168-line difference between the summed per-commit additions and removals and the range diff comes from intermediate edits that were later changed or removed within the range. Both calculations give the same net change of `+12,862` lines. Documentation and evidence files under `docs/` account for 7,021 added lines, so the code and test net change is much smaller than the total. Many commits add tests, and Stage 8 adds large regression test blocks to production files, so net production lines are smaller than the path-based "Other source" column suggests.

Regenerate the totals with:

```sh
git diff --shortstat e1da4b8..4dd756c
git diff --numstat e1da4b8..4dd756c
git show --numstat --format= <stage commits from the table below>
```

## Completed work

| Group | Commits | Outcome | Evidence |
| --- | --- | --- | --- |
| Stage 0 | `3233b89` | Recorded baseline commands, test counts, existing failures, and real-window screenshots. No source changes. Raw audit report copies were pruned under the approved evidence-retention pass. | `docs/maintainability/evidence/reusability-stage0/baseline.md` |
| Release safety and format fix | `4a105a1`, `e985667` | Added `SAFETY` comments and enabled `clippy::undocumented_unsafe_blocks`. Fixed `format_download_bytes` rounding carry so values promote at KB, MB, GB, and TB boundaries. | `release-safety-unsafe.md`, `format-download-bytes.md` |
| Stage 1 | `58fea19`, `6ce39ce`, `d7a0aa9`, `972d03b`, `72f2a9d` | Test-only reuse: shared catalog fixtures, merged e2e `ui_helpers` into `support.rs`, reused e2e serve and back hooks, shared app test helpers, consolidated library and download fixtures. | Commits in this row |
| Stage 2 | `1d5792a`, `6e27825`, `6560abf`, `8de9ba5`, `b0e1cce`, `cff8d89` | Shared settings action handlers and seeding cycle, video adjustments, history page renderer, text and plural helpers, and player track descriptors. The `8de9ba5` download status application commit was reverted by `5ed5063`. | Commits in this row and revert `5ed5063` |
| Stage 3 | `7c0cecd`, `635bc08`, `efe172b`, `e3ff1f5`, `f7d97a6` | Shared panel surfaces, player menu notes and rows, rail note and episode wrappers, eyebrow and heading helpers, settings row shell, and download dialog cards and error line. | Commits in this row |
| Stage 4 | `27f37e9`, `6f2188b`, `6a240f1`, `3a203d6`, `d806175` | Typed settings sections, player menu metadata and rows, download action presentation and badge geometry, page-equality navigation and typed profile menu links, watchlist tabs, explore filter toggle, and state region. | Commits in this row |
| Stage 5 | `12ed76c`, `7c3d142`, `d0df5a3`, `8888322` | Shared layout geometry tokens and named overlay geometry. Evaluated the shared cover helper and skipped it because collection and page chrome covers differ in layout and fallback behavior. The `d0df5a3` typed video framing rows commit was reverted by `c2abfeb`. | Commits in this row and revert `c2abfeb` |
| Stage 6 | `336c44e`, `e3bd02d`, `d675a3a` | Shared idle player state construction, added `lock_running()` in the download runtime, and shared profile mutation tasks. | Commits in this row |
| Stage 7 | `4687f67`, `8f845bd` | Shared named profile containment check and No-VPN policy predicates. | `stage7-profile-containment.md`, `stage7-no-vpn-predicates.md` |
| Stage 8 | `9c45e6c`, `365c131`, `7d111bd`, `ec1debc`, `9d95128`, `4dd756c` | Rem-based radius scaling, episode skeleton geometry, grid pitch correction, download runtime deferred waker crash fix, responsive page padding, and feature gating for two test-only imports. Final radius, pill, and popover unification remains pending design approval. | `stage8-episode-skeleton.md`, `stage8-grid-pitch.md`, `stage8-page-padding.md`, `stage8-rem-radii.md`, `download-waker-crash-fix.md` |

## Final verification

### Full matrix at `9d95128`

The full matrix ran at `9d95128` with 38 commits in range. Full logs and summary are in `/tmp/opencode/reusability-final-matrix/`.

| Gate | Result at `9d95128` |
| --- | --- |
| `cargo fmt --all -- --check` | Pass, clean output |
| Clippy, Playr four variants | Pass |
| Clippy, Vistora `vistora-tests` and `native-player,vistora-tests` | Pass |
| Clippy, Vistora default and `native-player` | Fail on 2 unused imports in the lib test target: `components/states.rs:226` (`gpui_kit::ParentElement as _`) and `pages/player_menu_panel.rs:22` (`InputState`) |
| `CARGO_BUILD_WARNINGS=deny` lib test `--no-run`, Vistora default and `native-player` | Fail at `9d95128` on the same 2 imports |
| Playr tests | 832 default (708 lib, 117 cli, 7 doctests), 650 no-default lib, 708 frontend-api lib, 650 no-default frontend-api lib. All passed, 0 ignored |
| Vistora lib tests | 1,700 default, 2,077 `vistora-tests`, 1,830 `native-player`, 2,208 `native-player,vistora-tests`. All passed with 1 ignored each |
| Vistora UI suites | e2e 106 passed, `vistora_player_fallback` 1 passed, `vistora_embedded_open` 1 passed default and 1 passed `native-player,vistora-tests` |
| Rustdoc | Clean with `-D warnings` for default and `native-player` |
| Build | `cargo build -p vistora --locked` clean |
| Policy and notices | `cargo deny check` passed with 91 non-fatal duplicate-crate warnings. Third-party notices check passed. Dependency isolation `cargo tree` produced 2,245 lines and 0 leaked GUI, window, or webview crates |
| Health checks | Architecture 769 files, 0 violations, 40 self-tests passed. Size budget 875 files, 6,386 functions, baseline 0 files and 3 functions, 27 self-tests passed |
| Python script tests | 173 passed total: 40 architecture, 27 size budget, 19 installers, 56 packaging, 16 playback tools, 15 runtime scripts |
| `git diff --check` | Clean |

The single ignored Vistora test in all four lib variants is `services::metadata::metadata_service::poster::tests::wikipedia_live_debug`, marked as a live-network manual test. The e2e suite took 276 seconds. No flakes or isolated failures appeared in the matrix. Vistora lib counts rose from the Stage 0 baseline of 1,659, 1,971, 1,789, and 2,102 by 41, 106, 41, and 106 tests. Playr default 832 and e2e 106 stayed the same.

The two failing imports are used only by code gated on `#[cfg(feature = "vistora-tests")]`. The `vistora-tests` Clippy builds passed because they compile that code.

### Post-matrix fix at `4dd756c`

Commit `4dd756c` (`fix(vistora): gate test-only imports by feature`) changed 2 files with `+2, -1`: `crates/vistora/src/components/states.rs` and `crates/vistora/src/pages/player_menu_panel.rs`.

Targeted verification after `4dd756c` passed these checks:

- All four Vistora Clippy variants.
- `CARGO_BUILD_WARNINGS=deny cargo test -p vistora --locked --lib --no-run` and the same command with `--features native-player`.
- Focused test-module filters for the touched modules.
- `python3 scripts/size-budget.py`: 875 files, 6,386 functions, baseline 0 files and 3 functions.
- `python3 scripts/check_architecture.py`: 769 files, 0 violations.
- `cargo fmt --all -- --check`.
- `git diff --check`.

The full matrix was not rerun after `4dd756c`. The full-suite counts and runtimes in the table above come from `9d95128`. The post-fix checks are targeted gates and focused tests only.

## Blocked owner decisions

These release-safety items need an owner decision and were not changed:

| Item | Status |
| --- | --- |
| `panic = "abort"` policy | Open. `[profile.release]` in `Cargo.toml` is unchanged. The owner must choose unwind for the VISTORA package build or document panic recovery as debug and test only. If unwind is chosen, shutdown, worker cleanup, and binary size need tests. |
| `SECURITY.md` | Blocked. Not created because the owner must supply the reporting contact and channel. |
| Signing, notarisation, and checksums | Open. Not changed. Owner decision remains pending. |

The other release-safety item is complete: `4a105a1` added `SAFETY` comments at the listed unsafe blocks and enabled `undocumented_unsafe_blocks = "warn"` in `Cargo.toml`, which makes the lint an error under `-D warnings`. It also repaired existing incomplete safety comments in `crates/playr`. The macOS and Windows `cfg` blocks in `playback_awake.rs` were formatted but not compiled on this Linux host.

## Intentionally not done

- Final Stage 8 radius, pill, and popover unification (plan items #1, #25, and #26): pending explicit design approval for `DESIGN.md` alignment. Commit `9c45e6c` converted rem radius tokens to rem-based layout. The `/` shortcut chip in `components/topbar.rs` still uses `px(6.)`, and radius, pill, and popover vocabularies remain separate.
- Stages 9 to 12 optional work: not started. These cover shared Playr test helpers in `crates/playr/tests/cli/common.rs` and playback and download test setup (Stage 9), a shared position poller for the Playr mpv and vlc capture backends (Stage 10), remaining VISTORA test fixtures and shared test setup (Stage 11), and shared script and CI workflow setup (Stage 12). The only changes outside `crates/vistora` in this range are the release-safety edits from `4a105a1` in `Cargo.toml` and four `crates/playr` files.
- Stage 5 shared cover helper: evaluated and skipped in `8888322`. `components/collections.rs` and `components/page_chrome.rs` match the base commit because their fallback padding, text, line clamp, wrapper height, and input shapes differ.

## Pre-existing open issues

- `LinkAdminEnvGuard` in `crates/vistora/src/app_downloads/tests/h5.rs:35` is a test-only environment variable seam for `PLAYR_MODERATION_ADMIN`, serialized by `LINK_ADMIN_ENV_LOCK`. Comment review flagged it earlier. This plan left the guard unchanged, including during the Stage 1 fixture consolidation.
- Earlier UI batch comment review flagged two global-state designs that remain open: `SettingsNavigationState` implements the GPUI `Global` trait in `crates/vistora/src/state/settings_form_state.rs:76-85`, and `PlayerMenuTriggerBounds` implements `Global` with per-menu `Rc<Cell<Option<Bounds<Pixels>>>>` measurement state in `crates/vistora/src/pages/player.rs:371`. This plan did not change either item.

## Untested screens and platforms

- Native Wayland `GpuiPanel` real-window panels and overlays: the Stage 0 real-window captures and most stage captures used the default WebView fallback with `PLAYR_VISTORA_NATIVE_PLAYER=0`. Native-player suites ran under Xvfb. The Stage 5 video framing rows were captured with `native-player` builds under Xvfb, not on Wayland. `c2abfeb` later reverted them.
- OS fullscreen and platform window chrome: Xvfb has no window manager, so these were not captured.
- PIN gate and PIN after restart: real-window captures used no protected profile. Automated tests cover these flows only.
- Real-window text zoom at 125% and 150%: not captured. Real-window screenshots cover 100% scale. Rem and geometry behavior at 150% is covered by GPUI construction and geometry tests at 390, 626, 820, 1280, and 1440 widths.
- 820px width: Stage 8 grid, pitch, and padding captures include 820x1035. Earlier stage captures mostly use 1440x960 and 390x844, so 820px remains untested for most other screens and panels.
- Screenshot gaps recorded during the plan: loading skeleton states, below-the-fold settings panels, some player menu panels, the shortcuts overlay, the notifications popover, the narrow go-to dialog, separate 1280px captures, and non-default themes. These paths have automated coverage where the plan recorded it.
- macOS and Windows: not built, tested, or captured. The platform-specific unsafe blocks in `playback_awake.rs` were not compiled here.
- Other matrix gaps: MSRV 1.100 checks, release builds, GitHub Actions runs, Lua VLC packaging tests, and live-network features were not run. The ignored live-network Wikipedia test stays ignored.
- Post-fix full matrix: not rerun after `4dd756c` or the later reverts `c2abfeb` and `5ed5063`. Only the targeted gates and focused test filters listed above ran.
- Optional Stages 9 to 12 and the final Stage 8 radius, pill, and popover unification were not started or verified.
