# Stage 4 item #27 subset: WatchlistTab, FilterToggle, state region

## Goal and scope

- Goal: reduce repeated UI definitions in the watchlist, explore filters, and state wrappers without visible or behaviour changes.
- Base commit: `f7d97a6` (`refactor(vistora): share settings rows and download dialogs`).
- Date: 2026-12-31.
- Scope: `state/watchlist_state.rs`, `pages/watchlist.rs`, `pages/explore/**`, `pages/explore_filters/**`, `components/states.rs`, and related tests.
- No commit or push.
- Concurrent unrelated Stage 4 edits were present in the main working tree (navigation/profile/settings and downloads work). Verification ran in an isolated detached worktree at `/tmp/opencode/stage4-misc-worktree` with only this task's 12 files applied; the same files were copied back to the main tree and matched by SHA-256. An initial `cargo fmt --all` ran on the shared tree before isolation; all later formatting was limited to the 12 scoped files.

## Summary

- Added `WatchlistTab::ALL`, `label()` and `id()` in `state/watchlist_state.rs`; `pages/watchlist.rs` now iterates `WatchlistTab::ALL` for the three tab buttons. IDs (`watchlist-tab-all`, `watchlist-tab-movies`, `watchlist-tab-recent`), labels (`All titles`, `Movies`, `Recently added`), order, selection styling and click handler are unchanged.
- Replaced the string-match `toggle_spec` fallback in `pages/explore_filters/groups.rs` with a typed `FilterToggle` enum (`MissingMetadata`, `MissingArtwork`, `LocalOnly`, `AvailableOnly`) with `ALL`, `id()`, `label()`, `is_on()` and `toggle()`. `availability_group` iterates the enum; toggle chip IDs/labels and pairing layout are unchanged. Source/kind chip loops and `components/filter_bar.rs` were left exact and untouched.
- Promoted the exact explore `keyed_state` wrapper to `components::states::state_region` and migrated the explore local/remote call sites (3 + 5). The wrapper keeps the exact chain: id, role, aria label, `test_support`, `w_full`, `min_w_0`, child. Home, TV and downloads wrappers were checked and kept separate because none matches that chain (see below); downloads is also outside this kickoff's scope.
- Stat card rows stay direct. The reviewed `stat_row` helper was removed because it added production lines and forced `.into_any_element()` conversions in its two callers; `pages/statistics.rs` and `pages/library/highlights.rs` keep their original `h_flex().items_stretch().gap_4()` chains. `history.rs::stat_cards_row` keeps its wrap/min-width geometry. `components/page_chrome.rs` is unchanged.
- Screenshots: 14 before/after pairs across Movies, Movies filters popover, Movies Trending keyed state, Watchlist tabs, Library stat row, History stat row and Statistics stat row matched pixel-for-pixel (`AE=0`, identical SHA-256).

## Changed files and lines

| File | Production lines | Test lines | Change |
| --- | ---: | ---: | --- |
| `crates/vistora/src/state/watchlist_state.rs` | `+22 / -0` (net `+22`) | `0` | Added `WatchlistTab::ALL`, `label()`, `id()`. |
| `crates/vistora/src/pages/watchlist.rs` | `+15 / -41` (net `-26`) | `0` | Iterates `WatchlistTab::ALL`; removed hand-written ids/labels. |
| `crates/vistora/src/pages/explore_filters/groups.rs` | `+59 / -36` (net `+23`) | `0` | Added typed `FilterToggle`; `availability_group` iterates `ALL`. |
| `crates/vistora/src/components/states.rs` | `+21 / -1` (net `+20`) | `+10 / -0` | Added `state_region`; construction test call. |
| `crates/vistora/src/pages/explore/header.rs` | `+0 / -17` (net `-17`) | `0` | Removed local `keyed_state`. |
| `crates/vistora/src/pages/explore/local.rs` | `+6 / -5` (net `+1`) | `0` | Calls `states::state_region`. |
| `crates/vistora/src/pages/explore/remote.rs` | `+6 / -7` (net `-1`) | `0` | Calls `states::state_region`. |
| `crates/vistora/src/pages/explore_filters/tests.rs` | `0` | `+55 / -0` | `FilterToggle` id/label/field mapping test. |
| `crates/vistora/src/state/watchlist_state/tests.rs` | `0` | `+27 / -0` | `WatchlistTab` ALL/label/id/default test. |
| **Total** | **`+129 / -107` (net `+22`)** | **`+92 / -0` (net `+92`)** | |

`docs/maintainability/evidence/reusability/stage4-misc.md` is new and not counted.

Production net lines rise by 22: WatchlistTab saves 4 net lines, state_region adds 3 net lines, and the typed FilterToggle enum plus lookup methods adds 23 net lines while removing the untyped fallback. `components/page_chrome.rs`, `pages/statistics.rs` and `pages/library/highlights.rs` have no diff.

## What stayed separate and why

