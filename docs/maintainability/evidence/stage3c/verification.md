# Stage 3c verification (2026-12-28)

Environment: Linux x86_64, branch `chore/maintainability-pass` at `9c585ac`;
rustc 1.100.1 (20ddd0171 2026-11-25), Python 3.14.10. Commands ran from the
repository root.

Scope: review of `.detach()` tasks, task lifecycle, cancellation, and error
propagation in `crates/vistora/src`, plus documentation updates only:
`docs/vistora-architecture.md` (Async task lifetime policy),
`docs/maintainability/STATUS.md` (Stage 3c section and status), and this
evidence file. Per `temp/START.md`, no bug/security fix is implemented. No
Rust code, tests, Cargo files, dependencies, `vendor/`, unsafe/FFI, or
`temp/` were changed. All proposed fixes/tests below are approval-gated.

## Exact commands and output counts

```text
$ rg -n '\.detach\(\)' crates/vistora/src | wc -l
45
$ rg -l '\.detach\(\)' crates/vistora/src | wc -l
26
$ rg -n '\.detach\(\)' crates/vistora/tests | wc -l
0
$ rg -n '\.detach\(\)' crates/vistora/src/app_remux/test_seam.rs | wc -l
1
$ rg -n 'mod test_seam|cfg\(feature = "vistora-tests"\)' crates/vistora/src/app_remux.rs
5:#[cfg(feature = "vistora-tests")]
6:mod test_seam;
```

Classification:

- `45` total `.detach()` sites in `26` files under `crates/vistora/src`.
- `44` production sites; `1` test-only feature seam
  (`crates/vistora/src/app_remux/test_seam.rs:45`, compiled only with the
  `vistora-tests` feature via `app_remux.rs:5-6`, not in the normal binary).
- `0` `.detach()` sites in `crates/vistora/tests` or inside `#[cfg(test)]`
  modules in `crates/vistora/src` (the remaining 44 are production code).
- Previous policy text named or covered `29` production sites; `15`
  production sites were missing or not explicit (7 downloads, 1 capture,
  2 pickers, 1 speed hold, 1 direct crop probe, 2 embedded cleanup, 1
  embedded remote prepare). `app_remux/test_seam.rs` was not mentioned.
- `app_downloads/poll.rs::ensure_download_poll` stores a task handle without
  calling `.detach()`; its lifecycle gap (poll handle never cleared after
  loop exit) is included in M4/L14.

## `.detach()` inventory (file:line, task, documentation status)

"Doc" is the previous Async task lifetime policy section: D = named or
explicitly covered by category, M = missing/not explicit, T = test-only
seam.

