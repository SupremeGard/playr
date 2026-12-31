# Stage 1 e2e test reuse: harness `ui_helpers` merge and serve/back hooks

## Summary

- Base commit: `e985667` (`fix(vistora): promote rounded download byte units`).
- Date: 2026-12-31.
- Scope: test-only changes under `crates/vistora/tests/vistora_e2e` for Stage 1 items
  #6 and #7 in `docs/maintainability/evidence/reusability-stage0/tests-formatting.md`.
  No commit or push. Unrelated working-tree edits from other Stage 1 items were left
  untouched.
- Net line change for the e2e files: `+288 / -507` (`-219` lines).
- No production, dependency, assertion-semantics, or fixture change.

## Item #6: merge `harness/ui_helpers.rs` into `harness/support.rs`

Changed files (all under `crates/vistora/tests/vistora_e2e/`):

- `harness/support.rs` (+138): moved the four unique helpers
  (`open_search_page_via_palette`, `open_settings_from_menu`, `input_value`,
  `text_input_with_value`); added `assert_element_visible` for `&ElementId` call sites;
  added `scroll_until_visible_loose` plus its private `scroll_anchor_id_visible`.
- `harness/ui_helpers.rs` (-209): deleted.
- `harness/mod.rs` (-1): removed `pub(crate) mod ui_helpers;`.
- `settings/preferences.rs` (+14/-14): imports from `support`, calls
  `scroll_until_visible_loose` for dynamic `ElementId` targets.
- `settings/tabs.rs` (+6/-6): same migration, including the qualified
  `open_shell_window_sized` call.
- `settings/profiles.rs` (+3/-4): imports from `support`, calls
  `scroll_until_visible_loose`.
- `settings/mod.rs` (+1/-1): calls `scroll_until_visible_loose` for the settings tab bar.
- `settings/pin.rs` (+3/-3): uses `assert_element_visible` with `&ElementId`.
- `settings/shortcuts.rs` (+1/-1): imports from `support`.
- `shell/chrome.rs` (+11/-11): imports `support`, uses `assert_element_visible` for
  `&ElementId` assertions.
- `shell/palette.rs` (+1/-1): imports `support`.
- `search/input.rs` (+1/-1): imports `support`.
- `player/transport.rs` (+3/-3): imports `support`, calls `scroll_until_visible_loose`.
- `library/watchlist.rs` (+6/-6): imports `support`, uses `assert_element_visible`.

Behavior notes:

- The two scroll helpers were compared before migration and kept distinct:
  - `support::scroll_until_visible` is unchanged: `&str` id, up to 12 iterations,
    requires a comfortable viewport band (top >= 90 px, bottom <= viewport - 30 px),
    and chooses a comfortably inside anchor.
  - The old `ui_helpers::scroll_until_visible` is preserved verbatim in behavior as
    `support::scroll_until_visible_loose`: `&ElementId` id, up to 6 iterations, requires
    only `visible()`, and anchors on any visible element inside `page-scroll` as before.
  - All previous dynamic `ElementId` callers (`settings/mod.rs`, `settings/tabs.rs`,
    `settings/profiles.rs`, `settings/preferences.rs`, `player/transport.rs`) call
    `scroll_until_visible_loose`, so no comfort-check behavior was silently swapped.
- `assert_element_visible` preserves the old `ui_helpers::assert_id_visible(&ElementId)`
  check and message; string call sites keep using `support::assert_id_visible(&str)`.
- `click_id`, `click_expect_page`, `open_shell_window`, `open_shell_window_sized`, and
  `element_bounds` now resolve to the existing `support` definitions.
- Item #6 line change: `+188 / -261` (`-73` lines).

## Item #7: reuse `harness/core.rs` serve/back hooks

Changed files (all under `crates/vistora/tests/vistora_e2e/`):

- `harness/core.rs` (+26): added `queue_stream_remux` and `deliver_stream_remux` with
  the same `VistoraView::test_*` forwarding as the removed local wrappers.
