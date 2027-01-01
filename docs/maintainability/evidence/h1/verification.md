# H1 verification evidence (2026-12-28)

Approved fix H1: VPN gate is never rechecked during CLI magnet playback.

Repository: `/home/playground/Projects/playr`, branch `chore/maintainability-pass`.
Scope: `crates/playr` only, plus this evidence file and `docs/maintainability/STATUS.md`.
H1 only: H2, H3 and H4 were already fixed; N1-N3 and all other findings were not changed.

## User-visible change

- CLI magnet playback under `VpnPolicy::Required` now rechecks the VPN gate while the player
  runs on the same `SERVED_VPN_RECHECK_INTERVAL` (2 s) and `VpnWatch` used by serve/download.
- On VPN loss the scheduler stops the player process promptly, returns the VPN error
  (`TorrentVpnDown` or `TorrentVpnNotRouted`), and cleans up through the existing
  `EmbeddedSession::close` path (range server listener, torrent session, session directory
  unless `--keep`, runtime). The CLI exits nonzero with the documented VPN usage exit code (2).
- The initial synchronous `ensure_vpn` preflight is unchanged.
- `VpnPolicy::AllowAbsent` still bypasses the watchdog without failure or repeated warnings;
  only the existing once-at-start warning remains.
- `Player::play_from` is unchanged for all other callers; the new guarded playback path is an
  internal `pub(crate)` method gated on `embedded-torrent`. Serve, download and VISTORA
  behavior are unchanged.

## Changed production code

- `crates/playr/src/embedded/session.rs`
  - `play_magnet` now calls `Player::play_from_guarded` with a closure that throttles
    `started.recheck_vpn()` to `SERVED_VPN_RECHECK_INTERVAL`. On loss, the guard error is
    returned through the existing `started.close()` teardown and `result.map(...)`.
- `crates/playr/src/player.rs`
  - Added `#[cfg(feature = "embedded-torrent")] pub(crate) fn play_from_guarded` with private
    `run_guarded` / `wait_guarded_child` helpers. The guarded path spawns the player, polls
    `try_wait` every 50 ms, invokes the guard callback, and on guard failure kills and reaps
    the child before returning the guard error. Position capture, socket/session-dir cleanup,
    print-plan behavior, spawn error mapping and non-zero exit handling mirror `play_from`.
    No unsafe or FFI was added or changed.

## Added tests

`crates/playr/src/embedded/session/start/loopback_tests.rs` (Unix-gated, loopback seeder):

- `play_magnet_rechecks_vpn_and_stops_playback_when_gate_drops`: seeds a local loopback
  torrent, starts `play_magnet` under `VpnPolicy::Required` with `TestVpnGate::connected()` and
  a pinned `tun0`, uses a fake player that logs argv and its PID then `exec sleep 5`. Once the
  player is running, the test switches the test gate to disconnected and asserts:
  `play_magnet` returns `TorrentVpnDown { wanted: "tun0" }` with exit code 2 in under 4 s,
  the torrent session directory existed while playing and is removed afterwards with no
  matching leftovers, the loopback range listener is closed, and the fake player PID is gone.
- `play_magnet_allow_absent_ignores_vpn_loss_during_playback`: under `VpnPolicy::AllowAbsent`
  with the fake player sleeping 3 s (past one 2 s recheck interval), switches the test gate to
  disconnected after playback starts and asserts `play_magnet` returns `Ok` with the session
  directory, listener and player process all cleaned up after normal exit.

## Failing before fix

Production code was unchanged when this regression test was added and run. The fake player
slept its full 5 s and `play_magnet` returned `Ok` instead of a VPN error.

```text
$ INSTA_UPDATE=no cargo test -p playr --locked --lib play_magnet_rechecks_vpn_and_stops_playback_when_gate_drops
   Compiling playr v1.9.0 (/home/playground/Projects/playr/crates/playr)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 3.25s
     Running unittests src/lib.rs (target/debug/build/playr/f600f44946479d16/out/playr-f600f44946479d16)

running 1 test
test embedded::session::start::loopback_tests::play_magnet_rechecks_vpn_and_stops_playback_when_gate_drops ... FAILED

failures:

---- embedded::session::start::loopback_tests::play_magnet_rechecks_vpn_and_stops_playback_when_gate_drops stdout ----
playr: streaming "Movie.mkv" from the embedded torrent engine

thread 'embedded::session::start::loopback_tests::play_magnet_rechecks_vpn_and_stops_playback_when_gate_drops' (95996) panicked at crates/playr/src/embedded/session/start/loopback_tests.rs:985:24:
VPN loss during playback must fail play_magnet, got Ok(EmbeddedOutcome { position_secs: None, subtitle_pref: None }) after 5.992258398s
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace


failures:
    embedded::session::start::loopback_tests::play_magnet_rechecks_vpn_and_stops_playback_when_gate_drops

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 670 filtered out; finished in 7.11s

error: test failed, to rerun pass `-p playr --lib`
```

