# Stage 3b-2 verification (2026-12-28)

Environment: Linux x86_64, branch `chore/maintainability-pass` at `c15ab8e`;
cargo/rustc 1.100.1, Python 3.14.10. Commands ran from the repository root. Changes are
uncommitted in the working tree for the controller.

Scope: `crates/vistora` remux (`app_remux.rs`, `app_remux/stream.rs`,
`app_remux/progressive_control.rs`) and storage action (`app_profiles/storage.rs`) slices plus
the maintainability records. No UI, behavior, timing, message, dependency, vendor, or
unsafe/FFI changes. H5, H6, M1-M4, all other Stage 0 findings, and Stage 2b N1-N3 remain
unfixed per `temp/START.md`.

## Refactors and touched files

- `crates/vistora/src/app_remux.rs`
  - Extracted `VistoraView::begin_remux_session` for the identical session-supersede, handle
    close, tracked-remux cleanup, and pending-UI prelude in `start_local_remux` and
    `start_remote_remux`; side-effect order and returned `serve_generation` are unchanged.
  - Extracted `VistoraView::close_served_player` for the identical served-handle close and
    `served_live_stats` clear in stream completion/failure and progressive failure teardown.
  - Extracted `VistoraView::install_remuxed_player_path` for the identical tracked-remux
    cleanup, remuxed path assignment, and `file_url_for_path` source-URL construction shared
    by local and stream complete-remux completion.
  - Extracted `VistoraView::apply_local_remux_chapters` for the identical `can_embed` chapter
    update and menu sync after complete and progressive local remux completion.
  - Extracted `take_current_prepared_remux` for the duplicate `PreparedRemuxGuard::take` and
    current-generation cleanup guard used by local and stream prepare completions.
  - Extracted pure `remux_subtitle_track` used by stream complete and progressive completion.
  - Extracted pure `remux_failure_note` from `show_remux_failure`; trim, four message variants,
    punctuation, and external-player suffix are unchanged.
- `crates/vistora/src/app_remux/stream.rs`
  - Reused `begin_remux_session`, `take_current_prepared_remux`, `close_served_player`,
    `remux_subtitle_track`, and `install_remuxed_player_path`.
- `crates/vistora/src/app_remux/progressive_control.rs`
  - Reused `close_served_player` in `fail_progressive_stream` and `remux_subtitle_track` in
    `finish_progressive_stream`.
- `crates/vistora/src/app_profiles/storage.rs`
  - Split the 91-line `handle_storage_action` (now 27 lines) into
    `storage_action_blocked_message`, pure `storage_confirm_action` and `storage_task`
    routing helpers, and `spawn_storage_operation`. Guard order, message text, notify count
    and order, async spawn/detach behavior, backup path resolution, and all storage outcomes
    are unchanged.
  - Added pure routing enums `StorageConfirmAction` and `StorageTask` (no behavior change).

No task placement, detach, cancellation, timing, error propagation, dependency, vendor, or
unsafe/FFI code changed. H5/H6/M4 and all other prior findings remain unfixed.

## Behavior-pinning tests added

- `app_remux::remux_helper_tests` (run in default and `vistora-tests` lib suites):
  - `remux_failure_note_trims_detail_and_appends_offer_suffix` covers empty/whitespace detail,
    detail trimming, and offer/no-offer message copy.
  - `remux_subtitle_track_builds_track_only_for_a_source_path` covers `None`, tagged language,
    untagged path, and subtitle size passthrough.
- `app_profiles::storage_action_routing_tests::storage_action_routing_separates_confirmation_and_tasks`
  (run in default and `vistora-tests` lib suites) covers all ten `StorageAction` variants:
  begin/cancel confirmations and clear/temp/export/import tasks route to the same handlers
  and never to both.

## Size measurements

Production line and function counts from `scripts/size-budget.py` machinery before and after
the slice (inline tests excluded).

| Function or file | Before | After |
| --- | --- | --- |
| `app_remux.rs` production lines | 303 | 337 |
| `start_local_remux` lines | 86 | 72 |
| `app_remux/stream.rs` production lines | 476 | 458 |
| `start_stream_remux_job` lines | 84 | 82 |
| `finish_stream_remux` lines | 64 | 53 |
| `app_remux/progressive_control.rs` production lines | 293 | 287 |
| `finish_progressive_stream` lines | 79 | 77 |
| `app_profiles/storage.rs` production lines | 360 | 412 |
| `handle_storage_action` lines | 91 | 27 |
| `spawn_storage_operation` lines | - | 54 |

All touched files stay below the 1000 production line file budget. Every function stays
within the 100 line and 5 argument budgets. `size-budget.toml` is unchanged.

## Checks

| Check | Result | Evidence |
| --- | --- | --- |
| `cargo fmt --all -- --check` | PASS | no output |
| `cargo clippy -p vistora --all-targets --locked -- -D warnings` | PASS | finished in 18.92s |
| `cargo clippy -p vistora --features vistora-tests --all-targets --locked -- -D warnings` | PASS | finished in 22.37s |
| `INSTA_UPDATE=no cargo test -p vistora --locked --lib` | PASS | 1633 passed, 1 ignored (12.74s) |
| `INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked` | PASS | 1854 passed, 1 ignored (43.27s) |
| `RUSTDOCFLAGS="-D warnings" cargo doc -p vistora --no-deps --locked` | PASS | generated `target/doc/vistora/index.html` (5.74s) |
| `python3 scripts/check_architecture.py` | PASS | 737 files, 0 violations |
| `python3 scripts/test_check_architecture.py` | PASS | 40 tests in 4.244s |
| `python3 scripts/size-budget.py` | PASS | baseline 0 files / 3 functions; measured 837 files / 6005 functions |
| `python3 scripts/test_size_budget.py` | PASS | 27 tests in 0.883s |
| `git diff --check` | PASS | no output |

Targeted runs before the full suites:
- `INSTA_UPDATE=no cargo test -p vistora --locked --lib remux_helper_tests`: 2 passed,
  1632 filtered.
- `INSTA_UPDATE=no cargo test -p vistora --locked --lib storage_action_routing_tests`:
  1 passed, 1633 filtered.

Not run here: VISTORA UI integration suites and real-window launch (no visible UI or
behavior change, so no screenshot was required or reused), macOS and Windows runners, and
GitHub Actions. No new bug or security findings in this slice.
