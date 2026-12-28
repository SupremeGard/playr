# H3 list-formats follow-up verification evidence (2026-12-28)

Approved H3 follow-up: apply the moderation probe gate to `--list-formats`, keep
local files, direct media URLs, and `--no-ytdlp` working with name/URL-only checking,
and document that limitation.

Repository: `/home/playground/Projects/playr`, branch `chore/maintainability-pass`.
Scope: `crates/playr` only, plus `docs/REFERENCE.md`, `README.md`,
`docs/maintainability/STATUS.md`, and this evidence file. H5/H6, N1-N3 and all
other findings were not changed; `crates/vistora` was not touched; no
dependencies, vendor, unsafe/FFI, `temp/`, commits, or pushes.

## User-visible changes

- `playr --list-formats` on a normal remote web URL now runs the same probe and
  resolved-URL moderation gate as playback before calling `yt-dlp -F`:
  - an adult resolved URL is blocked with `ModerationBlocked` (exit code 3) and
    formats are not listed;
  - a probe failure blocks with the underlying `yt-dlp failed` error (exit code
    1) and formats are not listed;
  - an outdated yt-dlp heal path is preserved: an outdated probe heals and
    re-probes once, and an outdated `-F` failure heals and re-probes before
    retrying formats.
- `--list-formats` on local files, non-URLs, direct media URLs, local-host URLs,
  and `--no-ytdlp` targets does not probe. It keeps the existing listing behavior
  and applies the existing name/URL moderation check; an adult-named skip target
  still blocks at run entry (exit 3) before invoking yt-dlp.
- `docs/REFERENCE.md` documents the gate and name/URL-only limit in the
  `--list-formats` option row, a new CLI `Moderation` section, and Known
  limitations. `README.md` documents it in the Safety bullet. Both note that
  local files, direct media URLs, local-host URLs, and `--no-ytdlp` targets on
  other commands are checked by name and URL only and are not content-inspected.
- CLI help text and snapshots were not changed. `--list-formats` still ignores
  `--dry-run` and calls formats as before.

## Production code and tests changed

- `crates/playr/src/run/playback.rs`:
  - added `skip_ytdlp_target(cli, target) -> Result<bool>`, which applies the
    existing skip predicate (existing path, non-URL, `--no-ytdlp`, direct media,
    local host) and runs `ensure_resolved_allowed` on skipped targets;
  - `decide` now uses that shared helper;
  - extracted the `list_formats` branch into `list_formats` using the helper,
    calling `ensure_ytdlp` and `probe_and_gate` for probed targets before
    `formats`, with heal and re-probe on the outdated `formats` path.
- `crates/playr/tests/cli/moderation.rs`: added
  `list_formats_probe_blocks_adult_resolved_url_before_listing`,
  `list_formats_probe_failure_blocks_before_listing`,
  `list_formats_skips_probe_for_local_direct_and_no_ytdlp_targets` (local file,
  direct media URL, local-host URL, `--no-ytdlp`), and
  `list_formats_blocks_adult_named_skip_target_before_ytdlp`.
- `crates/playr/tests/cli/download.rs`: existing list-formats fake yt-dlp
  scripts now answer `-g` with a benign resolved URL so success, generic `-F`
  failure, and heal tests continue to exercise their intended paths behind the
  new probe gate.

## Failing before fix

The new tests were added and run before changing production code. The two probe
regressions failed; the skip-path behavior pins, adult-named skip block, and
existing list-formats tests passed.

