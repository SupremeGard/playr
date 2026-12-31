# Stage 2 text helpers and pluralization

## Summary

- Base commit: `72f2a9d` (`test(vistora): share library and download fixtures`).
- Date: 2026-12-31.
- Scope: Stage 2 item `#10 (production)` from `docs/maintainability/evidence/reusability-stage0/tests-formatting.md` sections 10 and 11. Added shared text helpers and replaced exact duplicate truncation, sanitization and pluralization algorithms. No visible text changes, no commit or push.
- Source diff: 23 modified files, +91 / -150 (net -59). New `crates/vistora/src/services/text.rs`: 89 lines (44 production + 45 tests). Total source: 24 files, +180 / -150 (net +30).
- Concurrent unrelated working-tree edits were present in other files during commands; this task changed only the files below plus this evidence file.

## Changed files

| File | Lines | Change |
| --- | ---: | --- |
| `crates/vistora/src/services/text.rs` | +89 / -0 | New `pub(crate)` module with `collapse_whitespace`, `truncate_chars`, `collapse_and_truncate`, `sanitize_control_text`, `plural`, and focused unit tests. |
| `crates/vistora/src/services/mod.rs` | +1 / -0 | Declared `pub(crate) mod text;`. |
| `crates/vistora/src/services/downloads_service.rs` | +13 / -24 | Removed `bound_title`; callers use `text::collapse_and_truncate`. |
| `crates/vistora/src/pages/downloads/formatting.rs` | +4 / -15 | Removed `bounded_display`; `Failed` and share-error callers use `collapse_and_truncate`; peers label uses `plural`. |
| `crates/vistora/src/pages/downloads/tests.rs` | +5 / -5 | Existing test assertions kept; bounded-display test calls shared `collapse_and_truncate`. |
| `crates/vistora/src/components/search_panel.rs` | +7 / -16 | Removed `truncate_display`; callers/tests use `truncate_chars`; existing assertions kept. |
| `crates/vistora/src/services/playback/subtitle_search_service.rs` | +4 / -12 | Removed `clean_display_text`; callers use `sanitize_control_text`. |
| `crates/vistora/src/services/playback/player_preferences.rs` | +7 / -16 | Removed `sanitize_text`; callers use `sanitize_control_text`; `sanitize_filter_text` unchanged. |
| `crates/vistora/src/pages/history.rs` | +2 / -2 | `play`/`plays` uses `plural`. |
| `crates/vistora/src/pages/statistics.rs` | +9 / -12 | Movie/episode suffix, `entry`/`entries`, and `play`/`plays` use `plural`. |
| `crates/vistora/src/pages/tv_shows/render.rs` | +2 / -5 | Episode noun uses `plural`. |
| `crates/vistora/src/pages/tv_shows/local.rs` | +2 / -5 | Episode noun uses `plural`. |
| `crates/vistora/src/pages/library/series.rs` | +2 / -5 | Episode noun uses `plural`. |
| `crates/vistora/src/pages/player_menu_panel/chapters.rs` | +2 / -1 | Chapter suffix uses `plural`. |
| `crates/vistora/src/pages/player_menu_panel/bookmarks.rs` | +2 / -1 | Bookmark suffix uses `plural`. |
| `crates/vistora/src/pages/library.rs` | +2 / -5 | Folder noun uses `plural`. |
| `crates/vistora/src/pages/library/highlights.rs` | +2 / -1 | Tracked `play` suffix uses `plural`. |
| `crates/vistora/src/pages/explore/header.rs` | +3 / -2 | Library and remote title nouns use `plural`. |
| `crates/vistora/src/pages/watchlist.rs` | +2 / -5 | Saved title suffix uses `plural`. |
| `crates/vistora/src/components/page_chrome.rs` | +2 / -1 | Tracked `entry` suffix uses `plural`. |
| `crates/vistora/src/components/collections.rs` | +2 / -5 | Member count label uses `plural`. |
| `crates/vistora/src/state/player_ui_state/info.rs` | +6 / -5 | Channel count label uses `plural`. |
| `crates/vistora/src/services/profile/storage_service/backup.rs` | +2 / -1 | `count_phrase` inner selection uses `plural`. |
| `crates/vistora/src/services/library/library_service/duplicate_types.rs` | +8 / -6 | Removed local `plural`; `DuplicateSummary::line` uses shared `plural`. |
| `docs/maintainability/evidence/reusability/stage2-text.md` | new | This evidence file. |

## Behavior notes

- `collapse_and_truncate` collapses whitespace then applies char-count truncation with `…`; exact same boundary behavior as the old `bound_title` and `bounded_display`, including the ellipsis at `max_chars - 1` characters and `max_chars = 0` behavior.
- `truncate_chars` preserves the original text when within budget and counts Unicode scalar values, not bytes.
- `sanitize_control_text` filters control characters before applying `take(max_chars)` and trimming, preserving the old `clean_display_text`/`sanitize_text` ordering.
- `plural` is a `const fn` over `bool`; every replaced site keeps its exact sentence structure, prefixes, punctuation and capitalization. `count_phrase` and `duplicate_types::line` keep their surrounding behavior while using the shared helper.
- Deliberately left unchanged: `player_preferences::sanitize_filter_text`, diagnostics `webview_status_line` 80/81-char boundary, byte/time formatters, always-plural copy, and plural conditionals outside the section 11 list.
- Existing test names, test assertions and visible copy strings were preserved; tests that called removed local helpers now call the shared helper.

## Commands and results

All commands ran from `/home/playground/Projects/playr`.

| Command | Result |
| --- | --- |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked services::text` | exit 0; 6 passed, 0 failed, 1978 filtered out |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked -- services::text pages::downloads services::downloads_service components::search_panel services::playback::subtitle_search_service services::playback::player_preferences pages::history pages::statistics pages::player_menu_panel components::page_chrome components::collections storage_service::backup library_service::duplicate_types` | exit 0; 102 passed, 0 failed, 1882 filtered out |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked -- storage_service gpui_chapters_panel gpui_bookmarks_panel pages::library pages::tv_shows pages::explore pages::watchlist` | exit 0; 33 passed, 0 failed, 1951 filtered out |
| `cargo fmt --all -- --check` | exit 0; no output (final run) |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings |
| `git diff --check` on changed source files | exit 0; no output |

Note: the first combined filter used `storage_service::backup`, which matches no test path because the existing tests live at `services::profile::storage_service::tests::*`; the follow-up `storage_service` run above covers those 17 tests, including backup round-trip tests. `pages::watchlist` has no directly matching unit test name in this filter set.

## UNTESTED

- Full `vistora` library suite, e2e suites, and native-player/default-feature variants were not rerun for this focused refactor.
- The exact plural copy for UI surfaces without direct unit assertions was verified by code review and preservation of every surrounding format string; it was not separately snapshot-tested.
- Concurrent unrelated working-tree edits outside this task's files were not verified by this task.
