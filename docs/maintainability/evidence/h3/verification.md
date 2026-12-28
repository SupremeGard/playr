# H3 verification evidence (2026-12-28)

Approved fix H3: Moderation fails open when yt-dlp probing fails or is skipped.

Repository: `/home/playground/Projects/playr`, branch `chore/maintainability-pass`.
Scope: `crates/playr` only, plus this evidence file and `docs/maintainability/STATUS.md`.
H3 only: H1, H2, H4, N1-N3 and all other findings were not changed.

## Behavior changes

- Probe failures now block instead of proceeding in every probe-gated path:
  - `--download` precheck and heal recheck,
  - `--pipe` decision precheck and heal retry recheck,
  - normal play and `--serve` merge decisions (`decide`),
  - merged fetch (`fetch_merged`) constrained probe and heal rechecks.
- `gate_best_effort_probe` (which mapped any probe error to `Ok(())`) was replaced by
  `gate_probe`, which propagates the underlying probe `Error` (`YtDlpFailed`, `YtDlpNoUrl`,
  `Unsupported`, `Io`, etc.) or `ModerationBlocked`. No new error variants or messages were
  added; existing documented exit codes are unchanged.
- `decide` no longer maps non-`Unsupported` probe errors to `Source::Merge`.
- `YtDlp::probe_with_selector` now recognizes an outdated yt-dlp line before generic
  classification, so allowed outdated-yet-healable probes can heal and re-probe once; any
  probe failure after heal still fails closed.
- Probe success still moderates resolved single/merge URLs as before.
- Dry-run paths that intentionally skip external probes (`--download --dry-run`, the pipe
  decision dry-run branch, and merge/pipe dry-run plans) remain dry-run and do not gain probes.
- Existing fail-open unit test
  `best_effort_probe_gate_blocks_adult_and_swallows_probe_errors` was replaced by
  `probe_gate_blocks_adult_and_propagates_probe_errors`.
- Existing CLI test `download_generic_failure_keeps_generic_message_and_replays_stderr` now
  answers `-g` with a benign URL so it continues to exercise the download failure path behind
  the new probe gate.

## Changed production code

- `crates/playr/src/run/moderation.rs`: `gate_best_effort_probe` -> `gate_probe`
  (`ensure_probe_allowed(cli, &probe?)`).
- `crates/playr/src/run/playback.rs`: added `probe_and_gate` (probe, one-time outdated heal
  retry, moderation gate); download precheck, pipe decision precheck, `decide`, and
  `fetch_merged` constrained probe use it; download/fetch heal rechecks use `gate_probe`;
  `decide` returns probe errors instead of falling back to `Source::Merge`.
- `crates/playr/src/run/pipe.rs`: heal retry recheck uses `gate_probe`.
- `crates/playr/src/ytdlp/commands.rs`: `probe_with_selector` checks `outdated_line` on
  failure before generic classification.
- Tests added/updated: `crates/playr/src/run/moderation/tests.rs`,
  `crates/playr/src/run/playback/tests.rs`, `crates/playr/src/ytdlp/tests.rs`,
  `crates/playr/tests/cli/moderation.rs`, `crates/playr/tests/cli/download.rs`.

## Failing before fix

The new regression tests were run before editing production code.

### Lib tests

```text
$ INSTA_UPDATE=no cargo test -p playr --locked --lib
...
failures:

---- run::moderation::tests::probe_gate_blocks_adult_and_propagates_probe_errors stdout ----

thread 'run::moderation::tests::probe_gate_blocks_adult_and_propagates_probe_errors' (38346) panicked at crates/playr/src/run/moderation/tests.rs:212:10:
probe failure must fail closed: ()

---- run::playback::tests::decide_probe_failure_fails_closed_for_play_and_pipe stdout ----

thread 'run::playback::tests::decide_probe_failure_fails_closed_for_play_and_pipe' (38375) panicked at crates/playr/src/run/playback/tests.rs:380:28:
probe failure must not become Source::Merge: Merge

---- run::playback::tests::download_probe_failure_fails_closed_before_downloading stdout ----
downloaded-file.mp4

thread 'run::playback::tests::download_probe_failure_fails_closed_before_downloading' (38405) panicked at crates/playr/src/run/playback/tests.rs:342:24:
probe failure must block the download branch: None

---- run::playback::tests::fetch_merged_probe_failure_fails_closed_before_fetching stdout ----

thread 'run::playback::tests::fetch_merged_probe_failure_fails_closed_before_fetching' (38424) panicked at crates/playr/src/run/playback/tests.rs:436:24:
probe failure must block the merged fetch: "/tmp/playr-fetch-probe-fail-37130/media.mkv"

---- ytdlp::tests::probe_outdated_failure_surfaces_outdated_line stdout ----

thread 'ytdlp::tests::probe_outdated_failure_surfaces_outdated_line' (38778) panicked at crates/playr/src/ytdlp/tests.rs:488:5:
YtDlpFailed { detail: "extractor unavailable" }

failures:
    run::moderation::tests::probe_gate_blocks_adult_and_propagates_probe_errors
    run::playback::tests::decide_probe_failure_fails_closed_for_play_and_pipe
    run::playback::tests::download_probe_failure_fails_closed_before_downloading
    run::playback::tests::fetch_merged_probe_failure_fails_closed_before_fetching
    ytdlp::tests::probe_outdated_failure_surfaces_outdated_line

test result: FAILED. 662 passed; 5 failed; 0 ignored; 0 measured; 0 filtered out; finished in 23.84s
```

### CLI tests

