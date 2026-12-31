# VISTORA audit: test setup and formatting/helper repetition

Audit only. Nothing in `/home/playground/Projects/playr` was changed. All line numbers are from the committed `HEAD 7dbfbb1` snapshot at `/tmp/opencode/vistora-audit-head/crates/vistora`. Paths below are prefixed `crates/vistora/`.

Ranked by value against risk. Net savings are conservative estimates after adding the shared helper/module and any imports.

| Rank | Finding | Conservative net lines | Risk |
| --- | --- | ---: | --- |
| 1 | E2E harness `ui_helpers.rs` duplicates `support.rs` | ~110-125 | Low for exact helpers; medium for scroll variant |
| 2 | E2E serve/back hooks duplicated outside `harness/core.rs` | ~95 | Low |
| 3 | `catalog_service` test `media`/`ids`/`rich` builders copied 4x | ~90-110 | Low |
| 4 | Inline app UI test helpers `set_field`, `reveal_element`, `visible_bounds` copied across test modules | ~40-50 | Low |
| 5 | `library_service` test fixtures `dup_ref`/`at_secs`/`sizes_of`/`empty_hashes` copied 3-4x | ~35-45 | Low |
| 6 | `app_downloads` `h5.rs` duplicates `tests.rs` helpers | ~30-35 | Low |
| 7 | Small E2E helper copies: `clear_search`, local `element_bounds`, search env | ~25-35 | Low |
| 8 | Duplicate HTTP test servers/readers in E2E and in-crate fixtures | ~70-90 | Medium |
| 9 | Exact duplicate unit-test helper/fixture bodies | ~40-50 | Low |
| 10 | Production truncation/ellipsis and control-text sanitize helpers | ~15-20 | Low |
| 11 | Production pluralization conditionals (19 sites, 2 local helpers) | ~20-30 | Low |

---

## 1. E2E harness `ui_helpers.rs` duplicates `support.rs`

**Exact files and line ranges**

- `crates/vistora/tests/vistora_e2e/harness/ui_helpers.rs:5-8` (`click_id`) vs `harness/support.rs:34-38`
- `ui_helpers.rs:10-19` (`click_expect_page`) vs `support.rs:40-49`
- `ui_helpers.rs:50-58` (`open_shell_window_sized`) vs `support.rs:16-24`
- `ui_helpers.rs:60-64` (`open_shell_window`) vs `support.rs:12-14`
- `ui_helpers.rs:66-78` (`assert_id_visible`) vs `support.rs:51-60`
- `ui_helpers.rs:80-91` (`element_bounds`) vs `support.rs:240-248`
- `ui_helpers.rs:145-170` (`scroll_anchor_id`) vs `support.rs:160-194`
- `ui_helpers.rs:172-209` (`scroll_until_visible`) vs `support.rs:196-233`
- Unique helpers in `ui_helpers.rs`: `open_search_page_via_palette` lines 21-36, `open_settings_from_menu` lines 38-48, `input_value` lines 93-101, `text_input_with_value` lines 103-143.

**Repeated evidence**

- Five functions are exact or near-exact copies: both files build the same `ElementId` from a `&str`, render a frame, click or assert `visible()`. `open_shell_window`/`open_shell_window_sized` both wrap `harness/common.rs::open_shell_window_raw_sized`.
- `ui_helpers.rs` is still imported by 8 files: `shell/palette.rs:6`, `shell/chrome.rs:6`, `settings/shortcuts.rs:11`, `settings/preferences.rs:5`, `settings/pin.rs:7`, `search/input.rs:6`, `player/transport.rs:6`, `library/watchlist.rs:6`. The other 60+ E2E files use `harness/support.rs`.
- `ui_helpers` has four genuinely unique helpers. They belong in the same harness seam, not in a second helper file.

**Existing or proposed shared helper/module/signature**

Keep `tests/vistora_e2e/harness/support.rs` as the single seam. Move the four unique helpers there:

```rust
pub(crate) fn open_search_page_via_palette(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App);
pub(crate) fn open_settings_from_menu(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App);
pub(crate) fn input_value(window: &Window, frame_id: &ElementId) -> Option<String>;
pub(crate) fn text_input_with_value(window: &Window, want: &str) -> ElementId;
```

Then migrate the 8 imports and delete `harness/ui_helpers.rs` and `harness/mod.rs:7`. For `ElementId` callers of `assert_id_visible` (e.g. `shell/chrome.rs:36,50,77,95,139,141,148`, `settings/pin.rs:91,96`), either pass the id string or add one tiny `assert_element_visible(window, &ElementId, message)` wrapper in `support.rs`; do not keep a second whole module.

**What stays different per flow/test**

- Every test's navigation, click sequence, assertions, and fixture setup stays in its own flow file.
- `ui_helpers::scroll_until_visible` and `support::scroll_until_visible` are not identical: `ui_helpers` only requires `visible()`, loops 6 times, and its anchor accepts any visible clickable; `support` requires a comfortable band (top >= 90 px, bottom <= viewport-30 px), loops 12 times, and selects a comfortably-inside anchor. Do not silently replace one with the other. Keep the stricter comfort check for settings flows or preserve the old check as a clearly named helper while migrating; verify `settings/preferences.rs:19,35,46,70,75,91,107,115,144,163,172,180,196` and `player/transport.rs:58`.
- `scroll_anchor_id` differs by comfort margins (support: center within 100..height-60 and x 10..width-10; shortcuts local: 110 px top/bottom). Keep a parameterized margin if both are truly needed, not two copies.

**Conservative net lines saved**

~110-125. `ui_helpers.rs` is 209 lines; roughly 80 unique lines move into `support.rs`, ~130 duplicate/variant lines disappear.

**Risk and reason**

Low for exact-equivalent helpers; medium for the scroll helper migration because thresholds and loop counts differ and dynamic `ElementId` callers (`settings/preferences.rs`, `player/transport.rs`) take `&ElementId` from `text_input_with_value`. Wrong replacement can make scroll assertions fail or scroll differently.

**Smallest no-visible-change step and verification**

