# Stage 1 app test helpers

## Summary

- Base commit: `e985667` (`fix(vistora): promote rounded download byte units`).
- Date: 2026-12-31.
- Scope: Stage 1 item #10 app UI test helpers (`set_field`, `reveal_element`, `visible_bounds`, shared `click_revealed`) and the `play_and_settle` helper in `app_events/no_vpn.rs`. No commit or push.
- Source diff: 6 files changed, 112 insertions, 191 deletions (net -79 lines).
- Concurrent unrelated working-tree edits were present in other files during commands; this task changed only the files below plus this evidence file.

## Changed files

| File | Lines | Change |
| --- | --- | --- |
| `crates/vistora/src/app_profiles/test_support.rs` | +61 / -1 | Added shared `set_field`, `reveal_element`, `click_revealed`, and `visible_bounds`. `reveal_element` uses the 16-iteration loop and detailed failure snapshots from the report. |
| `crates/vistora/src/app_profiles/tests.rs` | +3 / -52 | Removed local `set_field`, `reveal_element`, and `click_revealed`; imported shared helpers; removed unused imports. |
| `crates/vistora/src/app_profiles/storage/tests.rs` | +2 / -12 | Removed local `set_field`; imported shared helper; removed unused imports. |
| `crates/vistora/src/app_loading/collections/tests.rs` | +2 / -13 | Removed local `set_field`; imported shared helper; removed unused imports. |
| `crates/vistora/src/app_events/tests.rs` | +16 / -26 | Removed local `visible_bounds`; imported shared helper. Label context stays in surrounding assertion messages; no test asserts the old panic string. |
| `crates/vistora/src/app_events/no_vpn.rs` | +28 / -87 | Removed local `reveal_element`, `reveal_and_click`, and `visible_bounds`; imported shared helpers. Added `play_and_settle`, replacing five repeated play/wait/render blocks while keeping each flow's setup, expect context, assertions, and policy checks separate. |
| `docs/maintainability/evidence/reusability/stage1-app-tests.md` | new | This evidence file. |

## Behavior notes

- `app_profiles::reveal_element` iterates 16 times instead of 8, per the report; a reveal that previously succeeded within 8 iterations still succeeds, and failure still asserts with detailed snapshots.
- `no_vpn::reveal_element` keeps 16 iterations. Its failure panic now uses the detailed shared message; no test asserts the old shorter string.
- `visible_bounds` uses the shared `"{id} visible"` panic message. No test asserts either old panic message (`rg` checked); surrounding assertions keep their labels.
- `no_vpn::click_revealed` replaces `reveal_and_click` at three call sites using the same element IDs.
- `play_and_settle` preserves the five original `.expect(...)` messages:
  `"play unprotected serve"`, `"play failed serve"`, `"play failing VPN media"` (used twice), and `"play failing no-match media"`.
- Flow-specific setup and assertions stay local, including the resize before the narrow-viewport VPN failure, the non-VPN failure's different serve script, and the manual-retry policy assertions.

## Commands and results

All commands ran from `/home/playground/Projects/playr`.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; no output |
| `rustfmt --edition 2024 --check <six changed Rust files>` | exit 0 |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked app_profiles` | exit 0; 26 passed, 0 failed, 1947 filtered out |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked app_loading::collections` | exit 0; 5 passed, 0 failed, 1968 filtered out |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked app_events` | exit 0; 41 passed, 0 failed, 1932 filtered out (includes 11 `app_events::no_vpn` tests) |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings |
| `git diff --check` | exit 0; no output |

The first `app_profiles` run reported three unused-import warnings from removed helper signatures; those imports were removed and the rerun above is clean.

## UNTESTED

- Full `vistora` library suite, e2e suites, `native-player` feature combinations, and the default no-`vistora-tests` variant were not rerun for this test-only change.
- Failure paths of `reveal_element` and missing-element panics of `visible_bounds` were not forced in tests.
- Other Stage 1 item #10 sites (`dup_ref`, off-UI assertions) and catalog/library/download tests outside `app_events/no_vpn.rs` were not touched.
- E2E harness files and `app_downloads` tests were not touched, despite unrelated concurrent edits in the working tree.
