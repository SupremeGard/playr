# H4 lockout verification evidence (2026-12-28)

Approved H4 lockout follow-up: make corrupt-profile recovery reachable and deliberate.
Goal: when the active boot profile has damaged PIN metadata, the boot gate offers switches
to other profiles and Settings reset of a corrupt PIN requires an explicit confirmation;
the PIN is documented as a UI lock only.

Repository: `/home/playground/Projects/playr`, branch `chore/maintainability-pass`.
Scope: `crates/vistora` and relevant docs only (`docs/REFERENCE.md`,
`docs/maintainability/STATUS.md`, this evidence file). No `temp/`, `crates/playr`,
dependencies, `vendor/`, unsafe/FFI, commits, or pushes.

## User-visible changes

- Corrupt boot gate:
  - Lists buttons for every listed profile except the gated corrupt one. Default is labeled
    `Switch to Default` and named profiles `Switch to <display name or slug>`, with stable
    ids `pin-gate-switch-default` (empty default slug) and `pin-gate-switch-<slug>`.
  - Clicking a switch uses `switch_profile_flushing_pending` (`set_default` + restart), never
    unlocks the corrupt profile, and never writes the corrupt profile's state/metadata.
  - Switch failures (missing/removed target, pending-save failure, busy guard) are shown in
    the gate message (`Could not switch profile: ...` or busy message).
  - Corrupt copy now says to switch to another profile below, then reset the damaged PIN
    from Settings → Profiles, or fix the `pin_phc` entry in `profile.json`; when no other
    profile exists it says to fix `profile.json`. The corrupt gate description names damaged
    PIN data instead of saying a PIN is needed.
  - Protected boot gates are unchanged: PIN input and unlock button only, no profile switches.
- Corrupt PIN reset in Settings → Profiles:
  - First `Reset PIN` (`profile-pin-apply`) validates the new PIN policy and matching
    confirmation, then arms an explicit confirmation step with copy `Reset damaged PIN? This
    replaces the damaged PIN data with a new PIN and unlocks the profile with it.` and
    buttons `profile-pin-reset-confirm` / `profile-pin-reset-cancel`. It does not call
    `profile_service::set_pin` or touch `profile.json`.
  - Confirm re-validates the currently entered new PIN/confirmation and calls
    `profile_service::set_pin` through the existing busy guard and background path.
    Validation/mismatch errors show the existing messages without resetting; cancel clears
    the confirmation and leaves metadata untouched.
  - Armed state is cleared on cancel, successful reset, target switch, profile-list refresh,
    profile switch, and fresh boot. Protected change/remove and unprotected set PIN behavior
    is unchanged.
- Documentation: `docs/REFERENCE.md` (Profiles, VISTORA security/persistence, Known
  limitations) and the Profiles UI help now state the PIN is a UI lock only, profile files
  are not encrypted, anyone with filesystem access can bypass/remove/change a PIN or corrupt
  metadata, and damaged PIN metadata fails closed and can be reset via the confirmed action
  or manual `profile.json` fix.

## Files changed

- Production:
  - `crates/vistora/src/app_boot/controllers.rs`
  - `crates/vistora/src/app_persistence.rs`
  - `crates/vistora/src/app_profiles/actions.rs`
  - `crates/vistora/src/app_profiles/pin_gate.rs`
  - `crates/vistora/src/app_profiles/pin_panel.rs`
  - `crates/vistora/src/app_render/overlays.rs`
  - `crates/vistora/src/app_render/page_shell.rs`
  - `crates/vistora/src/pages/settings.rs`
  - `crates/vistora/src/pages/settings/pin.rs`
  - `crates/vistora/src/pages/settings/profiles.rs`
  - `crates/vistora/src/services/profile/profile_service/mod.rs`
  - `crates/vistora/src/state/profiles_state.rs`
- Tests:
  - `crates/vistora/src/app_profiles/tests.rs` (corrupt boot-gate switch success/failure,
    protected gate no-switch check, corrupt reset validation/confirmation/cancel/mismatch/
    confirm flow)
  - `crates/vistora/src/state/profiles_state/tests.rs` (fixture field)
  - `crates/vistora/src/state/profiles_state/tests/state.rs` (armed-state clearing test)
- Docs:
  - `docs/REFERENCE.md`
  - `docs/maintainability/STATUS.md`
  - `docs/maintainability/evidence/h4-lockout/verification.md`

## Failing before fix

Regression tests were added and run against the unchanged code before production edits.