1. In `ui_helpers.rs`, replace the five exact/signature-compatible functions (`click_id`, `click_expect_page`, `open_shell_window`, `open_shell_window_sized`, `element_bounds`) with `pub(crate) use crate::harness::support::{...};`. Keep the rest for now.
2. Run the 8 affected test modules: `cargo test -p vistora --features vistora-tests --test vistora_e2e shell:: shell::palette settings:: search::input player::transport library::watchlist`.
3. Move the four unique helpers into `support.rs`, migrate imports, handle `ElementId` call sites, then delete `ui_helpers.rs`; rerun the same test set and `cargo clippy -p vistora --all-targets --features vistora-tests -- -D warnings`.

---

## 2. E2E serve/back hooks duplicated outside `harness/core.rs`

**Exact files and line ranges**

Existing core helpers:

- `tests/vistora_e2e/harness/core.rs:108-136` (`queue_serve`, `deliver_serve`, `reset_serve`)
- `harness/core.rs:254-282` (`back_from_player`)

Copies/variants:

- `tests/vistora_e2e/library/home/metadata.rs:16-44` (`queue_scripted_serve`, `deliver_scripted_serve`, `reset_scripted_serve`) — exact same bodies as core lines 108-136, only renamed.
- `metadata.rs:58-82` (`back_to_metadata_details`) — same 650 ms sleep, click `player-back`, assert `Page::Details` and `player_media_title() == None` as `core::back_from_player(cx, handle, view, Page::Details, context)`, minus the core`assert_single_player_back` check.
- `tests/vistora_e2e/library/tv_details/play.rs:17-39` (`queue_serve`, `deliver_pending_serve`) — exact copies of core `queue_serve`/`deliver_serve`.
- `play.rs:41-65` (`queue_stream_remux`, `deliver_pending_stream_remux`) — same test-hook wrappers, used by `tv_details/mkv.rs:10` and `back.rs:9`; not yet in core.
- `play.rs:111-136` (`back_to_details`) — duplicate of `core::back_from_player(..., Page::Details, ...)`.
- `tests/vistora_e2e/player/player_search/fallback.rs:255-259` (`queue_serve`) — exact duplicate; `fallback.rs:314-321` inlines `test_deliver_pending_serve_outcome`; `fallback.rs:366-371`/`397-401` inline stream-remux hook calls; `fallback.rs:425` inlines `test_reset_serve_outcomes`.
- `tests/vistora_e2e/library/tv_details/back.rs:137` inlines `test_reset_serve_outcomes`.
- Related assertion wrappers that can reuse core: `library/home/metadata.rs:98-180` (`assert_metadata_loading`, `assert_metadata_no_match`, `assert_metadata_serving_fallback`) overlaps `harness/core.rs:138-252`; `tv_details/play.rs:81-109` (`assert_loading_player_state`) overlaps `core::assert_player_loading` but adds episode/title/status assertions.

**Repeated evidence**

`queue_serve`, `deliver_serve`, `reset_serve` are three-line `cx.update(|cx| view.update(cx, |view, _| view.test_*))` wrappers written four times. `back_to_*` repeats the same sleep/render/click/assert sequence as `core::back_from_player` in two more files. `library/home/metadata.rs:16-44` is a renamed copy rather than a variant.

**Existing or proposed shared helper/module/signature**

Extend `harness/core.rs` (already used by these modules) with:

```rust
pub(crate) fn queue_stream_remux(cx: &mut TestAppContext, view: &Entity<VistoraView>, kind: &str, payload: &str);
pub(crate) fn deliver_stream_remux(cx: &mut TestAppContext, view: &Entity<VistoraView>, kind: &str, payload: &str);
```

Reuse existing `queue_serve`, `deliver_serve`, `reset_serve`, `back_from_player`. Replace local wrappers/imports in `metadata.rs`, `tv_details/play.rs`, `fallback.rs`, `tv_details/back.rs`. For metadata, use `core::assert_player_loading` / `assert_player_failed_no_source` / `assert_player_serving_fallback` plus only the metadata-specific status copy (`"Looking for a playable source"`) in a small flow wrapper; for `tv_details/play.rs`, call `core::assert_player_loading` then keep the episode label and exact torrent status assertion.

**What stays different per flow/test**

- The scripted serve kinds/payloads/titles and the status strings each flow expects (`"Looking for a playable source"`, `"Starting ..."`, `"Embedded player unavailable"`).
- Stream-remux scripts and failure messages.
- Flow-specific rendered assertions (`player-retry`, `player-open-external-embed`, episode label, metadata-only notes).
- `deliver_series_failure` in `player/tv_play.rs:588-600` should stay as a thin flow wrapper; it already calls core helpers.
- Do not collapse `assert_metadata_*` and `assert_player_*` into one state-only assertion; keep the flow-specific rendered checks and copy.

**Conservative net lines saved**

~95. Roughly 148 wrapper/copy lines disappear; ~25 lines of stream-remux hooks move into core; ~30 lines of assertion duplication collapse; imports change little.

**Risk and reason**

Low. The wrappers only forward to the same `VistoraView::test_*` methods. `core::back_from_player` adds `assert_single_player_back` to the two call sites that currently skip it; that is a stricter assertion and should pass, but verify those flows.

**Smallest no-visible-change step and verification**

1. Add `queue_stream_remux`/`deliver_stream_remux` to `core.rs`; replace `tv_details/play.rs` bodies with `pub(crate) use crate::harness::core::{...}` where signatures match.
2. Replace `metadata.rs:16-44` with imports from `core`; replace `metadata.rs:58-82` and `play.rs:111-136` with `back_from_player(..., Page::Details, ...)`.
3. Replace `fallback.rs` hook calls with core wrappers.
4. Verify: `cargo test -p vistora --features vistora-tests --test vistora_e2e library::home::metadata library::tv_details player::player_search player::tv_play library::movies::explore`.

---

## 3. `catalog_service` test builders copied 4x

**Exact files and line ranges**

- `src/services/catalog/catalog_service/watched.rs:81-121` (`media` 81-109, `ids` 111-113, `rich` 115-121)
- `src/services/catalog/catalog_service/source.rs:137-169` (`media` 137-165, `ids` 167-169); `tmdb_media` 171-182 is source-specific and stays.
- `src/services/catalog/catalog_service/genres.rs:70-110` (`media` 70-98, `ids` 100-102, `rich` 104-110)
- `src/services/catalog/catalog_service/filters/tests.rs:9-11` (`ids`), `30-36` (`rich`), `38-70` (`mod helpers { media }`)