```text
$ INSTA_UPDATE=no cargo test -p playr --locked --test cli probe_failure
...
---- moderation::download_probe_failure_blocks_before_downloading stdout ----
thread 'moderation::download_probe_failure_blocks_before_downloading' (39900) panicked at crates/playr/tests/cli/moderation.rs:165:10:
Unexpected return code, failed var == 1
└── var: 0
command=`XDG_DATA_HOME="/tmp/.tmpHgdyvz/data" "/home/playground/Projects/playr/target/debug/playr" "--ytdlp-bin" "/tmp/.tmpHgdyvz/fake-ytdlp" "--download" "--to" "/tmp/.tmpHgdyvz/out" "https://example.com/watch/1"`
code=0
stdout="downloaded-file.mp4\n"
stderr=""

---- moderation::pipe_probe_failure_blocks_before_starting_player_or_producer stdout ----
thread 'moderation::pipe_probe_failure_blocks_before_starting_player_or_producer' (39901) panicked at crates/playr/tests/cli/moderation.rs:210:10:
Unexpected return code, failed var == 1
└── var: 0
command=`PLAYR_TEST_LOG="/tmp/.tmpegG5wL/player.log" "/home/playground/Projects/playr/target/debug/playr" "--ytdlp-bin" "/tmp/.tmpegG5wL/fake-ytdlp" "--player" "/tmp/.tmpegG5wL/fake-player" "--pipe" "https://example.com/watch/1"`
code=0
stdout=""
stderr=""

---- moderation::probe_failure_blocks_play_before_fetching_or_launching_player stdout ----
thread 'moderation::probe_failure_blocks_play_before_fetching_or_launching_player' (39902) panicked at crates/playr/tests/cli/moderation.rs:128:10:
Unexpected return code, failed var == 1
└── var: 0
command=`PLAYR_TEST_LOG="/tmp/.tmpqO1CPm/player.log" "/home/playground/Projects/playr/target/debug/playr" "--ytdlp-bin" "/tmp/.tmpqO1CPm/fake-ytdlp" "--player" "/tmp/.tmpqO1CPm/fake-player" "https://example.com/watch/1"`
code=0
stdout=""
stderr=""

test result: FAILED. 0 passed; 3 failed; 0 ignored; 0 measured; 110 filtered out; finished in 0.07s
```

## Passing after fix

```text
$ INSTA_UPDATE=no cargo test -p playr --locked --lib probe_gate_blocks_adult_and_propagates_probe_errors
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 666 filtered out; finished in 0.00s

$ INSTA_UPDATE=no cargo test -p playr --locked --lib probe_failure
test run::playback::tests::fetch_merged_probe_failure_fails_closed_before_fetching ... ok
test run::playback::tests::download_probe_failure_fails_closed_before_downloading ... ok
test run::playback::tests::decide_probe_failure_fails_closed_for_play_and_pipe ... ok
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 663 filtered out; finished in 0.05s

$ INSTA_UPDATE=no cargo test -p playr --locked --lib probe_outdated_failure_surfaces_outdated_line
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 666 filtered out; finished in 0.01s

$ INSTA_UPDATE=no cargo test -p playr --locked --test cli probe_failure
test moderation::download_probe_failure_blocks_before_downloading ... ok
test moderation::probe_failure_blocks_play_before_fetching_or_launching_player ... ok
test moderation::pipe_probe_failure_blocks_before_starting_player_or_producer ... ok
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 110 filtered out; finished in 0.05s
```

## Required checks

All commands run from `/home/playground/Projects/playr`.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | PASS (exit 0) |
| `cargo clippy -p playr --all-targets --locked -- -D warnings` | PASS (exit 0) |
| `cargo clippy -p playr --no-default-features --lib --locked -- -D warnings` | PASS (exit 0) |
| `cargo clippy -p playr --locked --all-targets --features frontend-api -- -D warnings` | PASS (exit 0) |
| `INSTA_UPDATE=no cargo test -p playr --locked` | PASS: lib 667 passed, main 0 passed, CLI 113 passed, doc 7 passed; 0 failed |
| `cargo test -p playr --locked --features frontend-api --lib` | PASS: 667 passed, 0 failed |
| `python3 scripts/check_architecture.py` | PASS: 744 files, 0 violations |
| `python3 scripts/size-budget.py` | PASS: 0/3 baseline; 844 files, 6016 functions |
| `git diff --check` | PASS (exit 0) |

Selected exact outputs:

```text
$ cargo clippy -p playr --all-targets --locked -- -D warnings
    Checking playr v1.9.0 (/home/playground/Projects/playr/crates/playr)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 2.94s

$ cargo clippy -p playr --no-default-features --lib --locked -- -D warnings
    Checking playr v1.9.0 (/home/playground/Projects/playr/crates/playr)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.11s

$ cargo clippy -p playr --locked --all-targets --features frontend-api -- -D warnings
    Checking playr v1.9.0 (/home/playground/Projects/playr/crates/playr)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 3.02s

$ INSTA_UPDATE=no cargo test -p playr --locked
running 667 tests
test result: ok. 667 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 23.92s
running 0 tests
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
running 113 tests
test result: ok. 113 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.13s
running 7 tests
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

$ cargo test -p playr --locked --features frontend-api --lib
running 667 tests
test result: ok. 667 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 23.91s

$ python3 scripts/check_architecture.py
architecture: OK
  checked: 744 file(s), 0 violation(s)

$ python3 scripts/size-budget.py
size-budget: OK
  baseline: 0 file(s), 3 function(s); measured: 844 file(s), 6016 function(s)
  budgets: file <= 1000 production lines, function <= 100 lines, args <= 5
```

Not run: VISTORA tests/clippy/UI (scope is `crates/playr` only), macOS/Windows runners,
GitHub Actions. No commits or pushes were made.
