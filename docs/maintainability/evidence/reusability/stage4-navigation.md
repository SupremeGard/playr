# Stage 4 #21: navigation active check and typed profile menu links

## Goal and scope

- Goal: simplify the primary navigation active check to page equality and replace
  the hand-listed profile menu navigation calls with a typed table, with no visible
  or behavior change.
- Base commit: `f7d97a6` (`refactor(vistora): share settings rows and download dialogs`).
- Date: 2026-12-31.
- In scope: `crates/vistora/src/components/nav.rs`,
  `crates/vistora/src/components/profile_menu.rs`,
  `crates/vistora/tests/vistora_e2e/shell/navigation.rs`, and this evidence file.
- Out of scope: palette labels/commands (`services/system/command_palette`,
  `state/navigation_state.rs` back labels, and `topbar.rs` were not touched).
  No commit or push.
- Concurrent unrelated working-tree edits by other agents were present. Verification
  ran in an isolated worktree `/tmp/opencode/stage4-navigation-worktree` at
  `f7d97a6` plus only this task's diff
  (`/tmp/opencode/stage4-navigation.diff`). The three task files in the shared
  working tree match the isolated worktree byte-for-byte.

## Changed files and net lines

| File | Added | Removed | Net |
| --- | ---: | ---: | ---: |
| `crates/vistora/src/components/nav.rs` | 40 | 17 | +23 |
| `crates/vistora/src/components/profile_menu.rs` | 66 | 37 | +29 |
| `crates/vistora/tests/vistora_e2e/shell/navigation.rs` | 48 | 9 | +39 |
| **Total** | **154** | **63** | **+91** |

Production source net: +52 (23 + 29). Test source net: +39. This evidence file is
untracked and not counted.

## Page-case analysis (`components/nav.rs`)

`Page` has 14 variants: `Home`, `Explore`, `TvShows`, `Search`, `Watchlist`,
`ContinueWatching`, `History`, `Downloads`, `Statistics`, `Library`, `Settings`,
`Details`, `Collection`, `Player`.

`PRIMARY_NAV` has 5 destinations with pages: `Home`, `Explore`, `TvShows`,
`Watchlist`, `Downloads`. The old `is_active` matched exactly the five diagonal
pairs `(destination.page, current)` where both sides are equal for those five pages.
Every destination page is one of those five, so for every `PRIMARY_NAV` entry and
every `Page` variant the old result equals `destination.page == current`:

- own page: true (5 destinations);
- the other four primary pages: false (5 x 4 pairs);
- the remaining nine pages (`Search`, `ContinueWatching`, `History`, `Statistics`,
  `Library`, `Settings`, `Details`, `Collection`, `Player`): false (5 x 9 pairs).

`is_active` is now `destination.page == current` (no longer `const fn`, since it is
only called at render time and `PartialEq` is not const). `PRIMARY_NAV`, labels,
IDs, icons, and `NavDestination` are unchanged.

Added `active_state_matches_page_equality_for_every_page_case`, an exhaustive table
test over all 5 destinations x all 14 `Page` variants: it asserts equality with
`destination.page == current` and that the active list for each destination is
exactly `[destination.page]`.

## Profile menu table (`components/profile_menu.rs`)

- Added `ProfileNavItem { id, label, page }` and
  `PROFILE_NAV_ITEMS: &[ProfileNavItem]` for the four direct navigation rows, in
  exact order:
  1. `profile-menu-activity` / `Activity and stats` / `Page::Statistics`
  2. `profile-menu-continue` / `CONTINUE_WATCHING_LABEL` (`Continue watching`) /
     `Page::ContinueWatching`
  3. `profile-menu-history` / `History` / `Page::History`
  4. `profile-menu-library` / `Local library` / `Page::Library`
- `render` iterates the table in order and applies
  `track_focus(inputs.first_item_focus)` to index 0, preserving first-item focus.
- Kept explicit outside the table:
  - profile name/subtitle header;
  - separator after the four nav rows;
  - `header-notifications` / `Notifications` calling `on_notifications`;
  - `profile-menu-settings` / `My settings`: `SettingsNavigationState::request_tab(cx, SettingsTab::General)` then navigate `Page::Settings`;
  - `profile-menu-switch` / `Switch profile`: `SettingsNavigationState::request_profiles_with_focus(cx)` then navigate `Page::Settings`.
- `menu_item`, `separator`, deferred overlay (`priority 1`), ARIA/accessibility
  labels, click handlers, and `ProfileMenuInputs` are unchanged. No special action
  uses generic flags in the table.
- Added `profile_nav_items_keep_exact_order_ids_labels_and_pages` pinning the table.

Palette labels/commands stay separate and were not touched (`PaletteDestination`,
`SIDEBAR` order, palette `id()`/`canonical_label()`, and palette selectors remain
unchanged).

## E2E additions (`shell/navigation.rs`)

- `avatar_menu_destinations_flow` now asserts the accessible label of every
  profile-menu destination row and asserts the full top-to-bottom order of all
  seven visible entries (four nav rows, notifications, settings, switch) via
  element bounds.
- `notifications_empty_flow` asserts the `header-notifications` accessible label
  is `Notifications`.
- Existing flows remain: desktop header active state and navigation, profile menu
  open/close/Escape, destinations, notifications empty panel, focus restore,
  keyboard activation, narrow bottom tabs, and profile menu overlay click tests.
- Existing profile PIN-safe switching e2e in `settings/profiles.rs` and
  `settings/pin.rs` was rerun unchanged.

