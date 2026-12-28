# Stage 2c verification (2026-12-28)

Environment: Linux x86_64, branch `chore/maintainability-pass`;
rustc/cargo 1.100.1, Python 3.14.10. Commands ran from the repository root.
Scope: `crates/playr` only. No behavior, CLI, public API, config, dependency, vendor, or
unsafe/FFI changes.

## Changes verified

- Deduplicated `delta_bps` into `crates/playr/src/download.rs` for
  `download/torrent.rs` and `download/share/worker.rs`, with a new unit test covering floor
  division, zero elapsed, and saturation.
- Defined `ShareState`, `ShareProgress`, and `ShareStartOptions` once in
  `download/share/handle.rs` instead of separate stub/real copies.
- Extracted `run/catalog.rs::screen_archive_fallback` and shared it between
  `run/find.rs` and `run/serve.rs`, with a new screening policy unit test.
- Extracted `run/record.rs` `Resume`/`resume_find` for `--next` and `--continue`; existing
  CLI integration tests cover both commands.
- Added module-level docs to touched modules; skipped deduplication candidates are recorded
  with reasons in `docs/maintainability/STATUS.md`.

## Checks

| Check | Result | Evidence |
| --- | --- | --- |
| `cargo fmt --all -- --check` | PASS | no output |
| `cargo clippy -p playr --all-targets --locked -- -D warnings` | PASS | |
| `cargo clippy -p playr --no-default-features --lib --locked -- -D warnings` | PASS | |
| `cargo clippy -p playr --locked --all-targets --features frontend-api -- -D warnings` | PASS | |
| `INSTA_UPDATE=no cargo test -p playr --locked` | PASS | 663 lib, 0 bin, 110 CLI, 7 doc tests passed |
| `cargo test -p playr --locked --features frontend-api --lib` | PASS | 663 passed |
| `RUSTDOCFLAGS="-D warnings" cargo doc -p playr --no-deps --locked` | PASS | |
| `python3 scripts/check_architecture.py` | PASS | checked 736 files, 0 violations |
| `python3 scripts/size-budget.py` | PASS | baseline 0 files / 3 functions; measured 836 files / 5975 functions |
| `python3 scripts/test_check_architecture.py` | PASS | 40 tests |
| `python3 scripts/test_size_budget.py` | PASS | 27 tests |
| `git diff --check` | PASS | no output |
| `cargo clippy -p playr --no-default-features --features frontend-api --all-targets --locked -- -D warnings` | PASS | extra feature-matrix check for stub share types |
| `cargo test -p playr --locked --no-default-features --lib` | PASS | 621 passed |
| `cargo test -p playr --locked --no-default-features --features frontend-api --lib` | PASS | 621 passed |
| `cargo build -p playr --locked` | PASS | built `target/debug/playr` |
| Isolated-XDG `target/debug/playr --continue` smoke | PASS | exit 2; `playr: no watched episode to continue from` (unchanged) |

Manual smoke command:

```text
$ XDG_STATE_HOME=/tmp/opencode/stage2c/xdg-state \
  XDG_CONFIG_HOME=/tmp/opencode/stage2c/xdg-config \
  XDG_DATA_HOME=/tmp/opencode/stage2c/xdg-data \
  target/debug/playr --continue
playr: no watched episode to continue from
  play a series episode first (e.g. playr "show s01e01")
exit=2
```

Not run in this stage: VISTORA suites/UI (scope `crates/playr` only; no VISTORA files
touched), macOS/Windows runners, GitHub Actions.
