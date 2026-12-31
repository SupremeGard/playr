# Stage 3 item 19: shared rail note and episode wrappers

## Goal and scope

- Base commit: `cff8d89` (`refactor(vistora): share player track descriptors`).
- Date: 2026-12-31.
- Scope: `crates/vistora/src/pages/tv_shows/rails.rs`, `pages/home_sections.rs`, `pages/home_sections/remote.rs`, `components/poster_row.rs`, `components/states.rs`, plus focused tests in `pages/home/tests/ui.rs` and `pages/tv_shows/tests.rs`.
- No visible or behavior change. No commit or push.
- Concurrent unrelated working-tree edits from other Stage 3 items were present during builds and tests; this task changed only the files below plus this evidence file.
- Follow-up adjustment: removed `rail_skeleton_section` and reverted to exact per-site skeleton roots/wrappers; restricted the note helper to the shared note body so Home and TV keep their original root wrappers and headings. `EpisodeRailInputs`/`episode_rail` remains because it centralizes the exact duplicate episode-card and rail setup while preserving rendering.

## Summary

- Added `rail_note(id, message, cx)` in `components/poster_row.rs` for the identical note body used by Home remote notes and TV notes. Home keeps its original `v_flex().gap(RAIL_SECTION_GAP_REMS)` root and inline heading; TV keeps its original `v_flex().w_full().min_w_0().gap(RAIL_SECTION_GAP_REMS)` root and `rail_heading` call.
- Removed `rail_skeleton_section`. Home `poster_skeleton_row` is restored to its original `v_flex()` wrapper; TV `recent_episodes_rail` loading is restored to its original `div()` wrapper. Both still call the existing `states::skeleton_row`.
- Added `EpisodeRailInputs` and `episode_rail` in `components/poster_row.rs`. Home and TV loaded episode rails use it with explicit ids, titles, focus prefixes, handlers, responsive widths, and see-all options preserved exactly.
- Added focused helper/state/home/tv-shows tests. Captured before/after real-window screenshots at 1440x960 and 390x844; all eight pairs matched pixel-for-pixel (`compare -metric AE` = 0 and identical SHA-256).

## Changed files and lines

Production source: `+98 / -88` (net `+10`). Tests: `+366 / -2` (net `+364`). Total: `+464 / -90` (net `+374`).

| File | Production lines | Test lines | Change |
| --- | ---: | ---: | --- |
| `crates/vistora/src/components/poster_row.rs` | `+57 / -0` | `+124 / -0` | Added `EpisodeRailInputs`, `rail_note`, `episode_rail`; added GPUI helper test. |
| `crates/vistora/src/components/states.rs` | `+0 / -0` | `+34 / -0` | Added dimension-stability and construction tests; no production change. |
| `crates/vistora/src/pages/tv_shows/rails.rs` | `+19 / -41` | `0` | Note body calls `rail_note`; loaded episode rail calls `episode_rail`. Both skeleton roots (`div()` for recent loading, `skeleton_section` for remote) and note root remain exact. |
| `crates/vistora/src/pages/home_sections.rs` | `+18 / -34` | `0` | `local_episodes_section` loaded rail calls `episode_rail`; `poster_skeleton_row` restored to its original exact `v_flex()` wrapper. |
| `crates/vistora/src/pages/home_sections/remote.rs` | `+4 / -13` | `0` | `empty_remote_section` keeps its original root and inline heading; note body calls `rail_note`. |
| `crates/vistora/src/pages/tv_shows/tests.rs` | `0` | `+107 / -0` | Added recent-episodes loading-skeleton and loaded episode-rail GPUI tests. |
| `crates/vistora/src/pages/home/tests/ui.rs` | `0` | `+101 / -2` | Added home episode loading-skeleton and loaded episode-rail GPUI test; imports reflowed by rustfmt. |
| `docs/maintainability/evidence/reusability/stage3-rails.md` | new | new | This evidence file. |

## What stayed separate and why