**Repeated evidence**

All four `media` bodies are byte-for-byte equivalent after whitespace normalization (same default fields, `source_label: "Catalog"`, legacy-kind parse, optional quality/seeds). `ids` and `rich` are identical in three of the four. `filters/tests.rs` already moved `media` into a `helpers` module, showing the intended seam, but the sibling modules did not share it.

**Existing or proposed shared helper/module/signature**

Add `src/services/catalog/catalog_service/test_support.rs` (declared under `#[cfg(test)] mod test_support;` in `catalog_service/mod.rs`) with:

```rust
pub(super) fn media(id: &str, title: &str, year: Option<i64>, kind: &str, quality: Option<u32>, seeds: i64) -> MediaRef;
pub(super) fn ids(items: &[MediaRef]) -> Vec<&str>;
pub(super) fn rich(id: &str, title: &str) -> MediaRef;
```

Import these in the four modules and delete local copies. Keep `shelf()`, `with_query()`, `tmdb_media()`, and fixture-specific setup local.

**What stays different per flow/test**

- `source.rs`'s `tmdb_media` (sets `ExternalIds::tmdb` and derived id) and source-specific assertions.
- `filters/tests.rs`'s `shelf()`, `with_query()`, and per-filter inputs; `filtering.rs` and `presets_and_issues.rs` behavior stays untouched.
- Do not make the builder magically set genres/ratings/overview; keep `rich` explicit.

**Conservative net lines saved**

~90-110. Four copies (~150 lines total) collapse to one ~35-line helper module, minus imports.

**Risk and reason**

Low. Same crate, pure fixture builders, identical values. Only test-only visibility under `#[cfg(test)]` changes.

**Smallest no-visible-change step and verification**

1. Add `test_support.rs` and replace `filters/tests.rs`'s `helpers::media` plus top-level `ids`/`rich` with imports; run `cargo test -p vistora --lib services::catalog::catalog_service::filters`.
2. Replace `watched.rs`, `genres.rs`, `source.rs` test helpers; run `cargo test -p vistora --lib services::catalog::catalog_service`.

---

## 4. Inline app UI test helpers: `set_field`, `reveal_element`, `visible_bounds`

**Exact files and line ranges**

- `set_field` exactly duplicated:
  - `src/app_profiles/tests.rs:17-24`
  - `src/app_profiles/storage/tests.rs:20-27`
  - `src/app_loading/collections/tests.rs:12-19`
- `reveal_element` near-identical:
  - `src/app_profiles/tests.rs:52-81` (8 iterations, detailed panic snapshots)
  - `src/app_events/no_vpn.rs:138-162` (16 iterations, shorter panic)
  - `src/app_profiles/tests.rs:83-87` `click_revealed` vs `no_vpn.rs:164-167` `reveal_and_click`
- `visible_bounds` near-identical:
  - `src/app_events/tests.rs:359-367` (adds `label`)
  - `src/app_events/no_vpn.rs:176-183`

**Repeated evidence**

`set_field` is byte-for-byte identical in three modules (all already depend on `app_profiles::test_support::open_shell` or live in `app_profiles`). The two `reveal_element` bodies use the same scroll loop and `ElementId::from("page-scroll")`; only the iteration cap and panic detail differ. Both `visible_bounds` functions find the first visible element and panic if none.

**Existing or proposed shared helper/module/signature**

Add to existing `src/app_profiles/test_support.rs` (already `pub(crate) mod test_support` gated `#[cfg(all(test, feature = "vistora-tests"))]`):

```rust
pub(crate) fn set_field(input: &Entity<InputState>, value: &str, window: &mut Window, cx: &mut Context<VistoraView>);
pub(crate) fn reveal_element(window: &mut Window, cx: &mut App, id: &ElementId);
pub(crate) fn click_revealed(window: &mut Window, cx: &mut App, id: &str);
pub(crate) fn visible_bounds(window: &Window, id: &str) -> Bounds<Pixels>;
```

Use the 16-iteration reveal loop with the detailed failure message (superset of existing behavior) and let `app_events/tests.rs` wrap `visible_bounds` only for its label-bearing panic message if that message is checked. `no_vpn.rs` can import `set_field`, `reveal_element`, `click_revealed` (or keep a one-line `reveal_and_click` wrapper around the shared reveal).

**What stays different per flow/test**

- Pin/profile-specific setup (`open_settings_and_pin_panel`, `set_pin_inputs`, `write_corrupt_pin_metadata`, `seed_corrupt_*`) and VPN scenario state (`set_diagnostics`, `share_entry`, `entry`) stay local.
- `open_goto_modal`, `seed_player`, `seed_bookmark_player`, and `seed_loaded_series_episode` in `app_events/tests.rs` encode per-test player state and must stay local.
- `reveal_element` on different pages still reveals the element each test asks for; do not combine it with click or navigation.

**Conservative net lines saved**

~40-50. `set_field` saves ~16; reveal/click ~12-18; `visible_bounds` ~8-10; minus ~10 lines of shared functions.

**Risk and reason**

Low. The reveal loop change from 8 to 16 iterations only makes successful reveal more likely; failure paths still assert. All callers already depend on the app test-support seam. `visible_bounds` signature narrowing to `&str` matches all call sites.

**Smallest no-visible-change step and verification**

1. Move `set_field` to `app_profiles/test_support.rs` and replace its three copies; run `cargo test -p vistora --features vistora-tests app_profiles app_loading::collections`.
2. Move `reveal_element`/`visible_bounds`; update `app_events/tests.rs` and `app_events/no_vpn.rs`; run `cargo test -p vistora --features vistora-tests app_events`.

---

## 5. `library_service` test fixtures copied 3-4x

**Exact files and line ranges**

- `dup_ref` (18 lines each):
  - `src/services/library/library_service/series.rs:307-324`
  - `src/services/library/library_service/duplicate_types.rs:138-155`
  - `src/services/library/library_service/hashing/tests.rs:15-32`
  - `src/services/library/library_service/duplicates/tests.rs:8-25`
