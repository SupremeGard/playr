# Stage 7 #12: shared named-profile containment and existence check

## Goal and scope

- Goal: replace duplicated named-profile containment and existence gates in the
  profile store with shared helpers. Preserve symlink and traversal errors, the
  default-profile exception, mutator existence requirements, containment-only
  `load_in` and `verify_pin_in`, and `create_in` non-existence checks.
- Base commit: `d675a3a` (`refactor(vistora): share profile mutation tasks`).
- Date: 2026-12-31.
- In scope: `crates/vistora/src/services/profile/profile_service/store/metadata.rs`,
  `crates/vistora/src/services/profile/profile_service/store/pin_store.rs`,
  `crates/vistora/src/services/profile/profile_service/store/tests.rs`, and this
  evidence file. No commit or push.
- Only these three tracked files changed. `temp/` was already untracked.

## Helpers and migrated callers

`metadata.rs` adds two helpers:

- `checked_named_profile_dir(profiles_root, slug) -> Result<Option<PathBuf>>`
  returns `Ok(None)` for the default profile (`slug == ""`). For a named
  profile it calls `history::check_profile_dir` and returns `Ok(Some(dir))` or
  maps the error to `ServiceError::Containment` with the same message. It does
  not require the directory to exist.
- `existing_named_profile_dir(profiles_root, slug) -> Result<Option<PathBuf>>`
  calls `checked_named_profile_dir`, then returns the exact
  `ServiceError::NotFound("profile {slug:?} does not exist")` when a named
  directory is missing or is not a directory.

Migrated exact matching sites:

- `load_in` (`metadata.rs:171`) and `verify_pin_in` (`pin_store.rs:23`) call
  `checked_named_profile_dir`. Both stay containment-only and still accept a
  missing named directory.
- `create_in` (`metadata.rs:309`) calls `checked_named_profile_dir`. The `None`
  branch returns the existing exact `ServiceError::Validation` default-profile
  refusal. The `profile_dir.exists() || metadata_path.exists()` duplicate check
  and `ensure_profile_dir` call are unchanged.
- `rename_in` (`metadata.rs:340`), `set_avatar_in` (`metadata.rs:356`), and
  `set_default_in` (`metadata.rs:411`) call `existing_named_profile_dir`, then
  proceed to the existing metadata or settings writes.
- `delete_in` (`metadata.rs:369`) calls `existing_named_profile_dir`. The `None`
  branch returns the existing exact default-delete `ServiceError::Validation`.
  The canonicalize, direct-child check, and `remove_dir_all` steps are
  unchanged.
- `set_pin_in` (`pin_store.rs:50`), `change_pin_in` (`pin_store.rs:75`), and
  `remove_pin_in` (`pin_store.rs:105`) call `existing_named_profile_dir`. The
  old `ensure_pin_target` wrapper was removed; it had no other callers.
- `list_in`, `metadata_path_in`, `resolve_slug`, `read_settings_object`, and
  `playr::backend::history::{check_profile_dir, ensure_profile_dir}` are
  unchanged.

## Security guarantees preserved

- Named mutators still require a contained existing directory before reading or
  writing metadata. Error variants and messages are unchanged: invalid slug
  returns `ServiceError::Validation`, symlink or non-directory or escape returns
  `ServiceError::Containment`, and missing directory returns
  `ServiceError::NotFound`.
- A symlinked profile directory, a broken symlinked profile directory, and a
  symlinked `profiles/` root all return the exact
  `refusing to use symlinked profile path ...` containment error before any
  read, write, delete, or escape-target touch.
- The default profile (`""` or whitespace after `resolve_slug`) still bypasses
  named directory checks. Default rename, avatar, PIN set/change/remove/verify,
  and `set_default_in` work without a `profiles/` directory. Default delete and
  create still return their exact validation errors.
- `load_in` and `verify_pin_in` remain containment-only. A missing named
  directory returns a metadata-less `Profile` or `PinVerify::Unprotected`.
  Symlink and escape checks still run and still return `Containment`.
- `create_in` still rejects an existing directory or metadata file and still
  calls `ensure_profile_dir` for new profiles. It does not use the existence
  gate.
- No `ServiceError` variant or message changed.

## Changed files and net lines

Measured with `git diff --numstat` against `d675a3a`:

| File | Production added | Production removed | Test added | Test removed | Net |
| --- | ---: | ---: | ---: | ---: | ---: |
| `crates/vistora/src/services/profile/profile_service/store/metadata.rs` | 35 | 43 | 0 | 0 | -8 |
| `crates/vistora/src/services/profile/profile_service/store/pin_store.rs` | 8 | 25 | 0 | 0 | -17 |
| `crates/vistora/src/services/profile/profile_service/store/tests.rs` | 0 | 0 | 487 | 0 | +487 |
| **Total** | **43** | **68** | **487** | **0** | **+462** |

Production net is **-25 lines**. Test net is **+487 lines**. This evidence file
is not counted. File line totals moved from `metadata.rs` 460 to 452,
`pin_store.rs` 141 to 124, and `tests.rs` 516 to 1003.

