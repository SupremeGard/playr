# Stage 5 items #22, #23, #24: shared geometry helpers and card dimensions

## Goal and scope

- Goal: extract shared page-content-width, grid-row, poster/episode-card dimension, and page-bottom-padding geometry without visible changes; keep grid pitch and episode skeleton behavior for Stage 8.
- Base commit: `d806175` (`refactor(vistora): type watchlist and filter controls`).
- Date: 2026-12-31.
- Scope: `crates/vistora/src/theme.rs`, `app_helpers/player_wiring.rs`, `pages/explore.rs`, `pages/explore_filters.rs`, `pages/explore/render.rs`, `pages/library/series.rs`, `pages/watchlist.rs`, `pages/search/ready.rs`, `pages/tv_shows/local.rs`, `pages/tv_shows/render.rs`, `pages/home/render.rs`, `components/poster_card/card.rs`, `components/poster_card.rs`, `components/episode_card.rs`, `components/states.rs`, a new private `components/grid_row.rs`, and related tests.
- No commit or push.
- Concurrent unrelated Stage 5 edits were present in the main tree (`theme.rs` overlay constants, `components/collections.rs` + `components/page_chrome.rs` cover image, player/video rows). This work was edited and verified in a detached worktree `/tmp/opencode/stage5-geometry-worktree` at `d806175` with only these files, using a separate hard-linked target dir `/home/playground/Projects/playr-target-stage5-geometry` to avoid shared-target races. The same edits were then applied to the main tree without overwriting other agents' hunks (theme.rs handled with context edits).

## Summary

- **#22 content width and grid rows.** Added `theme::page_content_width_px` (`(viewport - 2 * page_padding_rems(viewport) * 16).max(0)`) and `theme::page_content_width_rems` (px / `REM_BASE_PX`). Replaced the duplicated arithmetic in `grid_columns`, `movies_grid_columns`, `movies_card_width_rems`, and `filters_panel_width_rems`, preserving every existing floor/output (`0`, `170px`, `16rem`, `80px` card floor). `GRID_CARD_PITCH_PX` remains `258.` unchanged; locked column outputs in tests (existing 1280→4, 600→2, 200→2, 2400→8; added 390→2, 820→2, 1440→5, plus content-width equality/floor tests and existing explore/filter tests).
- **#22 shared grid row.** Added `components/grid_row.rs` `grid_row(children)` = `h_flex().items_start().gap_3().children(children)`. Migrated six identical gap_3 chunked rows: `library/series.rs` (2: singles and season rows), `watchlist.rs` (1), `search/ready.rs` (1 single-group grid), `tv_shows/local.rs` (2: poster grid and season rows, appending their existing `.w_full().min_w_0()` unchanged). Added a GPUI geometry test rendering the helper row beside the direct chain and comparing row/child bounds, top alignment, and 0.75rem gap.
- **#23 card dimensions.** `poster_card/card.rs` now exposes `POSTER_WIDTH_COMPACT_REMS` (`8.75`); `episode_card.rs` exposes `EPISODE_WIDTH_REMS` (`16.875`), `EPISODE_WIDTH_NARROW_REMS` (`13.5`), and `EPISODE_HEIGHT_FACTOR` (`9/16`). `components/states.rs` aliases its existing `SKELETON_POSTER_WIDE_REMS`, `SKELETON_POSTER_NARROW_REMS`, `EPISODE_CARD_WIDE_REMS`, and `EPISODE_CARD_NARROW_REMS` to those card-owned constants; `skeleton_row` uses `POSTER_HEIGHT_FACTOR` instead of literal `1.5`. Skeleton widths, counts, and shapes/aspects are unchanged (episode skeleton fix remains Stage 8). Tests pin exact values in `poster_card/tests.rs`, `episode_card.rs`, and `states.rs`.
- **#24 page bottom padding.** Added `theme::page_bottom_padding_rems(viewport_width)` returning `2.5` below the 760px narrow breakpoint and `4.0` otherwise; replaced the three repeated responsive ternaries in `pages/home/render.rs`, `pages/explore/render.rs`, and `pages/tv_shows/render.rs`. The helper takes viewport width, matching `page_padding_rems`/`page_content_width_px` and avoiding a new bool-parameter shared helper; outputs are identical at 390/759.9/760/1440.
- **Skipped `padded_page` seam.** The optional `v_flex().gap_4().p_6()`/gap_3 seam was not added: it saves no lines, adds imports to eight fixed pages, and Stage 8's responsive frame changes its signature anyway. Fixed `p_6` pages (`watchlist`, `search`, `library`, `collection`, `statistics`, `history`, `settings`, `downloads`) remain untouched, and downloads/history fixed bottom padding stays as-is.