## Commands and results

All Rust commands ran in `/tmp/opencode/stage4-navigation-worktree` with
`CARGO_TARGET_DIR=/home/playground/Projects/playr/target`, `INSTA_UPDATE=no` for
tests, and `--locked`.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; no output (also ran `cargo fmt --all` after edits) |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings (final run 44.41s) |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked -- components::nav:: components::profile_menu:: components::topbar::` | exit 0; 6 passed, 0 failed, 1989 filtered out |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- shell::` | exit 0; 14 passed, 0 failed, 92 filtered out; 29.68s; log `/tmp/opencode/stage4-navigation-e2e-shell.log` |
| same `-- settings::` | exit 0; 16 passed, 0 failed, 90 filtered out; 72.60s; log `/tmp/opencode/stage4-navigation-e2e-settings.log` |
| `git diff --check` | exit 0; no output |
| `python3 scripts/size-budget.py` | `size-budget: OK`; 872 files, 6346 functions; budgets file <= 1000 lines, function <= 100 lines, args <= 5 |
| `python3 scripts/check_architecture.py` | `architecture: OK`; 766 files, 0 violations |

Unit tests (6): `primary_nav_maps_labels_to_existing_routes`,
`active_state_matches_page_equality_for_every_page_case`,
`profile_nav_items_keep_exact_order_ids_labels_and_pages`,
`profile_menu_paints_in_overlay_layer_and_items_remain_clickable`,
`profile_menu_fits_compact_viewport`,
`avatar_tooltip_is_suppressed_while_player_is_active_or_menu_open`.

E2E shell (14): includes `shell::navigation::shell_navigation_and_avatar_menus`,
`shell::chrome::{desktop_shell_navigation_flow, narrow_shell_flow,
sidebar_and_notifications_flow}`, and `shell::responsive::narrow_resize_flow`.

E2E settings (16): includes
`settings::profiles::switch_profile_menu_opens_profiles_tab_with_focus_and_closes_menu`,
`settings::profiles::switching_to_unprotected_profile_persists_and_loads_after_restart`,
`settings::profiles::switching_to_pin_protected_profile_boots_gate_and_unlocks_with_pin`,
`settings::profiles::switch_profile_menu_works_from_any_page_and_at_narrow_width`,
`settings::pin::pin_gate_flow`, and
`settings::tabs::settings_tabs_show_one_group_at_a_time` (opens Settings through
`profile-menu-settings` and asserts General selected).

## Screenshot comparison

- Harness: `/tmp/opencode/stage4-navigation-capture/capture.py` using an isolated
  copy of the Stage 0 Xvfb harness with `VISTORA_REDUCE_MOTION=1` on `Xvfb :132`
  at `1440x960x24`, seeded fixture, `PLAYR_VISTORA_NATIVE_PLAYER=0`, resized to
  `390x844` for narrow captures. Screens were reached through the real window:
  Movies via header nav click, profile menu via avatar click.
- Binaries: `/home/playground/Projects/playr/target/stage4-navigation-bin/before`
  built from clean worktree `/tmp/opencode/stage4-navigation-base` at `f7d97a6`;
  `after` built from `/tmp/opencode/stage4-navigation-worktree` with this diff.
  Screenshots live in
  `/home/playground/Projects/playr/target/stage4-navigation-capture/{before,after}/`;
  no PNGs were added to the repository.
- Determinism check: two `after` runs are byte-identical for all four captures on
  the Movies page. (Home page captures showed an 8-pixel animation/timing
  difference across runs, so the static Movies page was used for comparison.)
- Result: all four before/after pairs are byte-identical (`compare -metric AE` = 0
  and equal SHA-256).

| Capture | Size | AE | SHA-256 (before = after) |
| --- | --- | ---: | --- |
| `header-movies-1440.png` | 1440x960 | 0 | `37656c86aa6be7d6ed70d8046b5324fd4fe98ca0e7070ae82f086a8f3265f4cd` |
| `profile-menu-open-1440.png` | 1440x960 | 0 | `b93f52f393a6798f3d4659cba34b979904c004e59ec689fdacd3188bdaba3831` |
| `header-movies-390.png` | 390x844 | 0 | `f7a2d376bc8056fad5896fce31e4b9ec53545bcbfd8a9942efefcfb8f9b2922e` |
| `profile-menu-open-390.png` | 390x844 | 0 | `546c5e9c422bf89b3be1ed7964f7395cc36af77668a074f3cfe3b61ecf877e21` |

OCR confirmed the captured header shows `VISTORA`, `Home`, `Movies`, `TV shows`,
`My list`, `Downloads` and the profile menu shows `Default profile`,
`Activity and stats`, `Continue watching`, `History`, `Local library`,
`Notifications`, `My settings`, and `Switch profile` at normal and narrow sizes.

## UNTESTED

- Full `vistora` lib and e2e suites were not rerun; only the targeted unit tests
  and `shell::` / `settings::` e2e filters above ran.
- Palette tests were not rerun; palette labels/commands were not touched.
- Default-feature-only clippy (`--all-targets --locked -- -D warnings` without
  `vistora-tests`) was not rerun.
- 820px tablet width, non-100% text-scale zoom, non-default themes, native Wayland
  chrome, macOS, and Windows were not run.
- Screenshots cover the Movies page header and open profile menu; other page
  backgrounds and hover/keyboard focus visual states were not separately captured.