| Site | Task/function | Doc | Guard and closed-view behavior |
| --- | --- | --- | --- |
| `app_boot.rs:124` | `finish_boot` temp sweep | D | Background sweep; logs counts; no UI update |
| `app_downloads.rs:124` | `load_downloads` | M | `expected_ctx` profile check (`:61-63`); silent `let _ = this.update` |
| `app_downloads.rs:394` | `start_title_resolution` | M | `pending_titles` cancel token + `Resolving` check; no profile guard; silent closed |
| `app_downloads.rs:517` | `spawn_delete_download_folder` | M | Background cleanup; errors debug-logged; no UI update |
| `app_downloads/actions.rs:334` | `cancel_download` | M | Background cancel/remove then `finish_cancel_download`; no stale guard; cleanup error debug-logged; silent closed |
| `app_downloads/actions.rs:392` | `confirm_remove_keep` stop download | M | Background `stop_preserving_files`; no completion UI; pending token dropped uncancelled (`:387`) |
| `app_downloads/actions.rs:398` | `confirm_remove_keep` stop seed | M | Background `stop`; no completion UI; same pending-token drop |
| `app_downloads/share.rs:118` | `submit_share` | M | `share_busy` overlap gate; no profile/generation completion check; silent closed; handle drop joins worker |
| `app_loading/details.rs:58` | `enrich_from_tmdb` | D | Selected-id check (`apply_enrichment`); silent closed |
| `app_loading/details.rs:99` | `open_details` local copy lookup | D | Title check (`apply_local_copy`); silent closed |
| `app_loading/details.rs:136` | `spawn_details_episodes_load` | D | Title check (`apply_episodes_result`); silent closed |
| `app_loading/feeds.rs:57` | `load_trending` | D | No generation/profile guard; silent closed (gap) |
| `app_loading/feeds.rs:158` | `start_explore_fetch` | D | Explore generation check (`apply_fetch_outcome`); silent closed |
| `app_loading/feeds.rs:211` | `load_diagnostics` | D | No generation/profile guard; silent closed (gap) |
| `app_loading/feeds.rs:246` | `load_history` | D | No generation/profile guard; silent closed (gap) |
| `app_loading/library.rs:65` | `load_library` scan poller | D | Generation check + `CancelToken`; `unwrap_or_default` stops loop on closed view |
| `app_loading/library.rs:105` | `load_library` scan | D | Generation outcome check; scan token cancelled on replacement/cancel; silent closed |
| `app_loading/library.rs:190` | `start_duplicate_hashing` | D | Generation outcome check; hash token cancelled; silent closed |
| `app_loading/library.rs:222` | duplicate-hash progress poller | D | `hash_poll_active`/generation check; `unwrap_or_default` stops loop |
| `app_loading/search.rs:171` | `spawn_title_search` | D | Revision + cancel token checks between stages; `.ok()` and silent final update |
| `app_persistence.rs:66` | `spawn_persistence_worker` | D | Off-thread coalesced write; `let _ = this.update` closed view |
| `app_persistence.rs:195` | `switch_profile_flushing_pending` | D | Busy guard; closed view debug-logged |
| `app_playback/embedded.rs:136` | `start_local_direct_probe` | D | `serve_generation_is_current`; silent closed |
| `app_playback/embedded.rs:154` | `start_direct_crop_probe` | M | `serve_generation_is_current`; silent closed |
| `app_playback/embedded_html.rs:188` | `spawn_open_embedded_player_url` HTML write | D | `serve_generation` in completion; cleans temp HTML on closed view |
| `app_playback/embedded_html.rs:200` | `spawn_direct_media_open` | D | `serve_generation` in `finish_direct_media_open`; debug log closed |
| `app_playback/embedded_html.rs:545` | `spawn_player_html_cleanup` | M | Detached background cleanup; no UI completion |
| `app_playback/embedded_html.rs:550` | `spawn_player_subtitle_cleanup` | M | Detached background cleanup; no UI completion |
| `app_playback/embedded_remote.rs:138` | `prepare_remote_embedded_open` | M | `serve_generation` check; drops stale proxy/served handles; debug log closed |
| `app_playback/external.rs:139` | `play_external` wait | D | `begin_external_launch`/`finish_external_launch`; silent closed |
| `app_player/capture.rs:155` | `begin_capture_action` | M | `embedded_session_generation` check; silent closed |
| `app_player/commands.rs:516` | `pick_player_subtitle_file` | M | No `embedded_session_generation`/serve guard; prompt errors/cancel silent; silent closed |
| `app_player/commands/audio_effects.rs:290` | `pick_player_audio_file` | M | No `embedded_session_generation`/serve guard; prompt errors/cancel silent; silent closed |
| `app_player/episodes.rs:136` | `maybe_spawn_episode_nav_flag_resolve` | D | `serve_generation` + title/coords check; silent closed |
| `app_player/episodes.rs:220` | `navigate_episode` | D | `nav_completion_media` generation/title/coords check; silent closed |
| `app_player/episodes.rs:349` | `maybe_autoplay_next_episode` | D | `serve_generation_is_current` + consumed/title/coords checks; silent closed |
| `app_player/speed_hold.rs:46` | `press_player_speed_hold` delay | M | `SpeedHold` generation guards engage; reset clears; silent closed |
| `app_profiles.rs:31` | `spawn_background_task` | D | Generic off-thread apply; debug log closed; callers guard profile ops |
| `app_profiles/pin_gate.rs:67` | `submit_pin_gate` | D | `begin_submit` busy gate; debug log closed; unlock slug check |
| `app_profiles/storage.rs:373` | `spawn_storage_op` | D | Busy gate; debug log closed; no explicit profile/ctx completion check; not awaited on quit (gap) |
| `app_remux.rs:357` | `start_local_remux` | D | `remux_cancel` + `serve_generation` via guard; debug log closed; sync cleanup gap |
| `app_remux/stream.rs:423` | `start_stream_remux_job` | D | `remux_cancel` + `serve_generation` via guard; debug log closed; sync cleanup gap |
| `app_remux/test_seam.rs:45` | `spawn_view_update` | T | Feature-gated test seam; debug log closed; not in production binary |
| `components/hero/rotation.rs:60` | `HeroState::start_timer` | D | `auto_rotate` stop; `unwrap_or(false)` stops on closed view |
| `player_shell/state.rs:30` | `finish_pending_serve` | D | Clears `serve_cancel`, detaches finished serve task |

