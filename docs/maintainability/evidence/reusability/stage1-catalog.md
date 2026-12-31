# Stage 1 item 8: shared catalog_service test builders

## Summary

- Base commit: `e985667`.
- Date: 2026-12-31.
- Scope: deduplicate the four copies of the `catalog_service` test builders (`media`, `ids`, `rich`) from `docs/maintainability/evidence/reusability-stage0/tests-formatting.md` finding 3. Test-only change; no production code, no test assertions changed, no new dependencies, no commit.

## Changed files

| File | Change | Lines |
| --- | --- | ---: |
| `crates/vistora/src/services/catalog/catalog_service/test_support.rs` | New `#[cfg(test)]` helper module with shared `media`, `ids`, `rich` builders (exact bodies preserved) | +41 |
| `crates/vistora/src/services/catalog/catalog_service/mod.rs` | Declare `#[cfg(test)] mod test_support;` | +2 / -0 |
| `crates/vistora/src/services/catalog/catalog_service/watched.rs` | Remove local `media`/`ids`/`rich`; import shared helpers in tests | +1 / -42 |
| `crates/vistora/src/services/catalog/catalog_service/source.rs` | Remove local `media`/`ids`; import shared helpers in tests; keep `tmdb_media` local | +1 / -34 |
| `crates/vistora/src/services/catalog/catalog_service/genres.rs` | Remove local `media`/`ids`/`rich` and unused `MediaRef` import; import shared `ids`/`rich` | +1 / -43 |
| `crates/vistora/src/services/catalog/catalog_service/filters/tests.rs` | Remove local `ids`, `rich`, and `mod helpers { media }`; import shared helpers; keep `shelf`/`with_query` local | +1 / -48 |
| `docs/maintainability/evidence/reusability/stage1-catalog.md` | This evidence file | new |

Scoped source diff: 6 files, +47 / -167 (excluding the new helper file, net -120 lines including it). No production paths touched: `mod test_support` is `#[cfg(test)]`, and every removed helper lived inside `#[cfg(test)] mod tests`.

## Deliberately kept separate

- `source.rs::tmdb_media`: sets `ExternalIds::tmdb` and a derived id; source-specific, so it stays local and calls shared `media`.
- `filters/tests.rs::shelf` and `with_query`: per-module fixture list and query filter helper; call shared `media`.
- `filters/tests/filtering.rs` and `filters/tests/presets_and_issues.rs`: test bodies and per-filter inputs untouched; they continue to receive `media`/`ids`/`rich` through the parent module's imports.
- `source.rs`'s `MediaRef`/`MediaKind` imports and `watched.rs`'s explicit `MediaRef` import remain required by local code (`tmdb_media`, `[] as [MediaRef; 0]`).

## Verification commands and results

All commands ran from `/home/playground/Projects/playr`.

| Command | Result |
| --- | --- |
| `cargo test -p vistora --lib --locked services::catalog::catalog_service` | exit 0; 73 passed, 0 failed, 1588 filtered out |
| `rustfmt --edition 2024 --check` on the 6 touched catalog files | exit 0 |
| `cargo fmt --all -- --check` | exit 0; no output (final run) |
| `cargo clippy -p vistora --lib --locked -- -D warnings` | exit 0 |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 1; unrelated concurrent edits in `src/app_loading/collections/tests.rs`, `src/app_profiles/tests.rs`, and `src/app_profiles/test_support.rs` emit unused-import errors under `-D warnings`. No diagnostics in `catalog_service` files, which compiled before those errors |
| `git diff --check -- crates/vistora/src/services/catalog/catalog_service` | exit 0; no output |

Environment note: other concurrent working-tree edits were present (`app_downloads`, `library_service`, `tests/vistora_e2e/harness/support.rs`, `app_loading`, `app_profiles`) and are not part of this task's changes.

## UNTESTED

- The full `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` run could not reach a clean overall result because of unrelated concurrent edits outside `catalog_service`; the scoped catalog files produced no diagnostics.
- No E2E/UI tests were run; the change only touches `#[cfg(test)]` catalog unit-test fixture helpers, and all 73 `services::catalog::catalog_service` unit tests pass.
- No behavior assertions were added or removed; the refactor is covered by the existing catalog tests.
