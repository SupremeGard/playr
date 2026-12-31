# Stage 1 fixture consolidation: library_service and app_downloads

Date: 2026-12-31. Test-only changes from findings 5 and 6 of `docs/maintainability/evidence/reusability-stage0/tests-formatting.md`. No commit or push.

## Changed files

| File | Added | Removed | Net | Change |
| --- | ---: | ---: | ---: | --- |
| `crates/vistora/src/services/library/library_service/test_support.rs` | 39 | 0 | +39 | New `#[cfg(test)]` helpers: `at_secs`, `dup_ref`, `sizes_of`, `empty_hashes`. |
| `crates/vistora/src/services/library/library_service/mod.rs` | 2 | 0 | +2 | Declared `#[cfg(test)] pub(crate) mod test_support;`. |
| `crates/vistora/src/services/library/library_service/duplicate_types.rs` | 2 | 22 | -20 | Removed local `dup_ref`; imported shared helper. |
| `crates/vistora/src/services/library/library_service/series.rs` | 1 | 21 | -20 | Removed local `dup_ref`; kept `local_episode_ref` local. |
| `crates/vistora/src/services/library/library_service/duplicates/tests.rs` | 2 | 34 | -32 | Removed local `dup_ref`, `sizes_of`, `empty_hashes`; imported shared helpers. |
| `crates/vistora/src/services/library/library_service/hashing/tests.rs` | 2 | 37 | -35 | Removed local `at_secs`, `dup_ref`, `sizes_of`, `empty_hashes`; imported shared helpers. |
| `crates/vistora/src/services/library/library_service/scan/tests.rs` | 1 | 5 | -4 | Removed local `empty_hashes`; imported shared helper. |
| `crates/vistora/src/services/library/library_service/media_ref/tests.rs` | 2 | 5 | -3 | Removed local `at_secs`; imported shared helper. Kept local mtime backdate closure. |
| `crates/vistora/src/services/library/library_service/recently_added.rs` | 2 | 5 | -3 | Removed local test `at_secs`; imported shared helper. Kept local `ref_at`. |
| `crates/vistora/src/app_downloads/tests.rs` | 7 | 6 | +1 | `write_valid_stored_torrent` now returns `(PathBuf, Vec<u8>)`; three callers destructure. |
| `crates/vistora/src/app_downloads/tests/h5.rs` | 47 | 109 | -62 | Removed local `assert_no_violations`, `assert_off_ui_events`, `finish_one_job`, `write_valid_stored_torrent`; reused parent helpers. |

Total code/test files: 11 (10 modified, 1 new), 107 added lines, 244 removed lines, net -137 lines. The evidence file is `docs/maintainability/evidence/reusability/stage1-fixtures.md` (this file).

## What stays local

- Library fixtures keep per-test paths, titles, years, kinds, `added_at` values, expected results, and tempdir setup. `local_episode_ref`, `scan/tests.rs` fixtures, and the media-ref mtime helper remain local. No cross-capability `media` builders were merged.
- `app_downloads/tests/h5.rs` keeps `submit_download`, `write_seed_probe_state`, `write_fake_link_ytdlp`, share gates, `LinkAdminEnvGuard`, and per-test handlers/context strings. `tests.rs` keeps the completion/cancellation listeners and probes.
- `h5.rs` assertion sites now use parent `assert_blocking_events_off_ui`; this preserves the prior violation checks and also applies the parent helper's on-UI-event check at those call sites. `finish_download_jobs` call argument order was adjusted to parent signature. The parent `write_valid_stored_torrent` preserves the same 16 KiB piece length, empty trackers, file name, and bytes.

## Evidence and commands

All commands ran from `/home/playground/Projects/playr`. The working tree also contained unrelated concurrent edits in `catalog_service`, `app_loading`, and `app_profiles`; those files were not modified here.

| Command | Result |
| --- | --- |
| `cargo test -p vistora --lib --features vistora-tests services::library::library_service` | exit 0; `82 passed; 0 failed; 0 ignored; 0 measured; 1891 filtered out` |
| `cargo test -p vistora --lib --features vistora-tests app_downloads::tests` | exit 0; `41 passed; 0 failed; 0 ignored; 0 measured; 1932 filtered out` |
| `cargo fmt --all -- --check` | exit 0; no output |
| `git diff --check` | exit 0; no output |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 101; failed on 3 unrelated unused-import errors in concurrent edits (`app_loading/collections/tests.rs`, `app_profiles/test_support.rs`, `app_profiles/tests.rs`) |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings -A unused-imports` | exit 0; no other warnings/errors |

## UNTESTED

- Full `cargo test -p vistora --features vistora-tests` (all lib and E2E suites) was not run; only the two affected test sets above were executed.
- `native-player` feature combinations and non-Linux targets were not compiled or tested; file changes are test-only and `h5.rs` keeps its existing `#[cfg(unix)]` gate.
- No native-window screenshot or runtime UI check; changes are test-only helper consolidation and the affected tests passed.
