# Stage 3b-1 verification (2026-12-28)

Environment: Linux x86_64, branch `chore/maintainability-pass` at `1fcbd5c`;
rustc/cargo 1.100.1, Python 3.14.10. Commands ran from the repository root. Changes are
uncommitted in the working tree for the controller.

Scope: `crates/vistora` downloads slice plus the maintainability records. No UI, behavior,
timing, message, dependency, vendor, or unsafe/FFI changes. H5, H6, M4, and the remaining
Stage 0 findings stay unfixed per `temp/START.md`.

## Extracted helpers and touched files

- `crates/vistora/src/app_downloads.rs`
  - `VistoraView::prepare_loaded_seeding` now calls
    `downloads_service::apply_loaded_seeding_action` instead of matching
    `LoadedSeedingAction` inline.
  - Extracted `VistoraView::apply_resolved_title_source` from `finish_title_resolution`.
  - Extracted `VistoraView::discard_cancelled_entry`. The helper returns whether an entry
    was removed so callers keep their original persist and notify conditions.
  - Added `VistoraView::close_export_dialog_for` for the entry and share export dialog
    checks.
- `crates/vistora/src/app_downloads/actions.rs`
  - Uses `downloads_service::limit_option` for torrent start limits.
  - Uses `discard_cancelled_entry` and `close_export_dialog_for`.
  - Extracted `VistoraView::set_remove_confirm_error` for the three remove-confirm error
    paths.
- `crates/vistora/src/app_downloads/poll.rs`
  - Added `PollUpdate::record_change_and_persist`.
  - Split `poll_active_downloads` into `poll_active_download`,
    `handle_cancelled_active_download`, `handle_stopped_active_download`, and
    `apply_active_download_progress`.
  - Split `poll_active_seeds` into `poll_active_seed` and `stop_active_seed`.
- `crates/vistora/src/app_downloads/seeding.rs`
  - Split `resume_all_downloads` into `resume_active_torrents`, `resume_active_seeds`,
    `resume_paused_shares`, and `resume_paused_entries`, called in the original order.
  - Extracted `VistoraView::set_seeding_prompt` for the completion seeding decision.
  - Uses `downloads_service::limit_option` in `apply_transfer_limits`.
- `crates/vistora/src/app_downloads/share.rs`
  - Uses `close_export_dialog_for` in `stop_share`.
- `crates/vistora/src/pages/downloads/formatting.rs`
  - Extracted `peer_count_label` for the three repeated peer-count strings in
    `status_text` and `share_status_text`. Existing tests
    `status_text_lines_cover_every_download_state` and
    `share_status_text_covers_checking_seeding_paused_and_failed` pin the 0, 1, and 2 peer
    outputs.
- `crates/vistora/src/services/downloads_service.rs`
  - Extracted `non_empty_error_message` for the download and share failure fallback
    mappings.
  - Added `LoadedSeedingUpdate` and `apply_loaded_seeding_action` for the loaded-seeding
    state transition.
  - Made `limit_option` `pub(crate)` and reused it in `app_downloads/actions.rs` and
    `app_downloads/seeding.rs`.
  - Added tests `apply_loaded_seeding_action_updates_entry_and_reports_changes`,
    `blank_engine_errors_use_fallback_messages`, and
    `limit_option_treats_zero_as_unlimited`.

No threading, timer, persistence scheduling, task detach or cancel behavior, error or
status message text, dependency, vendor, or unsafe/FFI code changed. H5 (blocking work on
the GPUI main thread), H6 (joining stop handles on the UI thread), M1, M2, M3, and M4
remain unfixed.

## Size measurements

Production line and function counts from `scripts/size-budget.py` machinery before and
after the slice (inline tests excluded).

| Function or file | Before | After |
| --- | --- | --- |
| `poll_active_downloads` lines | 91 | split into 4 helpers; largest is 64 |
| `poll_active_seeds` lines | 46 | split into 2 helpers; largest is 34 |
| `resume_all_downloads` lines | 83 | orchestrator 9 lines; largest helper is 38 |
| `prepare_loaded_seeding` lines | 61 | 38 |
| `confirm_remove_delete` lines | 69 | 53 |
| `app_downloads/poll.rs` production lines | 277 | 308 |
| `app_downloads/actions.rs` production lines | 520 | 496 |
| `services/downloads_service.rs` production lines | 917 | 956 |

All touched files stay below the 1000 production line file budget. Every function stays
within the 100 line and 5 argument budgets. `size-budget.toml` is unchanged.

## Checks

| Check | Result | Evidence |
| --- | --- | --- |
| `cargo fmt --all -- --check` | PASS | no output |
| `cargo clippy -p vistora --all-targets --locked -- -D warnings` | PASS | finished in 19.38s |
| `cargo clippy -p vistora --features vistora-tests --all-targets --locked -- -D warnings` | PASS | finished in 22.35s |
| `INSTA_UPDATE=no cargo test -p vistora --locked --lib` | PASS | 1630 passed, 0 failed, 1 ignored (13.17s) |
| `INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked` | PASS | 1851 passed, 0 failed, 1 ignored (40.83s) |
| `RUSTDOCFLAGS="-D warnings" cargo doc -p vistora --no-deps --locked` | PASS | generated `target/doc/vistora/index.html` |
| `python3 scripts/check_architecture.py` | PASS | 737 files, 0 violations |
| `python3 scripts/test_check_architecture.py` | PASS | 40 tests |
| `python3 scripts/size-budget.py` | PASS | baseline 0 files / 3 functions; measured 837 files / 5994 functions |
| `python3 scripts/test_size_budget.py` | PASS | 27 tests |
| `git diff --check` | PASS | no output |

The first clippy run failed on two `clippy::missing_const_for_fn` diagnostics for
`PollUpdate::record_change_and_persist` and `apply_loaded_seeding_action`. Both helpers
became `const fn`, and the clippy matrix and tests above passed after that change.

Additional targeted check before the full suites:
`INSTA_UPDATE=no cargo test -p vistora --locked --lib services::downloads_service::tests::`
passed 27 tests (1604 filtered).

Controller follow-up verification (all PASS):
- `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_ui --locked`:
  1 passed (117.82 s).
- `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_redesign_ui --locked`:
  1 passed (441.29 s).
- Real-window launch with isolated `HOME`/XDG dirs; navigated to Downloads via XTest click;
  captured `downloads.png` (empty downloads state, no private media/paths). No file paths,
  account details, PINs, or private media are shown.

Not run here: macOS and Windows runners and GitHub Actions were not run.