## Verified / adjusted findings

### M4 downloads, pickers, guards, poll, error propagation

- Downloads detached sites confirmed at `app_downloads.rs:124,394,517`,
  `app_downloads/actions.rs:334,392,398`, and `app_downloads/share.rs:118`.
  `load_downloads` checks `expected_ctx` at `app_downloads.rs:61-63`;
  `start_title_resolution` checks the `pending_titles` token and `Resolving`
  status at `app_downloads.rs:405-421`, but has no profile guard.
- Stale guards missing: `finish_submit_share` (`share.rs:121-156`) and
  `finish_cancel_download` (`actions.rs:338-344`) have no expected profile or
  generation check. `finish_cancel_download` removes an entry by id and
  persists current state even if folder removal failed (error debug only at
  `actions.rs:325-327`).
- `pending_titles` cancellation: tokens are inserted at
  `app_downloads.rs:370-372`, cancelled on explicit cancel
  (`actions.rs:306-307`) and replacement (`app_downloads.rs:366-367`), but
  dropped without `cancel()` on remove keep/delete (`actions.rs:387,442`) and
  on view close (no `Drop` for `DownloadsState`/`VistoraView` beyond
  `system_integration.shutdown`; `app.rs:306-310`). Background title
  resolution can continue after removal/view close.
- `ensure_download_poll` (`app_downloads/poll.rs:29-53`) stores `poll_task` at
  line 52; the loop exits at lines 47-49 without clearing the field. The
  next `ensure_download_poll` sees `is_ready()` and replaces it (`:30-36`), so
  the effect is a retained ready handle, not a permanently stuck poll (L14).
- Background stop/cleanup errors: `spawn_delete_download_folder` debug-logs
  (`app_downloads.rs:513-515`); `cancel_download` debug-logs folder cleanup
  (`actions.rs:325-327`); `confirm_remove_keep` detaches stop tasks with no
  completion/error result (`actions.rs:389-398`). Closed-view completion
  updates for `load_downloads`, title resolution, cancel, and share are
  silently discarded via `let _ = this.update` (`app_downloads.rs:60,390`,
  `actions.rs:330`, `share.rs:114`).
- Closed-view share: if `submit_share` finishes after the view closes, the
  `TorrentShareHandle` in `result` is dropped with the failed update closure;
  backend `Drop` joins its worker
  (`crates/playr/src/download/share/handle.rs:306-310`). New finding 3c-2.
- `confirm_remove_keep` and `confirm_remove_delete` also stop handles
  synchronously in the latter (`actions.rs:436-441`) and leave pending token
  uncancelled; H6 covers the broader UI-thread join issue.

### Feeds / trending / diagnostics / history

- Confirmed no generation/profile guard in `load_trending`
  (`app_loading/feeds.rs:13-58`), `load_diagnostics` (`:161-212`), and
  `load_history` (`:214-247`); all discard closed views silently
  (`let _ = this.update` at `:50,206,231`). `start_explore_fetch` does have
  the explore-generation guard (`:97-104,149-151`). Same-view reloads after
  unlock, storage import, and history writes can race an older completion, so
  a stale result can overwrite newer state.
