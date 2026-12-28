# Stage 3e verification (2026-12-28)

Environment: Linux x86_64, branch `chore/maintainability-pass` at `0a2692b`,
rustc/cargo 1.100.1, Python 3.14.10. Commands ran from the repository root. Changes are
uncommitted in the working tree for the controller.

Scope: `crates/vistora` only plus maintainability records. No UI, behavior, message,
dependency, vendor, or unsafe/FFI changes. No bug or security fixes. H5, H6, M1-M4, all
other Stage 0 findings, and Stage 2b N1-N3 remain unfixed and approval-gated per
`temp/START.md`. `scripts/`, `crates/playr`, and `temp/` were not modified.

## Test module splits

Each inline `#[cfg(test)] mod tests { ... }` moved unchanged into a sibling `tests.rs`
file, and the production file now declares `#[cfg(test)] mod tests;`. All seven inline
modules were plain `#[cfg(test)]`, so no `vistora-tests` gate was needed. Module paths
are unchanged.

| Production file | New test file | `#[test]` count |
| --- | --- | --- |
| `crates/vistora/src/services/downloads_service.rs` | `crates/vistora/src/services/downloads_service/tests.rs` | 27 |
| `crates/vistora/src/services/playback/player_preferences.rs` | `crates/vistora/src/services/playback/player_preferences/tests.rs` | 13 |
| `crates/vistora/src/services/playback/player_keymap.rs` | `crates/vistora/src/services/playback/player_keymap/tests.rs` | 12 |
| `crates/vistora/src/player_backend/native/observed.rs` | `crates/vistora/src/player_backend/native/observed/tests.rs` | 11 |
| `crates/vistora/src/services/playback/bookmarks.rs` | `crates/vistora/src/services/playback/bookmarks/tests.rs` | 12 |
| `crates/vistora/src/pages/downloads.rs` | `crates/vistora/src/pages/downloads/tests.rs` | 9 |
| `crates/vistora/src/services/playback/capture.rs` | `crates/vistora/src/services/playback/capture/tests.rs` | 13 |

Total moved tests: 97. Default lib test listing reports 86 of them; the 11
`player_backend::native::observed::tests` tests compile only with the `native-player`
feature and passed in the filtered native-player run below.

A token comparison against `HEAD` confirmed that production code and test bodies are
identical apart from module wrapper removal, dedent, and rustfmt reflow. Function names
and test names are unchanged. `cargo fmt --all` formatted only the new test files after
dedent.

Module declaration placement note: `services/downloads_service.rs` declares
`#[cfg(test)] mod tests;` beside `mod paths;` and `mod storage;` near the top of the file
instead of at the end. The existing `scripts/size-budget.py` char-literal lexer misreads
the escaped char literal `'\\'` at
`crates/vistora/src/services/downloads_service.rs:1045`, in `looks_like_local_input`,
and stops tokenizing after that line. Placing the declaration before that line lets the
declaration-aware test-only index recognize the new test file without changing any
script. This is a crates/vistora-only adjustment; the lexer bug is recorded under
Boundary notes.

## Line counts and line tax

Raw line counts with `wc -l` before the split and after rustfmt.

| File | Before | After production file | Moved test file |
| --- | --- | --- | --- |
| `services/downloads_service.rs` | 2506 | 1197 | 1303 |
| `services/playback/player_preferences.rs` | 1718 | 1064 | 653 |
| `services/playback/player_keymap.rs` | 1506 | 1051 | 452 |
| `player_backend/native/observed.rs` | 1254 | 660 | 593 |
| `services/playback/bookmarks.rs` | 1233 | 675 | 557 |
| `pages/downloads.rs` | 1211 | 933 | 277 |
| `services/playback/capture.rs` | 1209 | 788 | 419 |
| **Total** | **10637** | **6368** | **4254** |

Totals across the seven production files and their new test files: 10637 before, 10622
after. Production files lost 4269 lines, the new test files hold 4254 lines, and the net
tree change is 15 fewer lines from removing module wrappers and rustfmt reflow. The
size-budget check still passes with 844 measured files, 7 more than before for the new
test modules, and the same 6009 production functions.

## Dead code allowances

No dead code was removed. The audit items and the checks that kept them:

- `crates/vistora/src/player_backend.rs`: `MenuPresentation::GpuiPanel` has
  `#[cfg_attr(not(feature = "native-player"), allow(dead_code))]`; `PlayerCapability` and
  `CapabilitySet::native()` have `expect(dead_code)` when neither `test` nor
  `native-player` is enabled. These are live native-player and test interfaces and
  feature-gated API, not private dead code.
- `crates/vistora/src/state/player_ui_state/capture.rs`: `BackendRecordingOutcome`
  constructors `saved`, `failed`, `cancelled` and `to_json`, plus
  `BackendRecordingState::to_json`, carry `cfg_attr(... allow(dead_code))` guards for
  non-native builds. Native recording code and capture/snapshot tests use them.
