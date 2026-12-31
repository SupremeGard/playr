# Stage 6: shared profile mutation wrapper

## Goal and scope

- Goal: share the profile create, rename, delete, and avatar background-task
  wrapper behind a typed `ProfileMutation<T>` and `spawn_profile_mutation`
  helper while preserving the PIN/busy/target checks, input-clearing timing,
  callback order, and storage/security behavior.
- Base commit: `8888322` (`docs: record skipped VISTORA cover helper`).
- Date: 2026-12-31.
- In scope: `crates/vistora/src/app_profiles.rs`,
  `crates/vistora/src/app_profiles/actions.rs`,
  `crates/vistora/src/app_profiles/pin_panel.rs`,
  `crates/vistora/src/app_profiles/tests.rs`,
  `crates/vistora/src/app_profiles/storage/tests.rs`, and this evidence file.
  No commit or push.
- Concurrent unrelated edits were present in the shared tree during the task
  (`services/downloads_service/runtime*`, `app_boot/controllers.rs`,
  `player_shell/*`). The final verification ran in a detached worktree at
  `/home/playground/stage6-profile-mutations-worktree` at `8888322` with only
  the five in-scope files from this task; the shared tree's copies of those
  five files match the worktree. No shared files outside scope were edited by
  this task.

## Wrapper and behavior preserved

`ProfileMutation<T>` carries `result: Result<T>` and `list: Option<ProfileList>`.
`ProfileMutation::run(root, work)` runs `work(root)` and calls
`profile_service::list(root)` only when the result is `Ok`.

`VistoraView::spawn_profile_mutation(cx, work, on_success)` in
`app_profiles.rs` wraps the existing `spawn_background_task` and keeps the
common action path:

1. Clone `state_root` and call `begin_profile_mutation()`; return immediately
   when the shared busy guard refuses the action.
2. Run `work(Option<&Path>) -> Result<T>` on the background executor through
   `ProfileMutation::run`.
3. On completion call `finish_profile_mutation()`, then either invoke the
   explicit success callback with `(T, Option<ProfileList>)` or set
   `profile_message = Some(error.to_string())`, then `cx.notify()`.

The four action callbacks remain explicit and preserve their original order:

| Operation | Success callback order | Target/busy guard |
| --- | --- | --- |
| Create | clear slug input, clear name input, apply refreshed list, set `Created profile {label}` | common begin/finish guard |
| Rename | if rename target still matches: `complete_rename` (message `Renamed {slug}`), clear rename input; then apply refreshed list | target check before completion/clear; list still refreshes when target changed |
| Delete | if delete target still matches: `complete_delete` (message `Deleted profile {slug}`), clear delete input; then apply refreshed list | typed-slug mismatch refusal before guard; target check before completion/clear; list still refreshes when target changed |
| Avatar cycle | apply refreshed list, then `profile_message = None` | profiles lookup before guard; common begin/finish guard |

Failure behavior is unchanged in every action: `profile_message` receives the
service error string only after background completion, no profile list refresh
runs, success-only input clearing is skipped, and the busy guard is released for
retry.

## PIN panel kept separate (why)

`pin_panel.rs` differs beyond its data and success callback, so it keeps its own
`spawn_pin_panel_op`/`complete_pin_panel_op` and only shares the exact identical
`ProfileMutation::run` work wrapper (and stores the typed
`ProfileMutation<Profile>` in `PinPanelCompletion`):

1. Each caller invokes `begin_pin_panel_op()` itself at a specific point after
   validation and, for change, after reading the current input; it synchronously
   clears `profile_message` and calls `cx.notify()` before spawning. The action
   helper's guard placement would change that ordering.
2. Completion releases the busy guard, applies the refreshed list **before**
   the target-slug guard, and on a changed target returns after `cx.notify()`
   without applying the result or clearing inputs.
3. On matching targets, error mapping and `apply_pin_success` happen before
   clearing the three PIN inputs, and inputs are cleared only when the result
   is `Ok`. Success also updates the current profile when the slug matches.
4. Keeping PIN completion separate preserves the existing security behavior:
   wrong current PIN reports the generic `Incorrect PIN` without leaking typed
   values, failed operations keep inputs for retry, and successful set/change/
   reset/remove clear every PIN input and store only Argon2id hashes.

## Changed files and net lines

Measured in the detached worktree against `8888322`:

| File | Production added | Production removed | Test added | Test removed | Net |
| --- | ---: | ---: | ---: | ---: | ---: |
| `crates/vistora/src/app_profiles.rs` | 45 | 0 | 0 | 0 | +45 |
| `crates/vistora/src/app_profiles/actions.rs` | 33 | 117 | 0 | 0 | -84 |
| `crates/vistora/src/app_profiles/pin_panel.rs` | 8 | 16 | 0 | 0 | -8 |
| `crates/vistora/src/app_profiles/tests.rs` | 0 | 0 | 993 | 6 | +987 |
| `crates/vistora/src/app_profiles/storage/tests.rs` | 0 | 0 | 109 | 0 | +109 |

