# Stage 3 item #20: shared eyebrow and heading helpers

## Goal and scope

- Base commit: `efe172b` (`refactor(vistora): share rail note and episode helpers`).
- Date: 2026-12-31.
- Scope: `crates/vistora/src/components/page_chrome.rs`, `pages/collection.rs`, `pages/tv_shows/render.rs`, `pages/tv_shows/tests.rs`, and the exact bare-eyebrow sites in `pages/history/featured.rs` and `pages/library/highlights.rs`.
- No visible or behavior change. No commit or push.
- Concurrent unrelated Stage 3 working-tree edits were present in `pages/downloads.rs` and `pages/settings/{general,playback,section}.rs` (owned by another task). This task did not touch them. Verification ran in an isolated detached worktree at `efe172b` (`/tmp/opencode/stage3-headings-worktree`) with only this item's diff applied; the same six files were copied back to the main tree and matched by SHA-256.

## Summary

- Added `eyebrow(label, cx)` in `components/page_chrome.rs` for the exact repeated chain `.text_xs().font_semibold().text_color(cx.theme().primary)`.
- Routed `heading_with_optional_subtitle` and `heading_block` through `eyebrow`; renamed their `eyebrow` parameter to `eyebrow_label` to avoid shadowing. Existing callers (`library.rs`, `search.rs`, `statistics.rs`, `history.rs`, `watchlist.rs`, `settings.rs`) keep the same gap/title/subtitle layout.
- Migrated the exact eyebrow sites in `pages/collection.rs` (`COLLECTION`), `pages/tv_shows/render.rs` (`BROWSE`), `pages/history/featured.rs` (`NOW PLAYING`), and `pages/library/highlights.rs` (`LIBRARY SOURCES`).
- Did not introduce a typed `HeadingSpec`. The remaining in-scope layouts differ in title size, weight/family, line height, gap, and accessibility identity; a shared spec would encode all of those as flags/options and add more code than it removes. Each page keeps its exact existing heading chain.
- Added focused render/geometry tests for the eyebrow helper, the collection header block, and the TV shows page header. The `tv-shows-heading` id, accessible label, role, and bounds are preserved.
- Captured before/after real-window screenshots at 1440x960 and 390x844 for Home, TV shows, Library (including scrolled sources panel), Collection, Continue watching, and Search. All 13 pairs matched pixel-for-pixel (`compare -metric AE` = 0 and identical SHA-256).

## Changed files and lines

| File | Production lines | Test lines | Change |
| --- | ---: | ---: | --- |
| `crates/vistora/src/components/page_chrome.rs` | `+18 / -19` (net `-1`) | `+70 / -0` (net `+70`) | Added `eyebrow`; used it in heading helpers; extended construction test and added inline-reference geometry test. |
| `crates/vistora/src/pages/collection.rs` | `+12 / -19` (net `-7`) | `+107 / -0` (net `+107`) | `header_block` uses `eyebrow`; added header geometry reference test. |
| `crates/vistora/src/pages/tv_shows/render.rs` | `+3 / -8` (net `-5`) | `0` | `page_header` uses `eyebrow`; made `page_header` `pub(super)` for the test. |
| `crates/vistora/src/pages/tv_shows/tests.rs` | `0` | `+127 / -0` (net `+127`) | Added TV shows header id/role/label and reference geometry test. |
| `crates/vistora/src/pages/history/featured.rs` | `+2 / -8` (net `-6`) | `0` | `NOW PLAYING` uses `eyebrow`. |
| `crates/vistora/src/pages/library/highlights.rs` | `+2 / -8` (net `-6`) | `0` | `LIBRARY SOURCES` uses `eyebrow`. |
| **Total** | **`+37 / -62` (net `-25`)** | **`+304 / -0` (net `+304`)** | |

`docs/maintainability/evidence/reusability/stage3-headings.md` is new and not counted.

## Migrated sites

- `components/page_chrome.rs::heading_with_optional_subtitle` (used by `heading_block` callers: Local library, Search, Statistics, History / Continue watching, Watchlist, Settings).
- `pages/collection.rs::header_block` (`COLLECTION`; keeps `gap_1`, 1.75rem semibold title, conditional subtitle, no id/role).
- `pages/tv_shows/render.rs::page_header` (`BROWSE`; keeps `0.375rem` gap, display 2.5rem bold title with `line_height(1.05)`, `id="tv-shows-heading"`, `Role::Heading`, aria `"TV shows"`, and `test_support`).
- `pages/history/featured.rs::featured_panel` (`NOW PLAYING`; panel eyebrow above 1.75rem title).
- `pages/library/highlights.rs::sources_panel` (`LIBRARY SOURCES`; panel eyebrow above `text_base` title).

All IDs, roles, aria labels, test-support markers, text, sizes, weights, gaps, and child order are unchanged.

## What stayed separate and why