- Details and episodes guards verified: `apply_enrichment`/`apply_local_copy`/
  `apply_episodes_result` in `app_loading/details.rs`; generation/title/
  completion guards in `app_player/episodes.rs`; search revision/cancel checks
  in `app_loading/search.rs:110-172`. Closed-view handling is still silent
  except where noted.

### Pickers / capture / speed hold

- Confirmed missing `embedded_session_generation` guard in
  `pick_player_subtitle_file` (`app_player/commands.rs:489-517`) and
  `pick_player_audio_file` (`app_player/commands/audio_effects.rs:250-291`);
  prompt `Err(_)`/`None` and closed-view update results are silently dropped
  (`commands.rs:500,502,512`; `audio_effects.rs:261,263,273`). A late picker
  can load a subtitle/audio file into a new session after the user changed
  media or closed the player.
- `capture.rs:146-155` has `embedded_session_is_current(generation)` before
  applying (`:149-151`), but no cancellation token and silent closed view;
  previously missing from the policy doc.
- `speed_hold.rs:46` detaches a `HOLD_DELAY` timer; `SpeedHold` generation
  rejects stale engages (`player_shell/speed_hold.rs:77-89`) and reset clears
  hold state (`player_shell/state.rs:106`); closed view is `let _ = this.update`.
  Previously missing from the policy doc.

### Storage import/quit and stale/profile guard

- `spawn_storage_op` (`app_profiles/storage.rs:309-374`) detaches the
  background flush/work/reload (`:334-355`) and applies the result at
  `:356-371` with no explicit captured profile/context/generation check.
  `begin_storage_operation` sets `storage_operation_in_progress`
  (`profiles_state.rs:216-227`), and `writes_blocked()` includes it
  (`profiles_state.rs:156-158`), which blocks overlapping UI profile/storage
  mutations; the missing completion guard remains defense-in-depth for state
  changes not gated by that flag.
- Quit does not wait for storage operations: `on_app_quit`
  (`persistence/writer.rs:25-40`) awaits only `queue.flush_pending`. A quit or
  restart during `ImportBackup`/`ExportBackup`/clear work can interrupt the
  detached task; no shutdown/await contract exists for storage ops.

### Synchronous remux/subtitle cleanup and joins on UI thread (adjusted)

- `take_current_prepared_remux` (`app_remux.rs:98-109`) calls
  `stream::cleanup_prepared_remux(result)` synchronously in the UI update at
  `:105`; `PreparedRemuxGuard::drop` (`app_remux/stream.rs:43-49`) invokes the
  same cleanup when a closed/stale update drops the guard.
  `cleanup_prepared_remux` (`stream.rs:51-64`) calls
  `remux_service::cleanup_remux_output` (sync file removals,
  `services/playback/remux_service/paths.rs:142-162`) and
  `cleanup_player_subtitle_file` (sync remove,
  `services/playback/player_subtitle.rs:25-27`). `begin_remux_session`
  (`app_remux.rs:118`) and `install_remuxed_player_path` (`:131`) call
  `cleanup_tracked_remux` synchronously.
- `cleanup_tracked_remux` (`player_shell/state.rs:128-138`) synchronously
  calls `backend.cleanup_progressive()` (`:131`) and
  `cleanup_remux_output` (`:136`). `ProgressiveState::cleanup`
  (`player_backend/progressive_state.rs:30-33`) drops `ProgressiveSession`;
  `ProgressiveSession::drop` (`services/playback/remux_service/progressive.rs:223-231`)
  signals shutdown and **joins** the stream thread. This contradicts the old
  architecture policy claim that it "drops the join handle without joining"
  and is new finding 3c-1. `RangeProxySession::drop`
  (`services/playback/range_proxy.rs:146-155`) also joins its accept thread
  when `source_proxy` is cleared on the UI path.
- `load_subtitle_path` (`app_playback/embedded_html.rs:506-541`) runs
  `validate_direct_subtitle` (`:512-516`) or `materialize_player_subtitle`
  (`:517-520`, file read/convert/write) synchronously on the UI thread.
  Cleanup from `cleanup_tracked_player_*` (`:488-497`) now runs through
  detached background `spawn_player_html_cleanup` / `spawn_player_subtitle_cleanup`
  (`:543-550`), and the closed-write cleanup at `:183-186` is also
  background; therefore the old L12 "cleanup" reference at `embedded_html` is
  stale—materialization remains sync, cleanup is off-thread.
