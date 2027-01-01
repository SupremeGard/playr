# VISTORA e2e suite merge verification (2026-12-29)

Environment: Linux x86_64, `xvfb-run -a`, branch `chore/maintainability-pass`.
Work was test-only. Production code, dependencies, and `vendor/` were unchanged.

## Baseline runs (before merge)

Commands:

```bash
INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_ui --locked
INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_redesign_ui --locked
```

| Suite | Run 1 | Run 2 | Run 3 | Flakes |
| --- | ---: | ---: | ---: | --- |
| `vistora_ui` | 126.07 s | 130.23 s | 128.20 s | none |
| `vistora_redesign_ui` | 467.69 s | 475.55 s | 481.13 s | none |

Each run reported `1 passed; 0 failed`.

## Flow and assertion inventory

- Old suite files: 75. New suite files: 80 (including `harness/fixture.rs` and
  `player/player_fullscreen/chrome.rs`).
- Old top-level test functions: 2 single sequential tests. New isolated tests: 97.
- Static `assert*`, `expect`, and `unwrap` call sites in old suites: 2206.
  New suite: 2210 (the original assertion call sites remain plus 4 fixture
  setup `expect` calls).
- Every flow is serialized by the fixture mutex and receives fresh state, empty
  library, downloads, TVMaze cache, and per-test `TMPDIR`; `HOME`,
  `XDG_CACHE_HOME`, `XDG_CONFIG_HOME`, and `XDG_DATA_HOME` resolve to a process
  run root. Environment is snapshot/restored on normal return and panic, TMDB
  caches/counters are reset, and mocks stop before the fixture drops. Shared
  process env, GPUI context, caches, network mocks, and background tasks are
  documented in the fixture and flow tests.
- Flows that span a stateful multi-step user interaction stay grouped only where
  splitting would lose setup state: `tv_details_flow`, `downloads_features_flow`,
  the first-window `home_seeded_actions_flow`, player serve/remux, options panel
  groups, subtitle load, core explore/TV/search-recents, and the legacy
  PIN/settings/shortcuts/watchlist/player chains. No assertion was removed or
  weakened to make grouping or splitting pass.

## Coverage mapping

### Original `vistora_ui` flows

| Original flow | New test / location |
| --- | --- |
| `desktop_shell_navigation_flow` | `shell::chrome::desktop_shell_navigation_flow` |
| `inline_search_flow` | `shell::chrome::header_search_flow` (same flow, now opens Settings prerequisite) |
| `sidebar_and_notifications_flow` | `shell::chrome::sidebar_and_notifications_flow` |
| `narrow_shell_flow` | `shell::chrome::narrow_shell_flow` |
| `palette_open_filter_enter` | `shell::palette::palette_open_filter_enter` |
| `palette_escape_and_click` | `shell::palette::palette_escape_and_click` (fresh palette command prerequisite) |
| `narrow_tiled_palette_keeps_player_video_height` | `shell::palette::narrow_tiled_palette_keeps_player_video_height` |
| `pin_gate_flow` | `settings::pin::pin_gate_flow` |
| `search_idle_duplicate_input` | `search::input::search_idle_duplicate_input` |
| `watchlist_toggle_flow` | `library::watchlist::watchlist_toggle_flow` |
| `settings_save_flow` | `settings::preferences::settings_save_flow` |
| `settings_transfer_flow` | `settings::preferences::settings_transfer_flow` |
| `settings_capture_flow` | `settings::preferences::settings_capture_flow` |
| `player_command_flow` | `player::transport::player_command_flow` |
| `shortcuts_accessibility_flow` | `settings::shortcuts::shortcuts_accessibility_flow` |

### Original `vistora_redesign_ui` flows