- `sizes_of`: `hashing/tests.rs:34-39`, `duplicates/tests.rs:27-32`
- `empty_hashes`: `hashing/tests.rs:41-43`, `duplicates/tests.rs:34-36`, `scan/tests.rs:13-15`
- `at_secs`: `hashing/tests.rs:11-13`, `media_ref/tests.rs:9-11`, `recently_added.rs:62-64` (inside its test module)

**Repeated evidence**

`dup_ref` is byte-for-byte identical in all four files; `sizes_of` differs only in using fully qualified `std::collections::BTreeMap` in `duplicates/tests.rs`. `empty_hashes` and `at_secs` are identical one-expression helpers duplicated across sibling test modules.

**Existing or proposed shared helper/module/signature**

Add `src/services/library/library_service/test_support.rs` under `#[cfg(test)] pub(crate) mod test_support;` in `library_service/mod.rs` (there is currently no shared library_service test support module):

```rust
pub(crate) fn at_secs(secs: u64) -> SystemTime;
pub(crate) fn dup_ref(path: &str, title: &str, year: Option<i64>, kind: MediaKind, added_at: Option<SystemTime>) -> MediaRef;
pub(crate) fn sizes_of(pairs: &[(&str, u64)]) -> BTreeMap<String, u64>;
pub(crate) fn empty_hashes() -> HashCache;
```

Import in the four sibling test modules and remove local copies. Keep `local_episode_ref` in `series.rs` and `write_pattern_file`/fixture setup in their files.

**What stays different per flow/test**

- Per-test paths, titles, years, kinds, added_at values, and expected duplicate/hash results.
- `local_episode_ref`, `at_secs` usage in recent-add ordering, and tempdir fixtures stay in their tests.
- Do not unify all `media` builders in the crate; the library `dup_ref` carries `source_label: "Local Library"` and `play_target`, unlike catalog/home builders.

**Conservative net lines saved**

~35-45. ~90 repeated lines collapse to a ~30-line module plus imports.

**Risk and reason**

Low. Pure test fixtures in one capability module; no production visibility or behavior changes.

**Smallest no-visible-change step and verification**

Move `dup_ref` first (largest and exact); run `cargo test -p vistora --lib services::library::library_service`. Then move `sizes_of`, `empty_hashes`, `at_secs`; rerun the same module.

---

## 6. `app_downloads` `h5.rs` duplicates `tests.rs` helpers

**Exact files and line ranges**

- `src/app_downloads/tests.rs:179-196` (`assert_blocking_events_off_ui`) vs `src/app_downloads/tests/h5.rs:109-129` (`assert_no_violations` + `assert_off_ui_events` — same two assertions and message shape).
- `tests.rs:115-119` (`finish_download_jobs`) vs `h5.rs:131-135` (`finish_one_job`, same three calls, different argument order).
- `tests.rs:75-88` (`write_valid_stored_torrent` returning `PathBuf`) vs `h5.rs:182-201` (same build-share-plan/torrent-bytes body, returns `(PathBuf, Vec<u8>)`).

**Repeated evidence**

`h5.rs` is a child module of `tests.rs` (`mod h5;` at `tests.rs:22`) and already imports `create_download_folder`, `open_window_action`, `test_entry`, `write_stored_torrent` from `super`. It redefines three helpers instead of using parent or parent-exposed helpers. The body of `write_valid_stored_torrent` is the same 15-line sequence in both files.

**Existing or proposed shared helper/module/signature**

- Replace `h5.rs` local `assert_no_violations`/`assert_off_ui_events` with `super::assert_blocking_events_off_ui(probe, context)`.
- Replace `finish_one_job(cx, harness)` with `super::finish_download_jobs(harness, cx)` (adjust call sites).
- Make `tests.rs`'s `write_valid_stored_torrent` return `(PathBuf, Vec<u8>)` (or add `pub(super) fn write_valid_stored_torrent_bytes(...) -> (PathBuf, Vec<u8>)` with the existing path helper delegating to it); use it from `h5.rs`. Update the three `tests.rs` call sites to destructure `(stored, _)`.

**What stays different per flow/test**

- `submit_download`, `write_seed_probe_state`, `write_fake_link_ytdlp`, share gates and per-test handlers stay in `h5.rs`.
- Download completion/cancellation fixture structs (`CompletionDownload`, `CancellationDownload`) and their probes stay in `tests.rs`.
- Keep distinct failure message context strings at each call site.

**Conservative net lines saved**

~30-35. ~40 lines of duplicate bodies disappear; ~5 lines of return destructuring/imports added.

**Risk and reason**

Low. Same module test-only helper changes; `assert_blocking_events_off_ui` is the stricter combined form and retains both violation and on-UI event checks. Verify the exact panic strings are not asserted anywhere (they are not).

**Smallest no-visible-change step and verification**

Use parent assertion/finish helpers first (smallest, no signature changes); run `cargo test -p vistora --lib app_downloads::tests`. Then share the torrent-bytes helper; rerun the same module.

---

## 7. Small E2E helper copies: `clear_search`, local `element_bounds`, search env

**Exact files and line ranges**

- `clear_search` body:
  - `tests/vistora_e2e/search/core_search.rs:117-121` (`clear_search_value`)
  - `tests/vistora_e2e/player/player_search/fallback.rs:32-38` (`clear_search_value`)
  - `tests/vistora_e2e/player/player_search.rs:22-29` (`clear_search`)
  - `tests/vistora_e2e/library/home/search.rs:76-79` inline in flow
- Local `element_bounds`:
  - `tests/vistora_e2e/settings/shortcuts.rs:18-26` vs `harness/support.rs:240-248` and `harness/ui_helpers.rs:80-91`.
- Search env URL setup:
  - `tests/vistora_e2e/harness/core.rs:19-48` (`set_loopback_env`, first six `PLAYR_*_URL`/API keys) and `50-65` (`clear_loopback_env` key list)
  - `tests/vistora_e2e/search/search_latency/mock.rs:32-54` (`set_search_env`, same six assignments) and `56-70` (`clear_search_env`, same keys plus `PLAYR_TEST_ARTWORK_HOOK`, `PLAYR_TEST_ARTWORK_DELAY_MS`, `PLAYR_TEST_ENRICH_HOLD_FILE`).

**Repeated evidence**

