# Stage 3a verification (2026-12-28)

Environment: Linux x86_64, branch `chore/maintainability-pass` at `376a6fa`;
rustc/cargo 1.100.1, Python 3.14.10. Commands ran from the repository root.
Scope: `crates/vistora` only. No UI, behavior, message, dependency, vendor, or unsafe/FFI
changes.

## Changes verified

- Moved the inline feature-gated test module from `crates/vistora/src/pages/player.rs` to
  `crates/vistora/src/pages/player/tests.rs` (module path unchanged at
  `pages::player::tests`). `player.rs` now declares:
  `#[cfg(all(test, feature = "vistora-tests"))] mod tests;`.
- All 56 tests and helper fixtures are preserved unchanged in logic and assertions; only
  rustfmt line-wrapping changes were applied after dedenting the extracted file.
- Test-only exemption needed no script or architecture-doc change: the external module
  declaration matches the declaration-aware `TestOnlyModuleIndex` rules in
  `scripts/size-budget.py` and `scripts/check_architecture.py`
  (`docs/vistora-architecture.md` lines 416-427).
- No visible UI change; screenshots are not applicable and none were reused.

## Size and test counts

| Item | Before | After |
| --- | --- | --- |
| `crates/vistora/src/pages/player.rs` lines | 5173 | 482 |
| `crates/vistora/src/pages/player/tests.rs` lines | 0 (inline) | 4660 |
| Inline/moved player tests (`#[test]`) | 56 | 56 |
| Player test run (filtered, `vistora-tests`) | n/a | 56 passed, 0 failed, 1793 filtered |

Before extraction the inline module spanned original `player.rs` lines 481-5173 (4690
content lines); after dedent and `cargo fmt --all`, the external file is 4660 lines.

## Checks

| Check | Result | Evidence |
| --- | --- | --- |
| `cargo fmt --all -- --check` | PASS | no output after formatting |
| `cargo clippy -p vistora --all-targets --locked -- -D warnings` | PASS | finished in 28.53s |
| `cargo clippy -p vistora --features vistora-tests --all-targets --locked -- -D warnings` | PASS | finished in 27.51s |
| `INSTA_UPDATE=no cargo test -p vistora --locked --lib` | PASS | 1627 passed, 0 failed, 1 ignored (12.99s) |
| `INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked` | PASS | 1848 passed, 0 failed, 1 ignored (45.63s) |
| `INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked pages::player::tests` | PASS | 56 passed, 0 failed, 1793 filtered (12.09s) |
| `RUSTDOCFLAGS="-D warnings" cargo doc -p vistora --no-deps --locked` | PASS | generated `target/doc/vistora/index.html` |
| `python3 scripts/check_architecture.py` | PASS | checked 737 files, 0 violations (before: 736 files) |
| `python3 scripts/test_check_architecture.py` | PASS | 40 tests |
| `python3 scripts/size-budget.py` | PASS | baseline 0 files / 3 functions; measured 837 files / 5975 functions (before: 836 files) |
| `python3 scripts/test_size_budget.py` | PASS | 27 tests (extra check) |
| `git diff --check` | PASS | no output |

First `cargo fmt --all -- --check` after extraction reported 16 formatting diffs in the new
`tests.rs` due to reduced indentation; `cargo fmt --all` applied formatting-only reflows and
the re-run check passed. No assertions or test logic changed.

Not run in this stage: VISTORA UI integration suites and real-window launch (test-only
move, no production code or visible UI change; screenshots not applicable); macOS/Windows
runners; GitHub Actions.