## Changed files and lines

Worktree `git diff --numstat` plus the new file:

| File | Added | Removed | Net |
| --- | ---: | ---: | ---: |
| `crates/vistora/src/app/tests/shell.rs` | 3 | 0 | +3 |
| `crates/vistora/src/app_helpers/player_wiring.rs` | 2 | 3 | -1 |
| `crates/vistora/src/components/episode_card.rs` | 10 | 2 | +8 |
| `crates/vistora/src/components/mod.rs` | 1 | 0 | +1 |
| `crates/vistora/src/components/grid_row.rs` | 124 | 0 | +124 |
| `crates/vistora/src/components/poster_card.rs` | 1 | 1 | 0 |
| `crates/vistora/src/components/poster_card/card.rs` | 1 | 1 | 0 |
| `crates/vistora/src/components/poster_card/tests.rs` | 7 | 0 | +7 |
| `crates/vistora/src/components/states.rs` | 33 | 6 | +27 |
| `crates/vistora/src/pages/explore.rs` | 3 | 5 | -2 |
| `crates/vistora/src/pages/explore/render.rs` | 2 | 2 | 0 |
| `crates/vistora/src/pages/explore_filters.rs` | 2 | 3 | -1 |
| `crates/vistora/src/pages/home/render.rs` | 2 | 2 | 0 |
| `crates/vistora/src/pages/library/series.rs` | 20 | 25 | -5 |
| `crates/vistora/src/pages/search/ready.rs` | 7 | 9 | -2 |
| `crates/vistora/src/pages/tv_shows/local.rs` | 30 | 35 | -5 |
| `crates/vistora/src/pages/tv_shows/render.rs` | 2 | 2 | 0 |
| `crates/vistora/src/pages/watchlist.rs` | 13 | 17 | -4 |
| `crates/vistora/src/theme.rs` | 41 | 0 | +41 |
| **Total** | **304** | **113** | **+191** |

Production source: `+122 / -112` (net `+10`; includes new `grid_row.rs` helper lines and imports/const aliases). Tests: `+182 / -1` (net `+181`; includes the new `grid_row` geometry test). This evidence file is new and not counted.

## What stayed separate and why

- **Explore fluid grid** (`pages/explore/local.rs`): keeps its own `0.875rem` gap, explicit `with_width_rems(card_width)` cards, 170px minimum, max 10 columns, and row gap `1.25rem`; not a `grid_row` site.
- **Downloads wrap grid** (`pages/downloads.rs`): keeps `.w_full().min_w_0().flex_wrap().items_start().gap_3()` because wrap behavior is different; also keeps its fixed `gap_3().p_6().pb(rems(4.0)).min_w_0()` frame.
- **Rails / collection / search multi-group rows**: rails use horizontal scroll and `RAIL_SECTION_GAP_REMS` (`0.875rem`); search multi-group results use `poster_row_with_play`; collection/stat/history rows keep their own layout.
- **Fixed `p_6` page frames**: unchanged per Stage 8 gate; no responsive padding unification. Scoped files left with no diff for this reason or because no identical pattern applied: `pages/explore/local.rs`, `pages/downloads.rs`, `pages/collection.rs`, `pages/statistics.rs`, `pages/history.rs`, `pages/settings.rs`, `pages/library.rs`, `pages/search.rs`.
- **Card shape ownership outside scope**: `pages/tv_shows/rails.rs` custom skeleton still uses its own `width_rems * 1.5` literal and `pages/details_episodes.rs` keeps its own thumbnail dimensions; neither file is in this task's allowed scope. `skeleton_dims`/episode loading branches still use poster width/count portrait skeletons (Stage 8 visible fix).
- **Unchanged existing helpers**: `controls::panel`/`panel_surface`/`compact_panel`/`compact_row`, `states::state_region`, `poster_row::rail`, `theme::page_padding_rems`, `theme::is_narrow`, and existing layout tests were reused untouched.