The clear-search helper clears the same `search_input` via `state.set_value(String::new(), window, cx)` + `window.render_frame(cx)` in four E2E modules. `settings/shortcuts.rs`'s `element_bounds` is an exact copy of support's (except `&'static str`), and is used at lines 162, 186, 769. `search_latency/mock.rs` duplicates the six URL assignments in `core.rs`.

**Existing or proposed shared helper/module/signature**

- Add to `harness/support.rs`:
  ```rust
  pub fn clear_search(window: &mut Window, view: &Entity<VistoraView>, cx: &mut App);
  ```
  Import in `core_search.rs`, `player_search.rs`, `fallback.rs`; replace inline block in `library/home/search.rs`.
- Remove local `element_bounds` in `settings/shortcuts.rs` and import `crate::harness::support::element_bounds` (after making its signature accept `&str`; already does).
- In `harness/core.rs` extract:
  ```rust
  pub(crate) fn set_search_url_env(base: &str);
  pub(crate) fn clear_search_url_env();
  ```
  `set_loopback_env` calls `set_search_url_env(mock.base())` then sets TVMaze/cache/artwork keys. `search_latency/mock.rs` calls `set_search_url_env(base)` and its `clear_search_env` calls `clear_search_url_env()` plus the extra enrichment/artwork keys. Keep `clear_loopback_env`'s TVMaze keys in `clear_loopback_env` (not in the shared URL list) so search_latency's env remains identical.

**What stays different per flow/test**

- `layout/workflow` assertions before/after clearing remain per test.
- `settings/shortcuts.rs` local `scroll_comfortably_into_view` is intentionally stronger than `support::scroll_until_visible`; keep it (or parameterize margins later) rather than swapping in the weaker helper.
- `set_loopback_env` still sets TVMaze API/cache and artwork hook keys; `set_search_env` intentionally does not. `search_latency` keeps its extra clear keys.

**Conservative net lines saved**

~25-35. Clear-search ~15; `element_bounds` ~9; env setup ~10-15.

**Risk and reason**

Low for clear-search and element bounds. Low-medium for env: keep exact key sets; a merged key list that adds TVMaze/artwork keys to search_latency or drops them from loopback would change test environment.

**Smallest no-visible-change step and verification**

1. Add `clear_search` to `support.rs`, replace four copies; run `cargo test -p vistora --features vistora-tests --test vistora_e2e search::player::player_search search::core_search library::home::search`.
2. Import `support::element_bounds` in `settings/shortcuts.rs`; run its test module.
3. Split `set_search_url_env` in `core.rs` and reuse from `search_latency/mock.rs`; run `search::search_latency` plus `search::core_search player::tv_play library::movies::explore`.

---

## 8. Duplicate HTTP test server/reader scaffolding

**Exact files and line ranges**

E2E:

- `tests/vistora_e2e/harness/mock_http.rs:74-224` (`MockServer` thread/stop/start, route matching, `read_request_target` 199-216, `write_json_response` 218-224)
- `tests/vistora_e2e/library/tv_details/mock.rs:13-137` (`MockTvMaze`: own `TcpListener` thread, stop flag, `percent_decode_query` 72-98, response routing 101-130, query assertions 132-145). It already reuses `read_request_target`/`write_json_response` at lines 127-129, so only the listener/state loop and query decoding are duplicated.

In-crate:

- `src/services/playback/subtitle_search_service/tests.rs:154-243` (`read_request` + `handle_connection` + response write)
- `src/app_playback/tests/local_subtitles.rs:16-100` (`read_mock_request`, `write_mock_response`, `start_subtitle_search_mock_server`)
- Similar request-head/range loops in `src/services/playback/range_proxy/tests/fixtures.rs:22-107` and `src/services/playback/remux_service/preflight/tests.rs:14-48`; specialized slow/range server in `remux_service/tests.rs:330-430` and `remux_service/tests/progressive_support.rs:160-230`.

**Repeated evidence**

`MockTvMaze` reimplements the listener/nonblocking/stop/thread skeleton of `harness/mock_http.rs::MockServer` (lines 25-70 vs mock_http.rs 81-116) and duplicates percent decoding/query handling not present in the harness. In-crate, `read_request` and `read_mock_request` both read until `\r\n\r\n`, parse the request line, read `Content-Length`, and collect the body; `write_mock_response` and `handle_connection` both write a `Content-Length` response with `Connection: close`. `range_proxy/tests/fixtures.rs` has a reusable `TestUpstream` struct (lines 14-87) that already generalizes the server lifecycle; `preflight/tests.rs:14-48` has a smaller `spawn_fixture` handler approach.

**Existing or proposed shared helper/module/signature**

- For E2E, add one generic constructor/route-capture option to `harness/mock_http.rs`:
  - `MockServer::start_with_handler(handler)` or `MockServer::requests()` / `MockServer::route_exact(path_predicate, body)` plus `percent_decode_query` in `mock_http.rs`.
  - Build `MockTvMaze` either as a thin wrapper around `MockServer` (recording decoded queries) or retain only `response_for_path`/`assert_clean_mock_queries` in `tv_details/mock.rs`.
- For in-crate fixtures, add `#[cfg(test)]` HTTP helpers to existing `src/services/test_support.rs`:
  ```rust
  pub(crate) struct TestHttpRequest { pub method: String, pub target: String, pub headers: HashMap<String, String>, pub body: String }
  pub(crate) fn read_http_request(stream: &mut TcpStream) -> Option<TestHttpRequest>;
  pub(crate) fn write_http_response(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]);
  ```
  Migrate `subtitle_search_service/tests.rs` and `local_subtitles.rs` first; leave `range_proxy::TestUpstream` and the slow/range remux servers as-is unless they adopt the same reader/writer.

**What stays different per flow/test**

- Route matching and scripted response bodies (TVMaze path/query rules, subtitle search step 0/1/2 sequence, OpenSubtitles JSON, remux range/status/delay behavior).
- Per-test query assertions, request counts, timing/delay gates, and socket shutdown details.
- Keep `range_proxy`'s `TestUpstream` handler model and remux's byte-rate/range-response server; only share request parsing/response header writing where identical.

**Conservative net lines saved**

