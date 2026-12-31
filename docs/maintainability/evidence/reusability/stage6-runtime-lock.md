# Stage 6 #4: download runtime `lock_running()` guard

## Goal and scope

- Goal: replace the repeated single-check `lock(); if shutting_down { drop; return ... }`
  blocks in the download runtime with `RuntimeShared::lock_running()`, keeping exact
  return values, flags, cleanup order, fallback behavior, and lock-poison expectation.
- Base commit: `8888322` (`docs: record skipped VISTORA cover helper`).
- Date: 2026-12-31.
- In scope: `crates/vistora/src/services/downloads_service/runtime.rs`,
  `crates/vistora/src/services/downloads_service/runtime/starts.rs`, and this evidence file.
- Out of scope: UI, player, profile, persistence, and no-VPN policy files. No commit or push.
- Concurrent unrelated Stage 6 edits from other agents were present in the shared working
  tree. Verification ran in an isolated worktree `/tmp/opencode/stage6-runtime-worktree`
  at `8888322` plus only this task's two source files. Logs are in
  `/home/playground/Projects/playr/target/stage6-runtime-logs/`.

## Changed files and net lines

| File | Production added/removed | Test added/removed | Net |
| --- | ---: | ---: | ---: |
| `crates/vistora/src/services/downloads_service/runtime.rs` | -17 | +552 | +535 |
| `crates/vistora/src/services/downloads_service/runtime/starts.rs` | -3 | 0 | -3 |
| **Total** | **-20** | **+552** | **+532** |

`runtime.rs` production region moved from 1149 to 1132 lines; its test module moved from
201 to 753 lines. `starts.rs` moved from 238 to 235 lines. This evidence file is not
counted.

## What changed

- Added `RuntimeShared::lock_running(&self) -> Option<MutexGuard<'_, RuntimeState>>` in
  `runtime.rs:135`. It locks with the existing
  `.expect("download runtime lock poisoned")` expectation, returns `None` while
  `shutting_down` is true (dropping the guard), and returns `Some(guard)` otherwise. It
  does not recover from poisoning and does not change lock scope.
- Added the thin `DownloadRuntime::lock_running(&self)` forwarder in `runtime.rs:360`.
- Converted only exact single-check guard blocks that returned immediately without extra
  cleanup:

| Site | Preserved shutdown result | Preserved other behavior |
| --- | --- | --- |
| `runtime.rs:436` `spawn_share_start` | `ShareStartSubmission::Unavailable` | completion + enqueue only when running |
| `runtime.rs:470` `discard_pending_share` | `false` | removes pending cleanup and share handle, then enqueues stop + torrent cleanup, returns `true` |
| `runtime.rs:496` `spawn_blocking` | `None` via `lock_running()?` | completion + enqueue only when running |
| `runtime.rs:514` `spawn_detached` | `false` | enqueue only when running |
| `runtime.rs:526` `spawn_active_start` | `ActiveStartSubmission::Unavailable` | existing `AlreadyRunning` / `AlreadyStarting` checks unchanged |
| `runtime.rs:563` `spawn_seed_start` | `SeedStartSubmission::Unavailable` | existing `AlreadyRunning` / `AlreadyStarting` checks unchanged |
| `runtime.rs:759` `stop_active_preserving` | `false` | pending cancel marking, active removal, stop-preserving job |
| `runtime.rs:777` `stop_seed` | `false` | pending cancel marking, seed removal, `pending_stopped` fallback result |
| `runtime.rs:795` `stop_share` | `false` | share removal, stop job |
| `runtime.rs:808` `release_active` | `false` | active removal, drop job |
| `runtime.rs:821` `release_seed` | `false` | seed removal, drop job |
| `starts.rs:71` `run_share_start` | `ShareStartOutcome::Unavailable` | guard still drops before `start()` runs; initial lock scope unchanged |

- Removed the now-unfulfilled `#[expect(dead_code, ...)]` on
  `CompletionReceiver::wait_blocking`: the new runtime tests call it directly, so test
  builds no longer trigger `dead_code` there.

## Lock and shutdown paths kept separate

- `runtime.rs:364` `enqueue_job_locked`: checks `state.shutting_down` to choose a fallback
  thread and returns without incrementing `pending_jobs`; sender send failure runs the job
  plus `finish_job` on a fallback thread, and fallback spawn failure calls `finish_job`
  inline. No early-return guard.
- `runtime.rs:401/413/425` test-only `insert_active` / `insert_seed` / `insert_share`:
  combined `shutting_down || contains_key` plus `drop_off_thread(handle)` cleanup.
- `runtime.rs:461` `confirm_share`: combined `shutting_down || !shares.contains_key`;
  returns `false` without extra cleanup.
- `runtime.rs:834` `cancel_active` and `runtime.rs:894` `stop_entry_handles_then`:
  combined `if shutting_down { None } else { remove ... }` still marks pending cancels,
  enqueues a job, and returns a completion receiver. Not an early-return guard.
- `runtime.rs:980` `shutdown`: state machine that sets `shutting_down`, initializes/cancels
  state, and dispatches cleanup. `is_shutting_down` reads the flag. Unconditional locks in
  `finish_job` / `run_shutdown_cleanup` must keep locking during shutdown.
- `runtime/protection.rs` and all other `self.lock()` query/mutation sites have no
  `shutting_down` guard and are unchanged.
- `starts.rs:89` `finish_share_start`: combined `shutting_down || shares.contains_key(id)`
  with order `drop(state)` -> `handle.stop()` -> `remove_share_torrent(...)` ->
  `ShareStartOutcome::Unavailable`.
