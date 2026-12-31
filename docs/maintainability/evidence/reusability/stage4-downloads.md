# Stage 4 #18 and #27 (badges): download action metadata, inline status rows, and artwork badge shell

## Goal and scope

- Goal: replace the download action presentation tuple with a typed
  `ActionPresentation` table reused across download controls and dialogs, share the
  exact muted/error inline status row chain, and share only the exact geometry of
  artwork overlay badges, with no visible, copy, ID, role, or behavior change.
- Base commit: `f7d97a6` (`refactor(vistora): share settings rows and download dialogs`).
- Date: 2026-12-31.
- In scope: `crates/vistora/src/pages/downloads.rs`,
  `crates/vistora/src/pages/downloads/cards.rs`,
  `crates/vistora/src/pages/downloads/tests.rs`,
  `crates/vistora/src/components/poster_card.rs`,
  `crates/vistora/src/components/poster_card/artwork.rs`,
  `crates/vistora/src/components/poster_card/tests.rs`, and this evidence file.
- Out of scope: download actions/policy/runtime (`app_downloads`), settings,
  shortcuts, navigation, and other Stage 4 scopes. No commit or push.
- Concurrent unrelated Stage 4 edits from other agents were present in the shared
  working tree. Verification and screenshots ran in an isolated worktree
  `/tmp/opencode/stage4-downloads-worktree` at `f7d97a6` plus only this task's diff.
  The six task files in the shared working tree match the isolated worktree
  byte-for-byte.

## Changed files and net lines

| File | Production added | Production removed | Test added | Test removed | Net |
| --- | ---: | ---: | ---: | ---: | ---: |
| `crates/vistora/src/components/poster_card.rs` | 2 | 2 | 0 | 0 | 0 |
| `crates/vistora/src/components/poster_card/artwork.rs` | 33 | 20 | 0 | 0 | +13 |
| `crates/vistora/src/components/poster_card/tests.rs` | 0 | 0 | 71 | 0 | +71 |
| `crates/vistora/src/pages/downloads.rs` | 90 | 93 | 0 | 0 | -3 |
| `crates/vistora/src/pages/downloads/cards.rs` | 80 | 69 | 0 | 0 | +11 |
| `crates/vistora/src/pages/downloads/tests.rs` | 0 | 0 | 570 | 1 | +569 |
| **Total** | **205** | **184** | **641** | **1** | **+661** |

Production net: +21 (typing the action table and adding the shared badge shell
and inline status helpers, partly offset by removing duplicated call-site chains
and `LimitKind::label`). Test net: +640. This untracked evidence file is not
counted.

## What changed

### `ActionPresentation` (`pages/downloads/cards.rs`, `pages/downloads.rs`)

- Replaced `(&'static str, &'static str, IconName)` with a typed
  `ActionPresentation { prefix, label, icon }` struct and a `const fn
  action_presentation(&DownloadAction) -> ActionPresentation` table covering every
  action with the exact previous prefix/label/icon values.
- Reused the table in:
  - `cards::action_button` (ID prefix, icon, label, accessibility label; existing
    `primary` and `show_label` matches unchanged);
  - `cards::seeding_prompt` (seed/stop-seeding IDs, labels);
  - `controls_row` (Share…, Pause all, Resume all icons/labels);
  - `add_bar` (Download icon and `DOWNLOAD` label);
  - `share_dialog` submit (`Share`), `export_dialog` confirm/cancel
    (`Export`/`Cancel`), `remove_confirm_actions` buttons
    (`Keep files`/`Delete files`/`Cancel`), `share_actions` buttons
    (`Copy magnet`/`Export .torrent`/`Resume`/`Pause`/`Stop` IDs, icons, labels);
  - `limit_control` labels (`Download limit`/`Upload limit`) through its existing
    down action; removed `LimitKind::label`.
