# Stage 8 #24: consistent responsive page padding

## Goal and scope

- Goal: replace the eight fixed `p_6` / `PAGE_PADDING_FIXED_REMS` page frames with responsive `theme::page_padding_rems(viewport_width)` horizontal padding, preserving each page's existing vertical top/bottom/gap conventions and explicit bottom padding, then compute fixed-area grid columns from the actual responsive padding at the current rem size.
- Base commit: `ec1debc` (`fix(vistora): avoid test-waker drops on download worker`).
- Date: 2026-12-31.
- Scope (modified): `crates/vistora/src/app/tests/shell.rs`, `crates/vistora/src/app_render.rs`, `crates/vistora/src/app_render/page_shell.rs`, `crates/vistora/src/app_render/page_views.rs`, `crates/vistora/src/pages/collection.rs`, `pages/downloads.rs`, `pages/history.rs`, `pages/library.rs`, `pages/search.rs`, `pages/settings.rs`, `pages/statistics.rs`, `pages/watchlist.rs`, `pages/downloads/tests.rs`, `pages/history/tests.rs`, and `theme.rs`. No commit or push.
- Not modified: radius/pill/popover styling, Explore's fluid grid formula, Home hero, Details and Player page padding, and non-page-frame `p_6` surfaces (`pages/settings/pin.rs`, `pages/history/featured.rs`, `pages/player_panels.rs`).

## Changes

- **Responsive page frames.** The eight pages now use `.px(rems(page_padding_rems(viewport_width)))` instead of `.p(rems(PAGE_PADDING_FIXED_REMS))`. Vertical conventions are unchanged: `pt(rems(1.5))` on all eight; `pb(rems(1.5))` on collection/library/search/settings/statistics/watchlist; downloads/history keep explicit `pb(rems(4.0))`. Gaps stay `gap_4` except downloads `gap_3`. Existing `w_full`/`min_w_0`/ids/roles/labels/selectors are untouched.
- **Viewport threading.** `VistoraView::render_page` already has `window.viewport_size().width`; it passes `viewport_width` through `app_render/page_views.rs` and `page_shell.rs` into each page input struct (`CollectionRenderInputs`, `DownloadsRenderInputs`, `HistoryRenderInputs`, `LibraryRenderInputs`, `SearchRenderInputs`, `SettingsRenderInputs`, `WatchlistRenderInputs`, and `statistics::render`). A small `PageGrid { viewport_width, columns }` groups the two grid values so page builder arities stay within the size budget. No global state.
- **Grid columns use actual padding.** `page_shell.rs` computes one `page_padding_rems = theme::page_padding_rems(viewport_width_px)` and uses it with `window.rem_size()` for full-poster grids (Library/Watchlist/Downloads), Search's compact-poster grid, and TV Shows (full at >=760px, compact below). `theme::PAGE_PADDING_FIXED_REMS` had no remaining callers and was removed with its `p_6` equivalence test; responsive breakpoint assertions were extended.
- **100% column outputs with responsive padding:**

| Grid | Padding used | Card width | 100% outputs |
| --- | --- | --- | --- |
| Library / Watchlist / Downloads | responsive `page_padding_rems` | full poster 11.875rem | 1440→6, 1280→5 (was 6), 1100→4, 820→3, 626→3, 600→2, 390→1, 200→1, 2400→8 |
| Search single group | responsive `page_padding_rems` | compact 8.75rem | 1440→8, 1280→7 (was 8), 820→5, 390→2 |
| TV Shows | responsive `page_padding_rems` | full >=760px, compact <760px | 1440→6, 1280→5, 820→3, 390→2 (unchanged) |

- **150% zoom (24px rem) geometry test** checks 390/626/820/1280/1440 for full, Search compact, and TV grids: every row fits its actual content width and the next card exceeds it when below the 8-column cap (full 1/1/2/3/4, Search 1/2/3/4/5, TV 1/2/2/3/4).
- **Tests added/updated.** `theme.rs`: responsive padding boundary assertions at 759.9/760/1099/1100 and px values at 390/820/1280. `app/tests/shell.rs`: responsive full-poster/Search boundary grids and the base/150% fit geometry test. `pages/history/tests.rs`: rendered `history-section-tracked` left/right insets at 1440/820/390. `pages/downloads/tests.rs`: rendered `downloads-toolbar` left/right insets at 1440/820/390.

## Changed files and net lines

Worktree `git diff --numstat` against `ec1debc`:

| File | Added | Removed | Net |
| --- | ---: | ---: | ---: |
| `crates/vistora/src/app/tests/shell.rs` | 24 | 20 | +4 |
| `crates/vistora/src/app_render.rs` | 6 | 0 | +6 |
| `crates/vistora/src/app_render/page_shell.rs` | 37 | 21 | +16 |
| `crates/vistora/src/app_render/page_views.rs` | 47 | 12 | +35 |
| `crates/vistora/src/pages/collection.rs` | 8 | 2 | +6 |
| `crates/vistora/src/pages/downloads.rs` | 5 | 2 | +3 |
| `crates/vistora/src/pages/downloads/tests.rs` | 28 | 1 | +27 |
| `crates/vistora/src/pages/history.rs` | 5 | 2 | +3 |
| `crates/vistora/src/pages/history/tests.rs` | 35 | 1 | +34 |
| `crates/vistora/src/pages/library.rs` | 8 | 2 | +6 |
| `crates/vistora/src/pages/search.rs` | 8 | 2 | +6 |
| `crates/vistora/src/pages/settings.rs` | 6 | 2 | +4 |
| `crates/vistora/src/pages/statistics.rs` | 13 | 3 | +10 |
| `crates/vistora/src/pages/watchlist.rs` | 8 | 2 | +6 |
| `crates/vistora/src/theme.rs` | 7 | 32 | -25 |
| **Total** | **245** | **104** | **+141** |

