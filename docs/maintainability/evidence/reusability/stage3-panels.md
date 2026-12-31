# Stage 3 item #1: shared panel surface helpers

## Summary

- Base commit: `cff8d89` (`refactor(vistora): share player track descriptors`).
- Date: 2026-12-31.
- Scope: Stage 3 item #1 in `temp/files/VISTORA_full_fix_plan.md`; finding #1 in
  `docs/maintainability/evidence/reusability-stage0/ui-components.md` and
  `layout-styling.md`. No commit or push.
- Unrelated concurrent Stage 3 working-tree edits (including `pages/player_menu_panel*`)
  were present. Verification ran in an isolated detached worktree at `cff8d89`
  (`/tmp/opencode/stage3-panels-worktree`) with only this item's diff
  (`/tmp/opencode/stage3-panels.diff`). The diff and evidence are limited to the files
  below.

### Changed files / net lines

`git diff --numstat` for the 18 touched files:

| File | Added | Removed | Net |
| --- | ---: | ---: | ---: |
| `crates/vistora/src/components/controls.rs` | 21 | 2 | +19 |
| `crates/vistora/src/components/page_chrome.rs` | 3 | 11 | -8 |
| `crates/vistora/src/pages/downloads.rs` | 5 | 25 | -20 |
| `crates/vistora/src/pages/history/featured.rs` | 3 | 5 | -2 |
| `crates/vistora/src/pages/library/duplicates.rs` | 13 | 19 | -6 |
| `crates/vistora/src/pages/library/highlights.rs` | 5 | 12 | -7 |
| `crates/vistora/src/pages/library/series.rs` | 3 | 7 | -4 |
| `crates/vistora/src/pages/search.rs` | 6 | 38 | -32 |
| `crates/vistora/src/pages/settings/accessibility.rs` | 3 | 7 | -4 |
| `crates/vistora/src/pages/settings/confirmations.rs` | 9 | 16 | -7 |
| `crates/vistora/src/pages/settings/general.rs` | 3 | 12 | -9 |
| `crates/vistora/src/pages/settings/pin.rs` | 3 | 5 | -2 |
| `crates/vistora/src/pages/settings/playback.rs` | 3 | 7 | -4 |
| `crates/vistora/src/pages/settings/profiles.rs` | 2 | 6 | -4 |
| `crates/vistora/src/pages/settings/section.rs` | 7 | 34 | -27 |
| `crates/vistora/src/pages/settings/shortcuts.rs` | 2 | 6 | -4 |
| `crates/vistora/src/pages/statistics.rs` | 19 | 31 | -12 |
| `crates/vistora/src/pages/watchlist.rs` | 2 | 5 | -3 |
| **Total** | **112** | **248** | **-136** |

- `controls.rs` includes the three new helper functions and construction-test lines.
- 31 call sites migrated: 18 compact sites (`compact_panel`/`compact_row`) and 13
  `panel_surface` sites. `statistics.rs` also normalizes the pre-existing indentation of
  `untracked_note` after shrinking its chain.
- Comment review: removed 19 pre-existing internal doc-comment lines on
  `SearchRenderInputs` and `render` in `search.rs` (field narration and rationale); no
  code lines changed.
- This evidence file is untracked and not counted.

## What changed

### `crates/vistora/src/components/controls.rs`

Added three helpers next to `panel` and `popover_panel`, using only existing theme
tokens and GPUI scale helpers:

- `panel_surface(cx: &App) -> Div`: `div().rounded_lg().bg(cx.theme().secondary).border_1().border_color(cx.theme().border)`.
  It returns a plain `div` so block-root call sites keep block layout.
- `compact_panel(cx: &App) -> Div`: `panel_surface(cx).v_flex().p_3()`.
- `compact_row(cx: &App) -> Div`: `panel_surface(cx).h_flex().p_3()`.

Existing `panel()` (panel radius and `PANEL_PADDING_REMS`) and `popover_panel()`
(popover background, panel radius, shadow) are unchanged.

Extended `shared_controls_construct_with_theme` to construct `panel_surface`,
`compact_panel`, and `compact_row`.

### Migrated call sites (31 exact surface chains)

- `components/page_chrome.rs` (2): `stat_panel` → `panel_surface(cx).v_flex().p_4()`;
  `portrait_artwork` → `panel_surface(cx)` with its existing `relative/w/h/flex_shrink_0/overflow_hidden`.
- `pages/downloads.rs` (4): `share_dialog`, `export_dialog`, `remove_confirm`, and
  `share_row` → `compact_panel(cx)`.
- `pages/history/featured.rs` (1): `featured_panel` →
  `panel_surface(cx).h_flex().items_start()`.
- `pages/library/duplicates.rs` (1): `duplicate_group_section` → `compact_panel(cx)`.
- `pages/library/highlights.rs` (2): `highlight_card` → `compact_panel(cx)`;
  `sources_panel` → `panel_surface(cx).v_flex()`.