- `finish_player_subtitle_download` (`app_player/subtitle_search.rs:307-371`)
  synchronously calls `cleanup_player_subtitle_file` on stale generation
  (`:320`), closed menu (`:327`), untracked loaded path (`:357`), and failure
  (`:366`); `:352` calls synchronous `load_subtitle_path`.
- Additional sync UI work found: `finish_stream_remux` copies subtitles
  synchronously (`app_remux/stream.rs:443` with
  `paths.rs:104`), and `local_playback_subtitles`
  (`app_remux.rs:159-214`) prepares/materializes sidecars synchronously from
  UI call sites `app_remux.rs:229,322` and `app_playback/embedded.rs:43`.
  New finding 3c-4.
- Background prepare cleanups at `app_remux/stream.rs:244,289` are already in
  the `background_spawn` work, not UI-thread paths.

### Closed-view error handling patterns

- Silent discard (`let _ = this.update`, `.ok()`, `unwrap_or_default()`):
  downloads (`app_downloads.rs:60,390`, `actions.rs:330`, `share.rs:114`),
  persistence worker (`app_persistence.rs:62-64`), embedded probes
  (`embedded.rs:106,148`, `embedded_html.rs:183-186` cleans up but logs no closed-view message),
  external wait (`external.rs:114`), feeds/details/history (`feeds.rs:50,149,
  206,231`, `details.rs:50,93,127`), library (`.unwrap_or_default()`),
  search final (`search.rs:167`), episodes (`episodes.rs:123,198,316`),
  capture (`capture.rs:148`), pickers (`commands.rs:502,512`,
  `audio_effects.rs:263,273`), speed hold (`speed_hold.rs:42-44`), and
  library/hero loops that stop on update failure.
- Debug-logged closed view: `app_profiles.rs:27-29`,
  `app_profiles/storage.rs:369-371`, `app_profiles/pin_gate.rs:63-65`,
  `app_persistence.rs:191-193` (profile switch), remux/stream
  (`app_remux.rs:353-355`, `app_remux/stream.rs:419-421`), direct/remote
  embedded open (`embedded_html.rs:196-198`, `embedded_remote.rs:134-136`),
  progressive monitor failure (`progressive_control.rs:330-332`), and test
  seam (`test_seam.rs:44-46`).
- No UI completion: background cleanup/stop tasks
  (`app_downloads.rs:512-517`, `actions.rs:389-398`,
  `embedded_html.rs:543-550`, `app_boot.rs:112-124`); most log errors at
  debug if they log at all.

## New Stage 3c findings (unfixed; approval-gated)

- **3c-1 (Medium, doc mismatch + synchronous join on UI teardown).**
  `ProgressiveSession::drop` (`progressive.rs:223-231`) joins the stream
  thread; `PlayerShellState::cleanup_tracked_remux` (`player_shell/state.rs:128-138`)
  reaches it from UI handlers, as does `RangeProxySession::drop`
  (`range_proxy.rs:146-155`) when `source_proxy` is cleared. The doc was
  corrected to describe current behavior; proposed fix: move shutdown/join
  to background teardown or detach handles for background join, update tests.
- **3c-2 (Low/Medium, share handle dropped on closed view).** Closed-view
  `submit_share` completion drops `TorrentShareHandle` on the failed update
  path; backend `Drop` joins its worker
  (`crates/playr/src/download/share/handle.rs:306-310`). Proposed fix:
  resolve/clean up the handle on background work when `update` fails; test
  closing the view while share setup is in flight.
- **3c-3 (Low/Medium, pending token/cleanup error propagation).**
  `confirm_remove_keep`/`confirm_remove_delete` drop pending title tokens
  without cancel (`actions.rs:387,442`); `cancel_download` removes the entry
  even when folder cleanup fails (`actions.rs:325-344`). Proposed fix:
  cancel on every removal/teardown path and report/retain state on cleanup
  failure; add tests.
