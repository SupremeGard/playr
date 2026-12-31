# Stage 6: one idle player state

## Goal and scope

- Goal: share the idle `PlayerShellState` construction between production boot
  and the `player_shell` test fixture without changing startup, player, security,
  or cleanup behavior.
- Base commit: `8888322` (`docs: record skipped VISTORA cover helper`).
- Date: 2026-12-31.
- Scope: `crates/vistora/src/app_boot/controllers.rs`,
  `crates/vistora/src/player_shell/mod.rs`,
  `crates/vistora/src/player_shell/state.rs`,
  `crates/vistora/src/player_shell/tests.rs`, and this evidence file.
- No commit or push. `temp/` was not edited.
- Concurrent unrelated Stage 6 edits were present in the shared tree
  (`services/downloads_service/runtime*` and `app_profiles*`).
  Verification ran in an isolated detached worktree at
  `/tmp/opencode/stage6-idle-player-worktree` at `8888322` with only this task's
  four files copied from the shared tree; the shared copies match the worktree
  byte-for-byte.

## Shared constructor

- `player_shell/mod.rs` adds `PlayerShellInputs` with six optional input
  entity fields and `Default` (all `None`).
- `PlayerShellState::idle(backend, inputs)` in `player_shell/state.rs` is the
  single full struct initializer. Every field keeps the exact prior default:
  `PlayerUiState::default()`, `ChromePhase::Visible`, `SeekRun::default()`,
  `TimelinePreviewState::new()`, `SpeedHold::default()`,
  `WheelAccumulator::default()`, `last_pointer_activity: Instant::now()`,
  `player_rate: 1.0`, `player_prefs_apply_stage: 0`, zero sequence/generation
  counters, and every task, cancel, handle, path, and resource field `None`.
- `app_boot/controllers.rs::new_player_ctl` now calls `PlayerShellState::idle`
  with `select_player_backend(native_player_requested, presentation)` and
  `PlayerShellInputs` mapping each required boot input to `Some(...)`.
- `player_shell/tests.rs::player_shell_state_fixture` now calls
  `PlayerShellState::idle(default_player_backend(), PlayerShellInputs::default())`.
- No new dependencies, features, flags, or hidden state were added.

## Differences preserved

- Backend: production passes
  `select_player_backend(native_player_requested, presentation)`; tests pass
  `default_player_backend()`, which is `select_player_backend(false,
  PresentationMode::Auto)` and selects the WebView backend.
- Inputs: production boot wires all six input entities as `Some(entity)`
  (`subtitle_search_title`, `subtitle_search_language`, `video_filter`,
  `audio_filter`, `audio_preset_name`, `goto_time`); unit tests keep all six as
  `None` through `PlayerShellInputs::default()`.
- Every other field is identical data and is shared. Test and production did
  not differ beyond data, so only the constructor and the typed input container
  are shared. Reset, terminate, serve, remux, preview, sleep timer, feedback,
  subtitle search, and drop cleanup paths are untouched.

## Changed files and net lines

| File | Production added | Production removed | Test added | Test removed | Net |
| --- | ---: | ---: | ---: | ---: | ---: |
| `crates/vistora/src/app_boot/controllers.rs` | 12 | 85 | 0 | 0 | -73 |
| `crates/vistora/src/player_shell/mod.rs` | 10 | 0 | 0 | 0 | +10 |
| `crates/vistora/src/player_shell/state.rs` | 92 | 2 | 0 | 0 | +90 |
| `crates/vistora/src/player_shell/tests.rs` | 0 | 0 | 125 | 83 | +42 |
| **Total** | **114** | **87** | **125** | **83** | **+69** |

Production net rises by 27 because the shared constructor and typed
`PlayerShellInputs` now live in production code. Test net rises by 42 because
two new inventory tests were added; the old 82-line test fixture collapsed to
one line. Excluding the new tests, the combined source change is a net reduction
of about 56 lines. This untracked evidence file is not counted.

## Tests added

- `idle_player_state_has_clean_session_defaults`: pins the idle backend is an
  unmounted WebView (`SurfaceKind::HtmlPage`), all session/flag/counter/timer/
  preview/feedback fields at their defaults, `ui == PlayerUiState::default()`,
  fresh `SeekRun` behavior, non-recordable history, no session facts, and no
  recent IPC command.
- `idle_player_state_has_no_served_tracked_or_search_resources`: pins no served
  session or VPN policy, no source proxy/cancel/tasks, no remux or tracked
  player/subtitle paths, no subtitle state or search generation, all six input
  entities `None`, and clean `take_*` behavior.

All existing `player_shell` tests were kept unchanged.

## Commands and results

Verification ran in `/tmp/opencode/stage6-idle-player-worktree` with
`CARGO_TARGET_DIR=/home/playground/Projects/playr/target`, except where noted.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; no output |
| `cargo test -p vistora --features vistora-tests --lib --locked -- app_boot:: player_shell::tests::` | exit 0; 36 passed, 0 failed, 1983 filtered out; 0.87s |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings |
| `cargo clippy -p vistora --all-targets --features native-player,vistora-tests --locked -- -D warnings` | exit 0; no warnings (extra check) |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- player::transport` | exit 0; 1 passed, 0 failed, 105 filtered out; 3.68s |
| `python3 scripts/size-budget.py` | exit 0; `size-budget: OK`; baseline 0 file(s), 3 function(s); measured 875 file(s), 6367 function(s); budgets file <= 1000 production lines, function <= 100 lines, args <= 5 |
| `python3 scripts/check_architecture.py` | exit 0; `architecture: OK`; checked 769 file(s), 0 violation(s) |
| `git diff --check` | exit 0; no output |

The first isolated clippy run failed on one new test assertion
(`clippy::assert_is_empty` on `last_page_key`); it was changed to
`assert_eq!(state.last_page_key, "")` and the final run above is clean.

The shared tree's `cargo fmt --all -- --check` and
`cargo clippy -p vistora --all-targets --features native-player,vistora-tests`
later failed only in the concurrent `services/downloads_service/runtime.rs`
edits, which are outside this task's scope and were not modified here. Further
concurrent `app_profiles*` edits appeared after this task's isolated run.

## UNTESTED

- Full `vistora` lib and e2e suites were not rerun; only the focused tests and
  the `player::transport::player_command_flow` e2e smoke ran.
- Native-player lib tests were not run; the native-player+`vistora-tests` clippy
  check compiled the feature-gated code and test assertions.
- A live desktop window was not launched; startup construction is covered by the
  unit tests, existing e2e smoke, and compile checks.
- macOS and Windows were not run.
- No screenshot comparison was performed because this change has no visible
  effect.
- Concurrent unrelated Stage 6 changes in `services/downloads_service/runtime*`
  and `app_profiles*` were not verified by this task.