- **Skeleton wrappers stay per-site.** Home `poster_skeleton_row` uses `v_flex()` with `home-skeleton-*`; TV recent loading uses `div()` with `tv-shows-skeleton-recent-episodes`; TV remote `skeleton_section` uses `v_flex()` with `rail_heading`, `RAIL_SECTION_GAP_REMS`, `w_full().min_w_0()`, and its own card strip. Merging these would change element type or spacing/heading semantics.
- **Poster skeleton aspect**: both Home and TV recent-episodes loading still use `skeleton_dims` and `skeleton_row` poster proportions. The loading-skeleton aspect for episode rails is unchanged; that is the Stage 8 item.
- **Note roots and headings stay per-site.** Home remote note keeps `v_flex().gap(RAIL_SECTION_GAP_REMS)` plus its inline heading; TV note keeps `v_flex().w_full().min_w_0().gap(RAIL_SECTION_GAP_REMS)` plus `rail_heading`. Only the identical note body is shared via `rail_note`.
- **TV recent-episodes empty branch**: `recent_episodes_rail` keeps its `loading`/`None` branch and its episode filtering (`episode_label` parse plus `recently_added_top`).
- **See-all and navigation**: home episode rail passes `Some(&see_all)` with `home-recent-episodes-see-all`; TV recent episodes passes `None`.
- **Focus keys and ids**: home keeps `home-rail-recent-episodes` track id and `home-rail-recent-episodes-{index}-{media.id}` focus keys; TV keeps `tv-shows-rail-recent-episodes` track id and `tv-shows-recent-episodes-{index}-{media.id}` focus keys.
- **Responsive widths**: both rails still derive width from `episode_card_width_rems(narrow)`; helper does not override responsive policy.
- **Unchanged existing helpers**: `states::skeleton_row`, `poster_row::rail`, `rail_heading`, `rail_track`, and `EpisodeCard` were reused as-is. `poster_row::rail` remained separate from `episode_rail` because it builds `PosterCard` items, not `EpisodeCard` items.

## Commands and results

All commands ran from `/home/playground/Projects/playr`.

| Command | Result |
| --- | --- |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked -- components::poster_row components::states pages::home pages::tv_shows` | exit 0; 29 passed, 0 failed, 1962 filtered out. Includes new helper/state/home/tv-shows tests. |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- library::home library::tv_shows` | exit 0; 12 passed, 0 failed, 94 filtered out. Included `library::home::loading`, `library::home::sections`, and all three `library::tv_shows` tests. |
| `cargo fmt --all -- --check` | exit 0; no output. |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings. |
| `git diff --check -- <changed files>` | exit 0; no output. |

## Screenshot comparison

Capture harness: `/tmp/opencode/stage3-rails-capture/capture.py` (adapted from the Stage 0 Xvfb harness; isolated `Xvfb :123`, screen 1440x960x24, synthetic seeded fixture, `PLAYR_VISTORA_NATIVE_PLAYER=0`). `before/` captured from the pre-change binary; `after-final/` captured from the rebuilt binary after the final parity edits. All images live in `/tmp/opencode/stage3-rails-capture/{before,after-final}/`; no PNGs were added to the repository.

| Capture | Size | AE | SHA-256 match |
| --- | --- | ---: | --- |
| `home-1440.png` | 1440x960 | 0 | yes |
| `home-rails-1440.png` | 1440x960 | 0 | yes |
| `home-episodes-1440.png` | 1440x960 | 0 | yes |
| `home-390.png` | 390x844 | 0 | yes |
| `tvshows-1440.png` | 1440x960 | 0 | yes |
| `tvshows-notes-1440.png` | 1440x960 | 0 | yes |
| `tvshows-episodes-1440.png` | 1440x960 | 0 | yes |
| `tvshows-390.png` | 390x844 | 0 | yes |

The captures include Home empty remote notes, Home recently added episodes rail, TV notes with missing TMDB key, and TV recently added episodes rail at normal and narrow widths.

## UNTESTED

- Loading skeleton screens (Home boot skeletons and TV remote/recent skeleton states) were not captured in before/after screenshots because the local seeded fixture loads before a stable screenshot can be taken; they are covered by unit/e2e id and accessible-label assertions, not visual pixel diff.
- 820px tablet width was not captured; only 1440x960 and 390x844 were compared.
- Home empty remote note copy with a TMDB key present was not screenshot-compared; copy selection logic was unchanged and the missing-key variants were pixel-compared and covered by e2e labels.
- macOS, Windows, native-player, and default-feature variants were not run; concurrent unrelated Stage 3 working-tree edits outside this task's files were not verified here.