- **Stat card rows**: `history.rs::stat_cards_row` uses `h_flex().w_full().min_w_0().flex_wrap().items_stretch().gap_4()` plus a per-card `stat_cell` (`v_flex().flex_1().min_w(rems(12.))`), while statistics and highlights use bare `h_flex().items_stretch().gap_4()`. A shared `stat_row` wrapper was tried and removed in review: because `stat_card` takes `&mut App`, it forced `.into_any_element()` conversions and added net production lines, so all three pages keep their direct chains and `components/page_chrome.rs` is untouched.
- **Home state wrappers**: `home_sections.rs` (`home-empty-nothing-played`, `home-empty-nothing-to-continue`, `home-empty-no-local-movies`, `poster_skeleton_row`) have `.id().role(Role::Status).aria_label().test_support().child(...)` but no `.w_full().min_w_0()`; adding them could change layout, so they stay separate.
- **TV state wrappers**: `tv_shows/local.rs` (`tv-shows-local-loading`, `tv-shows-local-empty`) and `tv_shows/rails.rs` (`tv-shows-skeleton-recent-episodes`) also lack `.w_full().min_w_0()`; `skeleton_section` additionally owns its own gap/heading/skeleton children. Kept separate.
- **Downloads state wrapper**: `downloads.rs::empty_downloads` is `v_flex().id("downloads-empty").test_support().child(...)` with no role, aria label, `w_full` or `min_w_0`; it also belongs to another scope and was not edited.
- **Source and kind filters**: `ExploreSource` and `KindFilter` chip loops in `explore_filters/primary.rs` and `groups.rs` are unchanged; only the four availability toggles got the typed enum. `components/filter_bar.rs` is unchanged, including its historical prefix IDs.
- **Filter render surfaces**: `filter_bar` buttons and `explore_filters` popover chips keep their separate styling/layout.
- **`accessors.rs::watchlist_tab_name`**: still maps the three variants to the same labels; `accessors.rs` was outside the allowed scope, so it was not redirected to `WatchlistTab::label()`.

## Commands and results

Verification ran in `/tmp/opencode/stage4-misc-worktree` with `CARGO_TARGET_DIR=/home/playground/Projects/playr/target`.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; no output |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings (18.88s) |
| `INSTA_UPDATE=no xvfb-run -a env CARGO_TARGET_DIR=/home/playground/Projects/playr/target cargo test -p vistora --features vistora-tests --lib --locked -- pages::statistics pages::library::highlights pages::explore pages::watchlist state::watchlist_state components::states pages::explore_filters` | 25 passed, 0 failed, 1971 filtered out; 0.01s |
| `INSTA_UPDATE=no xvfb-run -a env CARGO_TARGET_DIR=/home/playground/Projects/playr/target cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- library:: shell:: search::` | 64 passed, 0 failed, 42 filtered out; 169.63s (one combined run; `shell::search` overlaps `search::`) |
| `python3 scripts/check_architecture.py` | `architecture: OK`, 766 files checked, 0 violations |
| `python3 scripts/size-budget.py` | `size-budget: OK`, measured 872 files/6352 functions, budgets met |
| `git diff --check` | exit 0; no output |

The e2e run covers `library::` (home, movies/explore, movies/filters, empty/remote states, tv shows/details, watchlist, back navigation/history) plus `shell::` and `search::`. An earlier separate search run hit transient `Disk quota exceeded` in the harness seed while other agents were writing `/tmp`; the rerun passed and the final combined run above passed all 64 tests.

## Real-window screenshots

Harness: `/tmp/opencode/stage4-misc-capture/capture.py` on isolated `Xvfb :127` at 1440x960x24 with the baseline harness seed (synthetic library, history, downloads, profile; no private data). Before binary was built from clean `HEAD` worktree `/tmp/opencode/stage4-misc-base`; after binary from the changed worktree `/tmp/opencode/stage4-misc-worktree`. Binaries were saved under `/home/playground/Projects/playr/target/stage4-misc/`:
- `vistora-before`: SHA-256 `21e9f3088277e2fffa0cc81b969becf279a2996d7d88e2fee059a8f72a8ded9c`
- `vistora-after`: SHA-256 `923d6e59333f9254880b08872c35c9dd36ed66c79d4b6e370dde20a4f0361032`

Captures live under `/tmp/opencode/stage4-misc-capture/{before,after}/`; no PNGs were added to the repository. Pointer parked outside content before each shot; narrow captures are the same window resized to 390x844. OCR confirmed page identity (Movies, Watchlist tabs, Library sources/stat row, History, Statistics, TMDB no-key state, filters popover). `movies-filters-1440.png` shows the "Show only" Missing metadata/Missing artwork/Local only/Available only chips; `library-scrolled-1440.png` shows the three library summary stat cards; `movies-trending-1440/390.png` shows the `explore-remote-no-key` state region.

| Capture | Size | AE | SHA-256 match |
| --- | --- | ---: | --- |
| `movies-1440.png` | 1440x960 | 0 | yes |
| `movies-390.png` | 390x844 | 0 | yes |
| `movies-filters-1440.png` | 1440x960 | 0 | yes |
| `movies-trending-1440.png` | 1440x960 | 0 | yes |
| `movies-trending-390.png` | 390x844 | 0 | yes |
| `watchlist-1440.png` | 1440x960 | 0 | yes |
| `watchlist-390.png` | 390x844 | 0 | yes |
| `library-1440.png` | 1440x960 | 0 | yes |
| `library-390.png` | 390x844 | 0 | yes |
| `library-scrolled-1440.png` | 1440x960 | 0 | yes |
| `history-1440.png` | 1440x960 | 0 | yes |
| `history-390.png` | 390x844 | 0 | yes |
| `statistics-1440.png` | 1440x960 | 0 | yes |
| `statistics-390.png` | 390x844 | 0 | yes |

## UNTESTED

- 820px tablet width and non-100% text scale screenshots were not captured; only 1440x960 and 390x844 at default scale.
- Narrow filters popover was not captured; only `movies-filters-1440.png`.
- Explore library loading/empty/filtered-empty and remote loading/error/filtered-empty states were not screenshot-captured; `movies-trending` covers the remote no-key state wrapper, and e2e `library::movies::empty`, `seeded`, `remote`, `filters` and `explore_filters` tests cover the state IDs/labels.
- Home/TV/downloads state wrappers were intentionally not migrated, so they were not screenshot-compared for this change.
- macOS, Windows, native-player feature combinations, and unrelated concurrent working-tree edits were not verified here.
- Shortcut key chip and badge parts of Stage 4 #27 are outside this subset.