- What stayed explicit per caller:
  - Button variants: `.primary()`/`.ghost()` in `action_button`, `.outline()` on
    Share…/Copy magnet/Keep files, `.ghost()` on icon/text secondary controls and
    Cancel, `.danger()` on Delete files. No `ActionEmphasis` field was added
    because the same action uses different emphasis across surfaces (for example
    card `Resume` is primary while `ResumeShare`/`ResumeAll` are ghost).
  - IDs and ID shapes: fixed `downloads-*` IDs for toolbar/dialogs, `download-*`
    card IDs, `share-*` share row IDs, and `download-seed-*` prompt IDs remain
    caller-owned and unchanged.
  - Icons that existing controls did not show stay absent (share/export dialog
    buttons, remove-confirm buttons, seeding prompt buttons). Limit controls keep
    direction-based `Minus`/`Plus` icons while only their labels reuse the table.
  - Dynamic copy and tooltips: `Seeding: {policy}`, `Pause all transfers`,
    `Resume all transfers`, `Decrease/Increase {label}`, dialog titles/ARIA labels,
    and remove confirmation paths stay caller-owned.
  - `CloseShare` metadata keeps its existing `"Close"` label while the share dialog
    button keeps its existing visible `"Cancel"` copy; the caller remains explicit.
  - Policy gates remain at call sites: `Delete files` disabled when
    `error.is_some()`, share actions gated by `ShareState`, seeding prompt gated by
    `entry.seeding_prompt`, and no-VPN badges gated by unprotected sets.

### Inline status rows (`pages/downloads.rs`)

- Replaced `error_line` with `inline_status` (muted) and `inline_error` (danger),
  both delegating to `inline_status_color` for the shared
  `.role(Status).aria_label().test_support().text_xs().text_color(...)` chain.
- Migrated `downloads-share-status` (busy, muted, still takes precedence over
  `share_error`), `downloads-share-feedback` and `downloads-export-feedback`
  (muted), and `downloads-share-error`/`downloads-export-error`/
  `downloads-remove-error` (danger).

### Artwork badge shell (`components/poster_card/artwork.rs`)

- Added `BadgeCorner::{TopLeft, TopRight}` and
  `artwork_badge_shell(corner, background) -> Div` with named inset and padding
  constants for the exact shared absolute positioning, pill radius, background,
  and padding.
- Reused it in poster `rating_or_quality_pill`/`new_badge` and downloads
  `status_badge`/`percent_chip`.
- Per-surface differences stay explicit: primary vs backdrop-alpha background,
  text size/weight/color, rating pill's `.h_flex()` content with star/rating or
  quality text, and IDs/roles/ARIA/test markers only where they already existed
  (`poster-new-*`, `download-badge-*`).

## Kept separate

- **Download actions with different presentation policy:** `action_button`
  primary/show-label rules, toolbar tooltips, destructive/disabled state, dialog
  titles and dynamic seeding/limit labels; `CloseShare` caller `"Cancel"` copy.
- **Status rows with different layout or semantics:** card
  `download-status-{id}` and share `share-status-{id}` keep their dynamic status
  colors plus width/nowrap/ellipsis layout; `downloads-add-error` stays
  `text_sm`; `downloads-remove-no-files`, remove paths, share infohash/magnet,
  and limit labels stay `Role::Label`; `downloads-folder` remains a `Label`.
- **Other download artwork layers:** progress bar, play overlay, scrim, and card
  play button were not merged with badges.
- **Other overlay badges:** `no_vpn_badge` (semantic danger role/border),
  `card_play_button` pill, and hero/player pills keep their separate styling.

## Tests

Added in `pages/downloads/tests.rs`:

- `action_presentation_metadata_covers_every_download_action` asserts prefix,
  label, and icon for all 28 `DownloadAction` variants.
- `ui::rendered_download_actions_keep_ids_labels_and_policy_gates` renders the page
  with seeded cards, shares, dialogs, feedback/error rows, no-VPN and seeding
  prompt gates, asserting exact IDs/labels/roles, seeding prompt presence only
  for prompted entries, unprotected-only no-VPN badges, share action state gates,
  and `Delete files` disabled while remove error is shown.
- `ui::share_busy_status_takes_precedence_over_error_copy` asserts busy status
  copy/role and that error copy is hidden while busy.
- `ui::download_status_badge_keeps_artwork_inset_and_accessibility` asserts the
  download status badge sits inside artwork with the rem-based top/right inset and
  keeps `Role::Label`, `Completed`, and visibility.

Added in `components/poster_card/tests.rs`:

- `poster_new_badge_keeps_pill_inset_and_accessible_label` renders a poster card
  with rating and New badge, asserting badge bounds inside the card with rem-based
  top/left inset and `Role::Label` / `New` accessibility.

Existing downloads action tests, poster card tests, downloads e2e flows, and the
no-VPN badge placement test were preserved and passed. Button variants are not
observable through the snapshot API; they stay explicit in source and are covered
by the pixel-identical screenshot pairs plus existing click e2e flows.

