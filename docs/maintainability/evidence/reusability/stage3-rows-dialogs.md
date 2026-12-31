# Stage 3: settings row shell/label and downloads dialog card/error line

## Goal and scope

- Goal: share the exact repeated settings row shell and label plus the downloads
  dialog card and error line, with no visible or behavior change.
- Base commit: `efe172b` (`refactor(vistora): share rail note and episode helpers`).
- Date: 2026-12-31.
- Scope: `crates/vistora/src/pages/settings/section.rs`,
  `pages/settings/general.rs`, `pages/settings/playback.rs`,
  `pages/downloads.rs`, and this evidence file. No commit or push.
- `pages/downloads/cards.rs` and download card Play overlay behavior were not touched.
- Concurrent unrelated Stage 3 working-tree edits (heading/eyebrow work in
  `components/page_chrome.rs`, `pages/collection.rs`, `pages/history/featured.rs`,
  `pages/library/highlights.rs`, `pages/tv_shows/render.rs`,
  `pages/tv_shows/tests.rs`, and `stage3-headings.md`) were present. Verification and
  screenshots ran in an isolated worktree at `efe172b` with only this task's diff
  (`/tmp/opencode/stage3-rows-dialogs-worktree`). The four task files in the shared
  working tree match the worktree byte-for-byte.

## Changed files and net lines

| File | Added | Removed | Net |
| --- | ---: | ---: | ---: |
| `crates/vistora/src/pages/downloads.rs` | 92 | 123 | -31 |
| `crates/vistora/src/pages/settings/general.rs` | 3 | 18 | -15 |
| `crates/vistora/src/pages/settings/playback.rs` | 3 | 16 | -13 |
| `crates/vistora/src/pages/settings/section.rs` | 28 | 53 | -25 |
| **Total** | **126** | **210** | **-84** |

This evidence file is untracked and not counted.

## What changed

### Settings rows (`pages/settings/section.rs`, `general.rs`, `playback.rs`)

- Added `row_shell(cx)` in `section.rs`: `compact_row(cx).flex_wrap().items_center().gap_3()`.
- Added `row_label(label, cx)` in `section.rs`: the existing label chain
  `div().w(rems(10.0)).flex_shrink_0().text_sm().font_semibold().text_color(foreground).child(label.to_string())`.
  The old audit's `w_56` lead was re-checked: the current HEAD label width is
  `rems(10.0)`, preserved exactly.
- Migrated `section::row`, `edit_row_with_input_id`, and `cycle_row`,
  `general::limit_row`, and `playback::subtitle_delay_row` to `row_shell`/`row_label`.
- `general::allow_no_vpn_row` uses `row_shell` for the shell only. Its IDs
  (`settings-allow-torrents-without-vpn-row`, `-label`, `-detail`), `Role::Group`/`Label`/`Status`,
  ARIA labels, `test_support` markers, warning/detail color split, label, button
  tooltip/accessibility/label, `track_focus`, `on_click`, and conditional no-VPN badge
  are unchanged. It does not use `row_label`.
- Removed now-unused `compact_row` imports from `general.rs` and `playback.rs`.
- No changes to `frame_panel`, `retained_panel`, `frame_row`, panel helper surfaces,
  row density, padding, gaps, wrapping, or control order.

### Downloads dialogs and error line (`pages/downloads.rs`)

- Added `dialog_card(id, aria_label, title, description, cx) -> Stateful<Div>` for the
  exact shared dialog presentation: `compact_panel(cx)` surface, `id`, `Role::Dialog`,
  ARIA label, `w_full().min_w_0().gap_2()`, and the existing title and description typography.
  Each dialog applies `.test_support()` immediately after the helper so all three roots
  keep the test marker.
- Migrated `share_dialog`, `export_dialog`, and `remove_confirm` to `dialog_card`.
  Preserved dialog IDs (`downloads-share-dialog`, `downloads-export-dialog`,
  `downloads-remove-confirm`), roles, ARIA labels (including curly quotes in export/remove
  titles), visible title/description copy, field and button order, handlers, and
  `Delete files` disabled-when-error behavior.
- Added `error_line(id, error, cx)` for the exact shared `Role::Status` error line:
  `id`, ARIA error text, `test_support`, `text_xs`, `danger`, child error text. It now
  serves `downloads-share-error`, `downloads-export-error`, and `downloads-remove-error`;
  `remove_confirm_error` was removed.
- Left separate because visual/behavior contracts differ: share busy status
  (`downloads-share-status`, muted), feedback rows (`downloads-share-feedback`,
  `downloads-export-feedback`, muted), add-input error (`downloads-add-error`, `text_sm`),
  remove no-files label (`downloads-remove-no-files`, `Role::Label`), share-row status,
  no-VPN badges, and seeding prompts. All no-VPN and seeding policy paths are unchanged.

