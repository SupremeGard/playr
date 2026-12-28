# H4 verification evidence (2026-12-28)

Approved fix H4: PIN gate fails open on corrupt/unreadable profile metadata.

Repository: `/home/playground/Projects/playr`, branch `chore/maintainability-pass`.
Scope: `crates/vistora` only, plus this evidence file and `docs/maintainability/STATUS.md`.

Changed production code:

- `crates/vistora/src/services/profile/profile_service/store/metadata.rs`
  - Only `ErrorKind::NotFound` maps missing metadata to `Metadata::default()`
    (`PinCredential::None`, `PinStatus::Unprotected`).
  - Malformed JSON, non-object JSON (including `null`), and invalid UTF-8 (`InvalidData`)
    return `PinStatus::Corrupt`; before quarantining, an owner-only
    `profile.json.corrupt` marker is written so later reads/boots stay locked instead of
    treating the missing file as a new unprotected profile.
  - Permission and other read I/O errors return `PinStatus::Corrupt` without moving or
    deleting the file.
  - `write_metadata` keeps the atomic owner-only write and removes the corrupt marker after a
    successful rewrite, so explicit `set_pin_in` reset recovers while rename/avatar preserve
    corrupt status (a rewritten corrupt block serializes as an invalid `pin_phc` string and
    stays `Corrupt`).
- Tests added/updated:
  - `crates/vistora/src/services/profile/profile_service/store/tests.rs`
    (`corrupt_profile_json_is_quarantined_not_overwritten` extended;
    `malformed_json_metadata_is_corrupt_and_quarantine_keeps_it_locked`;
    `wrong_top_level_json_type_metadata_is_corrupt`;
    `missing_metadata_is_unprotected`;
    `unreadable_metadata_is_corrupt_and_not_quarantined` (Unix)).
  - `crates/vistora/src/state/profiles_state/tests/boot.rs`
    (`boot_plan_corrupt_metadata_json_fails_closed_across_restart`).

H4 only: 3f-1..3f-4 (gate `Unprotected` unlock, symlink metadata reads, boot load-error
default, unlock reload slug mismatch) were not changed.

## Failing before fix

The regression tests were added and run before editing `metadata.rs`.

### Store / service tests

```text
$ INSTA_UPDATE=no cargo test -p vistora --locked --lib services::profile::profile_service::store::tests
running 19 tests
...
test services::profile::profile_service::store::tests::corrupt_profile_json_is_quarantined_not_overwritten ... FAILED
test services::profile::profile_service::store::tests::malformed_json_metadata_is_corrupt_and_quarantine_keeps_it_locked ... FAILED
test services::profile::profile_service::store::tests::wrong_top_level_json_type_metadata_is_corrupt ... FAILED
test services::profile::profile_service::store::tests::unreadable_metadata_is_corrupt_and_not_quarantined ... FAILED

failures:

---- services::profile::profile_service::store::tests::corrupt_profile_json_is_quarantined_not_overwritten stdout ----

thread 'services::profile::profile_service::store::tests::corrupt_profile_json_is_quarantined_not_overwritten' (15166) panicked at crates/vistora/src/services/profile/profile_service/store/tests.rs:195:5:
assertion `left == right` failed
  left: Unprotected
 right: Corrupt
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

---- services::profile::profile_service::store::tests::malformed_json_metadata_is_corrupt_and_quarantine_keeps_it_locked stdout ----

thread 'services::profile::profile_service::store::tests::malformed_json_metadata_is_corrupt_and_quarantine_keeps_it_locked' (15174) panicked at crates/vistora/src/services/profile/profile_service/store/tests.rs:225:5:
assertion `left == right` failed
  left: Unprotected
 right: Corrupt

---- services::profile::profile_service::store::tests::wrong_top_level_json_type_metadata_is_corrupt stdout ----

thread 'services::profile::profile_service::store::tests::wrong_top_level_json_type_metadata_is_corrupt' (15183) panicked at crates/vistora/src/services/profile/profile_service/store/tests.rs:272:9:
assertion `left == right` failed: payload []
  left: Unprotected
 right: Corrupt

---- services::profile::profile_service::store::tests::unreadable_metadata_is_corrupt_and_not_quarantined stdout ----

thread 'services::profile::profile_service::store::tests::unreadable_metadata_is_corrupt_and_not_quarantined' (15182) panicked at crates/vistora/src/services/profile/profile_service/store/tests.rs:324:5:
assertion `left == right` failed: unreadable metadata must fail closed
  left: Unprotected
 right: Corrupt

failures:
    services::profile::profile_service::store::tests::corrupt_profile_json_is_quarantined_not_overwritten
    services::profile::profile_service::store::tests::malformed_json_metadata_is_corrupt_and_quarantine_keeps_it_locked
    services::profile::profile_service::store::tests::unreadable_metadata_is_corrupt_and_not_quarantined
    services::profile::profile_service::store::tests::wrong_top_level_json_type_metadata_is_corrupt

test result: FAILED. 15 passed; 4 failed; 0 ignored; 0 measured; 1624 filtered out; finished in 5.84s

error: test failed, to rerun pass `-p vistora --lib`
```