- `pages/library/series.rs` (1): `local_series_section` → `compact_panel(cx)`.
- `pages/search.rs` (3): `render_recents`, `render_sources`, and `idle_body` →
  `panel_surface(cx).v_flex()`.
- `pages/settings/accessibility.rs` (1): `accessibility_row` → `compact_row(cx)`.
- `pages/settings/confirmations.rs` (1): `profile_panel_shell` → `compact_panel(cx)`.
- `pages/settings/general.rs` (2): `allow_no_vpn_row` and `limit_row` → `compact_row(cx)`.
- `pages/settings/pin.rs` (1): `render_pin_gate` card → `panel_surface(cx).v_flex()`.
- `pages/settings/playback.rs` (1): `subtitle_delay_row` → `compact_row(cx)`.
- `pages/settings/profiles.rs` (1): `profile_row` → `compact_row(cx)`.
- `pages/settings/section.rs` (5): `row`, `edit_row_with_input_id`, and `cycle_row` →
  `compact_row(cx)`; `frame_panel` and `retained_panel` →
  `panel_surface(cx).v_flex()` (their `p_4`, gaps, and layout modifiers kept).
- `pages/settings/shortcuts.rs` (1): `preset_row` → `compact_row(cx)`.
- `pages/statistics.rs` (3): `coverage_panel` and `series_panel` (with its existing
  `relative`) → `panel_surface(cx)`; `untracked_note` → `compact_panel(cx)`.
- `pages/watchlist.rs` (1): `hint_panel` → `panel_surface(cx)`.

All IDs, roles, aria labels, `test_support` markers, children, gaps, padding, widths,
and event handlers are unchanged. Every site keeps its original root display/flex
direction: `panel_surface` supplies no flex direction, compact sites use the matching
`compact_panel`/`compact_row`, and variable-padding sites add the prior
`v_flex()`/`h_flex()` explicitly.

## What stayed separate

- `controls::panel` (panel radius + 24px padding) and `controls::popover_panel`
  (popover surface + shadow) are unchanged.
- Conditional/semantic border surfaces: `settings/shortcuts.rs` `action_row`
  (`border_color(if capturing …)`), `capture_banner` (primary border), and
  `watchlist.rs` `tab_button` (conditional primary-alpha background) were not treated
  as exact surface matches.
- Different backgrounds: `search.rs` `source_row` and `collections.rs` `collection_card`
  use `bg(background)`; `details/hero.rs` `back_control` uses `.background.alpha(0.55)`
  with `.border.alpha(0.55)`.
- Different radius or padding: `player_panels.rs` `temporary_error_panel`
  (`RADIUS_PANEL_REMS`, `p_6`), `tv_shows/local.rs` `local_series_section`
  (`RADIUS_PANEL_REMS`, `p(rems(1.25))`), and `settings/section.rs` `frame_pill`
  (`rounded_md`).
- Other chains: `library/highlights.rs` nested artwork (`rounded_lg` + `bg(secondary)`
  without border), `details_episodes.rs` episode tiles/rows (no bordered secondary
  surface), and `player_panels.rs` `up_next_card` (bottom border only) stayed separate.
- The stale `history.rs` audit lead was re-checked: current `history.rs` contains no
  `rounded_lg` surface chain; the page gets `stat_panel` through `page_chrome`.

## Verification commands and results

All commands ran in `/tmp/opencode/stage3-panels-worktree` against `cff8d89` + this diff,
using the shared build target dir and `INSTA_UPDATE=no` for tests.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; no output |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings |
| `cargo build -p vistora --locked` | exit 0; built screenshot binary (37.15s) |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked components::controls::tests` | 1 passed, 0 failed; 1983 filtered out |
| same for `components::page_chrome::tests` | 2 passed, 0 failed; 1982 filtered out |
| same for `pages::settings::` | 17 passed, 0 failed; 1967 filtered out |
| same for `pages::downloads::` | 12 passed, 0 failed; 1972 filtered out |
| same for `pages::library::` | 7 passed, 0 failed; 1977 filtered out |
| same for `pages::statistics::` | 2 passed, 0 failed; 1982 filtered out |
| same for `pages::history::` | 11 passed, 0 failed; 1973 filtered out |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked settings::` | 16 passed, 0 failed; 90 filtered out; 57.18s |
| same for `downloads::` | 5 passed, 0 failed; 101 filtered out; 14.04s |
| same for `library::` | 31 passed, 0 failed; 75 filtered out; 103.85s |
| same for `shell::` | 14 passed, 0 failed; 92 filtered out; 23.03s |
| same for `search::` | 22 passed, 0 failed; 84 filtered out; 49.32s |
| `git diff --check -- <18 touched files>` | exit 0; no output |