## Commands and results

All Rust commands ran in `/tmp/opencode/stage3-rows-dialogs-worktree` against `efe172b`
plus this diff, using the shared build target directory. `INSTA_UPDATE=no` for tests.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; no output |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings (final run 21.35s) |
| `cargo clippy -p vistora --all-targets --locked -- -D warnings` | exit 0; no warnings (default features also checked) |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked pages::settings::` | exit 0; 17 passed, 0 failed, 0 ignored, 1974 filtered out |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked pages::downloads::` | exit 0; 12 passed, 0 failed, 0 ignored, 1979 filtered out |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- settings::` | exit 0; 16 passed, 0 failed, 90 filtered out; 66.78s; log `/tmp/opencode/stage3-rows-e2e-settings.log` |
| same `-- downloads::` | exit 0; 5 passed, 0 failed, 101 filtered out; 14.11s; log `/tmp/opencode/stage3-rows-e2e-downloads.log` |
| `git diff --check` | exit 0; no output |
| `python3 scripts/size-budget.py` | `size-budget: OK`; baseline 0 files, 3 functions; measured 872 files, 6345 functions; file <= 1000 lines, function <= 100 lines, args <= 5 |
| `python3 scripts/check_architecture.py` | `architecture: OK`; checked 766 files, 0 violations |

Targeted test total: 29 lib tests passed (17 settings + 12 downloads); 21 e2e tests passed
(16 settings + 5 downloads).

## Screenshot comparison

- Harness: `/tmp/opencode/stage3-rows-dialogs-capture/capture.py`, adapted from the Stage 0
  Xvfb harness: isolated `Xvfb :129` at `1440x960x24`, seeded Stage 0 fixture,
  `PLAYR_VISTORA_NATIVE_PLAYER=0`, window resized to `390x844` for narrow captures.
- Binaries: `/tmp/opencode/stage3-rows-dialogs-bin/before` built from clean `efe172b`
  worktree; `/tmp/opencode/stage3-rows-dialogs-bin/after` built from the isolated worktree
  with this diff. Screenshots live in
  `/tmp/opencode/stage3-rows-dialogs-capture/{before,after}/`; no PNGs were added to the
  repository.
- Screens were reached through the real window: Settings via profile menu and tab clicks;
  Downloads via header nav and actual Share/Export/Remove button clicks. Error states were
  triggered through the UI: empty share submit, export confirm on the seeded completed
  entry (`No stored torrent for this download yet`), and remove request after deleting the
  completed file (`deletion path does not exist: …`). The pointer was parked at a neutral
  position before each capture.
- Result: all 22 before/after pairs are byte-identical (`compare -metric AE` = 0 and equal
  SHA-256 for every pair).

| Capture | Sizes | AE | Result |
| --- | --- | ---: | --- |
| `settings-general` | 1440x960, 390x844 | 0 | byte-identical |
| `settings-playback` | 1440x960, 390x844 | 0 | byte-identical |
| `settings-subtitles` | 1440x960, 390x844 | 0 | byte-identical |
| `settings-network` | 1440x960, 390x844 | 0 | byte-identical |
| `settings-diagnostics` | 1440x960, 390x844 | 0 | byte-identical |
| `share-open` | 1440x960, 390x844 | 0 | byte-identical |
| `share-error` | 1440x960, 390x844 | 0 | byte-identical |
| `export-open` | 1440x960, 390x844 | 0 | byte-identical |
| `export-error` | 1440x960, 390x844 | 0 | byte-identical |
| `remove-open` | 1440x960, 390x844 | 0 | byte-identical |
| `remove-error` | 1440x960, 390x844 | 0 | byte-identical |

OCR confirmed the captured Settings tabs and dialogs rendered the expected content
(including `Allow torrents without VPN`, `Download limit`/`Upload limit`, `Subtitle delay`,
Diagnostics rows, share dialog/error, export dialog/error, and remove dialog/error).

## UNTESTED

- Settings General Library/Discovery panels and Playback Audio/Capture panels are below the
  fold in the 1440 captures and were not scrolled into separate screenshots. They use the
  same `row_shell`/`row_label` helpers covered by visible rows and by the `settings::` e2e
  suite; their visual pixel diff is UNTESTED.
- Share busy/status and muted feedback lines, add-input error, remove no-files row, share-row
  status, download cards, and seeding prompts were not separately screenshot-captured; they
  were kept unchanged or have distinct contracts and are covered by existing unit/e2e
  assertions where applicable.
- 820px tablet width, non-100% text-scale zoom, non-default themes, native Wayland chrome,
  `native-player`/default feature combinations, macOS, and Windows were not run.
- Full `vistora` lib/e2e suites were not rerun; only the focused settings/downloads filters
  above ran.