~70-90 total: ~45-55 E2E (`MockServer` reuse/query capture vs `MockTvMaze`), ~25-35 in-crate for the two identical request/response readers.

**Risk and reason**

Medium. HTTP fixture code is timing-sensitive (nonblocking accept loops, read timeouts, `Content-Length`, connection close, delayed routes). A generic server must preserve stop behavior and response semantics exactly. `MockTvMaze` also needs query strings/decoding and per-query responses, not just prefix matching. Do not rewrite all range/stream servers in one step.

**Smallest no-visible-change step and verification**

1. Move `percent_decode_query` into `harness/mock_http.rs` and add exact/query-aware route support to `MockServer` (or a small `MockServer::start_with` helper); convert only `tv_details/mock.rs` while preserving `assert_clean_mock_queries`. Run `cargo test -p vistora --features vistora-tests --test vistora_e2e library::tv_details`.
2. Add `read_http_request`/`write_http_response` to `services/test_support.rs`; replace only `read_mock_request`/`write_mock_response` bodies in `local_subtitles.rs` with thin wrappers and keep its step server. Run `cargo test -p vistora --lib app_playback::tests::local_subtitles`.
3. Only if that is green, migrate `subtitle_search_service/tests.rs`; run its module.

---

## 9. Exact duplicate unit-test helper/fixture bodies

**Exact files and line ranges**

1. Duplicate test of same pure function:
   - `src/state/ui_copy.rs:92-98` and `src/components/hero/tests.rs:36-43` (`progress_caption_clamps_and_rounds`, identical assertions, both import `crate::state::ui_copy::progress_caption`).
2. `details_key` fixture:
   - `src/services/metadata/metadata_service/cache/tests.rs:28-33` and `.../cache/tests/ttl_cap.rs:68-73` (child module can use `super::details_key` if made `pub(super)` or moved to a small helper).
3. `autoplay_series_ref` (8 lines each, identical):
   - `src/state/details_state/tests.rs:12-21`
   - `src/player_shell/autoplay/tests.rs:18-27`
   - `src/app/tests.rs:19-28`
4. `explore_test_media` (5 lines each, identical, both `#[cfg(feature = "vistora-tests")]`):
   - `src/state/search_state/test_support.rs:5-11`
   - `src/state/explore_state/tests.rs:5-11`
5. `watchlist_enrichment_history` (13 lines each, identical):
   - `src/state/history_state.rs:155-172` (inside `#[cfg(test)] mod tests`)
   - `src/state/watchlist_state/tests.rs:15-33`
6. Backup envelope builder:
   - `src/app_profiles/storage/tests.rs:29-48` (`write_backup(path, settings)`) and `50-68` (`write_backup_without_settings`); the same 12-line `json!` envelope appears twice in one file.

**Repeated evidence**

All six are exact bodies (ignoring whitespace), not near variants. `progress_caption_clamps_and_rounds` is literally the same assertions against the same function in two modules. `write_backup`/`write_backup_without_settings` differ only in the `"settings"` field's presence.

**Existing or proposed shared helper/module/signature**

- Delete one `progress_caption_clamps_and_rounds` copy (keep the one in `state/ui_copy.rs`, where the function lives; `hero/tests.rs` then no longer imports unused `progress_caption`).
- Make `cache/tests.rs` `pub(super) fn details_key` and delete `ttl_cap.rs`'s copy (child module can call `super::details_key`).
- Add `#[cfg(test)]` helper in existing `src/services/test_support.rs`:
  ```rust
  pub(crate) fn autoplay_series_ref(episode_label: Option<&str>) -> MediaRef;
  pub(crate) fn history_fixture(title: &str, kind: MediaKind, position_secs: Option<u64>, duration_secs: Option<u64>) -> HistoryItem;
  ```
  Provide `autoplay_series_ref` directly and use it from the three modules; for history, either add `history_fixture` to `services/personalization/history_service` test support or expose `history_state::tests::watchlist_enrichment_history` through a shared state test helper. Keep the function returning a base `HistoryItem` and let callers override fields (`..` not available on struct update? yes struct update syntax works on `HistoryItem` if fields public in crate; tests already use struct literals).
- Expose `explore_test_media` from one state test support location (`#[cfg(all(test, feature = "vistora-tests"))]` helper) and delete the other copy; or have `explore_state/tests.rs` import `super::super::search_state::test_support::explore_test_media` only if visibility is widened `pub(super)`—simplest is one small `state/test_support.rs` under cfg.
- In `app_profiles/storage/tests.rs`, add `fn backup_envelope(settings: Option<Value>) -> Value` (or `write_backup_envelope(path, Option<Value>)`) used by both writers.

**What stays different per flow/test**

- Per-test titles, years, kinds, positions, durations, and additional fields.
- `write_backup` callers may pass different settings payloads; only the envelope shape is shared.
- `autoplay_series_ref` is only the fixed `"Dark"` series fixture; do not turn it into a generic MediaRef builder that hides per-test title/kind setup.
- Do not merge `media` builders across different capabilities (`catalog_service` `media` sets catalog source/quality/seeds; `library_service` `dup_ref` sets local source/play_target; `pages/home` `media` sets genres; `collections` `media` sets play_target). Their defaults differ for a reason.

**Conservative net lines saved**

~40-50 (`progress_caption` 7, `details_key` 6, `autoplay_series_ref` ~16, `explore_test_media` 5, `watchlist_enrichment_history` ~12, backup envelope ~10; minus helper/import lines).

**Risk and reason**

Low. Pure test fixtures and one exact duplicate test. No production code touched.

**Smallest no-visible-change step and verification**

Remove duplicate test + `details_key` copy first, then move one shared fixture at a time. Verify: `cargo test -p vistora --features vistora-tests --lib state:: components::hero services::metadata::metadata_service::cache services::test_support app_profiles::storage` (or full lib test suite).

---

## 10. Production truncation/ellipsis and control-text sanitize helpers

**Exact files and line ranges**