Targeted unit total: 52 passed, 0 failed. Targeted e2e total: 88 passed, 0 failed.

Comment-review rerun after deleting the 19 doc-comment lines in `search.rs`:
- `cargo fmt --all -- --check`: exit 0.
- `rustfmt --edition 2024 --check crates/vistora/src/pages/search.rs`: exit 0.
- `git diff --check -- crates/vistora/src/pages/search.rs`: exit 0.

## Real-window screenshots

Harness: existing isolated Xvfb pattern from `/tmp/opencode/reusability-baseline/harness.py`
on display `:124` at 1440x960x24, same synthetic seed as baseline
(`/tmp/opencode/ui-round2/item6/scripts/seed.py` + baseline harness extras). Binary:
`/tmp/opencode/stage3-panels-bin/vistora` built from the isolated worktree. Captures and
scripts are in `/tmp/opencode/stage3-panels-capture/`; screenshots in
`/tmp/opencode/stage3-panels-capture/screenshots/`. Narrow captures are the real window
resized to 390x844.

### Baseline comparisons

| Surface | Size | Result |
| --- | --- | --- |
| Home | 1440x960 | byte-identical to baseline `01-home-1440.png` (sanity) |
| Downloads | 390x844 | byte-identical to baseline `02b-downloads-390.png` |
| Downloads | 1440x960 | layout/content matches baseline `02-downloads-1440.png`; 3712 differing pixels confined to an 88x44 box at (610,11) for the Downloads nav hover state after pointer alignment (`downloads-1440-aligned.png`) |
| Settings General | 1440x960 | byte-identical to baseline `04-settings-general-1440.png` |
| Settings General | 390x844 | byte-identical to baseline `04b-settings-general-390.png` |
| Settings Network & Safety | 1440x960 | byte-identical to baseline `08-no-vpn-network-safety-1440.png` |
| Settings Profiles | 1440x960 | 1 differing pixel at (1378,439) vs baseline `05-settings-profiles-1440.png`; content/layout matches |
| Settings Profiles | 390x844 | 1 differing pixel at (245,639) vs baseline `05b-settings-profiles-390.png`; content/layout matches |
| History | 1440x960 | byte-identical to baseline `03-history-1440.png` (covers `stat_panel`) |
| History | 390x844 | byte-identical to baseline `03b-history-390.png` |

### Additional real-window captures (no baseline image for these states)

- `settings-playback-1440/390.png`: `retained_panel`, `cycle_row`, `edit_row`.
- `settings-subtitles-1440/390.png`: `retained_panel`, `subtitle_delay_row`.
- `settings-shortcuts-1440/390.png`: `retained_panel`, `preset_row`.
- `settings-network-390.png`: narrow Network & Safety row including allow-without-VPN
  (limits are visible in the 1440 capture).
- `library-1440/390.png`, `library-scrolled-1440/390.png`, `library-top-1440.png`:
  highlight cards (`compact_panel`), library sources panel (`panel_surface`), stat cards,
  and library grid.
- `statistics-1440/390.png`: coverage panel, stat cards, breakdown panels, series panel.
- `statistics-untracked-1440/390.png`: untracked-only history state showing
  `untracked_note` (`compact_panel`).
- `continue-watching-1440/390.png`: history featured panel + portrait artwork.
- `watchlist-1440/390.png`, `watchlist-scrolled-1440.png`: seeded one-item watchlist
  showing `hint_panel` (`panel_surface`).

OCR confirmed each capture rendered the expected page and components before comparison.

### UNTESTED in real-window screenshots

- Downloads share/export/remove dialogs and share-row rendering: not opened in the
  real-window harness; covered by `downloads::` e2e (5 passed).
- Library `local_series_section` and `duplicate_group_section`: baseline seed has no
  multi-episode local series or duplicate groups; compile + library tests passed, but
  these render paths were not captured.
- Settings rename/delete/PIN panels and PIN gate card: not opened in the real-window
  harness; `profile_panel_shell` was captured via the Create profile panel, and
  `settings::` e2e passed (16 tests).
- Search idle panels (`render_recents`, `render_sources`, `idle_body`): Search idle page
  was not entered in the real-window harness; `search::` e2e passed (22 tests).
- Settings Storage/Diagnostics tabs were not separately captured (same
  `retained_panel`/`row` helpers as captured Playback/Subtitles/Shortcuts).
- Baseline has no screenshots for Library, Statistics, Watchlist, Continue watching, or
  Settings Playback/Subtitles/Shortcuts, so those were inspected only by OCR/content
  check, not pixel-compared.
- Full `vistora` lib suite (targeted filters only), full e2e suite (88 of 106 filtered
  tests), player/fallback/embedded suites, `native-player` feature combinations,
  macOS/Windows, 820px width, and non-100% text scale were not run.
- Native Wayland/window-manager chrome was not tested; screenshots use Xvfb with no WM.