### Boot gate switch tests

```text
$ INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked corrupt_boot_gate -- --nocapture
   Compiling vistora v1.9.0 (/home/playground/Projects/playr/crates/vistora)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 46.53s
     Running unittests src/lib.rs (target/debug/build/vistora/8307de568c29c249/out/vistora-8307de568c29c249)

running 2 tests

thread 'app_profiles::tests::corrupt_boot_gate_switch_failure_is_shown_on_the_gate' (227180) panicked at crates/vistora/src/app_profiles/tests.rs:745:9:
corrupt boot gate lists the other profile even before switch validation
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test app_profiles::tests::corrupt_boot_gate_switch_failure_is_shown_on_the_gate ... FAILED

thread 'app_profiles::tests::corrupt_boot_gate_switches_to_another_profile_without_touching_corrupt_metadata' (227181) panicked at crates/vistora/src/app_profiles/tests.rs:651:9:
corrupt boot gate must offer a switch to the default profile; rendered ids: []
test app_profiles::tests::corrupt_boot_gate_switches_to_another_profile_without_touching_corrupt_metadata ... FAILED

failures:

failures:
    app_profiles::tests::corrupt_boot_gate_switch_failure_is_shown_on_the_gate
    app_profiles::tests::corrupt_boot_gate_switches_to_another_profile_without_touching_corrupt_metadata

test result: FAILED. 0 passed; 2 failed; 0 ignored; 0 measured; 1867 filtered out; finished in 0.05s

error: test failed, to rerun pass `-p vistora --lib`
```

### Reset confirmation test

```text
$ INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked corrupt_profile_pin_reset_requires_confirmation -- --nocapture
   Compiling vistora v1.9.0 (/home/playground/Projects/playr/crates/vistora)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 40.69s
     Running unittests src/lib.rs (target/debug/build/vistora/8307de568c29c249/out/vistora-8307de568c29c249)

running 1 test

thread 'app_profiles::tests::corrupt_profile_pin_reset_requires_confirmation_and_validates_inputs' (228462) panicked at crates/vistora/src/app_profiles/tests.rs:878:5:
assertion `left == right` failed: arming reset confirmation must not rewrite corrupt metadata
  left: [123, 10, 32, 32, 34, 100, 105, 115, 112, 108, 97, 121, 95, 110, 97, 109, 101, 34, 58, 32, 34, 66, 111, 98, 34, 44, 10, 32, 32, 34, 97, 118, 97, 116, 97, 114, 34, 58, 32, 34, 111, 114, 98, 105, 116, 34, 44, 10, 32, 32, 34, 99, 114, 101, 97, 116, 101, 100, 95, 97, 116, 34, 58, 32, 49, 44, 10, 32, 32, 34, 112, 105, 110, 95, 112, 104, 99, 34, 58, 32, 34, 36, 97, 114, 103, 111, 110, 50, 105, 100, 36, 118, 61, 49, 57, 36, 109, 61, 49, 57, 52, 53, 54, 44, 116, 61, 50, 44, 112, 61, 49, 36, 117, 66, 73, 97, 102, 121, 86, 48, 81, 88, 98, 80, 80, 88, 84, 50, 70, 119, 102, 89, 107, 65, 36, 72, 103, 105, 106, 99, 48, 89, 84, 74, 76, 66, 70, 105, 57, 97, 51, 88, 83, 85, 78, 88, 89, 80, 74, 56, 107, 113, 49, 103, 53, 113, 68, 100, 81, 118, 76, 79, 87, 69, 105, 49, 77, 115, 34, 10, 125, 10]
 right: [123, 34, 100, 105, 115, 112, 108, 97, 121, 95, 110, 97, 109, 101, 34, 58, 34, 66, 111, 98, 34, 44, 34, 97, 118, 97, 116, 97, 114, 34, 58, 34, 111, 114, 98, 105, 116, 34, 44, 34, 99, 114, 101, 97, 116, 101, 100, 95, 97, 116, 34, 58, 49, 44, 34, 112, 105, 110, 95, 112, 104, 99, 34, 58, 52, 50, 125]
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
test app_profiles::tests::corrupt_profile_pin_reset_requires_confirmation_and_validates_inputs ... FAILED

failures:

failures:
    app_profiles::tests::corrupt_profile_pin_reset_requires_confirmation_and_validates_inputs

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 1868 filtered out; finished in 8.61s

error: test failed, to rerun pass `-p vistora --lib`
```

