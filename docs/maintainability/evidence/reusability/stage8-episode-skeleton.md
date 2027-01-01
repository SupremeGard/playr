# Stage 8 item #23: episode loading skeleton geometry

## Goal and scope

- Goal: make episode loading skeletons match loaded `EpisodeCard` width and 16:9 artwork geometry, without changing loaded cards or poster skeletons.
- Base commit: `8f845bd` (`refactor(vistora): share no-VPN policy predicates`).
- Date: 2026-12-31.
- Scope: `crates/vistora/src/components/states.rs`, `crates/vistora/src/pages/home_sections.rs`, `crates/vistora/src/pages/tv_shows/rails.rs`, plus focused tests in `crates/vistora/src/pages/home/tests/ui.rs` and `crates/vistora/src/pages/tv_shows/tests.rs`.
- No commit or push. Concurrent unrelated Stage 8 edits were present in the working tree during verification runs.

## Summary

- `SkeletonShape` now owns both width and aspect: `SkeletonShape::Poster.width_rems(narrow)` reads `skeleton_dims(narrow).1` (`11.875` / `8.75` rem); `SkeletonShape::Episode.width_rems(narrow)` reads `episode_card_width_rems(narrow)` (`16.875` / `13.5` rem, owned by `components/episode_card.rs`). `card_height_rems(width)` multiplies by `POSTER_HEIGHT_FACTOR` (`1.5`) for `Poster` and `EPISODE_HEIGHT_FACTOR` (`9.0 / 16.0`) for `Episode`.
- `skeleton_card(shape, narrow, cx)` derives both width and height from the shape; `skeleton_row(title, shape, count, narrow, cx)` renders shape-derived cards. TV Shows `skeleton_section` reuses `skeleton_card(SkeletonShape::Poster, narrow, cx)` and drops its local `width_rems * 1.5` literal.
- Home `Recently added episodes` loading uses `SkeletonShape::Episode`; Home poster sections keep `SkeletonShape::Poster`. TV Shows `recent_episodes_rail` loading uses `SkeletonShape::Episode`; TV Shows remote sections keep `SkeletonShape::Poster`.
- Counts (`4` wide / `2` narrow), gaps (`gap_3`), wrappers, IDs, labels, roles, spacing, loaded `PosterCard`/`EpisodeCard`, and poster skeleton behavior are unchanged.
- Caption-zone decision: skeleton cards represent artwork tiles only, matching the existing poster skeleton design (`PosterCard` caption zones are not reserved either). Loaded `EpisodeCard` total height includes its caption zone, so episode skeleton geometry matches loaded `EpisodeCard` width and artwork height (`width * EPISODE_HEIGHT_FACTOR`); no caption reserve was added.
- Tests added/updated:
  - `components::states::tests::skeleton_shapes_pin_card_widths_and_aspects` compares poster and episode skeleton widths to their existing card width sources, including wide and narrow `EpisodeCard` widths, and checks poster 2:3 and episode 16:9 heights.
  - `components::states::tests::rendered_geometry::skeleton_cards_match_poster_and_loaded_episode_dimensions` renders skeleton cards beside actual loaded `EpisodeCard` instances and compares episode skeleton width to loaded `EpisodeCard` width and height to loaded width times `EPISODE_HEIGHT_FACTOR` (within 0.5px).
  - `pages::home::tests::ui::home_episode_loading_skeleton_matches_loaded_episode_dimensions` and `pages::tv_shows::tests::recent_episodes_rail_tests::recent_episodes_loading_skeleton_matches_loaded_episode_dimensions` render each real loading branch at wide and narrow widths beside a loaded `EpisodeCard`, asserting the skeleton row width is `count * loaded_card_width + gaps` and the card height equals loaded width times `EPISODE_HEIGHT_FACTOR`.

## Changed files and lines

`git diff --numstat` for the five touched files (this evidence file is new and not counted):

| File | Added | Removed | Net |
| --- | ---: | ---: | ---: |
| `crates/vistora/src/components/states.rs` | 254 | 14 | +240 |
| `crates/vistora/src/pages/home_sections.rs` | 22 | 5 | +17 |
| `crates/vistora/src/pages/tv_shows/rails.rs` | 8 | 12 | -4 |
| `crates/vistora/src/pages/home/tests/ui.rs` | 115 | 4 | +111 |
| `crates/vistora/src/pages/tv_shows/tests.rs` | 109 | 3 | +106 |
| **Total** | **508** | **38** | **+470** |

Production source: `+79 / -28` (net `+51`). Tests: `+429 / -10` (net `+419`).

## What stayed separate and why