```text
$ INSTA_UPDATE=no cargo test -p playr --locked --test cli list_formats
   Compiling playr v1.9.0 (/home/playground/Projects/playr/crates/playr)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 5.21s
     Running tests/cli.rs (target/debug/build/playr/9cdfe8dc55e8238d/out/cli-9cdfe8dc55e8238d)

running 8 tests
test moderation::list_formats_blocks_adult_named_skip_target_before_ytdlp ... ok
test download::list_formats_generic_failure_keeps_generic_message_and_replays_stderr ... ok
test moderation::list_formats_probe_blocks_adult_resolved_url_before_listing ... FAILED
test download::list_formats_outdated_failure_surfaces_the_outdated_line ... ok
test download::list_formats_prints_captured_output_on_success ... ok
test moderation::list_formats_probe_failure_blocks_before_listing ... FAILED
test download::list_formats_heals_outdated_and_retries_once ... ok
test moderation::list_formats_skips_probe_for_local_direct_and_no_ytdlp_targets ... ok

failures:

---- moderation::list_formats_probe_blocks_adult_resolved_url_before_listing stdout ----

thread 'moderation::list_formats_probe_blocks_adult_resolved_url_before_listing' (259475) panicked at crates/playr/tests/cli/moderation.rs:244:10:
Unexpected return code, failed var == 3
└── var: 0

command=`XDG_DATA_HOME="/tmp/.tmpf1HJk3/data" "/home/playground/Projects/playr/target/debug/playr" "--ytdlp-bin" "/tmp/.tmpf1HJk3/fake-ytdlp" "--list-formats" "https://example.com/watch/1"`
code=0
stdout="137 mp4 1920x1080\n"
stderr=""

note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

---- moderation::list_formats_probe_failure_blocks_before_listing stdout ----
thread 'moderation::list_formats_probe_failure_blocks_before_listing' (259477) panicked at crates/playr/tests/cli/moderation.rs:276:10:
Unexpected return code, failed var == 1
└── var: 0

command=`XDG_DATA_HOME="/tmp/.tmpHFdrtH/data" "/home/playground/Projects/playr/target/debug/playr" "--ytdlp-bin" "/tmp/.tmpHFdrtH/fake-ytdlp" "--list-formats" "https://example.com/watch/1"`
code=0
stdout="137 mp4 1920x1080\n"
stderr=""



failures:
    moderation::list_formats_probe_blocks_adult_resolved_url_before_listing
    moderation::list_formats_probe_failure_blocks_before_listing

test result: FAILED. 6 passed; 2 failed; 0 ignored; 0 measured; 109 filtered out; finished in 0.16s

error: test failed, to rerun pass `-p playr --test cli`

[exit:101]
```

## Passing after fix

```text
$ INSTA_UPDATE=no cargo test -p playr --locked --test cli list_formats
   Compiling playr v1.9.0 (/home/playground/Projects/playr/crates/playr)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 3.53s
     Running tests/cli.rs (target/debug/build/playr/9cdfe8dc55e8238d/out/cli-9cdfe8dc55e8238d)

running 8 tests
test moderation::list_formats_blocks_adult_named_skip_target_before_ytdlp ... ok
test moderation::list_formats_probe_failure_blocks_before_listing ... ok
test moderation::list_formats_probe_blocks_adult_resolved_url_before_listing ... ok
test download::list_formats_outdated_failure_surfaces_the_outdated_line ... ok
test download::list_formats_generic_failure_keeps_generic_message_and_replays_stderr ... ok
test download::list_formats_prints_captured_output_on_success ... ok
test download::list_formats_heals_outdated_and_retries_once ... ok
test moderation::list_formats_skips_probe_for_local_direct_and_no_ytdlp_targets ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 109 filtered out; finished in 0.17s
```

## Required checks

All commands run from `/home/playground/Projects/playr`.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | PASS (exit 0, no output) |
| `cargo clippy -p playr --all-targets --locked -- -D warnings` | PASS (exit 0) |
| `cargo clippy -p playr --no-default-features --lib --locked -- -D warnings` | PASS (exit 0) |
| `cargo clippy -p playr --locked --all-targets --features frontend-api -- -D warnings` | PASS (exit 0) |
| `INSTA_UPDATE=no cargo test -p playr --locked` | PASS: lib 671 passed, main 0 passed, CLI 117 passed, doc 7 passed; 0 failed |
| `cargo test -p playr --locked --features frontend-api --lib` | PASS: 671 passed, 0 failed |
| `python3 scripts/check_architecture.py` | PASS: 744 files, 0 violations |
| `python3 scripts/size-budget.py` | PASS: 0/3 baseline; 844 files, 6036 functions |
| `git diff --check` | PASS (exit 0) |

Selected exact outputs:

```text
$ cargo clippy -p playr --all-targets --locked -- -D warnings
    Checking playr v1.9.0 (/home/playground/Projects/playr/crates/playr)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 4.51s

$ cargo clippy -p playr --no-default-features --lib --locked -- -D warnings
    Checking playr v1.9.0 (/home/playground/Projects/playr/crates/playr)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 2.04s

$ cargo clippy -p playr --locked --all-targets --features frontend-api -- -D warnings
    Checking playr v1.9.0 (/home/playground/Projects/playr/crates/playr)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 6.28s

$ INSTA_UPDATE=no cargo test -p playr --locked
running 671 tests
test result: ok. 671 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 33.96s
running 0 tests
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
running 117 tests
test result: ok. 117 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.15s
running 7 tests
test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

$ cargo test -p playr --locked --features frontend-api --lib
running 671 tests
test result: ok. 671 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 34.60s

$ python3 scripts/check_architecture.py
architecture: OK
  checked: 744 file(s), 0 violation(s)

$ python3 scripts/size-budget.py
size-budget: OK
  baseline: 0 file(s), 3 function(s); measured: 844 file(s), 6036 function(s)
  budgets: file <= 1000 production lines, function <= 100 lines, args <= 5
```

Not run: VISTORA tests/clippy/UI (scope is `crates/playr` plus docs), macOS/Windows
runners, GitHub Actions. No commits or pushes were made.