### Boot test

```text
$ INSTA_UPDATE=no cargo test -p vistora --locked --lib boot_plan_corrupt_metadata_json_fails_closed_across_restart
running 1 test
test state::profiles_state::tests::boot::boot_plan_corrupt_metadata_json_fails_closed_across_restart ... FAILED

failures:

---- state::profiles_state::tests::boot::boot_plan_corrupt_metadata_json_fails_closed_across_restart stdout ----

thread 'state::profiles_state::tests::boot::boot_plan_corrupt_metadata_json_fails_closed_across_restart' (15322) panicked at crates/vistora/src/state/profiles_state/tests/boot.rs:132:9:
assertion `left == right` failed: attempt 0
  left: Ready
 right: Locked
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 1642 filtered out; finished in 0.00s

error: test failed, to rerun pass `-p vistora --lib`
```

## Passing after fix

```text
$ INSTA_UPDATE=no cargo test -p vistora --locked --lib services::profile::profile_service::store::tests
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 1624 filtered out; finished in 6.54s
```

```text
$ INSTA_UPDATE=no cargo test -p vistora --locked --lib boot_plan_corrupt_metadata_json_fails_closed_across_restart
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1642 filtered out; finished in 0.00s
```

## Required checks

All commands run from `/home/playground/Projects/playr`.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | PASS (exit 0) |
| `cargo clippy -p vistora --all-targets --locked -- -D warnings` | PASS (exit 0) |
| `cargo clippy -p vistora --features vistora-tests --all-targets --locked -- -D warnings` | PASS (exit 0) |
| `INSTA_UPDATE=no cargo test -p vistora --locked --lib` | PASS: 1640 passed, 0 failed, 3 ignored |
| `INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked` | PASS: 1862 passed, 0 failed, 3 ignored |
| `RUSTDOCFLAGS="-D warnings" cargo doc -p vistora --no-deps --locked` | PASS (exit 0) |
| `python3 scripts/check_architecture.py` | PASS: 744 files, 0 violations |
| `python3 scripts/size-budget.py` | PASS: 0/3 baseline; 844 files, 6012 functions |

Selected exact outputs:

```text
$ cargo clippy -p vistora --all-targets --locked -- -D warnings
    Checking vistora v1.9.0 (/home/playground/Projects/playr/crates/vistora)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 9.05s

$ cargo clippy -p vistora --features vistora-tests --all-targets --locked -- -D warnings
    Checking vistora v1.9.0 (/home/playground/Projects/playr/crates/vistora)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 11.09s

$ INSTA_UPDATE=no cargo test -p vistora --locked --lib
test result: ok. 1640 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; finished in 12.39s

$ INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked
test result: ok. 1862 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; finished in 41.44s

$ RUSTDOCFLAGS="-D warnings" cargo doc -p vistora --no-deps --locked
    Checking playr v1.9.0 (/home/playground/Projects/playr/crates/playr)
 Documenting vistora v1.9.0 (/home/playground/Projects/playr/crates/vistora)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 8.80s
   Generated /home/playground/Projects/playr/target/doc/vistora/index.html

$ python3 scripts/check_architecture.py
architecture: OK
  checked: 744 file(s), 0 violation(s)

$ python3 scripts/size-budget.py
size-budget: OK
  baseline: 0 file(s), 3 function(s); measured: 844 file(s), 6012 function(s)
  budgets: file <= 1000 production lines, function <= 100 lines, args <= 5
```

Additional check:

```text
$ git diff --check
(passed; exit 0)
```

Not run: VISTORA UI integration suites (`tests/vistora_ui`), real-window launch,
macOS/Windows runners, GitHub Actions. No commits or pushes were made.
