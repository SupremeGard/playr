# Stage 8 #22: grid pitch correction

## Goal and scope

- Goal: correct stale `GRID_CARD_PITCH_PX` and poster grid column math so fixed-column poster grids fill their actual content width at default and text zoom; share the fixed page-frame padding token; keep Explore's fluid policy and other card/rail policies unchanged.
- Base commit: `8f845bd` (`refactor(vistora): share no-VPN policy predicates`).
- Date: 2026-12-31.
- Scope (modified): `crates/vistora/src/app_helpers.rs`, `crates/vistora/src/app_helpers/player_wiring.rs`, `crates/vistora/src/app_render/page_shell.rs`, `crates/vistora/src/app/tests/shell.rs`, `crates/vistora/src/pages/explore/tests.rs`, `crates/vistora/src/theme.rs`, and the fixed page-frame roots `pages/collection.rs`, `pages/downloads.rs`, `pages/history.rs`, `pages/library.rs`, `pages/search.rs`, `pages/settings.rs`, `pages/statistics.rs`, `pages/watchlist.rs`. No commit or push.
- Not modified: `pages/explore.rs`, `pages/explore_filters.rs`, page render wrappers, Explore's fluid formula, and non-page-frame `p_6` surfaces (`pages/history/featured.rs` chrome, `pages/player_panels.rs`, `pages/settings/pin.rs` dialog).
- Verification used isolated detached worktree `/tmp/opencode/stage8-grid-worktree` and hard-linked target dir `/home/playground/Projects/playr-target-stage8-grid` because other agents had concurrent edits in `components/states.rs`, `components/topbar.rs`, `theme.rs`, `pages/player_*`, `pages/home_sections.rs`, and their tests.

## Root cause fixes

- **Stale full-poster pitch.** `GRID_CARD_PITCH_PX` was `258.`. The real full-poster pitch is `POSTER_WIDTH_REMS` (`11.875rem`) + `POSTER_GRID_GAP_REMS` (`0.75rem`, matching `gap_3` in `components/grid_row`) = `12.625rem` (202px at 16px rem).
- **Page padding mismatch.** `grid_columns` previously used responsive `page_content_width_px` for every page. Fixed `p_6` pages actually use `1.5rem` horizontal padding each side, while TV Shows uses `theme::page_padding_rems(viewport_width)` (1/2/3.5rem). `render_page` now computes columns per frame with the page's real padding.
- **Shared fixed-page padding token.** Added `theme::PAGE_PADDING_FIXED_REMS = 1.5` as the single source of truth. All eight fixed `p_6` page-frame roots now use `.p(rems(PAGE_PADDING_FIXED_REMS))`, and grid math uses the same token. A theme test asserts the token resolves to the same top/right/bottom/left padding as `.p_6()` at 100% and 150% text scale.
- **Fixed-px rem baking.** Removed `GRID_CARD_WIDTH_PX`, `GRID_CARD_GAP_PX`, `GRID_CARD_PITCH_PX`, and the `REM_BASE_PX` import from grid math. `grid_columns(viewport_width, rem_size, padding_rems, card_width_rems)` converts card width, gap, and padding with the window's actual `rem_size` (`window.rem_size()` in `render_page`), so 150% text scale (24px rem) scales cards, gaps, and page padding together.
- **Consumer card widths.** Fixed full-grid pages use `POSTER_WIDTH_REMS`; Search single-group uses `POSTER_WIDTH_COMPACT_REMS` (`8.75rem` = 140px at base) because `ready_results` renders `poster_card(...).compact()`; TV Shows uses full posters at ≥760px and compact posters below 760px. Search multi-group results stay on `poster_row_with_play` rails. Minimum column clamp is 1 so narrow/zoomed windows never force an overflowing column.
- **Exact fit math.** `grid_columns` checks `row_width = card_width + (n - 1) * (card_width + gap)` against actual content width; the rightmost card fits, capped at 8 columns, and the next card exceeds content width when below the cap.
- **Explore unchanged.** `movies_grid_columns` and `movies_card_width_rems` were not changed: 390→2, 820→4, 1280→6, 1440→7, minimum 170px card, maximum 10 columns, 0.875rem gap. Added Explore test proves the fluid row fills content width at 390/820/1280/1440 and another minimum card would exceed it.

## 100% column outputs and zoom