| Original flow | New tests / locations |
| --- | --- |
| `shell::shell_navigation_and_avatar_menus` | `shell::navigation::shell_navigation_and_avatar_menus` |
| `shell::search_width_and_header_controls_flow` | `shell::search::search_width_and_header_controls_flow` |
| `shell::search_task_handles_bounded_and_debounce_canceled` | `shell::search::search_task_handles_bounded_and_debounce_canceled` |
| `shell::narrow_resize_flow` | `shell::responsive::narrow_resize_flow` |
| `shell::phone_search_flow` | `shell::inline::phone_search_flow` |
| `shell::inline_search_flow` | `shell::inline::inline_search_flow` |
| `shell::legacy_search_via_palette_flow` | `shell::inline::search_via_palette_flow` |
| `shell::settings_status_toast_flow` | `settings::shell_settings::settings_status_toast_flow` |
| `shell::tmdb_key_snapshot_avoids_disk_reads` | `settings::shell_settings::tmdb_key_snapshot_avoids_disk_reads` |
| `player_search::player_search_flow` | `player::player_search::click_typing_enter_flow`, `direct_player_commands_dismiss_header_search_flow`, `slash_layout_escape_and_row_flow`, `stale_focus_on_player_entry_flow`, `local_enter_flow`; `player::player_search::fallback::avi_fallback_slash_flow`, `serve_and_remux_slash_flow`; `player::player_search::fullscreen_focus::fullscreen_from_header_control_keeps_root_keys_flow` |
| `player_back::player_back_flow` | `player::player_back::player_back_flow` |
| `player_fullscreen::player_fullscreen_flow` | `player::player_fullscreen::{fullscreen_layout_flow, compositor_exit_inversion_flow, external_entry_inversion_flow, windowed_chrome_fade_geometry_flow, compact_playing_controls_flow, loading_playing_controller_parity_flow, responsive_player_geometry_flow, windowed_loading_error_geometry_flow, overlay_arrow_controls_flow}` |
| `player_feel::player_feel_flow` | `player::player_feel::{rapid_seek_accumulation_flow, controls_wake_volume_flow, seek_hover_preview_flow, speed_hold_flow, goto_time_wheel_and_feedback_flow, options_panel_flow_1280, options_panel_flow_1024, compact_volume_slider_flow}`; `player::player_feel::player_tracks::tracks_panel_subtitle_load_flow` |
| `home::home_loading_and_empty_flow` | `library::home::loading::home_loading_and_empty_flow` |
| `home::home_finished_flow` | `library::home::finished::home_finished_flow` |
| `home::home_seeded_sections_flow` | `library::home::sections::home_seeded_sections_flow` |
| `home::home_seeded_actions_flow` | `library::home::actions::{home_seeded_actions_flow, home_seeded_focus_and_keyboard_flow}`; `library::home::metadata::home_metadata_trending_card_flow` |
| `home::home_search_local_flow` | `library::home::search::home_search_local_flow` |
| `home::home_overlay_and_scroll_flow` | `library::home::overlay::home_overlay_and_scroll_flow` |
| `home::home_reduced_motion_flow` | `library::home::reduced_motion::home_reduced_motion_flow` |
| `tv_shows::tv_shows_flow` | `library::tv_shows::{tv_shows_flow, tv_shows_empty_flow}` |
| `tv_shows::tv_shows_responsive_flow` | `library::tv_shows::tv_shows_responsive_flow` |
| `tv_details::tv_details_flow` | `library::tv_details::tv_details_flow` |
| `movies::movies_flow` | `library::movies::seeded::seeded_movies_flow`, `empty::empty_and_no_key_flow`, `remote::remote_states_flow`, `keyboard::keyboard_focus_flow`, `responsive::responsive_layout_flow` |
| `movies::filters_panel_flow` | `library::movies::filters::filters_panel_flow` |
| `back_navigation::back_navigation_flow` | `library::back_navigation::home::{home_back_and_keyboard_flow, responsive_back_flow}`, `catalog::{continue_watching_back_flow, movies_back_flow, tv_shows_back_flow, watchlist_back_flow}`, `history::{history_origin_back_flow, search_results_back_flow}`, `nested::{nested_details_back_flow, collection_back_flow}` |
| `search_latency::search_latency_flow` | `search::search_latency::{search_latency_catalog_ready_before_slow_enrichment, search_latency_superseded_search_stops_enrichment, search_latency_local_survives_catalog_failure, search_latency_tmdb_enrichment_after_ready, search_latency_catalog_failure_without_local_is_failed, search_latency_catalog_failure_with_failing_tmdb_stays_failed, search_latency_catalog_failure_with_tmdb_rows_stays_failed}` |
| `core_flows::core_flows` | `library::movies::explore::core_explore_flow`; `player::tv_play::core_tv_play_flow`; `search::core_search::{core_search_recents_flow, core_search_mixed_playable_and_metadata_flow, core_search_metadata_only_query_flow}` |
| `downloads::downloads_flow` | `downloads::{downloads_seeded_flow, downloads_empty_flow}` |
| `downloads::downloads_features_flow` | `downloads::downloads_features_flow` |
| `downloads::downloads_restore_flow` | `downloads::{downloads_restore_always_flow, downloads_restore_ask_flow}` |

