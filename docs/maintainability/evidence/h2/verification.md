# H2 verification evidence (2026-12-28)

Approved fix H2: VPN gate is never rechecked while seeding.

Repository: `/home/playground/Projects/playr`, branch `chore/maintainability-pass`.
Scope: `crates/playr` only, plus this evidence file and `docs/maintainability/STATUS.md`.
H2 only: H1, H3 (already fixed), H4 (already fixed), N1-N3 and all other findings were not
changed.

## User-visible change

- A share or stored-torrent seed that starts connected under `VpnPolicy::Required` now
  rechecks the VPN gate on the same `SERVED_VPN_RECHECK_INTERVAL` (2 s) used by downloads and
  serve during both verification and seeding.
- If the VPN gate fails after startup, the torrent session is stopped cleanly through the
  existing `fail_and_cleanup` path (session stop, runtime shutdown, session directory removed)
  and `ShareState::Failed` is set with `VPN gate failed: {error}`; seeding does not continue.
- The initial synchronous `ensure_vpn` startup check and public APIs are unchanged.
- `VpnPolicy::AllowAbsent` continues to bypass the gate, with no repeated log warnings during
  rechecks; only the existing once-at-start warning remains.

## Changed production code

- `crates/playr/src/download/share/handle.rs`
  - `ShareWorkerParams` carries `vpn_iface: Option<String>` and `vpn_policy: VpnPolicy` again,
    populated by `start_share` and `start_torrent_seed` from `ShareStartOptions`.
  - `start_share_worker` keeps the synchronous `ensure_vpn` gate and
    `ShareError::Engine("VPN gate failed: {error}")` startup error, now reading the params.
- `crates/playr/src/download/share/worker.rs`
  - Added `ShareVpnGate` wrapping `VpnWatch` and throttling `recheck()` to
    `SERVED_VPN_RECHECK_INTERVAL`, returning `VPN gate failed: {error}` on failure.
  - `verify_share_torrent` and `run_seeding_loop` both call `recheck_due()` every loop
    iteration (throttled to the 2 s interval; existing 25 ms / 50 ms sleeps remain). A failure
    returns through the existing `VerifyOutcome::Failed` / seeding `Err` paths to
    `fail_and_cleanup`.
  - `VerifyOutcome::Verified` bundles `VerifiedShare { total, applied_pause }` so both loop
    signatures stay within the 5-argument budget.
- `crates/playr/src/embedded/vpn.rs` and `crates/playr/src/embedded.rs`
  - Added a narrowly scoped `#[cfg(all(test, feature = "embedded-torrent"))]`
    `test_override::TestVpnGate` hook and `pub(crate)` re-exports. It is serialized through a
    mutex guard and clears the override on `Drop`; `ensure_vpn` consults it only in that
    test/feature configuration. `VpnWatch` is re-exported `pub(crate)` for the share worker
    with the same `embedded-torrent + (frontend-api or test)` gate as the download module.

## Added tests

`crates/playr/src/download/tests.rs`:

- `seeding_fails_and_stops_when_vpn_drops_after_start`: builds a local share plan, starts
  `start_share` under `VpnPolicy::Required` with a connected test gate, waits for
  `ShareState::Seeding`, verifies the session directory exists, switches the test gate to
  disconnected, and asserts `ShareState::Failed`, error containing `VPN gate failed`,
  `stop()` joins the exited worker with state still `Failed`, the session directory is
  removed, the torrent session listener is closed, and source media is unchanged.
- `allow_absent_policy_keeps_seeding_when_vpn_status_disconnects`: with
  `VpnPolicy::AllowAbsent`, disconnects after `Seeding`, waits past
  `SERVED_VPN_RECHECK_INTERVAL`, and asserts the share stays `Seeding` with no error and
  stops to `Stopped` cleanly.

## Failing before fix

The regression test ran before editing `handle.rs` / `worker.rs`. The test-only override
re-export was already present, hence the unused-import warning before the worker consumed it.

```text
$ INSTA_UPDATE=no cargo test -p playr --locked --lib seeding_fails_and_stops_when_vpn_drops_after_start
    Blocking waiting for file lock on package cache
    Blocking waiting for file lock on package cache
warning: unused import: `vpn::VpnWatch`
  --> crates/playr/src/embedded.rs:45:16
   |
45 | pub(crate) use vpn::VpnWatch;
   |                ^^^^^^^^^^^^^
   |
   = note: `#[warn(unused_imports)]` (part of `#[warn(unused)]`) on by default

warning: `playr` (lib test) generated 1 warning (run `cargo fix --lib -p playr --tests` to apply 1 suggestion)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.56s
     Running unittests src/lib.rs (target/debug/build/playr/f600f44946479d16/out/playr-f600f44946479d16)