## Commands and results

All Rust commands ran in `/tmp/opencode/stage4-downloads-worktree` with
`CARGO_TARGET_DIR=/home/playground/Projects/playr/target`,
`TMPDIR=/home/playground/Projects/playr/target/tmp`, and `--locked`. Logs are in
`/home/playground/Projects/playr/target/stage4-downloads-logs/`.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; no output |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings (10.05s) |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked pages::downloads::` | exit 0; 16 passed, 0 failed, 0 ignored, 1983 filtered out (0.92s) |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked components::poster_card::` | exit 0; 6 passed, 0 failed, 0 ignored, 1993 filtered out (0.02s) |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- downloads::` | exit 0; 5 passed, 0 failed, 0 ignored, 101 filtered out (12.93s; 51.11s build) |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked app_events::no_vpn::downloads_and_shares_show_no_vpn_badges_without_covering_status` | exit 0; 1 passed, 0 failed, 1998 filtered out (1.07s) |
| `cargo test -p vistora --locked --lib pages::downloads::` | exit 0; 12 passed, 0 failed, 1660 filtered out |
| `python3 scripts/size-budget.py` | `size-budget: OK`; measured 872 files, 6349 functions; baseline 0 files, 3 functions |
| `python3 scripts/check_architecture.py` | `architecture: OK`; 766 files, 0 violations |
| `git diff --check` | exit 0; no output |

Downloads lib 16: the 12 pre-existing download unit tests plus the 4 new tests
above. Poster card 6: the 5 pre-existing tests plus the new badge test. Downloads
e2e 5: `downloads_features_flow`, `downloads_restore_always_flow`,
`downloads_restore_ask_flow`, `downloads_seeded_flow`, `downloads_empty_flow`.

## Screenshot comparison

- Harness: `/home/playground/Projects/playr/target/stage4-downloads-capture/capture.py`
  (adapted from the Stage 0 harness), isolated `Xvfb :131` at `1440x960x24`,
  seeded Stage 0 fixture with the three synthetic download rows,
  `PLAYR_VISTORA_NATIVE_PLAYER=0`, resized to `390x844` for narrow captures, with
  the pointer parked at a neutral position before each shot.
- Binaries: `before` built from clean worktree
  `/home/playground/Projects/playr/target/stage4-downloads-base` at `f7d97a6`;
  `after` built from `/tmp/opencode/stage4-downloads-worktree` with only this diff.
  Both in `/home/playground/Projects/playr/target/stage4-downloads-bin/`.
  Screenshots live in
  `/home/playground/Projects/playr/target/stage4-downloads-capture/{before,after}/`;
  no PNGs were added to the repository.
- Captures were reached through the real window: header Downloads navigation, then
  toolbar/dialog button clicks for the share, export, and remove open/error states.
- Result: all 14 before/after pairs are byte-identical (`compare -metric AE` = 0
  and equal SHA-256).

| Capture | Sizes | AE | Result |
| --- | --- | ---: | --- |
| `downloads` | 1440x960, 390x844 | 0 | byte-identical |
| `share-open` | 1440x960, 390x844 | 0 | byte-identical |
| `share-error` | 1440x960, 390x844 | 0 | byte-identical |
| `export-open` | 1440x960, 390x844 | 0 | byte-identical |
| `export-error` | 1440x960, 390x844 | 0 | byte-identical |
| `remove-open` | 1440x960, 390x844 | 0 | byte-identical |
| `remove-error` | 1440x960, 390x844 | 0 | byte-identical |

OCR of `after/downloads-1440.png` recognized the Downloads heading, seeded
Completed/Failed/Paused rows, Share/Export controls, `Seeding: Ask`, and both
Download/Upload limit controls.

## UNTESTED

- Share rows/actions and share-row no-VPN badges, seeding prompt, muted feedback
  rows, add-input error, and remove no-files row were not separately captured in
  screenshots (the Stage 0 seed has no shares and no seeding prompt); they are
  covered by the focused unit/GPUI test, e2e downloads flows, and the no-VPN test.
- Full `vistora` lib and e2e suites were not rerun; only the focused downloads and
  poster-card filters plus the targeted no-VPN test ran.
- Default-feature clippy without `vistora-tests` was not rerun; default-feature
  downloads lib tests passed.
- 820px tablet width, non-100% text-scale zoom, non-default themes, native Wayland
  chrome, native-player feature, macOS, and Windows were not run.