Production: +86 / -133, net **-47** lines. Tests: +1102 / -6, net **+1096**
lines. This untracked evidence file is not counted.

## Tests added and extended

Tests were written before the production refactor and passed on base `8888322`
(see the pre-refactor row below). `app_profiles::tests` grew from 11 to 23
GPUI tests; `app_profiles::storage::tests` grew by one storage test. Extended
existing tests pin in-flight busy/input/message/list timing; new tests cover:

- `profile_actions_are_refused_while_pin_locked`: locked writes guard for
  create/rename/delete/avatar/PIN entry points, no disk mutation or PIN change.
- `profile_rename_target_change_skips_ui_completion_but_refreshes_list` and
  `profile_delete_target_change_skips_ui_completion_but_refreshes_list`: target
  slug guards preserve new targets/message/inputs while the successful service
  result still refreshes the profile list.
- `profile_rename_failure_keeps_target_and_input_without_refreshing_list`,
  `profile_delete_failure_keeps_target_and_input_without_refreshing_list`,
  `profile_avatar_failure_reports_error_and_keeps_list`: error message set,
  list not refreshed, inputs/targets preserved on failure.
- `pin_panel_set_pin_success_clears_inputs_refreshes_status_and_never_stores_plaintext`,
  `pin_panel_change_pin_success_rotates_hash_and_clears_inputs`,
  `pin_panel_remove_pin_success_clears_secret_and_inputs`: PIN success clears
  all three inputs, refreshes list/status, writes Argon2id hash only, and never
  writes plaintext PINs.
- `pin_panel_change_pin_failure_keeps_panel_open_and_does_not_leak_pin`:
  generic `Incorrect PIN` message, byte-identical metadata, retained inputs,
  no typed PIN in the message.
- `pin_panel_success_refreshes_list_before_target_guard_and_skips_ui_when_target_changed`:
  completion order (busy release, list refresh, target guard, skipped result
  and input clear).
- `storage_operation_blocks_all_profile_mutation_actions`: all four action
  paths refuse to spawn or write while a storage operation holds the shared
  busy guard.
- Extended create/double-submit/avatar/rename/delete/failure/corrupt-reset tests
  with pre-completion busy, input, message, list, and target assertions and
  broader PIN plaintext/input-clearing checks.

## Commands and results

Tests-first run on base `8888322` in the shared tree (before production refactor):

| Command | Result |
| --- | --- |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked -- app_profiles::tests` | exit 0; 22 passed, 0 failed, 2023 filtered out; 7.42s |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked -- app_profiles::storage::tests` | exit 0; 15 passed, 0 failed, 2031 filtered out; 7.01s |

Final runs in `/home/playground/stage6-profile-mutations-worktree` at `8888322` +
the five task files, with `CARGO_TARGET_DIR=/home/playground/stage5-video-rows-target`:

| Command | Result |
| --- | --- |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked -- app_profiles` | exit 0; 39 passed, 0 failed, 1991 filtered out; 10.68s |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked -- state::profiles_state` | exit 0; 32 passed, 0 failed, 1998 filtered out; 0.01s |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- settings::profiles` | exit 0; 4 passed, 0 failed, 102 filtered out; 8.36s |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- settings::pin` | exit 0; 1 passed, 0 failed, 105 filtered out; 3.30s |
| `cargo fmt --all -- --check` | exit 0; no output |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` (with `CARGO_TARGET_DIR` above) | exit 0; no warnings |
| `python3 scripts/size-budget.py` | exit 0; `size-budget: OK`; baseline 0 file(s), 3 function(s); measured 875 file(s), 6368 function(s); budgets file <= 1000 production lines, function <= 100 lines, args <= 5 |
| `python3 scripts/check_architecture.py` | exit 0; `architecture: OK`; checked 769 file(s), 0 violation(s) |
| `git diff --check` | exit 0; no output |

The first clippy pass on the refactor reported `ignored_unit_patterns` for the
delete callback's unit parameter and `too_many_lines` on the large
rename/delete combined test and three PIN tests. Fixes: use `()` for the unit
pattern, split rename and delete into separate tests, add shared
`assert_pin_inputs` test helper, and mark the single multi-action storage test
with an explained `#[expect(clippy::too_many_lines, ...)]`.

## UNTESTED

- Full `vistora` lib/e2e suites and other crates were not run; only the focused
  commands above ran.
- Concurrent unrelated Stage 6 working-tree changes in the shared tree
  (`downloads_service`, `app_boot`, `player_shell`) were not verified by this
  task and were excluded from the detached verification worktree.
- Native window screenshot/manual checks and macOS/Windows were not run;
  behavior is covered by the GPUI app tests and e2e profile/PIN tests above.