- `crates/vistora/src/services/playback/capture.rs`: the module-level
  `cfg_attr(not(feature = "native-player"), allow(dead_code))` covers capture helpers
  used by the native player backend. They are live under `native-player`.
- `crates/vistora/src/components/sidebar.rs`: the `SelectHandler` alias is used at 30+
  call sites across `app.rs`, `app_handlers`, `app_render`, components, pages, and
  tests. It is kept.

Evidence: temporarily removing every `dead_code` allowance in those three modules and
running clippy showed 0 `dead_code` warnings with
`--features native-player --all-targets` and
`--features native-player,vistora-tests --all-targets`. Default and `vistora-tests`
builds without `native-player` reported only the expected native-only items (35 lib
warnings, plus 10 or 9 lib-test warnings), which are used when `native-player` is
enabled. The original allowances were restored unchanged.

## Boundary notes

- All seven new `tests.rs` files resolve as test-only in both `scripts/size-budget.py`'s
  `TestOnlyModuleIndex` and `scripts/check_architecture.py`'s `TestOnlyIndex`
  (confirmed true for each file). The architecture guard checked 744 files with 0
  violations, up from 737 files for the seven new test modules. Size-budget measured
  844 files and 6009 functions, with 7 new files and no new production functions.
  `size-budget.toml` and the guard scripts are unchanged.
- No additional safe crates/vistora-only boundary tightening was found beyond the test
  module split. The remaining boundary items are deferred and approval-gated:
  - M1 backend type re-exports cross service and state boundaries in
    `services/downloads_service.rs:14-22`, `state/downloads_state.rs:14-16`,
    `services/profile/settings_service/mod.rs:13-14`, and
    `services/personalization/history_service.rs:12`. Moving them to VISTORA-owned DTOs
    changes cross-layer types and UI/state code.
  - M2 `vistora-tests` test hooks remain compiled in feature builds in
    `state/search_state.rs`, `state/search_state/enrichment_test_hook.rs`,
    `app_playback.rs`, and `app_playback/embedded_html_test_hook.rs`. Re-gating them
    changes the feature test surface used by the UI integration suites.
  - M3 the UI path probe `entry.folder.is_dir()` remains in
    `app_downloads.rs:78` inside the downloads load completion. Moving the check into a
    service or background result changes async behavior and folder state handling.
- Script proposal, not implemented because scripts are outside this stage's
  crates/vistora scope:
  - Update `scripts/check_architecture.py` `PATH_PROBE_METHODS` to include `is_dir`,
    `is_symlink`, `canonicalize`, `try_exists`, `read_dir`, and `symlink_metadata`, with
    self-tests, and update the guard description in `docs/vistora-architecture.md`.
  - Fix `scripts/size-budget.py` `blank_literals_and_comments` handling of escaped char
    literals such as `'\\'`. The current scan skips the closing quote and blanks the rest
    of the file, which also truncates `scripts/check_architecture.py` tokens after that
    line because the architecture guard reuses `STRIP_FOR_MEASURE`. Add lexer tests that
    parse tokens and declarations after the char literal.

## Checks

| Check | Result | Evidence |
| --- | --- | --- |
| `cargo fmt --all -- --check` | PASS | exit 0, no output |
| `cargo clippy -p vistora --all-targets --locked -- -D warnings` | PASS | `Finished dev profile ... in 41.14s` |
| `cargo clippy -p vistora --features vistora-tests --all-targets --locked -- -D warnings` | PASS | `Finished dev profile ... in 41.06s` |
| `INSTA_UPDATE=no cargo test -p vistora --locked --lib` | PASS | `test result: ok. 1635 passed; 0 failed; 3 ignored; ... finished in 15.51s` |
| `INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked` | PASS | `test result: ok. 1857 passed; 0 failed; 3 ignored; ... finished in 44.78s` |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features native-player --lib --locked player_backend::native::observed::tests` | PASS | 11 passed, 0 failed, 1756 filtered (extra check for the native-only moved module) |
| `RUSTDOCFLAGS="-D warnings" cargo doc -p vistora --no-deps --locked` | PASS | generated `target/doc/vistora/index.html` (9.13s) |
| `python3 scripts/check_architecture.py` | PASS | `architecture: OK`; `checked: 744 file(s), 0 violation(s)` |
| `python3 scripts/test_check_architecture.py` | PASS | 40 tests, `OK` (5.569s) |
| `python3 scripts/size-budget.py` | PASS | `size-budget: OK`; baseline 0 files, 3 functions; measured 844 files, 6009 functions |
| `python3 scripts/test_size_budget.py` | PASS | 27 tests, `OK` (0.729s) |
| `git diff --check` | PASS | exit 0, no output |

Test counts are unchanged from Stage 3d: 1635 passed and 3 ignored in the default lib
suite; 1857 passed and 3 ignored in the `vistora-tests` lib suite. No UI change was
made, so screenshots are not applicable and none were reused. Not run here: VISTORA UI
integration suites, real-window launch, macOS and Windows runners, GitHub Actions. No
new bug or security findings. Next per plan: Stage 3f PIN security audit.