- `src/services/downloads_service.rs:605-618` `bound_title`: collapse whitespace (`split_whitespace().collect::<Vec<_>>().join(" ")`), then if over budget keep `max_chars - 1` chars + `…`.
- `src/pages/downloads/formatting.rs:64-72` `bounded_display`: byte-for-byte same collapse+truncate algorithm as `bound_title`, different name/module.
- `src/components/search_panel.rs:445-452` `truncate_display`: same truncation tail without whitespace collapse; returns original when within budget.
- `src/services/system/diagnostics_service.rs:54-61` inline in `webview_status_line`: flattens whitespace, takes 80 chars, appends `…` if flat count > 80 (one-char difference at exactly 81 chars from `bounded_display`; leave exact behavior unless parameterized).
- `src/services/playback/subtitle_search_service.rs:401-409` `clean_display_text`: filter control chars, `take(max_chars)`, trim.
- `src/services/playback/player_preferences.rs:1044-1053` `sanitize_text`: byte-for-byte same as `clean_display_text`.
- `src/services/playback/player_preferences.rs:1054-1063` `sanitize_filter_text`: maps control chars to spaces, collapses whitespace, truncates without ellipsis — related but distinct; keep separate unless generalized carefully.

**Repeated evidence**

`bound_title` and `bounded_display` are exact duplicates. `truncate_display` repeats the same `chars().count() <= max` / `take(max-1)` / push `…` algorithm. `clean_display_text` and `sanitize_text` are exact duplicates.

**Existing or proposed shared helper/module/signature**

Add `src/services/text.rs` (`pub(crate) mod text;` in `src/services/mod.rs`; no new dependency) or equivalent small helper module with pure functions:

```rust
pub(crate) fn collapse_whitespace(text: &str) -> String;
pub(crate) fn truncate_chars(text: &str, max_chars: usize) -> String;
pub(crate) fn collapse_and_truncate(text: &str, max_chars: usize) -> String;
pub(crate) fn sanitize_control_text(raw: &str, max_chars: usize) -> String;
```

- `downloads_service::bound_title` → `collapse_and_truncate`
- `downloads/formatting::bounded_display` → `collapse_and_truncate`
- `search_panel::truncate_display` → `truncate_chars` (no whitespace collapse)
- `subtitle_search_service::clean_display_text` and `player_preferences::sanitize_text` → `sanitize_control_text`
- Leave diagnostics' 80-char + ellipsis-at-81 behavior unchanged in the first step; it can call `collapse_whitespace` if desired.

**What stays different per flow/test**

- Whether whitespace is collapsed before truncation (`bounded_display` yes; `truncate_display` no; downloads title yes).
- Whether control characters are stripped (`clean_display_text`/`sanitize_text`) or replaced with spaces and flattened (`sanitize_filter_text`); do not merge the latter without its own exact tests.
- Diagnostics' exact 80/81-char boundary and `"Build failed: "` prefix.
- Distinct byte formatters (`services/profile/storage_service.rs:34-49` KiB/MiB, `state/player_ui_state/info.rs:417-435` KB/MB precision, `pages/downloads/formatting.rs:18-38` KB rounded downloads) stay separate; their outputs differ at boundaries and are pinned by tests (`info.rs:661-681`, `pages/downloads/tests.rs:13-22`). Do not merge them.

**Conservative net lines saved**

~15-20. Five local helpers (~50 lines) become three shared helpers (~33 lines) plus imports; value is also one tested truncation/sanitization contract instead of four drifting copies.

**Risk and reason**

Low for pure functions. Existing tests pin outputs: `pages/downloads/tests.rs:273-277` (`bounded_display`), `components/search_panel.rs:489-494` (`truncate_display`), `subtitle_search_service/tests.rs` sanitize tests, `player_preferences.rs` tests. Unicode char counting must remain char-based, not byte-based.

**Smallest no-visible-change step and verification**

1. Add `src/services/text.rs` with `collapse_and_truncate` and replace `bound_title` and `bounded_display` (exact duplicate behavior).
2. Run `cargo test -p vistora --lib pages::downloads services::downloads_service`.
3. Add `truncate_chars` and migrate `search_panel`; add `sanitize_control_text` and migrate `clean_display_text`/`sanitize_text`; run `components::search_panel services::playback::subtitle_search_service services::playback::player_preferences`.
4. Full pre-handoff checks: `cargo fmt --all -- --check`, `cargo clippy -p vistora --all-targets --features vistora-tests -- -D warnings`, `cargo test -p vistora --features vistora-tests`.

---

## 11. Production pluralization conditionals

**Exact files and line ranges**

Multi-line `if count == 1` label constructions:

- `src/pages/history.rs:31-35` (`"1 play"` / `"{n} plays"`)
- `src/pages/statistics.rs:202-207` (movie/episode `s` suffix), `260` (`y`/`ies`), `284-288` (`1 play` / `{n} plays`)
- `src/pages/tv_shows/render.rs:17-21` (`episode`/`episodes`)
- `src/pages/tv_shows/local.rs:175-179` (`episode`/`episodes`)
- `src/pages/library/series.rs:64-68` (`episode`/`episodes`)
- `src/pages/player_menu_panel/chapters.rs:25-26` (`chapter`/`chapters`)
- `src/pages/player_menu_panel/bookmarks.rs:25-26` (`bookmark`/`bookmarks`)
- `src/pages/downloads/formatting.rs:99-101` (`peer`/`peers`)
- `src/pages/library.rs:50-55` (`folder`/`folders`)
- `src/pages/library/highlights.rs:67-70` (`play{}` suffix)
- `src/pages/explore/header.rs:25,59` (`title`/`titles`)
- `src/pages/watchlist.rs:114-118` (`title{}` suffix)
- `src/pages/explore/header.rs` above; `src/components/page_chrome.rs:89-92` (`entr{}` suffix)
- `src/components/collections.rs:42-48` (`1 title` / `{n} titles`)
- `src/components/collections.rs` above; `src/state/player_ui_state/info.rs:472-478` (`1 channel` / `channels`)
- `src/services/profile/storage_service/backup.rs:27-32` (`count_phrase`)
- `src/services/library/library_service/duplicate_types.rs:106-111` (local `plural` helper and its use in `line()`)

**Repeated evidence**

The same singular/plural conditional is written inline 19 times across pages/components/services, including two private helpers (`count_phrase` and `plural`) with the same comparison. `history.rs` and `statistics.rs` duplicate the exact `play`/`plays` label.

**Existing or proposed shared helper/module/signature**