### File relocation summary

- `harness/`: `common.rs` (from `tests/common/mod.rs`), `seed.rs`, `support.rs`,
  `mock_http.rs`, `core.rs` (`core_flows/mod.rs`), `ui_helpers.rs` (old
  `vistora_ui/support.rs`), `fixture.rs` (new isolation harness).
- `shell/`: both suites' shell/palette flows, including old `shell.rs` as
  `chrome.rs` and old `palette.rs` as `palette.rs`.
- `search/`: old `search.rs` as `input.rs`, `core_flows/search.rs` as
  `core_search.rs`, and `search_latency/` unchanged in structure.
- `player/`: both suites' player flows; old `player.rs` as `transport.rs`,
  `core_flows/tv_play.rs` as `tv_play.rs`, plus the existing player search,
  fullscreen, feel, and tracks modules.
- `settings/`: old `settings.rs` as `preferences.rs`, old `pin.rs`, old
  `shortcuts.rs`, and old `shell/settings.rs` as `shell_settings.rs`.
- `library/`: both suites' home, movies, TV, back-navigation, and watchlist
  modules, including `core_flows/explore*.rs` under `movies/`.
- `downloads/`: old `downloads.rs` as `downloads/mod.rs`.
- Deleted only aggregate wrappers/suite entrypoints replaced by isolated tests;
  no flow assertion was deleted. `back_navigation/flow.rs` was an aggregate
  wrapper with no assertions of its own.

## After: isolated `vistora_e2e`

Command:

```bash
INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked
```

Five consecutive runs on the committed test tree:

| Run | Result | Test time |
| --- | --- | ---: |
| 1 | 97 passed; 0 failed | 442.27 s |
| 2 | 97 passed; 0 failed | 438.62 s |
| 3 | 97 passed; 0 failed | 443.53 s |
| 4 | 97 passed; 0 failed | 433.39 s |
| 5 | 97 passed; 0 failed | 437.28 s |

Median 438.62 s, range 433.39-443.53 s. No flakes or failures. The old combined
baseline median was 605.78 s across two separate processes (593.76 / 605.78 /
609.33 s); the merged suite is faster on the same host while running isolated
flows serially.

## Failure-injection checks

Three important flows were temporarily broken in their committed test files,
run individually, confirmed to fail with the flow named, then restored byte-for-byte.
Command shape:
`xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked <flow> -- --exact --nocapture`.

| Broken flow | Temporary change | Result | Restored |
| --- | --- | --- | --- |
| `settings::pin::pin_gate_flow` | expected `Some("Incorrect PIN")` changed to `Some("BROKEN EXPECTED PIN")` | FAILED, exit 101, `left: Some("Incorrect PIN") right: Some("BROKEN EXPECTED PIN")`, 1.46 s | yes |
| `shell::chrome::desktop_shell_navigation_flow` | initial `Page::Home` expectation changed to `Page::Settings` | FAILED, exit 101, `left: Home right: Settings`, 1.09 s | yes |
| `player::player_fullscreen::fullscreen_layout_flow` | fullscreen assertion inverted with `BROKEN f enters OS fullscreen` | FAILED, exit 101, panicked with the flow assertion, 1.93 s | yes |

