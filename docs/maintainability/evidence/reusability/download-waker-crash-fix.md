# VISTORA download runtime deferred waker crash fix

Date: 2026-12-31

## Root cause

The test-only `DeferredWakers::wake` queues GPUI `Waker` values in a
`Mutex<Vec<Waker>>` instead of waking them from the `vistora-download-runtime`
worker thread. `RuntimeShared` holds `Arc<DeferredWakers>`, and the worker
thread holds `Arc<RuntimeShared>` through `worker_shared`.

When the last `DownloadRuntime` clone was dropped, `RuntimeInner` dropped its
`shared` and `sender` fields. Closing the sender made the worker exit, and the
worker became the last owner of `RuntimeShared` (or a queued job held the last
runtime clone). Dropping `DeferredWakers` on the worker dropped any still-queued
`Waker`s there. In GPUI tests, async-task `drop_waker` scheduled the local task
through `TestScheduler::schedule_local` on the worker, which recorded
`Detected activity on thread Some("vistora-download-runtime")`, then panicked
while dropping the local task on the wrong thread. A panic during destructor
cleanup aborted the test binary (`SIGABRT`).

A second ownership path existed in `app_downloads/share.rs`: the export job
captured a `DownloadRuntime` clone, so the worker could hold the last clone and
drop `RuntimeInner` on the worker.

## Ownership fix

All extra lifetime handling is gated by `cfg(all(test, feature = "vistora-tests"))`;
production behavior and release builds are unchanged.

- `RuntimeInner` now keeps the worker `JoinHandle`, stores the sender in
  `Option<Sender<WorkerCommand>>`, and tracks fallback-thread `JoinHandle`s in
  test builds.
- `Drop for RuntimeInner` (test builds) drops the sender to close the worker
  channel, joins the worker and tracked fallback threads on the owning thread,
  then calls `DeferredWakers::wake_all` so queued wakers are woken and dropped
  on the owning thread before `RuntimeShared`/`DeferredWakers` are released.
- Added `spawn_fallback` so test builds retain the fallback thread handles that
  can hold `CompletionSender`/`DeferredWakers` references.
- Added `TorrentBytesSource`, a lightweight `Arc<RuntimeShared>` handle for the
  export worker job. It reads the same active/share torrent bytes under the same
  state lock, but no worker job owns a `DownloadRuntime` clone.

## Regression tests and proof

Added in `crates/vistora/src/services/downloads_service/runtime.rs` tests:

- `runtime_drop_wakes_and_drops_pending_waker_on_owner_thread` uses an
  `OwnerThreadWaker` whose `Drop` asserts it runs on its owner thread and records
  wake/drop thread ids. It blocks the worker, registers a shutdown waiter waker,
  lets worker shutdown cleanup queue the waker in `DeferredWakers`, then drops
  `DownloadRuntime` without calling `test_wake_pending`. Asserts the waker is
  woken and dropped on the owner thread.
- `dropping_runtime_with_active_job_and_shutdown_joins` has an active blocked
  job plus a queued shutdown command, drops the runtime on another thread, and
  proves the drop completes after releasing the job and waiting for shutdown.
- Adapted `dropping_runtime_stops_handles_off_the_calling_thread` to open the
  cleanup gate after the worker enters cleanup, proving test-build `Drop` waits
  for cleanup without deadlock while handle work stays off the UI thread.

Focused runs (final code):

- `INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked runtime::tests -- --nocapture`:
  23 passed, 0 failed, 0 ignored, 2054 filtered.
- `INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked app_downloads::tests -- --test-threads=4`:
  45 passed, 0 failed, 0 ignored, 2032 filtered, 15.03 s.
- `INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked app_events:: -- --test-threads=4`:
  41 passed, 0 failed, 0 ignored, 2036 filtered, 13.98 s.

## Full suite runs

Command: `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked`

| Run | Result | Suite time | Wall time |
|---|---|---|---|
| 1 | 2076 passed, 0 failed, 1 ignored, 0 filtered | 51.04 s | 55.085 s |
| 2 | 2076 passed, 0 failed, 1 ignored, 0 filtered | 52.27 s | 56.385 s |

Both runs completed without SIGABRT or GPUI test-scheduler nondeterminism
activity on `vistora-download-runtime`.

## Verification commands

- `cargo fmt --all -- --check`: passed.
- `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings`: passed.
- `python3 scripts/size-budget.py`: `size-budget: OK`; baseline 0 file(s), 3 function(s); measured 875 files, 6386 functions.
- `python3 scripts/check_architecture.py`: `architecture: OK`; checked 769 files, 0 violations.
- `cargo check -p vistora --locked`: passed.

## UNTESTED

- `native-player` feature combination and integration/e2e test binaries
  (`vistora_e2e`, `vistora_player_fallback`, `vistora_embedded_open`) were not
  run; only the `vistora-tests` library suite and checks above were run.
- macOS and Windows test execution was not performed; the fix uses portable
  `std::thread`/`JoinHandle` behavior and no platform-specific code.
- No commit or push was made.