The reset test failed because the old `ApplyPin` path immediately spawned `profile_service::set_pin`, rewriting
`profile.json` before any confirmation. Boot-gate tests failed because no profile switch control
was rendered on the corrupt gate.

## Passing after fix

```text
$ INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked corrupt_boot_gate -- --nocapture
running 2 tests
test app_profiles::tests::corrupt_boot_gate_switches_to_another_profile_without_touching_corrupt_metadata ... ok
test app_profiles::tests::corrupt_boot_gate_switch_failure_is_shown_on_the_gate ... ok

test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 1868 filtered out; finished in 0.10s
```

```text
$ INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked corrupt_profile_pin_reset_requires_confirmation -- --nocapture
running 1 test
test app_profiles::tests::corrupt_profile_pin_reset_requires_confirmation_and_validates_inputs ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1869 filtered out; finished in 16.59s
```

```text
$ INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked profiles_pin_reset_confirmation -- --nocapture
running 1 test
test state::profiles_state::tests::state::profiles_pin_reset_confirmation_clears_on_target_switch_cancel_success_and_list_refresh ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1869 filtered out; finished in 0.01s
```

## Required checks

All commands run from `/home/playground/Projects/playr` after the fix and docs changes; `git diff --check` was also rerun PASS after adding this evidence file.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | PASS (exit 0) |
| `cargo clippy -p vistora --all-targets --locked -- -D warnings` | PASS (exit 0; `Finished dev profile ... in 1.74s`) |
| `cargo clippy -p vistora --features vistora-tests --all-targets --locked -- -D warnings` | PASS (exit 0; `Finished dev profile ... in 41.49s`) |
| `INSTA_UPDATE=no cargo test -p vistora --locked --lib` | PASS: 1640 passed, 0 failed, 3 ignored (`16.26s`) |
| `INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked` | PASS: 1867 passed, 0 failed, 3 ignored (`48.16s`) |
| `python3 scripts/check_architecture.py` | PASS: `architecture: OK`, checked 744 files, 0 violations |
| `python3 scripts/size-budget.py` | PASS: `size-budget: OK`, baseline 0 files/3 functions; measured 844 files, 6030 functions |
| `git diff --check` | PASS (exit 0, no output) |

Selected exact outputs:

```text
$ cargo fmt --all -- --check
(exit 0, no output)

$ cargo clippy -p vistora --all-targets --locked -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.74s

$ cargo clippy -p vistora --features vistora-tests --all-targets --locked -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 41.49s

$ INSTA_UPDATE=no cargo test -p vistora --locked --lib
test result: ok. 1640 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; finished in 16.26s

$ INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked
test result: ok. 1867 passed; 0 failed; 3 ignored; 0 measured; 0 filtered out; finished in 48.16s

$ python3 scripts/check_architecture.py
architecture: OK
  checked: 744 file(s), 0 violation(s)

$ python3 scripts/size-budget.py
size-budget: OK
  baseline: 0 file(s), 3 function(s); measured: 844 file(s), 6030 function(s)
  budgets: file <= 1000 production lines, function <= 100 lines, args <= 5

$ git diff --check
(exit 0, no output)
```

## Screenshot evidence

- `corrupt-boot-gate.png`: real VISTORA window with isolated state (corrupt `alice` active
  profile plus default profile), showing the damaged-PIN lockout copy and
  `Switch to Default` button. Captured from the live window with no private data, paths, or
  accounts.
- `pin-reset-panel.png`: real VISTORA Settings → Profiles → PIN for Alice (PIN damaged) panel
  in the isolated profile, showing `New PIN`, `Confirm new PIN`, `RESET PIN`, and `CANCEL`.
- Confirmation-step screenshot: **BLOCKED** in this headless Xvfb attempt because synthetic
  XTest keyboard input into GPUI text fields did not focus/reliably type the required new PIN
  fields; the confirmation step itself is covered by the passing UI/lib regression test
  above. Manual capture steps: open the app with a corrupt profile, switch to another profile
  if gated, go to Settings → Profiles → PIN… for the corrupt profile, enter a valid new PIN
  and matching confirmation, click `RESET PIN`, and capture the confirmation panel with
  `Reset damaged PIN?` copy and `Confirm reset`/`Cancel` buttons.

Not run in this capture pass: `vistora_redesign_ui` / `vistora_embedded_open` suites; final
all-check rerun is recorded separately in the final report. H3 list-formats was fixed
separately (`e023c25`); H5/H6 and other findings remain unchanged.