Raw output: `target/vistora-e2e/break-tests.log` (local ignored evidence).

## Final checks

All commands ran from the repository root on 2026-12-29 after the merge and
documentation changes, except the five-run loop which ran on the final test tree.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | PASS, exit 0 |
| `cargo clippy -p playr --all-targets --locked -- -D warnings` | PASS, exit 0 |
| `cargo clippy -p playr --no-default-features --lib --locked -- -D warnings` | PASS, exit 0 |
| `cargo clippy -p playr --locked --all-targets --features frontend-api -- -D warnings` | PASS, exit 0 |
| `cargo clippy -p playr --no-default-features --features frontend-api --all-targets --locked -- -D warnings` | PASS, exit 0 |
| `cargo clippy -p vistora --all-targets --locked -- -D warnings` | PASS, exit 0 |
| `cargo clippy -p vistora --features vistora-tests --all-targets --locked -- -D warnings` | PASS, exit 0 |
| `cargo clippy -p vistora --features native-player --all-targets --locked -- -D warnings` | PASS, exit 0 |
| `cargo clippy -p vistora --features native-player,vistora-tests --all-targets --locked -- -D warnings` | PASS, exit 0 |
| `INSTA_UPDATE=no cargo test -p playr --locked` | PASS: 671 lib, 0 bin, 117 CLI, 7 doc |
| `cargo test -p playr --locked --no-default-features --lib` | PASS: 625 |
| `cargo test -p playr --locked --features frontend-api --lib` | PASS: 671 |
| `cargo test -p playr --locked --no-default-features --features frontend-api --lib` | PASS: 625 |
| `xvfb-run -a cargo test -p vistora --locked --lib` | PASS: 1638 passed, 1 ignored |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked` | PASS: 1864 passed, 1 ignored |
| `xvfb-run -a cargo test -p vistora --features native-player --lib --locked` | PASS: 1767 passed, 1 ignored |
| `xvfb-run -a cargo test -p vistora --features native-player,vistora-tests --lib --locked` | PASS: 1994 passed, 1 ignored |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_player_fallback --locked` | PASS: 1 passed, 24.92 s |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_embedded_open --locked` | PASS: 1 passed, 18.39 s |
| `xvfb-run -a cargo test -p vistora --features native-player,vistora-tests --test vistora_embedded_open --locked` | PASS: 1 passed, 17.61 s |
| `cargo deny check` | PASS: advisories, bans, licenses, sources ok (ignored RUSTSEC-2026-0724 warning unchanged) |
| `cargo tree --locked --workspace --exclude vistora --edges all --prefix none --format '{p}'` GUI leak grep | PASS: no leaked GUI crates |
| `python3 scripts/check_architecture.py` | PASS: 744 files, 0 violations |
| `python3 scripts/test_check_architecture.py` | PASS: 40 tests |
| `python3 scripts/size-budget.py` | PASS: 0 file / 3 function recorded baseline; 849 files, 6065 functions |
| `python3 scripts/test_size_budget.py` | PASS: 27 tests |
| `git diff --check` | PASS, exit 0 |

Transient test note: the first full-matrix pass reported one failure in the
`native-player` lib and one in `native-player,vistora-tests` lib. The native lib
passed on rerun (1767 passed). The `native-player,vistora-tests` rerun failed
`player_backend::native::preview::tests::preview_worker_decodes_requested_time_and_disposes_cleanly`
once; the isolated test passed, and the next full rerun passed 1994/0 failures
(46.65 s). A stale `Xvfb :99` from an earlier interrupted run was killed before
the clean rerun. This is the existing timing-sensitive native preview test, not
a change in the production code or the merged UI tests.

## Untested

- macOS and Windows runners were not executed here. The merged target is wired
  into both CI jobs (25-minute timeout each).
- Real-window screenshots and live manual playback are out of scope for this
  test-only merge; the suite runs headless under Xvfb.