The `AllowAbsent` regression test already passed before the fix (expected: it pins the bypass):

```text
$ INSTA_UPDATE=no cargo test -p playr --locked --lib play_magnet_allow_absent_ignores_vpn_loss_during_playback
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.32s
     Running unittests src/lib.rs (target/debug/build/playr/f600f44946479d16/out/playr-f600f44946479d16)

running 1 test
test embedded::session::start::loopback_tests::play_magnet_allow_absent_ignores_vpn_loss_during_playback ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 670 filtered out; finished in 5.15s
```

## Passing after fix

```text
$ INSTA_UPDATE=no cargo test -p playr --locked --lib play_magnet_rechecks_vpn_and_stops_playback_when_gate_drops
   Compiling playr v1.9.0 (/home/playground/Projects/playr/crates/playr)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 7.06s
     Running unittests src/lib.rs (target/debug/build/playr/f600f44946479d16/out/playr-f600f44946479d16)

running 1 test
test embedded::session::start::loopback_tests::play_magnet_rechecks_vpn_and_stops_playback_when_gate_drops ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 670 filtered out; finished in 4.12s
```

```text
$ INSTA_UPDATE=no cargo test -p playr --locked --lib play_magnet_allow_absent_ignores_vpn_loss_during_playback
    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.33s
     Running unittests src/lib.rs (target/debug/build/playr/f600f44946479d16/out/playr-f600f44946479d16)

running 1 test
test embedded::session::start::loopback_tests::play_magnet_allow_absent_ignores_vpn_loss_during_playback ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 670 filtered out; finished in 5.12s
```

## Required checks

All commands run from `/home/playground/Projects/playr`.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | PASS (exit 0) |
| `cargo clippy -p playr --all-targets --locked -- -D warnings` | PASS (exit 0) |
| `cargo clippy -p playr --no-default-features --lib --locked -- -D warnings` | PASS (exit 0) |
| `cargo clippy -p playr --locked --all-targets --features frontend-api -- -D warnings` | PASS (exit 0) |
| `INSTA_UPDATE=no cargo test -p playr --locked` | PASS: lib 671 passed, main 0 passed, CLI 113 passed, doc 7 passed; 0 failed |
| `cargo test -p playr --locked --features frontend-api --lib` | PASS: 671 passed, 0 failed |
| `python3 scripts/check_architecture.py` | PASS: 744 files, 0 violations |
| `python3 scripts/size-budget.py` | PASS: 0/3 baseline; 844 files, 6021 functions |
| `git diff --check` | PASS (exit 0) |

Selected exact outputs:

```text
$ cargo clippy -p playr --all-targets --locked -- -D warnings
    Checking playr v1.9.0 (/home/playground/Projects/playr/crates/playr)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 3.20s

$ cargo clippy -p playr --no-default-features --lib --locked -- -D warnings
    Checking playr v1.9.0 (/home/playground/Projects/playr/crates/playr)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.11s

$ cargo clippy -p playr --locked --all-targets --features frontend-api -- -D warnings
    Checking playr v1.9.0 (/home/playground/Projects/playr/crates/playr)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 3.21s

$ INSTA_UPDATE=no cargo test -p playr --locked
running 671 tests
test result: ok. 671 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 33.57s
running 0 tests
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
running 113 tests
test result: ok. 113 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.14s
running 7 tests
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

$ cargo test -p playr --locked --features frontend-api --lib
running 671 tests
test result: ok. 671 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 33.50s

$ python3 scripts/check_architecture.py
architecture: OK
  checked: 744 file(s), 0 violation(s)

$ python3 scripts/size-budget.py
size-budget: OK
  baseline: 0 file(s), 3 function(s); measured: 844 file(s), 6021 function(s)
  budgets: file <= 1000 production lines, function <= 100 lines, args <= 5
```

Not run: VISTORA tests/clippy/UI (scope is `crates/playr` only), macOS/Windows runners,
GitHub Actions. No commits or pushes were made.