- **3c-4 (Low, extra synchronous subtitle work on UI).**
  `finish_stream_remux` synchronous subtitle copy (`stream.rs:443`) and
  `local_playback_subtitles` sidecar preparation (`app_remux.rs:159-214,229,322`,
  `embedded.rs:43`) run on UI handlers beyond the L12 list. Proposed fix:
  move copy/materialization to background preparation; test via injected
  blocking helper.

## Proposed fixes and tests (all approval-gated; not implemented)

1. Downloads/share/feed/storage stale guards: capture profile context and/or
   generation/revision in detached tasks, check it in completion before
   applying state (matching `load_downloads` `expected_ctx` and
   `apply_fetch_outcome` patterns); cancel `pending_titles` tokens in
   `DownloadsState`/`VistoraView` drop and remove paths; clear `poll_task`
   when `ensure_download_poll` loop exits; propagate/report background cleanup
   failures; ensure closed-view log consistency. Tests: title resolution
   cancelled on remove/view close; stale profile completion rejected for
   downloads/share/feed/history/diagnostics; poll handle cleared; share
   closed-view cleanup; cleanup failure status. Screenshots not applicable to
   task lifecycle, but a manual Downloads check is planned with the fix.
2. Pickers/speed/capture lifecycle: capture `embedded_session_generation`
   (and/or `serve_generation`) before awaiting the picker and drop stale
   results; surface prompt failure/cancel; keep capture generation guard;
   add tests driving picker completion after session generation bump/close.
3. Storage shutdown contract: register pending storage operations with quit
   handling and await/complete or cancel them explicitly; add captured ctx
   check on completion. Tests: quit during import waits or reports; stale
   profile completion rejected.
4. UI-thread cleanup/joins: move `ProgressiveSession`/`RangeProxySession`
   shutdown joins and remux/subtitle cleanup/materialization off the GPUI
   thread (background executor), preserving teardown ordering; add teardown
   tests that assert cleanup is scheduled off-thread / non-blocking and that
   temporary files are still removed.
5. Logging/error consistency: replace silent `let _ =` closed-view outcomes
   with the existing debug pattern where safe, without changing user-facing
   behavior/messages (needs approval only if behavior-visible changes result).

Existing related tests: capture action tests (`app_player/capture.rs`),
`SpeedHold` generation tests (`player_shell/speed_hold.rs`), storage
operation busy/state tests (`app_profiles/storage/tests.rs`), and library/
search guard tests exist. No tests were found for download cancel/share/title
resolution/poll lifecycle, picker generation guards, feed stale guards,
storage quit waiting, or UI-thread cleanup joins.

## Documentation changes

- `docs/vistora-architecture.md`: Async task lifetime policy now names all
  detached groups (including downloads, capture/pickers/speed-hold, feed/
  history/diagnostics gaps, embedded open/cleanup/remote prepare, remux sync
  cleanup, and the test seam), corrects the `ProgressiveSession`/range-proxy
  join description, and points to `STATUS.md` Stage 3c for known gaps. No fix
  or behavior change is claimed.
- `docs/maintainability/STATUS.md`: Stage progress table updated (3c DONE
  review + docs only) and Stage 3c section added with verified/adjusted
  findings, new findings, and next stage 3d.

## Checks

| Check | Result | Output |
| --- | --- | --- |
| `python3 scripts/check_architecture.py` | PASS | `architecture: OK`; `checked: 737 file(s), 0 violation(s)` |
| `python3 scripts/test_check_architecture.py` | PASS | `Ran 40 tests ... OK` (4.167s) |
| `python3 scripts/size-budget.py` | PASS | `size-budget: OK`; `baseline: 0 file(s), 3 function(s); measured: 837 file(s), 6005 function(s)` |
| `git diff --check` | PASS | no output |

Not run: Rust fmt/clippy/tests (no Rust/Cargo/testing files changed), VISTORA
UI suites/real-window launch (docs-only, no visible change; screenshots not
applicable), macOS/Windows runners, GitHub Actions.