## Verification commands and results

All commands ran in `/tmp/opencode/stage5-geometry-worktree` with `CARGO_TARGET_DIR=/home/playground/Projects/playr-target-stage5-geometry` unless noted.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; no output |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings (1m46s) |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked -- --test-threads=4` | 2010 passed, 0 failed, 1 ignored; 110.86s. Includes new `components::grid_row::tests`, `theme::tests::page_content_width_and_bottom_padding_follow_the_padding_scale`, `components::states::tests::card_dimensions_share_poster_and_episode_geometry_sources`, card dimension tests, `app::tests::shell::grid_columns_budgets_content_width`, and existing explore/filter tests. |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked` (default threads) | 1851 passed, 159 failed, 1 ignored; failures were parallel contention under concurrent agents; every spot-rerun passed and the `--test-threads=4` run above passed all 2010. |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- downloads::` | 5 passed, 0 failed; 18.54s |
| same for `settings::` | 16 passed, 0 failed; 65.00s |
| same for `shell::` | 14 passed, 0 failed; 26.85s |
| same for `search::` | 22 passed, 0 failed; 58.70s |
| same for `library::` | 31 passed, 0 failed; 114.80s (first combined run had one `seeded_movies_flow` label flake; isolated rerun and module rerun passed) |
| `cargo build -p vistora --locked` | exit 0; 33.27s (binary used for screenshot comparison) |
| `python3 scripts/check_architecture.py` | `architecture: OK`; 769 files checked, 0 violations |
| `python3 scripts/size-budget.py` | `size-budget: OK`; baseline 0 files/3 functions; measured 875 files, 6362 functions |
| `git diff --check` | exit 0; no output |

## Screenshot comparison

- Harness: `/home/playground/Projects/playr/target/stage5-geometry/capture.py` adapted from the reusability baseline harness (`/tmp/opencode/reusability-baseline/harness.py`) on isolated `Xvfb :142` at 1440x960x24, synthetic seed from `item6` plus a 4-item seed watchlist. Both runs used the same absolute capture root `/home/playground/Projects/playr/target/stage5-geometry/root-capture` (so library folder-path text is identical); `harness.start()` reseeds per run.
- Binaries (debug build):
  - before: `/home/playground/Projects/playr/target/stage5-geometry/vistora-before`, SHA-256 `482d6b1056e5c9ffe33f383ea20e85e717c776792d0823a899fa432daa39245d`
  - after: `/home/playground/Projects/playr/target/stage5-geometry/vistora-after`, SHA-256 `f4e33516464ef945986a1b16333301a395f8c0bcb8461b4a0094cd24b1ace4dc`
- Captures: `/home/playground/Projects/playr/target/stage5-geometry/shots-before/` and `shots-after/` (20 images each; no PNGs added to the repository). OCR confirmed page identity (Home, Movies, TV shows, Watchlist with 4 saved titles, Downloads, Local library, Watch history, Statistics, Settings General, Search results).
- `compare -metric AE` and SHA-256 comparison of all 20 pairs (`compare.tsv`): every pair has `AE 0` and identical SHA-256. Covered 1440x960 and 390x844 for `home`, `movies`, `tvshows`, `watchlist`, `downloads`, `library`, `history`, `statistics`, `settings-general`, `search`.

## UNTESTED

- 820px tablet width and non-100% text-scale screenshots were not captured; only 1440x960 and 390x844 at default scale.
- Collection, Continue watching, player, PIN gate, downloads dialogs/empty states, TV shows loading/empty remote states, Explore loading/empty/filtered states, and Library duplicate panels were not screenshot-captured in this pass; automated coverage is in the lib/e2e runs above.
- `pages/tv_shows/rails.rs` custom skeleton and `pages/details_episodes.rs` dimensions were not modified (out of scope; still use local literals).
- Native Wayland/native-player feature combinations, macOS/Windows runners, and GitHub Actions were not run.
- Concurrent Stage 5 edits outside this worktree (cover image, overlay constants, video rows) were not part of the isolated verification; the main tree combines them.