- `library/home/metadata.rs` (+37/-108): removed `queue_scripted_serve`,
  `deliver_scripted_serve`, `reset_scripted_serve`, and `back_to_metadata_details`;
  uses `core::{queue_serve, deliver_serve, reset_serve, back_from_player}`. Its
  `assert_metadata_*` wrappers now call `core::{assert_player_loading,
  assert_player_failed_no_source, assert_player_serving_fallback}` and keep the
  metadata-specific status assertion (`"Looking for a playable source"`) and flow
  statuses in core (`"No playable source found"`, `"Embedded player unavailable"`).
- `library/tv_details/play.rs` (+7/-94): removed local `queue_serve`,
  `deliver_pending_serve`, `queue_stream_remux`, `deliver_pending_stream_remux`, and
  `back_to_details`; imports the core equivalents. `assert_loading_player_state` now
  calls `core::assert_player_loading` and keeps the flow-specific S01E01 episode label
  and exact status `"Starting “The O.C.” over the torrent engine…"`.
- `library/tv_details/back.rs` (+9/-12): uses core `queue_serve`, `deliver_serve`,
  `back_from_player`, and top-level `reset_serve` instead of `play` wrappers and inline
  reset; keeps its VPN payloads and assertions.
- `library/tv_details/mkv.rs` (+9/-7): import/call-site update for the core hooks after
  the `play` wrappers were removed; keeps all MKV/remux payloads and assertions.
- `player/player_search/fallback.rs` (+12/-25): removed local `queue_serve`; replaced
  inline serve/stream-remux/reset hook calls with core `queue_serve`, `deliver_serve`,
  `queue_stream_remux`, `deliver_stream_remux`, and `reset_serve`; keeps all flow payloads,
  titles, statuses, assertions, and the inline back-click flow unchanged.
- Item #7 line change: `+100 / -246` (`-146` lines).

Behavior notes:

- Flow-specific status strings, titles, payloads, and assertion checks remain in their
  flow files; differences are not hidden in core helpers.
- `core::back_from_player` adds `assert_single_player_back` before clicking Back. That
  strict check is now also exercised by metadata and `tv_details` back flows; the tests
  pass.
- `fallback.rs` moves its final `test_reset_serve_outcomes` call out of the
  `update_window` closure to a top-level `core::reset_serve(cx, view)` immediately after
  the closure (before `run_until_parked`), with the same test semantics.

## Verification

Commands ran from `/home/playground/Projects/playr`.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; no output |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked --no-run` | exit 0; compiled e2e test binary |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked` | exit 0; 106 passed, 0 failed, 0 ignored; finished in 304.84s |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings |
| `git diff --check -- crates/vistora/tests/vistora_e2e` | exit 0; no output |

Focused coverage included in the full `vistora_e2e` run: `shell::*`, `settings::*`,
`search::*`, `player::transport`, `player::player_search::*`,
`library::home::metadata`, `library::tv_details::*`, and `library::watchlist`
(55 matching tests in the run, all passed). The full run included
`library::home::metadata::home_metadata_trending_card_flow`,
`library::tv_details::tv_details_flow`, `library::watchlist::watchlist_toggle_flow`,
`player::transport::player_command_flow`, `player::player_search::fallback::*`,
`settings::preferences::*`, `settings::tabs::*`, `settings::pin::*`,
`settings::shortcuts::*`, `shell::chrome::*`, `shell::palette::*`,
`search::input::*`, and `search::search_latency::*`.

## UNTESTED

- No commit or push was made, so per-item commit separation is reported in this file only.
- Separate e2e targets `vistora_player_fallback` and `vistora_embedded_open` were not
  executed; they were compiled by `cargo clippy --all-targets`.
- Native-player feature combinations (`native-player`) and non-Linux platforms were not
  run for this test-only change.
- Non-e2e test targets were not modified; the full crate/lib suite was not rerun for
  these test-only edits beyond the commands above.