- `starts.rs:138` `finish_active_start`: first lock resolves pending token/cancel mode and
  merges shutdown into `StopPreserving`; second lock uses combined
  `shutting_down || active.contains_key(id)` with `handle.stop_preserving_files()` and
  `ActiveStartOutcome::Discarded`.
- `starts.rs:187` `finish_seed_start`: first lock computes `canceled` from token mismatch,
  cancel flag, `shutting_down`, and existing seed; second lock uses combined
  `shutting_down || seeds.contains_key(id)` with `handle.stop()` and
  `SeedStartOutcome::Discarded`.

## Tests first

Added 14 behavior tests before the helper or migrations and ran them on base `8888322`
(only tests changed):

- `cargo test ... services::downloads_service::runtime::` -> `20 passed; 0 failed;
  0 ignored; 2019 filtered out` (`6` original + `14` new; log `tests-before.log`).

Then added the helper and one poison-expectation test; final runtime suite has 21 tests.
New tests and what they pin:

- `shutdown_rejects_new_work_and_lifecycle_calls`: `spawn_blocking` -> `None`,
  `spawn_detached` -> `false`, share/active/seed start -> `Unavailable`, and
  `discard_pending_share` / `stop_share` / `stop_seed` / `stop_active_preserving` /
  `release_active` / `release_seed` / `confirm_share` -> `false` after shutdown.
- `running_runtime_spawns_jobs_and_discard_pending_share_cleans_up`: blocking and
  detached jobs run; `discard_pending_share` removes state and runs `handle.stop()` before
  `remove_share_torrent`, both off the UI thread; missing id returns `false`.
- `insert_helpers_reject_shutdown_and_duplicates_off_thread`: combined
  `shutting_down || contains_key` for active/seed/share returns `false` and drops handles
  off-thread both for duplicates and after shutdown.
- `confirm_share_requires_running_share_and_clears_pending_cleanup`.
- `stop_share_and_release_seed_clean_up_off_thread`: running removal, missing-id `false`,
  and off-thread stop/drop.
- `stop_active_preserving_and_stop_seed_clean_up_off_thread`: running removal,
  missing-id `false`, and off-thread stop-preserving/stop.
- `run_share_start_skips_start_when_shutdown_preceded_job`: queued share job sees shutdown
  in `run_share_start`, returns `Unavailable`, and never runs the start closure.
- `finish_share_start_stops_new_handle_when_share_id_exists`: duplicate share id stops
  the new handle and returns `Unavailable`; existing share remains.
- `finish_share_start_stops_handle_when_shutdown_starts_during_start`: shutdown after
  initial gate but before finish still stops the handle and returns `Unavailable`.
- `finish_active_start_discards_when_active_id_appeared_during_start`: second combined
  check stops the new handle with `StopPreserving` and returns `Discarded`.
- `finish_active_start_discards_handle_when_shutdown_starts_during_start`: first lock
  merges shutdown into `StopPreserving`, stops the handle, returns `Discarded`.
- `finish_seed_start_discards_when_seed_id_appeared_during_start`: combined seed check
  stops the new handle and returns `Discarded`.
- `finish_seed_start_discards_handle_when_shutdown_starts_during_start`: shutdown during
  start marks canceled, stops the handle, returns `Discarded`.
- `post_shutdown_jobs_run_on_fallback_worker`: a post-shutdown job runs on the named
  `vistora-download-fallback` thread via `enqueue_job_locked`.
- `lock_running_keeps_download_runtime_lock_poison_expectation`: poisoning
  `RuntimeShared.state` makes `lock_running()` panic with
  `"download runtime lock poisoned"`.

## Commands and results

All Rust commands ran in `/tmp/opencode/stage6-runtime-worktree` with
`CARGO_TARGET_DIR=/home/playground/Projects/playr/target`,
`TMPDIR=/home/playground/Projects/playr/target/tmp`, and `--locked`.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; no output |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings (22.15s) |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked services::downloads_service::runtime::` | exit 0; 21 passed, 0 failed, 0 ignored, 2011 filtered out (0.00s) |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked app_downloads::tests::` | exit 0; 41 passed, 0 failed, 0 ignored, 1991 filtered out (11.30s) |
| `python3 scripts/size-budget.py` | `size-budget: OK`; baseline 0 files / 3 functions; measured 875 files / 6368 functions |
| `python3 scripts/check_architecture.py` | `architecture: OK`; 769 files, 0 violations |
| `git diff --check -- <runtime.rs> <starts.rs>` | exit 0; no output |

Exact logs: `/home/playground/Projects/playr/target/stage6-runtime-logs/`.

## UNTESTED

- Worker-channel send-failure fallbacks in `enqueue_job_locked` (spawn job fallback plus
  `finish_job`, and inline `finish_job` if fallback spawn fails) and
  `dispatch_shutdown` (fallback `run_shutdown_cleanup`) were not forced; the receiver
  cannot be disconnected through the public runtime controls. The post-shutdown fallback
  worker branch was tested.
- The second-lock `shutting_down`-only race in `finish_active_start` and
  `finish_seed_start` (shutdown set between first and second lock acquisition) was not
  deterministically hit; shutdown-during-start exercises the first-lock path, and the
  combined second-lock branch is covered by the existing-id collision tests.
- `cancel_active` post-shutdown fallback job and other no-return wrapper jobs
  (`cleanup_entry`, `remove_folder`, `spawn_detached` wrappers) share the tested fallback
  path but were not asserted separately.
- The direct combined lock sites in `starts.rs` and `DownloadRuntime::lock()` were not
  separately poison-tested; only `RuntimeShared::lock_running` was. Their expect string is
  unchanged.
- Full `vistora` lib/e2e suites, default-feature-only builds, other feature matrices,
  and macOS/Windows were not run.