running 1 test
test download::tests::torrent_tests::seeding_fails_and_stops_when_vpn_drops_after_start ... FAILED

failures:

---- download::tests::torrent_tests::seeding_fails_and_stops_when_vpn_drops_after_start stdout ----

thread 'download::tests::torrent_tests::seeding_fails_and_stops_when_vpn_drops_after_start' (76623) panicked at crates/playr/src/download/tests.rs:858:13:
timed out waiting for share progress; last=ShareProgress { state: Seeding, total_bytes: 32768, verified_bytes: 32768, uploaded_bytes: 0, upload_bps: 0, peers: Some(0), error: None }
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace


failures:
    download::tests::torrent_tests::seeding_fails_and_stops_when_vpn_drops_after_start

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 668 filtered out; finished in 7.11s

error: test failed, to rerun pass `-p playr --lib`
```

The `AllowAbsent` regression test already passed before the fix (expected: it pins the bypass):

```text
$ INSTA_UPDATE=no cargo test -p playr --locked --lib allow_absent_policy_keeps_seeding_when_vpn_status_disconnects
running 1 test
test download::tests::torrent_tests::allow_absent_policy_keeps_seeding_when_vpn_status_disconnects ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 668 filtered out; finished in 3.56s
```

## Passing after fix

```text
$ INSTA_UPDATE=no cargo test -p playr --locked --lib seeding_fails_and_stops_when_vpn_drops_after_start
   Compiling playr v1.9.0 (/home/playground/Projects/playr/crates/playr)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 7.68s
     Running unittests src/lib.rs (target/debug/build/playr/f600f44946479d16/out/playr-f600f44946479d16)

running 1 test
test download::tests::torrent_tests::seeding_fails_and_stops_when_vpn_drops_after_start ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 668 filtered out; finished in 3.01s
```

```text
$ INSTA_UPDATE=no cargo test -p playr --locked --lib allow_absent_policy_keeps_seeding_when_vpn_status_disconnects
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.33s
     Running unittests src/lib.rs (target/debug/build/playr/f600f44946479d16/out/playr-f600f44946479d16)

running 1 test
test download::tests::torrent_tests::allow_absent_policy_keeps_seeding_when_vpn_status_disconnects ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 668 filtered out; finished in 3.60s
```

## Required checks

All commands run from `/home/playground/Projects/playr`.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | PASS (exit 0) |
| `cargo clippy -p playr --all-targets --locked -- -D warnings` | PASS (exit 0) |
| `cargo clippy -p playr --no-default-features --lib --locked -- -D warnings` | PASS (exit 0) |
| `cargo clippy -p playr --locked --all-targets --features frontend-api -- -D warnings` | PASS (exit 0) |
| `INSTA_UPDATE=no cargo test -p playr --locked` | PASS: lib 669 passed, main 0 passed, CLI 113 passed, doc 7 passed; 0 failed |
| `cargo test -p playr --locked --features frontend-api --lib` | PASS: 669 passed, 0 failed |
| `python3 scripts/check_architecture.py` | PASS: 744 files, 0 violations |
| `python3 scripts/size-budget.py` | PASS: 0/3 baseline; 844 files, 6018 functions |
| `git diff --check` | PASS (exit 0) |

Selected exact outputs:

```text
$ cargo clippy -p playr --all-targets --locked -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.36s

$ cargo clippy -p playr --no-default-features --lib --locked -- -D warnings
    Checking playr v1.9.0 (/home/playground/Projects/playr/crates/playr)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.16s

$ cargo clippy -p playr --locked --all-targets --features frontend-api -- -D warnings
    Checking playr v1.9.0 (/home/playground/Projects/playr/crates/playr)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 5.46s

$ INSTA_UPDATE=no cargo test -p playr --locked
running 669 tests
test result: ok. 669 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 24.37s
running 0 tests
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
running 113 tests
test result: ok. 113 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.13s
running 7 tests
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

$ cargo test -p playr --locked --features frontend-api --lib
running 669 tests
test result: ok. 669 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 24.34s

$ python3 scripts/check_architecture.py
architecture: OK
  checked: 744 file(s), 0 violation(s)

$ python3 scripts/size-budget.py
size-budget: OK
  baseline: 0 file(s), 3 function(s); measured: 844 file(s), 6018 function(s)
  budgets: file <= 1000 production lines, function <= 100 lines, args <= 5
```

Not run: VISTORA tests/clippy/UI (scope is `crates/playr` only), macOS/Windows runners,
GitHub Actions. No commits or pushes were made.