- **Poster skeletons**: `SkeletonShape::Poster` keeps `skeleton_dims(narrow)` widths (`11.875` / `8.75` rem), counts, and 2:3 height; Home poster sections and TV Shows remote poster skeletons are unchanged.
- **Skeleton widths/counts**: counts stay `SKELETON_WIDE_COUNT = 4` / `SKELETON_NARROW_COUNT = 2`; gaps stay `gap_3`; episode skeleton widths now come from `episode_card_width_rems`, matching loaded `EpisodeCard`.
- **Caption zone**: loaded `EpisodeCard` height includes its caption zone, while skeleton tiles reserve artwork only, consistent with poster skeleton tiles. No caption height was added; tests target artwork height explicitly.
- **Narrow wrappers**: wrappers are unchanged per scope. At 390px, two episode skeleton cards (`2 * 216 + 12 = 444px`) exceed the `358px` content width and clip at the window edge; the loaded episode rail scrolls horizontally. Keeping the non-scrolling skeleton wrapper is a consequence of preserving wrappers in this change.
- **Unchanged components**: `EpisodeCard`, `PosterCard`, `controls::skeleton`, `skeleton_dims`, `episode_card_width_rems`, `loading_state`, and `pages/details_episodes.rs` were not modified.

## Screenshot comparison

- Harness: Xvfb `1440x1900x24`; synthetic item6 seed with empty history and `library_dirs` pointed at a 350,000-file slow directory to hold the transient loading state. Window resized tall (`1438x1880` wide, `390x1500` narrow) so all loading sections fit; Home and TV Shows captured at 1440 and 390.
- Binaries (debug build):
  - before: `target/stage8-skeleton/vistora-before`, SHA-256 `6e2b2615621aad9c9214255e1c4e2ba0846f95782dffb5b0384bee3decbbc7e2`
  - after: `target/stage8-skeleton/vistora-after`, SHA-256 `fb98a80956bbfa44b1572f6eb6535e69e8603f3cf15abefb86a1ededa05de59a`
- Screenshots live at `/tmp/opencode/stage8-episode-skeleton/{before,after}/` (raw captures in `target/stage8-skeleton/shots-before/` and `shots-after-v2/`; no PNGs added to the repository).
- Skeleton fill regions measured from the exact skeleton color `#1b1918` (`rgb(27,25,24)`) connected components:

| Capture | Skeleton row | Before bounds | After bounds | Other skeleton rows |
| --- | --- | --- | --- | --- |
| `home-1440.png` | Recently added episodes (4 cards) | 190x285 at y=995 | 270x152 at y=995 (x=56,338,620,902) | Poster 190x285 at y=384 unchanged |
| `home-390.png` | Recently added episodes (2 cards) | 140x210 at y=979 | 216x121 first card at x=16; second clipped to 146x121 at x=244 | Poster 140x210 at y=422 unchanged |
| `tvshows-1440.png` | Recently added episodes (4 cards) | 190x285 at y=706 | 270x152 at y=706 (x=56,338,620,902) | Local loading bars 288x20 and 192x20 at y=294/322 unchanged |
| `tvshows-390.png` | Recently added episodes (2 cards) | 140x210 at y=748 | 216x121 first card at x=16; second clipped to 146x121 at x=244 | Local loading bars 288x20 and 192x20 at y=294/322 unchanged |

- Rendered geometry matches: wide episode width `270px = 16.875rem * 16`; artwork height `270 * 9/16 = 151.875px` renders 152px. Narrow episode width `216px = 13.5rem * 16`; artwork height `216 * 9/16 = 121.5px` renders 121px of solid fill. Poster widths/heights stay 190x285 and 140x210 (`width * 1.5`).
- Before/after pixel diff (`magick` RGB comparison) is confined to the episode skeleton rows: `home-1440` 157,302 pixels in bbox `(56,995)-(1171,1279)`, `home-390` 37,958 in `(16,979)-(389,1188)`, `tvshows-1440` 157,302 in `(56,706)-(1171,990)`, `tvshows-390` 37,958 in `(16,748)-(389,957)`. No other pixels changed in the captured windows.

## Verification commands and results

| Command | Result |
| --- | --- |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked -- --test-threads=4 components::states pages::home pages::tv_shows` | exit 0; 33 passed, 0 failed, 2040 filtered out; includes the 4 updated geometry tests and existing home/tv-shows tests |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- --test-threads=4 library::home library::tv_shows` | exit 0; 12 passed, 0 failed, 94 filtered out; includes `home::loading` and all three `tv_shows` tests |
| `cargo fmt --all -- --check` | exit 0; no output |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings |
| `python3 scripts/check_architecture.py` | `architecture: OK`; 769 files checked, 0 violations |
| `python3 scripts/size-budget.py` | `size-budget: OK`; baseline 0 files/3 functions; measured 875 files, 6380 functions |
| `git diff --check` | exit 0; no output |

## UNTESTED

- 820px tablet width screenshots were not captured; only 1440x1880 and 390x1500 loading states.
- Loading screenshots used a synthetic 350,000-file slow library to hold the transient loading state; normal quick loads complete before a stable window capture.
- Native Wayland/native-player feature combinations, macOS, Windows, and full-suite runs were not executed in this task.