Production files: +158 / -82 (net +76). Test files: +87 / -22 (net +65). This evidence file is new and not counted.

## Verification commands and results

Commands ran in the main worktree `/home/playground/Projects/playr` against final code unless noted.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; clean |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked pages::collection:: -- --test-threads=4` | exit 0; 1 passed |
| same `pages::downloads::` | exit 0; 17 passed |
| same `pages::history::` | exit 0; 12 passed |
| same `pages::library::` | exit 0; 7 passed |
| same `pages::settings::` | exit 0; 17 passed |
| same `pages::statistics::` | exit 0; 2 passed |
| same `pages::tv_shows::` | exit 0; 6 passed |
| same `app::tests::shell::` | exit 0; 17 passed |
| same `theme::tests::` | exit 0; 7 passed |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- --test-threads=4` | exit 0; 106 passed, 0 failed, 0 filtered out (278.07s) |
| `python3 scripts/check_architecture.py` | `architecture: OK`; 769 file(s), 0 violation(s) |
| `python3 scripts/size-budget.py` | `size-budget: OK`; baseline 0 file(s)/3 function(s); measured 875 file(s), 6386 function(s) |
| `git diff --check` | exit 0; clean |

The focused eight-test padding/grid subset also passed directly: `grid_columns_budget_responsive_page_content_width`, `search_compact_grid_fills_responsive_page_content_width`, `grid_columns_follow_tv_shows_padding_and_compact_width`, `poster_grid_fits_responsive_content_at_base_and_zoom_150`, `downloads_page_uses_responsive_horizontal_padding`, `history_page_uses_responsive_horizontal_padding`, `responsive_padding_and_narrow_breakpoints_follow_design_scale`, and `page_content_width_and_bottom_padding_follow_the_padding_scale`.

## Real-window screenshots

- Harness: `/home/playground/Projects/playr/target/stage8-padding-capture/capture.py` on isolated Xvfb `:144` at `1500x1200x24` (no `:0` processes touched). Seed extends the Stage 0 fixture with 8 watchlist items, 6 extra `Signal Lost` episodes, 8 unique `Qxzvbn Film` local movies for a single-group Search result list, one seeded collection (`Weekend Picks`, 4 local library members), and the 3 seeded downloads. Same seed, navigation, scroll reset, and capture actions for both runs. Window captures at 1440x960, 820x1035, and 390x844 for all eight pages: 24 PNGs per run, no PNG added to the repository.
- Binaries (debug, isolated base/after worktrees at `/tmp/opencode/stage8-padding-base` and `/tmp/opencode/stage8-padding-worktree`, shared target `/home/playground/Projects/playr-target-stage8-padding`):
  - before (base `ec1debc`): `target/stage8-padding-capture/vistora-before`, SHA-256 `86300afed7f19e37963d97bd77244cb7a899a8f28621f0ec6db0ec64d2172d99`
  - after (final change): `target/stage8-padding-capture/vistora-after-final`, SHA-256 `7aa14b97401f5a7a571dab66f8c4703d1982d8d1da1510307eb437bf797a5129`
- Captures: `target/stage8-padding-capture/shots-before/` and `shots-after/`. Comparison log: `target/stage8-padding-capture/compare.tsv`.
- Observations:
  - **All eight pages:** horizontal content inset changes 24px→56px at 1440, 24px→32px at 820, and 24px→16px at 390. Top-of-page content y stays aligned (diff starts at the heading row around y=97, not at the top padding), and gaps plus explicit bottom padding (`4rem` on downloads/history, `1.5rem` on the other six) are unchanged. No clipping or overflow at any captured width.
  - **Column counts at captured widths are unchanged:** full-poster grids render 6/3/1 columns at 1440/820/390, Search's single group renders 8/5/2, and TV Shows was not changed; captures show the padding shift without column reflow. Expected column changes from the responsive-padding grid math occur at 1280px: full-poster grids 6→5 and Search compact 8→7 (also at the 1100px padding breakpoint full 4 vs 5 at 1099; see unit table above). TV Shows keeps its existing columns.
  - **Per page:** collection, library, downloads, history, settings, statistics, and watchlist all shift their first column/panels/headers from x=24 to x=56 at 1440, x=24 to x=32 at 820, and x=24 to x=16 at 390; search shifts the same way while keeping all 8 compact cards on one 1440 row and 2 on 390. Downloads and history keep their deeper 4rem bottom padding.

## UNTESTED

- Real-window screenshots at 125%/150% text scale were not captured; 150% rem behavior is covered by the deterministic grid/padding geometry tests at 390/626/820/1280/1440 for full, Search compact, and TV grids.
- 1280px screenshots were not captured separately (1280 behavior is covered by the unit grid outputs and the 150% geometry test).
- Native Wayland/native-player feature combinations, other themes, and macOS/Windows were not run.
- Full `vistora` `--lib` suite and `crates/playr` tests were not run; focused page/theme/shell lib modules and the full `vistora_e2e` suite (106 tests) were run.
- Continue Watching was not captured separately; it uses the same `pages/history.rs` render path as History, and no pages/Home/Explore/TV shows/Details/Player padding was changed.