## Comment review

Deleted 10 internal doc-comment lines in `metadata.rs`: 6 above
`checked_named_profile_dir` and 4 above `existing_named_profile_dir`. No code
changed. The deleted comment on `existing_named_profile_dir` claimed named
profiles fail with `ServiceError::NotFound`, but containment failures return
`ServiceError::Containment` before the existence check can return `NotFound`.
Removing it eliminates that inaccurate precedence statement. Tests and clippy
ran before this comment-only deletion; code is unchanged, and both formatting
checks were rerun after it.

## Tests first

Added 8 tests to `store/tests.rs` before changing production code. Ran the
store suite on base `d675a3a` with only `tests.rs` changed:

- `cargo test -p vistora --features vistora-tests --lib --locked services::profile::profile_service::store::tests::`
  passed 27 tests (19 existing and 8 new), 0 failed, 0 ignored, 2028 filtered
  out, finished in 3.93s.

New tests and pinned behavior:

- `missing_named_dir_is_not_found_for_mutators_and_unprotected_for_containment_checks`:
  exact `NotFound` for rename, avatar, set default, delete, PIN set, PIN change,
  and PIN remove. Canonical settings and profile root are untouched. `load_in`
  returns a metadata-less profile and `verify_pin_in` returns
  `PinVerify::Unprotected`.
- `default_profile_empty_slug_bypasses_named_path_checks_and_delete_still_refuses`:
  default rename, avatar, and set default succeed without a `profiles/`
  directory. Default delete and create return their exact validation messages.
- `default_profile_pin_operations_bypass_named_path_checks`: default PIN set,
  verify, change, verify, and remove succeed without a `profiles/` directory.
- `invalid_and_traversal_slugs_are_rejected_with_exact_validation_errors`:
  traversal and invalid slugs including `../escape`, `..`, `a/b`, `Bad`, and
  padded `Bad` return the exact validation error across all store entry points.
  Canonical settings, profile root, and outside files stay untouched.
- `file_at_named_profile_path_is_containment_not_missing`: a regular file at the
  profile path returns the exact `profile path ... is not a directory`
  containment error, never `NotFound`.
- `named_operations_reject_symlinked_profile_dir_with_exact_error`: a symlinked
  profile directory returns the exact symlink containment error for every
  operation. The outside target, symlink, and canonical settings stay unchanged.
- `named_operations_reject_broken_symlinked_profile_dir_with_exact_error`: a
  broken symlink returns the same symlink containment error, not `NotFound` or
  `Unprotected`. The symlink and target path stay unchanged.
- `symlinked_profiles_root_rejects_named_ops_but_default_profile_still_works`:
  a symlinked `profiles/` root rejects every named operation with the exact root
  symlink containment error and leaves the outside target empty. Default rename,
  avatar, PIN set and verify, and set default still work beside canonical
  settings.

Existing symlink, traversal, create, rename, avatar, delete, default, and PIN
tests remain unchanged and pass.

## Commands and results

All commands ran in `/home/playground/Projects/playr` at base `d675a3a` plus
these three file changes. Logs are in
`target/stage7-profile-containment-logs/`.

| Command | Result |
| --- | --- |
| `cargo test -p vistora --features vistora-tests --lib --locked services::profile::profile_service::store::tests::` (tests-only base run) | exit 0; 27 passed, 0 failed, 0 ignored, 2028 filtered out; 3.93s |
| `cargo test -p vistora --features vistora-tests --lib --locked services::profile::profile_service::store::tests::` (final) | exit 0; 27 passed, 0 failed, 0 ignored, 2028 filtered out; 4.17s |
| `cargo test -p vistora --features vistora-tests --lib --locked services::profile::profile_service::` | exit 0; 37 passed, 0 failed, 0 ignored, 2018 filtered out; 4.23s |
| `cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- settings::profiles` | exit 0; 4 passed, 0 failed, 0 ignored, 102 filtered out; 8.28s |
| `cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- settings::pin` | exit 0; 1 passed, 0 failed, 0 ignored, 105 filtered out; 3.27s |
| `cargo fmt --all -- --check` (rerun after comment deletion) | exit 0; no output |
| `cargo fmt --manifest-path crates/vistora/Cargo.toml -- --check crates/vistora/src/services/profile/profile_service/store/metadata.rs` | exit 0; no output |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings; 8.91s |
| `python3 scripts/size-budget.py` | `size-budget: OK`; baseline 0 files / 3 functions; measured 875 files / 6372 functions; file <= 1000 production lines, function <= 100 lines, args <= 5 |
| `python3 scripts/check_architecture.py` | `architecture: OK`; checked 769 files, 0 violations |
| `git diff --check` | exit 0; no output |

## Untested

- Full `vistora` library and e2e suites, default-feature-only builds, other
  feature combinations, and other workspace crates were not run.
- macOS and Windows were not run. Symlink tests are `#[cfg(unix)]`, so Windows
  symlink handling is untested here.
- No new test covers a concurrent filesystem change between the containment
  check and the metadata write. Check order and behavior are unchanged from the
  base code.