Put in the shared text helper module from Finding 10 (or `src/state/ui_copy.rs` if keeping UI copy separate; `services/text.rs` lets services/profile/backup use it too):

```rust
pub(crate) const fn plural<'a>(is_singular: bool, one: &'a str, many: &'a str) -> &'a str {
    if is_singular { one } else { many }
}
```

Use it as `plural(count == 1, "episode", "episodes")` or `format!("{count} {}", plural(count == 1, "chapter", "chapters"))`; for suffix forms use `plural(count == 1, "", "s")` / `plural(count == 1, "y", "ies")`. Replace `count_phrase`'s inner conditional and `duplicate_types`'s local `plural`. Optionally add `count_label(count: usize, one: &str, many: &str)` only if it stays simple; the bool-parameter form works for both `usize` and `u32` counters without casts.

**What stays different per flow/test**

- All surrounding sentence structure, punctuation, capitalization, and prefixes (`"tracked play{}"`, `"Across {} tracked entr{}"`, `"1 channel"`, `"N live peers"`).
- Keep `play_count` formatting in `history`/`statistics` exact strings; if wanted, one `ui_copy::play_count_label` can replace the two duplicated blocks, but do not normalize other labels into it.
- Do not change always-plural strings as part of this helper (`player_episodes.rs:340` `format!("{} episodes", ...)`, `settings/storage.rs:51` `({files} files)`, `diagnostics_service.rs:106` `live peers`). Those are visible copy questions, not no-visible-change refactors; note them separately if fixing copy is desired.

**Conservative net lines saved**

~20-30. ~19 sites; helper ~5-8 lines; imports; most savings come from multi-line `if/else` -> one expression (tv shows, library, collections, chapters/bookmarks, statistics, history, backup, duplicate_types).

**Risk and reason**

Low. The helper only chooses between two string literals; exact output is unchanged at every site. Risk is copy drift if someone uses it to fix unrelated grammar bugs at the same time; keep the refactor mechanical.

**Smallest no-visible-change step and verification**

1. Add `plural` and convert one capability group (e.g. `player_menu_panel/chapters.rs`, `bookmarks.rs`, `downloads/formatting.rs`) first.
2. Run existing copy tests: `cargo test -p vistora --lib pages::history pages::statistics pages::player_menu_panel components::page_chrome components::collections services::profile::storage_service services::library::library_service::duplicate_types`.
3. Full pre-handoff checks as above.

---

## Checked and deliberately left separate

- **Byte formatters**: `src/services/profile/storage_service.rs:34-49` (binary KiB/MiB, truncating tenth), `src/state/player_ui_state/info.rs:417-435` (KB/MB with rounding promotion and hundredths), `src/pages/downloads/formatting.rs:18-38` (download KB with carry rounding). Outputs and tests differ; merging would change visible strings.
- **Time/duration formatters**: `state/player_ui_state/seek.rs:14-29` `format_clock` (`m:ss`, float floor, invalid -> `0:00`), `services/personalization/history_service/progress.rs:111-124` `format_position` (`mm:ss` with leading zero, `None` -> empty), `components/poster_card/labels.rs:74-80` `format_runtime_secs` (`h m` / `min`), `services/personalization/stats_service.rs:272-286` `format_tracked_duration` (`h m` / `m` / `s`). Distinct contracts; do not merge.
- **Page/nav labels**: `components/nav.rs:13-56` (`Movies`, `My list`), `state/navigation_state.rs:73-95` (`Activity`, `Local library`, `Back to ...`), `services/system/command_palette/commands.rs:83-97` (`Explore`, `Watchlist`, `Statistics`). Each surface intentionally has its own labels; merging would change visible copy.
- **Fixture profile selection**: `tests/vistora_e2e/harness/fixture.rs:161-257` methods create/seed profiles but do not select them. Many tests run the default profile without calling `select`; other tests explicitly call `seed::select_profile` after seeding. Do not make `fixture.shell()`/`fixture.seeded()` auto-select; that would change which profile boots in flows that currently rely on the default profile. A separate convenience method could be added later, but it is not pure deduplication.
- **Buttons/components with similar styling**: `components/controls.rs:15-44` `primary_button`/`secondary_button` vs `components/poster_card/buttons.rs:15-29` `cream_button` are presentation components with different sizing/variant contracts; not formatting helpers.
- **Diagnostics 80-char truncation**: `services/system/diagnostics_service.rs:54-61` is close to `bounded_display` but has a different boundary at exactly 81 chars; leave behavior pinned unless its tests are updated deliberately.

## Tests asserting implementation details vs behavior (do not over-abstract)

- **E2E player menu protocol** (`tests/vistora_e2e/player/player_tracks.rs:16-96`) deliberately asserts exact WebView menu script JSON (`window.__vistora?.setMenu(...)`), payload keys (`kind`, `can_embed`, absence of `position`), and trigger checked state. That is a cross-surface implementation contract for the WebView player; keep these helpers local and do not fold them into generic rendered-state helpers.
- **Inline download runtime tests** (`src/app_downloads/tests.rs:157-177`, `947-1040`, etc.) assert `downloads_runtime.active_ids()`, persisted entry fields, thread IDs, and shutdown ordering. These are white-box invariants for background work, appropriate where they are; moving them into shared UI helpers would hide their setup and weaken failure messages.
- **Inline player shortcut/admin state fixtures** (`src/app_events/tests.rs:24-55` `seed_player`, `601-636` `seed_bookmark_player`) assign `view.player_ctl.ui` and page directly, then exercise keyboard behavior through the window. Each test sets different chapters/capabilities/menus; do not collapse these into one generic player fixture.
- **Rendered assertions are the behavior layer**: `harness/core.rs:138-252` and many `tests/vistora_e2e/**` combine `view.read(cx)` test-API checks with rendered `ElementId`/label/visibility checks. When reusing `assert_player_*` or extracting click/visibility helpers, keep the rendered assertions and flow-specific copy/status checks; do not replace them with state reads.
- **Duplicate pure-function test**: `components/hero/tests.rs:36-43` duplicates `state/ui_copy.rs:92-98` exactly against the same imported function. Removing one copy loses no coverage because the function has one implementation and both tests assert identical values; keep the test in the function's home module (`ui_copy.rs`).