- **No `HeadingSpec`**: page_chrome, Collection, and TV shows titles differ in size (`1.875rem` vs `1.75rem` vs `2.5rem`), weight (`semibold` vs `bold`), family (`ui` vs `FONT_DISPLAY`), line height (`default` vs `1.05`), gap (`gap_2` vs `gap_1` vs `rems(0.375)`), and identity (`tv-shows-heading` id/role/aria/test-support only). A struct covering those differences would be larger and would hide the deliberate hierarchy.
- **`pages/explore/header.rs`**: no eyebrow, responsive display title (`2.125`/`2.5625`/`3.5rem`) and a labelled subtitle; stayed separate.
- **`pages/downloads.rs`**: has the same eyebrow chain, but its header uses `gap_1`, title `1.875rem` with `id="downloads-title"`/role/aria/test-support, and an extra folder row. The file is owned by another Stage 3 task and was not touched.
- **`pages/settings/section.rs`**: owned by another Stage 3 task and not touched; its current section headers do not use the eyebrow chain.
- **Status labels**: `pages/details_episodes.rs` `"Watched"` shares the text style but is a status label with `flex_shrink_0`, not an eyebrow; kept separate.
- **Hero eyebrow**: `components/hero/content.rs` uses a pill treatment, not the bare eyebrow chain; kept separate.
- **`pages/player_episodes.rs`** header: display title with line clamp and labelled subtitle, no eyebrow; kept separate.
- **Search optional subtitle**: `heading_with_optional_subtitle` keeps its optional subtitle branch; Search continues to show the subtitle only in idle state.

## Commands and results

All verification commands ran in `/tmp/opencode/stage3-headings-worktree` with `CARGO_TARGET_DIR=/home/playground/Projects/playr/target`.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; no output |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked -- components::page_chrome pages::collection pages::tv_shows pages::history pages::library` | 27 passed, 0 failed, 1967 filtered out; 0.16s |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- library::` | 31 passed, 0 failed, 75 filtered out; 123.19s |
| same for `search::` | 22 passed, 0 failed, 84 filtered out; 56.37s (filter also matched player/shell search tests) |
| same for `settings::` | 16 passed, 0 failed, 90 filtered out; 56.77s |
| `git diff --check -- <six changed files>` (worktree and main) | exit 0; no output |

Built baseline binary from clean HEAD (`/tmp/opencode/stage3-headings-base`) and after binary from the changed worktree (`/tmp/opencode/stage3-headings/vistora-before-clean`, `/tmp/opencode/stage3-headings/vistora-after`; SHA-256 `417ae281...` vs `3b9ee7f5...`).

## Real-window screenshots

Capture harness: `/tmp/opencode/stage3-headings-capture/capture.py` on isolated `Xvfb :125` at 1440x960x24, using the baseline harness seed plus a seeded `vistora-collections.json` entry (`Weekend Picks`, 1 member). `before/` was captured with the clean-HEAD binary; `after/` with the changed binary. Captures live under `/tmp/opencode/stage3-headings-capture/{before,after}/`; no PNGs were added to the repository. OCR confirmed page identity (TV shows / `BROWSE`, Collection / `Weekend Picks`, Continue watching / `NOW PLAYING`, Library / Collections, Search results).

| Capture | Size | AE | SHA-256 match |
| --- | --- | ---: | --- |
| `home-1440.png` | 1440x960 | 0 | yes |
| `home-390.png` | 390x844 | 0 | yes |
| `tvshows-1440.png` | 1440x960 | 0 | yes |
| `tvshows-390.png` | 390x844 | 0 | yes |
| `library-1440.png` | 1440x960 | 0 | yes |
| `library-390.png` | 390x844 | 0 | yes |
| `library-scrolled-1440.png` | 1440x960 | 0 | yes |
| `collection-1440.png` | 1440x960 | 0 | yes |
| `collection-390.png` | 390x844 | 0 | yes |
| `continue-watching-1440.png` | 1440x960 | 0 | yes |
| `continue-watching-390.png` | 390x844 | 0 | yes |
| `search-1440.png` | 1440x960 | 0 | yes |
| `search-390.png` | 390x844 | 0 | yes |

## UNTESTED

- 820px tablet width and non-100% text scale were not captured; only 1440x960 and 390x844 at default scale.
- Standalone Settings, Statistics, Watchlist, and History page screenshots were not captured; Settings was covered by `settings::` e2e, Watchlist/History by `library::`, and all share the same `page_chrome` eyebrow helper covered by unit geometry tests.
- Search idle state with the optional subtitle was not screenshot-captured; the captured Search page was the submitted-result state. The optional subtitle construction path remains covered by the existing helper construction test.
- Collection not-found header (`collection: None`) was not screenshot-captured; the test covers the Some(collection) header path.
- macOS/Windows, native-player feature combinations, and the concurrent unrelated working-tree edits in downloads/settings files were not verified here.
