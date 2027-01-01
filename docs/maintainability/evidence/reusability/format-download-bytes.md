# format_download_bytes boundary promotion fix

## Summary

- Base commit: `3233b89` (`docs: record VISTORA reusability baseline`).
- Date: 2026-12-31.
- Scope: the `format_download_bytes` bug from Stage 8 of `temp/files/VISTORA_full_fix_plan.md`. No commit or push.
- Changed files:
  - `crates/vistora/src/pages/downloads/formatting.rs` (`format_download_bytes`, lines 32-39).
  - `crates/vistora/src/pages/downloads/tests.rs` (new regression test, lines 23-31).

## Root cause

`format_download_bytes` picks the display unit from the raw byte count, then rounds the value to one decimal place. When rounding carries the tenths digit to 10, the code increments the whole number but leaves the unit unchanged. Values just below a unit boundary therefore render as `1024.0` in the smaller unit. For example, `1_048_575` bytes (`1024 * 1024 - 1`) rendered as `"1024.0 KB"` instead of `"1.0 MB"`.

The same carry issue applied at every non-final boundary: KB to MB, MB to GB, and GB to TB. The formatter uses binary thresholds (`1024`) with the fixed unit list `["B", "KB", "MB", "GB", "TB"]`, whole bytes without decimals below 1024, and fixed one-decimal output for other units. The final TB unit has no next unit, so values at or above its boundary remain in TB; `u64::MAX` stays `"16777216.0 TB"`.

## Fix

In `crates/vistora/src/pages/downloads/formatting.rs:32-39`, when a rounding carry increments `whole` and `whole == 1024` with another unit available, set `whole = 1` and advance `unit` by one. Normal values, fixed one-decimal formatting, byte output, and the TB cap are unchanged.

All callers stay on `format_download_bytes` as before: `format_speed` (line 46), `format_rate_limit` (line 50), `upload_summary` (lines 86, 93), `status_text` (lines 119, 120, 145, 146, 151), and `share_status_text` (lines 210, 211). The byte formatter remains separate from time formatters.

## Failing test before fix

Command:

```sh
xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked pages::downloads::tests::byte_and_speed_formatting_promote_at_rounded_unit_boundaries -- --exact
```

Output summary:

```text
running 1 test
test pages::downloads::tests::byte_and_speed_formatting_promote_at_rounded_unit_boundaries ... FAILED

failures:

---- pages::downloads::tests::byte_and_speed_formatting_promote_at_rounded_unit_boundaries stdout ----

thread 'pages::downloads::tests::byte_and_speed_formatting_promote_at_rounded_unit_boundaries' (2425933) panicked at crates/vistora/src/pages/downloads/tests.rs:26:5:
assertion `left == right` failed
  left: "1024.0 KB"
 right: "1.0 MB"
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

failures:
    pages::downloads::tests::byte_and_speed_formatting_promote_at_rounded_unit_boundaries

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 1972 filtered out; finished in 0.00s
```

Exit code: `101`.

## Passing test after fix

Command:

```sh
xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked pages::downloads::tests::byte_and_speed_formatting_promote_at_rounded_unit_boundaries -- --exact
```

Output summary:

```text
running 1 test
test pages::downloads::tests::byte_and_speed_formatting_promote_at_rounded_unit_boundaries ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1972 filtered out; finished in 0.00s
```

The regression test covers rounding stays in unit at `1_048_524` -> `"1023.9 KB"`, and promotion at MB, GB, and TB boundaries, `format_speed` propagation, and the TB cap at `u64::MAX`.

## Verification commands and results

All commands ran from `/home/playground/Projects/playr`.

| Command | Result |
| --- | --- |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked pages::downloads::tests::` | exit 0; 12 passed, 0 failed, 1961 filtered out |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked` | exit 0; 1972 passed, 0 failed, 1 ignored (1973 total); baseline had 1971 passed before adding this test |
| `cargo fmt --all -- --check` | exit 0; no output |
| `cargo clippy -p vistora --all-targets --locked -- -D warnings` | exit 0 |
| `cargo clippy -p vistora --features vistora-tests --all-targets --locked -- -D warnings` | exit 0 |
| `git diff --check` | exit 0; no output |

Environment note: unrelated concurrent working-tree edits were present in other files during the full-suite and Clippy runs. The change recorded here is limited to the two files listed above; the scoped diff is 14 added lines across those files.

## UNTESTED

- No native-window screenshot of the Downloads page with a boundary value. The fix is in a pure formatting function and existing status rendering tests pass unchanged.
- Feature combinations outside `vistora-tests` (such as `native-player` Clippy and test variants) and the separate E2E suites were not run for this change.
- The status strings that call `format_download_bytes` were not given new boundary-specific integration assertions; existing `status_text` and `share_status_text` tests cover their normal formatting paths.