| Page / grid | Padding used | Card width used | 100% outputs |
| --- | --- | --- | --- |
| Library / Watchlist / Downloads | fixed `PAGE_PADDING_FIXED_REMS` = 1.5rem each side | full poster 11.875rem | 1440→6, 1280→6, 820→3, 626→2, 600→2, 390→1, 200→1, 2400→8 |
| Search single group | fixed `PAGE_PADDING_FIXED_REMS` = 1.5rem each side | compact 8.75rem | 390→2, 820→5, 1280→8, 1440→8 (cap) |
| TV Shows | responsive `page_padding_rems` | full poster ≥760px, compact <760px | 1440→6, 1280→5, 820→3, 390→2 |
| Explore Movies | untouched responsive formula | fluid card | 390→2, 820→4, 1280→6, 1440→7 |

At 150% text scale (24px rem), the geometry test checks 390/626/820/1280/1440 for fixed full, Search compact, and TV grids. Fixed full outputs are 1/1/2/4/4; Search compact outputs are 1/2/3/5/6; TV outputs are 1/2/2/3/4. Every row fits its actual content width; when below the 8-column cap the next card would exceed it.

Changes relative to the prior Stage 8 attempt: fixed pages at 1280 use 6 columns (was 5); fixed pages return 2 at 626-641 instead of 3; fixed full pages at 390 use 1 column instead of forced 2; Search now uses compact columns (390→2 preserved, 820 3→5, 1280 6→8, 1440 6→8) so 390 fits two compact cards and 1440 fills to the 8-column cap; page padding comes from one shared token; 150% zoom no longer overflows; TV Shows keeps 2 compact columns at 390/100%.

## Changed files and net lines

Worktree `git diff --numstat` against `8f845bd`:

| File | Added | Removed | Net |
| --- | ---: | ---: | ---: |
| `crates/vistora/src/app/tests/shell.rs` | 135 | 8 | +127 |
| `crates/vistora/src/app_helpers.rs` | 2 | 1 | +1 |
| `crates/vistora/src/app_helpers/player_wiring.rs` | 32 | 11 | +21 |
| `crates/vistora/src/app_render/page_shell.rs` | 36 | 6 | +30 |
| `crates/vistora/src/pages/collection.rs` | 3 | 2 | +1 |
| `crates/vistora/src/pages/downloads.rs` | 6 | 1 | +5 |
| `crates/vistora/src/pages/explore/tests.rs` | 29 | 0 | +29 |
| `crates/vistora/src/pages/history.rs` | 7 | 1 | +6 |
| `crates/vistora/src/pages/library.rs` | 3 | 2 | +1 |
| `crates/vistora/src/pages/search.rs` | 3 | 2 | +1 |
| `crates/vistora/src/pages/settings.rs` | 3 | 1 | +2 |
| `crates/vistora/src/pages/statistics.rs` | 3 | 2 | +1 |
| `crates/vistora/src/pages/watchlist.rs` | 3 | 2 | +1 |
| `crates/vistora/src/theme.rs` | 32 | 0 | +32 |
| **Total** | **297** | **39** | **+258** |

Production files: +133 / -31 (net +102; includes the theme token test block). Test files: +164 / -8 (net +156). Follow-up from the previous Stage 8 commit state: +90 / -13 (net +77). This evidence file is new and not counted.

## Verification commands and results

