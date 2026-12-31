# Stage 2 item #11: one download entry status application

## Summary

- Base commit: `72f2a9d` (`test(vistora): share library and download fixtures`).
- Date: 2026-12-31.
- Scope: Stage 2 item #11 in `temp/files/VISTORA_full_fix_plan.md` and section 5 of
  `docs/maintainability/evidence/reusability-stage0/state-tasks.md`. No commit or push.
- Unrelated Stage 2 working-tree edits from other items were left untouched.

### Changed files / net lines

`git diff --numstat -- crates/vistora/src/app_downloads/poll.rs crates/vistora/src/state/downloads_state.rs`:

| File | Added | Removed | Net |
| --- | ---: | ---: | ---: |
| `crates/vistora/src/app_downloads/poll.rs` | 45 | 69 | -24 |
| `crates/vistora/src/state/downloads_state.rs` | 237 | 1 | +236 |
| Total | 282 | 70 | +212 |

- Production portion: `poll.rs` -24; `downloads_state.rs` +65/-1 (+64), net +40. The
  typed result/outcome and single state method add lines while removing the duplicated
  mutation block and lookup.
- Tests: `downloads_state.rs` +172 lines for a small fixture and two focused
  `gpui_kit::test` cases.
- This evidence file is untracked and not counted in the table.

## What changed

### `crates/vistora/src/state/downloads_state.rs`

- Added `EntryStatusUpdate` (lines 55-64) with `old_status`, `new_status`, `title`,
  `kind`, `session_changed`, `status_changed`, and `terminal`.
- Added `EntryStatusOutcome` (lines 66-71): `Updated(EntryStatusUpdate)`,
  `MissingEntry`, `StatusNotDerivable`.
- Added `DownloadsState::apply_entry_status_progress` (lines 182-224):
  1. Looks up the entry by id; missing returns `MissingEntry`.
  2. Calls the caller's `FnOnce(&DownloadEntry) -> Option<DownloadStatus>` closure with
     the pre-mutation entry snapshot; `None` returns `StatusNotDerivable` with no state
     mutation.
  3. Snapshots old status/session/title/kind, applies `session.apply_progress(progress)`,
     sets `completed_path` for `Completed`/`Seeding`, and compares the session against
     the old session.
  4. Updates `entry.status` only when different and reports `status_changed`.
  5. Computes `terminal = new_status.is_terminal()` and removes the id from
     `unprotected_entries` when terminal.
  6. Returns the typed `EntryStatusUpdate`.
- Added two focused tests (lines 536-628) plus fixture/helpers (lines 465-534):
  - `apply_entry_status_progress_updates_session_completed_path_and_flags`: covers
    progress/session updates, `completed_path` for `Seeding`, change flags, old/new
    status, and an idempotent repeat.
  - `apply_entry_status_progress_handles_missing_non_derivable_and_terminal`: covers
    `StatusNotDerivable` leaving state and unprotected tracking untouched, terminal
    `Completed` removing only that unprotected entry, and missing ids returning
    `MissingEntry` without invoking the derive closure.

### `crates/vistora/src/app_downloads/poll.rs`

- `apply_verified_download_status` (lines 247-296):
  - Calls `apply_entry_status_progress` with `|_| Some(new_status)`.
  - Releases the runtime active handle and returns on `MissingEntry`; returns on
    `StatusNotDerivable`.
  - Keeps old-badge/completed checks from `update.old_status`, the exact persist
    condition (`session_or_status_changed || badge change || terminal`), terminal
    `release_active`, `should_check_seeding`/`newly_completed` from `update.kind` and
    `update.title`, persistence, `set_status`/`load_library`, seeding check, and
    `cx.notify()` in the same order. The state-side terminal `unprotected_entries`
    removal now happens inside the helper before the caller releases the runtime handle.
- `apply_active_download_progress` (lines 298-333):
  - Calls `apply_entry_status_progress` with a closure deriving
    `DownloadStatus::from_progress_with_expected(progress, progress.file_len.or(entry.session.file_len))`
    from the pre-mutation snapshot.
  - Matches `Updated` to keep `PollUpdate` batching unchanged: `poll.changed` on
    session/status change, `poll.persist` on session change or badge change, terminal
    `release_active` plus `poll.persist`.
  - Matches `MissingEntry` to release the runtime active handle and `StatusNotDerivable`
    to return with no mutation, matching the old early return.
  - All persistence/notify side effects stay in the callers; helper never calls
    `persist_downloads` or `cx.notify`.
  - The unified `Completed | Seeding` `completed_path` rule matches the reachable active
    states: `poll_active_download` handles `EngineDownloadState::Completed` before calling
    `apply_active_download_progress`, so the active path reaches only `Seeding` among those
    variants.

## Verification commands and results

All commands ran from `/home/playground/Projects/playr`.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; no output |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked state::downloads_state::` | exit 0; 5 passed, 0 failed, 1979 filtered out |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked app_downloads::tests::poll` | exit 0; 1 passed (`poll_terminal_removal_drops_handle_off_ui`) |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked app_downloads::tests::opt_out` | exit 0; 1 passed (`opt_out_stops_unprotected_downloads_seeds_and_shares_and_keeps_protected`) |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked app_downloads::tests::vpn_loss` | exit 0; 1 passed (`vpn_loss_failures_surface_and_do_not_restart_unprotected`) |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked app_downloads::tests::quit_during_completion` | exit 0; 1 passed (`quit_during_completion_persists_completed_download_across_reload`) |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked app_downloads::tests::h5::pending_unprotected_share_completing_after_opt_out_is_stopped` | exit 0; 1 passed |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked app_downloads::tests::h5::play_download_verifies_completion_off_ui` | exit 0; 1 passed |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked app_events::no_vpn::turning_off_from_settings_row_stops_unprotected_work_and_clears_indicators` | exit 0; 1 passed |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked app_events::no_vpn::` | exit 0; 11 passed, 0 failed, 1973 filtered out |
| `git diff --check -- crates/vistora/src/app_downloads/poll.rs crates/vistora/src/state/downloads_state.rs` | exit 0; no output |

## UNTESTED

- Full `vistora` library suite, `vistora_e2e`, `vistora_player_fallback`, and
  `vistora_embedded_open` suites were not run for this refactor; only the focused filters
  above were executed.
- No native-window screenshot or interactive UI check: the state transition and caller
  side-effect behavior are unchanged and covered by existing GPUI tests above, but no
  UI-visible difference was introduced or visually verified.
- Feature combinations outside `vistora-tests` (for example `native-player`), and
  macOS/Windows builds, were not run.
- Concurrent unrelated Stage 2 working-tree edits from other items were present during
  builds/tests; this change and its diff are limited to the two source files above and
  this evidence file.