Commands ran in `/tmp/opencode/stage8-grid-worktree` with `CARGO_TARGET_DIR=/home/playground/Projects/playr-target-stage8-grid` unless noted.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; clean |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked grid -- --test-threads=4` | exit 0; 10 passed, 0 failed (includes `grid_columns_budgets_fixed_page_content_width`, `search_compact_grid_fills_fixed_page_content_width`, `grid_columns_follow_tv_shows_padding_and_compact_width`, `poster_grid_fits_content_at_base_and_zoom_150`, Explore grid tests, `components::grid_row::tests`, `player_episodes` and `history` grid tests) |
| same `--lib --locked app::tests::shell::` | exit 0; 17 passed, 0 failed |
| same `--lib --locked theme::tests::` | exit 0; 7 passed, 0 failed (includes `fixed_page_padding_matches_p6_at_base_and_zoom`) |
| same `--lib --locked pages::collection::` | exit 0; 1 passed |
| same `--lib --locked pages::downloads::` | exit 0; 16 passed |
| same `--lib --locked pages::history::` | exit 0; 11 passed |
| same `--lib --locked pages::library::` | exit 0; 7 passed |
| same `--lib --locked pages::settings::` | exit 0; 17 passed |
| same `--lib --locked pages::statistics::` | exit 0; 2 passed |
| same `--lib --locked pages::explore::` | exit 0; 4 passed |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- downloads:: --test-threads=4` | exit 0; 5 passed, 0 failed (12.24s) |
| same `-- settings:: --test-threads=4` | exit 0; 16 passed, 0 failed (53.38s) |
| same `-- shell:: --test-threads=4` | exit 0; 14 passed, 0 failed (21.76s) |
| same `-- library:: --test-threads=4` | exit 0; 31 passed, 0 failed (96.64s; includes TV shows responsive, watchlist, movies responsive) |
| same `-- search:: --test-threads=1` | exit 0; 22 passed, 0 failed (47.56s) |
| `python3 scripts/check_architecture.py` | `architecture: OK`; 769 files, 0 violations |
| `python3 scripts/size-budget.py` | `size-budget: OK`; baseline 0 files/3 functions; measured 875 files, 6375 functions |
| `git diff --check` | exit 0; clean |

Full `--lib` run note: both `--test-threads=4` and `--test-threads=1` aborted in the unrelated `app_downloads::tests::profile_switch_stops_unprotected_handles_and_isolates_opt_in` gpui test-scheduler isolation panic (`Detected activity on thread vistora-download-runtime`); that test passes in isolation, and every grid/page/theme module above plus the full relevant e2e modules pass.

## Real-window screenshots

- Harness: `target/stage8-grid-capture/capture.py` on isolated Xvfb `:143` at `1500x1200x24`, using the Stage 0 harness seed plus 6 extra `Signal Lost` episodes, 8 unique `Qxzvbn Film` local movies for a single-group Search query, 8 watchlist items, and 3 seeded downloads. Same harness/seed/scroll actions for both runs; screenshots captured by window id at 1440x960, 820x1035, and 390x844.
- Binaries (debug):
  - before (base HEAD, old `258px` pitch): `target/stage8-grid-capture/vistora-before`, SHA-256 `929455535e14b2aa8b339379a716488f49e926f3eaed5579b9431758c99bc9b9`
  - after (this change): `target/stage8-grid-capture/vistora-after`, SHA-256 `f54efd1cd7cbca0bdcceeb552f5d3e4478c28752b4e390e4f47e3919647cc15c`
- Captures: `target/stage8-grid-capture/shots-before/` and `shots-after/` (21 PNGs each; no PNGs added to the repository). Comparison log: `target/stage8-grid-capture/compare.tsv`.
- Visible changes:
  - **Search** (single Local group, 8 compact results): 1440 5→8 columns (cap; AE 53118.8), 820 2→5 columns (AE 102369), 390 2 columns unchanged (AE 0). The 1440 row is 1204px within 1392px content; the 390 row is 292px within 342px content.
  - **Library / Watchlist / Downloads**: 1440 and 820 unchanged from the previous Stage 8 layout (Library/Watchlist 6/3 columns; Downloads 820 3 in one row); 390 still single-column for Library/Watchlist and single-column Download chunks; fixed frames use the shared token instead of `.p_6()` with equivalent geometry.
  - **TV shows**: 1440 5→6, 820 2→3; 390 compact 2 unchanged (AE 0).
  - **Movies / Explore**: unchanged; 1440/390 AE 0, 820 AE 0 with 1% fuzz (sub-pixel render noise only).
  - **Home**: rails only; 390 AE 0; 1440/820 differ only in the rotating hero slide captured at different times.

## UNTESTED

- Real-window screenshots at 125%/150% text scale were not captured; the 150% rem behavior is covered by the deterministic geometry test at 390/626/820/1280/1440 for fixed, Search compact, and TV grids, and the padding token equivalence test at 100%/150%.
- Native Wayland/native-player feature combinations and other platforms.
- Full repository suite and full `vistora_e2e` suite were not run; relevant page lib modules and `downloads::`, `settings::`, `shell::`, `library::`, `search::` e2e modules were run. Full `--lib` was blocked by the unrelated download-runtime scheduler isolation panic noted above.
- Fixed `p_6` pages still use fixed `1.5rem` padding while TV Shows uses responsive padding; unifying page frames remains a separate Stage 8 item.
