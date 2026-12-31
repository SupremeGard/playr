# Vistora state, background tasks, persistence, error and no-VPN audit

Scope: committed HEAD `7dbfbb1` snapshot at
`/tmp/opencode/vistora-audit-head/crates/vistora` (all paths below are relative to
`crates/vistora/`). Read-only audit: nothing in `/home/playground/Projects/playr`
was changed.

Focus checked: async spawn/cancel/generation guards and lifecycle cleanup;
error/toast/status presentation; persisted profile/settings/download/history
operations and flush/save orchestration; repeated state update/polling/sync
methods; command handling between `app_player` and `pages/player`; settings/
profile validation and dialog opening; no-VPN policy checks; file/path/read/
write helpers; formatting/label helpers in `state/ui_copy`,
`state/player_ui_state` vs `services`; test-support hooks that mirror production
repetition.

Existing shared pieces inspected first: `services/profile/settings_service`
(`sanitize`, `policy`, `store`, `paths`), `services/store.rs` (`load_json_from`,
`save_json_to`, `guarded_profile_path`), `persistence/{queue,flush,writer,payload}.rs`,
`app_profiles.rs::spawn_background_task` / input helpers, `app_downloads/ops.rs`
completion spawn helpers, `state/profiles_state.rs` write gates, `player_shell`
generation helpers, and each service's in-memory/cancel helpers.

Ranked by value against risk (highest value/lowest risk first).

---

## 1. DownloadRuntime repeats `lock(); if shutting_down { drop; return ... }` around every lifecycle method

**Files / line ranges**
- `services/downloads_service/runtime.rs:349-355` (`lock`),
  `429-454` (`spawn_share_start`), `465-491` (`discard_pending_share`),
  `493-527` (`spawn_blocking`, `spawn_detached`), `529-566`
  (`spawn_active_start`), `568-605` (`spawn_seed_start`),
  `766-819` (`stop_active_preserving`, `stop_seed`, `stop_share`),
  `821-849` (`release_active`, `release_seed`).
- `services/downloads_service/runtime/starts.rs:71-90` (`run_share_start`),
  `92-112` (`finish_share_start`), `141-188` (`finish_active_start`),
  `190-235` (`finish_seed_start`).

**Repeated evidence**
- The same four-line guard appears at `runtime.rs:438-442`, `466-470`,
  `498-502`, `519-523`, `533-537`, `572-576`, `767-771`, `787-791`,
  `807-811`, `822-826`, `837-841`:
  `let mut state = self.lock(); if state.shutting_down { drop(state); return ...; }`.
- `starts.rs` repeats direct `shared.state.lock().expect("download runtime lock poisoned")`
  followed by the same `shutting_down` test (`81-85`, `99-105`, `147-164`,
  `171-176`, `196-207`, `214-219`).
- There are 18 `shutting_down` checks in `runtime.rs` and six in `starts.rs`,
  plus the identical poison message in each lock call.

**Existing shared piece / proposed typed helper**
- Add `RuntimeShared::lock_running(&self) -> Option<MutexGuard<'_, RuntimeState>>`
  and a thin `DownloadRuntime::lock_running(&self)` forwarding to it. It locks
  with the existing `"download runtime lock poisoned"` expect and returns `None`
  when `shutting_down` is true; otherwise returns the guard.
- Simple callers become
  `let Some(mut state) = self.lock_running() else { return <same value>; };`.
  `starts.rs` callers use `shared.lock_running()` for their initial gate (and
  keep combined `shutting_down || map.contains_key` checks where cleanup must
  happen before returning).

**What stays different**
- Per-operation failure values (`false`, `None`, `Unavailable`,
  `Discarded`) and per-operation cleanup order (`drop_off_thread`,
  `handle.stop`, `remove_share_torrent`, `stop_active_handle`,
  `stop_preserving_files`, requeue/fallback thread behavior in
  `enqueue_job_locked`, and `Shared` vs `RuntimeInner` ownership) must remain
  exactly as today. Do not fold the combined checks that also own cleanup into
  the helper.

**Conservative net lines saved**
~35–45 lines.

**Risk and reason**
Low. The helper performs the same lock, same expect message, and same
`shutting_down` check before returning a guard; only the duplicated branch
disappears. Lock scope and poison behavior are unchanged.

**Smallest no-visible-change step + tests**
1. Add `RuntimeShared::lock_running` and convert one method at a time
   (`spawn_blocking`, `spawn_detached`, `discard_pending_share`, `stop_share`,
   `release_active`, `release_seed`).
2. Run existing `services/downloads_service/tests.rs` runtime/shutdown tests
   (`shutdown_stops_all_handles_cancels_pending_and_is_idempotent`,
   `idle_shutdown_is_idempotent`, and the download runtime tests around
   `runtime.rs:1172+`), plus add assertions that each converted method returns
   its same "unavailable"/false/None value after `shutdown()`.

---

## 2. Profile actions and PIN panel repeat the same background mutation + list reload + error mapping

**Files / line ranges**
- `app_profiles/actions.rs:74-108` (`create_profile_from_inputs`),
  `111-153` (`apply_profile_rename`), `156-202` (`confirm_profile_delete`),
  `205-243` (`cycle_profile_avatar`).
- `app_profiles/pin_panel.rs:67-104` (`spawn_pin_panel_op`).
- Existing shared piece: `app_profiles.rs:16-32` (`spawn_background_task`).

**Repeated evidence**
- Four action methods each do:
  1. `if !self.profiles_ctl.begin_profile_mutation() { return; }`
  2. `Self::spawn_background_task(cx, move || { let result = profile_service::X(...); let list = result.as_ref().ok().map(|_| profile_service::list(root.as_deref())); (result, list) }, ...)`
  3. `view.profiles_ctl.finish_profile_mutation();`
  4. `match result { Ok(...) => { ...clear_input...; if let Some(list) = list { apply_profile_list(list); } ... } Err(error) => view.profiles_ctl.profile_message = Some(error.to_string()) }`
- `pin_panel.rs:81-103` repeats the exact same `profile_service::list` wrapper and passes the same `(result, list)` shape into `complete_pin_panel_op`. The line count is dominated by this identical wrapper rather than the differing success callbacks.

**Existing shared piece / proposed typed helper**
- Existing `spawn_background_task` is already the async seam.
- Add a small typed outcome + helper in `app_profiles.rs`, e.g.:
  ```rust
  pub(crate) struct ProfileMutation<T> {
      pub(crate) result: Result<T>,
      pub(crate) list: Option<ProfileList>,
  }

  fn spawn_profile_mutation<T, F, A>(
      &mut self,
      cx: &mut Context<Self>,
      work: F,
      apply: A,
  )
  ```
  where `spawn_profile_mutation` checks `begin_profile_mutation()` first,
  clones `state_root`, runs `work(root.as_deref())` to get `Result<T>`, loads
  `profile_service::list` only on `Ok`, calls `finish_profile_mutation()`, maps
  `Err` to `profile_message = Some(error.to_string())` by default, and invokes a
  success callback for the operation-specific target checks/input clearing.
  `pin_panel` can call the same helper with its existing busy/target check kept
  in its callback (or a second small `spawn_profile_list_task` helper).

**What stays different**
- Success behavior is deliberately not identical: create sets `Created profile …`
  and clears two inputs; rename/delete only act when the target slug still
  matches and clear the relevant input; avatar sets `profile_message = None`;
  PIN panel checks `pin_panel_busy`, `profile_pin_target`, clears three inputs,
  and uses `apply_pin_success`. Those callbacks and their exact ordering must
  stay as-is.
- `spawn_background_task` logs a debug line when the view is closed; do not add
  new user-visible errors.

**Conservative net lines saved**
~55–70 lines once the four actions and PIN panel share the wrapper; ~30–40 if
only actions are migrated.

**Risk and reason**
Medium-low. The core mutation/list/error orchestration is identical; the main
risk is accidentally clearing an input before checking the target slug or
changing when `finish_profile_mutation` runs. Keeping callbacks explicit and
migrating one operation first controls that risk.

**Smallest no-visible-change step + tests**
1. Extract `ProfileMutation<T>` + `spawn_profile_mutation` in `app_profiles.rs`
   and migrate `cycle_profile_avatar` (simplest success callback), then
   `create_profile_from_inputs`.
2. Run `app_profiles/tests.rs` and `app_profiles/storage/tests.rs` (profile
   create/rename/delete/avatar/PIN panel flows), plus the PIN panel tests in
   `pages/settings/pin.rs`/`app_profiles` if present.

---

## 3. `app_handlers/settings.rs` hand-rolls closures that `settings_handler` already provides, and duplicates seeding-policy cycling

**Files / line ranges**
- Existing helper `app_handlers/settings.rs:22-36` (`settings_handler`);
  `100-115` (`accessibility_handler` same skeleton).
- Repeated boilerplate:
  - `app_handlers/settings.rs:189-225` (`rebind`, `unbind`, `reset`
    `ShortcutActionHandler`s each repeat `entity.clone()/Rc::new/entity.update/
    writes_blocked/cx.notify()`).
  - `app_handlers/settings.rs:475-521` (`on_toggle_hash_setting`,
    `on_cycle_quality`, `on_toggle_torrent_discovery` each repeat the exact
    `settings_handler` body).
- Duplicate seeding-policy cycle: `app_handlers/settings.rs:153-159`
  (`next_seeding_policy`) and `app_downloads/seeding.rs:397-407`
  (`cycle_seeding_policy` inline `Ask => Seed => Stop => Ask`).

**Existing shared piece / proposed typed helper**
- Reuse `settings_handler(entity, ...)` for the three save-handler toggles by
  moving their mutation closures into it.
- Add `shortcut_action_handler(entity, apply: impl Fn(&mut VistoraView, ShortcutAction, &mut Window, &mut Context<Self>) + 'static)`
  (or two helpers: one for rebind which also focuses root, one for
  unbind/reset) returning `pages::settings::ShortcutActionHandler`; or make
  `settings_handler` generic over the handler arg type. Keep it in
  `app_handlers/settings.rs`, no new dependency.
- Move `next_seeding_policy` into `services/downloads_service.rs` (or
  `services/profile/settings_service/policy.rs` next to `torrent_vpn_policy`)
  as a `pub(crate) const fn next_seeding_policy(SeedingPolicy) -> SeedingPolicy`
  and call it from both `app_handlers/settings.rs` and
  `app_downloads/seeding.rs`.

**What stays different**
- `on_save_settings` calls `Self::save_settings` directly (no
  `writes_blocked` pre-check beyond `save_settings`'s own guard), so keep it
  separate.
- `rebind` moves focus to the root after `begin_shortcut_capture`; `unbind` and
  `reset` do not. Keep that difference in the helper callback.
- `quality_cap` cycle here (`None -> 720 -> 1080 -> 2160 -> None`) is not the
  catalog filter `next_quality_floor` (`None -> 720 -> 1080 -> None`); do not
  merge those.
- `seeding_policy` remains the same `SeedingPolicy` enum semantics and
  `apply_seeding_policy` behavior; only the pure next-value mapping is shared.

**Conservative net lines saved**
~40–50 lines.

**Risk and reason**
Low. Pure closure deduplication and moving a const mapping; exact strings,
`writes_blocked` checks, notify timing, and focus call remain unchanged.

**Smallest no-visible-change step + tests**
1. Replace the three save-handler closures with `settings_handler(entity, ...)`;
   then add the shortcut helper and convert `unbind`/`reset`/`rebind`.
2. Move `next_seeding_policy` to `services/downloads_service.rs` (or settings
   policy) and use it in `app_downloads/seeding.rs:397-402`.
3. Run settings UI/handler tests (search `settings` tests under
   `app_events`, `app_handlers`, `app_downloads`), plus any
   `app_profiles`/`app_events/tests.rs` settings save tests. Add a unit test for
   `next_seeding_policy` three-state cycle.

---

## 4. Named-profile directory containment/existence check is copied five times across metadata and PIN stores

**Files / line ranges**
- `services/profile/profile_service/store/metadata.rs:316-325`
  (`rename_in`), `340-349` (`set_avatar_in`), `368-374` (`delete_in`),
  `410-419` (`set_default_in`).
- `services/profile/profile_service/store/pin_store.rs:14-26`
  (`ensure_pin_target`), `37-40` (`verify_pin_in` containment-only check).
- `metadata.rs:138-150` (`load_in`) also performs the containment check but
  intentionally does not require `is_dir`.

**Repeated evidence**
- Four blocks are byte-for-byte the same:
  ```rust
  if !slug.is_empty() {
      let profile_dir = history::check_profile_dir(profiles_root, &slug)
          .map_err(ServiceError::Containment)?;
      if !profile_dir.is_dir() {
          return Err(ServiceError::NotFound(format!(
              "profile {slug:?} does not exist"
          )));
      }
  }
  ```
- `pin_store::ensure_pin_target` repeats the same block (with `slug` parameter
  instead of `&slug`), and `verify_pin_in` repeats only the
  `check_profile_dir(...).map_err(ServiceError::Containment)?` part.

**Existing shared piece / proposed typed helper**
- `pin_store::ensure_pin_target` is already the exact named-profile gate.
  Move/rename it to a shared helper in `metadata.rs` (or keep it in `pin_store`
  and expose it to `metadata`):
  ```rust
  pub(crate) fn checked_named_profile_dir(
      profiles_root: &Path,
      slug: &str,
  ) -> Result<Option<PathBuf>> { ... }
  ```
  returning `Ok(None)` for the default empty slug, `Ok(Some(checked_dir))` for
  a contained named profile, and `Err(Containment)` on symlink/traversal.
  Metadata mutators call it then check `is_dir()` for `NotFound`;
  `ensure_pin_target` calls it and checks `is_dir()`; `verify_pin_in` calls it
  and ignores the `Option`/existence result while keeping only containment.
  Alternatively simply expose `ensure_pin_target` and let `metadata` call it
  (no new file needed).

**What stays different**
- Default profile (`slug == ""`) always exists and is never checked on disk.
- `create_in` must reject an existing profile and call `ensure_profile_dir`
  for a new one; it does not use the existence gate.
- `load_in` and `verify_pin_in` intentionally do not reject a missing directory
  the same way mutators do; preserve that behavior. Error text and
  `ServiceError::Containment`/`NotFound` variants must remain identical.

**Conservative net lines saved**
~22–30 lines.

**Risk and reason**
Low but security-sensitive. Centralizing the checked path makes the
containment check harder to accidentally omit while keeping every caller's
existence policy explicit. Preserve `check_profile_dir` (not raw `is_dir`) and
the symlink/traversal tests.

**Smallest no-visible-change step + tests**
1. Add `checked_named_profile_dir` in `metadata.rs`; rewrite
   `rename_in`/`set_avatar_in`/`set_default_in`/`delete_in` to call it.
2. Rewrite `pin_store::ensure_pin_target` to call it; leave `verify_pin_in` on
   the containment-only path.
3. Run `services/profile/profile_service/store/tests.rs` (especially
   `list_ignores_symlinked_profile_dirs`, `delete_refuses_symlinked_profile_dir`,
   profile create/rename/delete tests).

---

## 5. `app_downloads/poll.rs` duplicates entry session/status mutation in two status-applying methods

**Files / line ranges**
- `app_downloads/poll.rs:247-308` (`apply_verified_download_status`).
- `app_downloads/poll.rs:310-352` (`apply_active_download_progress`).

**Repeated evidence**
- Both methods perform the same `DownloadsState` mutation block:
  - fetch `entry_snapshot` or release active + return (`254-257` / `316-319`)
  - clone `old_badge = status.badge_label()`
  - `let old_session = entry.session.clone(); entry.session.apply_progress(&progress);`
  - set `entry.session.completed_path` from `new_status` path
  - `session_changed = entry.session != old_session;`
  - `if entry.status != new_status { entry.status = new_status.clone(); status_changed = true; }`
  - release active and remove `unprotected_entries` on `new_status.is_terminal()`.
- Lines `265-281` and `327-340` are the same ~12-line state update with only
  the `Completed | Seeding` vs `Seeding` pattern difference; as shown above the
  active caller never receives `Completed` (handled earlier at
  `poll.rs:178-180`).

**Existing shared piece / proposed typed helper**
- Put a pure-ish state helper in `state/downloads_state.rs`:
  ```rust
  pub(crate) struct EntryStatusUpdate {
      pub(crate) old_status: DownloadStatus,
      pub(crate) session_changed: bool,
      pub(crate) status_changed: bool,
  }
  impl DownloadsState {
      pub(crate) fn apply_entry_status_progress(
          &mut self,
          id: &str,
          progress: &DownloadProgress,
          new_status: &DownloadStatus,
      ) -> Option<EntryStatusUpdate> { ... }
  }
  ```
  It updates session progress, records `completed_path` for
  `Completed`/`Seeding`, updates `status`, and returns change flags/old status.
  Callers keep fetching `entry_snapshot` for title/kind/timestamps and keep
  all side effects outside the helper.

**What stays different**
- `apply_verified_download_status` keeps terminal release, notification/
  persistence conditions, `newly_completed` status text + `load_library`, and
  `handle_completed_torrent_seeding`; `apply_active_download_progress` keeps
  `PollUpdate.changed`/`poll.persist` accumulation and returns early when
  duration/status is not derivable.
- `PollUpdate` batching (`finish_poll` persists/notifies once) must stay in the
  caller; do not call `persist_downloads` or `cx.notify` from the helper.
- Preserve `completed_path` assignment behavior for both
  `Completed`/`Seeding` (verified path) and the reachable Seeding path.

**Conservative net lines saved**
~25–30 lines.

**Risk and reason**
Medium-low. Touches status lifecycle and completion path; keeping all
mutation inside one helper and all side effects in callers preserves ordering.
Existing poll tests (`app_downloads/tests.rs:419-..., 763-..., 2030-...`
`test_poll_downloads_once`) and shutdown tests exercise this path.

**Smallest no-visible-change step + tests**
1. Add `apply_entry_status_progress` to `state/downloads_state.rs` with unit
   tests for progress/status change flags and `completed_path`.
2. Rewrite `apply_verified_download_status` first (call helper, keep side
   effects), then `apply_active_download_progress`.
3. Run `app_downloads` poll/status tests and `state/downloads_state.rs` tests,
   plus `app_events/no_vpn.rs` opt-out tests (terminal/unprotected cleanup).

---

## 6. `app_player/commands/video.rs` repeats mutate-video + set-backend 8 times

**Files / line ranges**
- `app_player/commands/video.rs:20-83` (`CycleAspect`, `CycleCrop`,
  `CycleZoom`, `CycleRotation`, `CycleFlip`, `CycleDeinterlace`,
  `ToggleHighQualityScaling`, `Adjust`), with `Reset` at `85-91`.
- Existing mutation helper: `player_shell/prefs.rs:91-...`
  (`PlayerShellState::mutate_video_adjustments`) and
  `app_player/commands/video.rs:109-124` custom filter path.

**Repeated evidence**
- Each of the eight arms is the identical 5–6 line pattern:
  ```rust
  let adjustments = self.player_ctl.mutate_video_adjustments(|video| {
      video.<field> = <next>(video.<field>);
  });
  self.player_ctl.backend.set_video_adjustments(&adjustments, cx);
  ```
- Only the field/mutation differs; backend call is identical.

**Existing shared piece / proposed typed helper**
- Add a private method on `VistoraView` in `app_player/commands/video.rs`:
  ```rust
  fn apply_video_adjustments(
      &mut self,
      cx: &mut Context<Self>,
      mutate: impl FnOnce(&mut VideoAdjustments),
  ) {
      let adjustments = self.player_ctl.mutate_video_adjustments(mutate);
      self.player_ctl
          .backend
          .set_video_adjustments(&adjustments, cx);
  }
  ```
  Each arm becomes `self.apply_video_adjustments(cx, |video| video.aspect = next_video_aspect(video.aspect));`.

**What stays different**
- `Reason` of each arm and cycle function stay distinct.
- `Reset` also syncs the video filter input to empty and uses
  `reset_video_adjustments` (session override reset semantics), so leave the
  reset arm explicit or call a helper only for `mutate_video_adjustments`.
- `ApplyCustomFilters` validates/sanitizes and syncs the input; keep it
  separate.

**Conservative net lines saved**
~28–35 lines.

**Risk and reason**
Low. Same call order (`mutate` then `backend.set_video_adjustments`) and same
sanitization path; no state fields or backend semantics change.

**Smallest no-visible-change step + tests**
1. Add the helper and convert one arm (`CycleAspect`), then the other seven
   cycle/toggle arms.
2. Run existing player video tests (`state/player_ui_state/tests/video.rs`,
   `player_shell` tests, any `app_events/tests.rs` video command tests) and a
   backend-spy test if available.

---

## 7. No-VPN policy and unprotected-registry checks are repeated across downloads, playback, rendering, and test hooks

**Files / line ranges**
- Pure policy duplicate:
  `app_downloads/policy.rs:9-15` (`must_stop_unprotected`), `17-23`
  (`must_stop_share_start`), `25-29` (`torrent_vpn_policy` wrapper).
  Existing central policy: `services/profile/settings_service/policy.rs:14-24`
  (`torrent_vpn_policy`); `VpnProtection` is re-exported at
  `services/profile/settings_service/mod.rs:16`.
- Inline playback check: `app_playback/serve.rs:351-352`
  (`matches!(&serving.vpn_protection, Some(Unprotected)) && !allow_torrents_without_vpn`)
  duplicates `must_stop_unprotected`; `458-461` re-checks the same predicate.
- `matches!(protection, Some(VpnProtection::Unprotected))` repeated at
  `app_downloads/actions.rs:296-297`, `app_downloads/seeding.rs:161-163`,
  `app_downloads/share.rs:223-224`, `app_playback/serve.rs:351,458-460`,
  `app.rs:262-265`, `app_render/page_shell.rs:132-135, 201-204`.
- Unprotected registry insert/remove repeated at
  `app_downloads/actions.rs:303,314-318`, `app_downloads/seeding.rs:169,185-190`,
  `app_downloads/share.rs:230,241-245`, `app_downloads/policy.rs:50-51,74,95,119`,
  `app_downloads/poll.rs:288,349,356,371,395,400,420,454`.
- Test hooks encode the same registry mutations 4 times:
  `app_downloads/test_support.rs:26-30, 42-46, 53-58, 70-74, 100-102`.
- Existing `app_downloads/policy.rs:129-158` unit tests cover the two pure
  predicates.

**Existing shared piece / proposed typed helper**
- Move/export the pure policy functions into
  `services/profile/settings_service/policy.rs`:
  ```rust
  pub(crate) const fn is_unprotected(protection: Option<&VpnProtection>) -> bool;
  pub(crate) const fn must_stop_unprotected(
      protection: Option<&VpnProtection>, allow_torrents_without_vpn: bool) -> bool;
  pub(crate) const fn must_stop_share_start(
      protection: Option<&VpnProtection>, allow_torrents_without_vpn: bool) -> bool;
  ```
  Keep `torrent_vpn_policy` in the same module. Replace the inline check in
  `app_playback/serve.rs` with `must_stop_unprotected(...)` and all
  `matches!(..., Some(Unprotected))` with `is_unprotected(...)`. The view
  helper `VistoraView::torrent_vpn_policy` can remain as a thin delegate.
- Add two typed registry methods on `DownloadsState`
  (`state/downloads_state.rs`, near `remove_entry`/`remove_share` at
  `144-148` and `126-130`):
  ```rust
  pub(crate) fn set_entry_unprotected(&mut self, id: &str, unprotected: bool);
  pub(crate) fn set_share_unprotected(&mut self, id: &str, unprotected: bool);
  ```
  Use them in the production insert/remove sites and in
  `app_downloads/test_support.rs`, so tests call the same registry invariant as
  production.

**What stays different**
- Manual vs automatic intent mapping stays `torrent_vpn_policy` (manual opt-in
  allows no VPN; automatic always requires VPN).
- Share start is intentionally stricter than active/seed start:
  `must_stop_share_start` requires `Protected`, not merely "not Unprotected";
  do not merge the two predicates.
- Playback stop path differs from download/seed/share stop paths: playback
  closes/replaces the served session and records error status; downloads set
  per-entry Failed/Completed status and persist. Keep those effects in their
  existing functions.
- `app.rs:259-277` `no_vpn_indicator_visible` also includes the
  settings-allowed + diagnostics-disconnected branch; do not reduce it to only
  `has_active_unprotected_torrents`.

**Conservative net lines saved**
~25–35 lines across policy checks + registry/test hooks.

**Risk and reason**
Low. Pure predicate extraction and one-line registry methods; no change to
security policy, VPN policy selection, or cleanup ordering. Existing no-VPN
integration tests (`app_events/no_vpn.rs`, including
`turning_off_from_settings_row_stops_unprotected_work_and_clears_indicators`,
`playback_play_without_vpn_requires_confirm_then_retries_manually`) and
`app_downloads/policy.rs` unit tests directly cover the behavior.

**Smallest no-visible-change step + tests**
1. Add `is_unprotected`/`must_stop_unprotected`/`must_stop_share_start` to
   `settings_service::policy`, re-export them, replace
   `app_playback/serve.rs:351-352` first, then the `matches!` sites.
2. Move the existing `app_downloads/policy.rs` tests to the service (or keep
   testing the re-export) and add tests for `is_unprotected`.
3. Add the two `DownloadsState` methods and update `test_support.rs`; run
   `app_events/no_vpn.rs`, `app_downloads/tests.rs` VPN opt-out/share tests, and
   `app_playback/tests.rs`.

---

## 8. `app_render` repeats history-page input construction and player video-surface/n-oVPN derivation

**Files / line ranges**
- `app_render/page_views.rs:211-234` (`render_continue_watching_page`) and
  `236-258` (`render_history_page`): `HistoryRenderInputs` constructed twice
  identically except `continue_only` and `pool`/`pool: &[]` (+ `enrichment_refs`
  only for continue).
- `app_render/page_shell.rs:92-166` (`render_player_page`) and `168-209`
  (`render_mini_strip`): identical 11-line `uses_native_underlay` /
  `native_video_visible` / `video_slot` block (`98-107` and `174-183`);
  `backdrop` uses `native_video_visible && self.player_ctl.ui.can_embed` in
  player vs `native_video_visible` in mini; `no_vpn` predicate
  `matches!(self.player_ctl.served_vpn_protection, Some(VpnProtection::Unprotected))`
  repeated at `132-135` and `201-204`.
- `app.rs:259-266` also repeats the served playback unprotected predicate as
  part of `has_active_unprotected_torrents`.

**Existing shared piece / proposed typed helper**
- Add a private helper in `app_render/page_views.rs`:
  ```rust
  fn render_history_with(&self, pool: &[&MediaRef], continue_only: bool,
      handlers: &PageHandlers, watchlisted: &dyn Fn(&str) -> bool, cx: &mut App)
      -> gpui_kit::AnyElement
  ```
  `render_continue_watching_page` computes `pool` and calls with `true`;
  `render_history_page` calls with `false` and `&[]`.
- Add a small helper on `VistoraView` (or `PlayerShellState`) such as
  `fn served_playback_unprotected(&self) -> bool` / `fn player_video_surface(&self, window, cx) -> (AnyElement, bool)`
  in `app_render/page_shell.rs` (returns the video slot and whether the native
  surface is visible). Keep the backdrop condition difference explicit by
  passing `self.player_ctl.ui.can_embed` at the player call site.

**What stays different**
- Continue-watching passes an enrichment pool; history passes empty pool. Only
  continue-watching has a non-empty pool; preserve.
- Player page backdrop requires `can_embed`; mini strip does not (mini uses
  native underlay unconditionally once visible). Preserve exact condition.
- `no_vpn` in player chrome is only "served session is Unprotected", not the
  broader header indicator (which includes active downloads/shares and
  diagnostics). Do not substitute `no_vpn_indicator_visible()`.

**Conservative net lines saved**
~25–35 lines.

**Risk and reason**
Low. Pure rendering input construction; no state or layout change. Existing
player/mini UI tests and page render tests should be extended or rerun.

**Smallest no-visible-change step + tests**
1. Extract `render_history_with` and convert both pages.
2. Extract `served_playback_unprotected` and use it in `page_shell.rs` +
   `app.rs`; extract video-slot helper and convert both render functions.
3. Run `pages/player` / `app_events/tests.rs` / `app_render` UI snapshot tests
   covering player, mini-player, history and continue-watching pages.

---

## 9. Percent decoding is copied verbatim in stream URL handling and bookmark source keys

**Files / line ranges**
- `services/playback/stream_format_service.rs:246-271`
  (`percent_decode_path` + `hex_value`).
- `services/playback/bookmarks.rs:592-617` (`percent_decode` + `hex_value`).

**Repeated evidence**
- The two functions have identical logic and identical `const fn hex_value`
  (`b'0'..=b'9'`, `b'a'..=b'f'`, `b'A'..=b'F'`, `None`), both returning
  `String::from_utf8(out).ok()`. Only local variable names (`out` vs `output`)
  differ.

**Existing shared piece / proposed typed helper**
- Add one small private helper module, e.g.
  `services/playback/percent_codec.rs` (`mod percent_codec;` in
  `services/playback/mod.rs`), with
  `pub(super) fn percent_decode(input: &str) -> Option<String>` and
  `const fn hex_value`, and call it from both services. Alternatively expose
  `percent_decode` from `stream_format_service` and import from `bookmarks`,
  but keeping it in a neutral sibling avoids making bookmark domain code depend
  on stream formatting.

**What stays different**
- `stream_format_service::local_path_from_file_url` still handles `file://`,
  `localhost`, leading slash, and `mpv_source_path`; bookmark code still
  applies its own source-key normalization and `stream_scheme` checks.
- Invalid `%` sequences and invalid UTF-8 still return `None`; decoding
  semantics must not change.

**Conservative net lines saved**
~20–24 lines.

**Risk and reason**
Low. Exact algorithm move; existing URL tests
(`services/playback/stream_format_service/tests.rs`) and bookmark tests cover
the behavior. Run both suites plus a malformed-escape test.

**Smallest no-visible-change step + tests**
1. Move the functions to a new `percent_codec.rs`, update both call sites.
2. Run `services/playback/stream_format_service/tests.rs`,
   `services/playback/bookmarks.rs` tests, and add a test for `"%2"`, `"%ZZ"`,
   valid `"%2f"`.

---

## 10. `settings_service::store::load_from` duplicates `services::store::load_json_from`

**Files / line ranges**
- `services/profile/settings_service/store.rs:101-116` (`load_from`).
- `services/store.rs:33-54` (`load_json_from`).
- Existing tests: `services/profile/settings_service/store/tests.rs:252-305`
  (`load_from_quarantines_garbage_file_once_and_returns_default`,
  `load_from_quarantines_non_object_json`,
  `load_from_missing_file_does_not_quarantine_anything`) and `services/store.rs`
  tests `173-219`.

**Repeated evidence**
- Both handle `fs::read_to_string`:
  - parse JSON; invalid/non-object -> `quarantine_corrupt(path)` and default/None
  - `InvalidData` read error -> `quarantine_corrupt(path)` and default/None
  - other read errors -> default/None without quarantine
- `load_from` repeats all four branches with `from_json_value` / `UserSettings::default()`.

**Existing shared piece / proposed typed helper**
- Replace `load_from` body with delegation:
  ```rust
  fn load_from(path: &Path) -> UserSettings {
      load_json_from(path, |value| value.is_object().then(|| from_json_value(value)))
          .unwrap_or_default()
  }
  ```
  (`load_json_from` already returns `Option<T>` after quarantine.)

**What stays different**
- `load` (`93-99`) still performs `validate_profile_containment` before calling
  `load_from`; keep that security check outside the JSON helper.
- Missing file remains no-quarantine default; non-object or parse failure still
  quarantines exactly once; valid object with partial fields still goes through
  `from_json_value` without quarantine. Preserve all of these.

**Conservative net lines saved**
~10–13 lines.

**Risk and reason**
Low. Identical branch semantics; existing tests pin quarantine and missing-file
behavior. Watch the subtle `Ok(_) | Err(_)` non-object/parse path: the decode
closure returning `None` reproduces quarantine.

**Smallest no-visible-change step + tests**
1. Replace `load_from` with the delegate.
2. Run `services/profile/settings_service/store/tests.rs` (all 16 tests,
   especially the three quarantine/missing-file ones) and `services/store.rs`
   tests.

---

## 11. `state/player_ui_state` re-implements player preference sanitizers/constants from `services`

**Files / line ranges**
- `state/player_ui_state/audio.rs:91-99` (`sanitize_device_text`) duplicates
  `services/playback/player_preferences.rs:1044-1052` (`sanitize_text`), exact
  body (`filter(!is_control).take(max_chars).trim().to_string()`).
- `state/player_ui_state/media.rs:107-113` (`next_subtitle_offset`) duplicates
  the snap/round/clamp logic of
  `services/profile/settings_service/sanitize.rs:71-78`
  (`sanitize_subtitle_delay_secs`); `format_subtitle_offset` at `125-131` calls
  it. Both use 0.1s steps and ±10s clamp.
- `state/player_ui_state/transport.rs:4-5` hardcodes native speed bounds
  `0.25..16.0` that are repeated in
  `services/profile/settings_service/sanitize.rs:4-9`
  (`sanitize_playback_speed` clamp `0.25..16.0`); `clamp_speed` in
  `media.rs:263-272` also clamps with those constants.
- Related helper: `state/player_ui_state/audio.rs:263-282`
  (`sanitize_audio_delay`/`next_audio_delay`) uses the same shape but a
  different step (0.05s, units = 20) and is intentionally distinct.

**Existing shared piece / proposed typed helper**
- Make `player_preferences::sanitize_text` `pub(crate)` and import/use it from
  `state/player_ui_state/audio.rs`; remove `sanitize_device_text`.
- Move the subtitle-offset quantization into
  `settings_service::sanitize_subtitle_delay_secs` or a named helper
  `snap_subtitle_offset(base, delta)`; have `next_subtitle_offset` delegate
  using the same finite-base/finite-step rules, and keep
  `sanitize_subtitle_delay_secs` as the single-value wrapper. (For strict
  behavior, preserve `next_subtitle_offset`'s treatment of non-finite
  `current`/`delta` as 0.0 rather than passing `NaN` through `sanitize`.)
- Define `PLAYBACK_SPEED_MIN`/`PLAYBACK_SPEED_MAX` once in
  `services/playback/player_preferences.rs` (or `settings_service::sanitize`)
  and use them in `sanitize_playback_speed`, `transport.rs`, and
  `media.rs::clamp_speed`. Keep `WEBVIEW_SPEED_MIN/MAX` separate because
  WebView max is 4.0.

**What stays different**
- Audio delay uses 0.05s steps and 2-decimal formatting; subtitle delay uses
  0.1s steps and 1-decimal formatting; do not merge their formatting.
- Native speed range `0.25..16.0` vs WebView `0.25..4.0` stay distinct.
- `player_preferences::sanitize_text` also sanitizes filter/preset names with
  different max lengths; only the common `sanitize_text(value, max_chars)`
  helper is shared.

**Conservative net lines saved**
~15–20 lines.

**Risk and reason**
Low. Pure functions/constants; exact numeric behavior must be pinned by tests.
Existing tests: `state/player_ui_state/tests/media.rs` (subtitle offset/style),
`state/player_ui_state/tests/audio.rs` (audio delay/device labels),
`state/player_ui_state/tests/controls.rs` (speed label/clamp), and
`services/profile/settings_service/sanitize.rs` tests (speed/volume/subtitle
delay sanitize).

**Smallest no-visible-change step + tests**
1. Export `player_preferences::sanitize_text` and replace
   `sanitize_device_text`; run audio state tests.
2. Extract subtitle offset snap into `sanitize_subtitle_delay_secs` or shared
   helper, preserving `next_subtitle_offset` non-finite behavior; run both test
   suites.
3. Export speed bounds and use in `sanitize_playback_speed` + transport;
   run control/sanitize tests.

---

## 12. Persistence errors/orchestration repeat prefix mapping, guard+context, and duplicate settings-save wrappers

**Files / line ranges**
- `app_persistence.rs:125-149` (`report_persistence_error`) repeats five
  `self.set_status_error(format!("Couldn’t ...: {message}"), cx)` branches by
  `PersistErrorReport` variant.
- `app_persistence.rs:244-249` (`persist_hash_duplicates_setting`) and
  `386-391` (`persist_bookmarks`) are identical `writes_blocked -> return;
  save_player_settings_quiet(cx)` wrappers; `save_player_settings_quiet`
  (`342-355`) already re-checks `writes_blocked`.
- `app_persistence.rs:453-468` (`persist_settings_quiet`) duplicates the
  `writes_blocked` + `profile_ctx().cloned()` + `schedule_state_write` shape
  from `save_player_settings_quiet` (`342-355`), differing only in
  `normalized()` and `SettingsForm` report.
- `app_persistence/recents.rs:13-27`, `31-45`, `49-63` and
  `app_downloads.rs:91-96`, `700-714` repeat `writes_blocked` then
  `profile_ctx().cloned()` before scheduling.
- Existing enum: `persistence/payload.rs:37-45` (`PersistErrorReport`); existing
  tests `app_persistence/tests.rs`.

**Existing shared piece / proposed typed helper**
- Add `PersistErrorReport::user_prefix(self) -> Option<&'static str>` in
  `persistence/payload.rs` with exact existing strings (including the existing
  curly/straight apostrophe differences):
  `Watchlist => "Couldn’t update watchlist"`, `Rating => "Couldn’t update your rating"`,
  `SettingsForm => "Couldn’t save settings"`, `Downloads => "Couldn't save downloads"`,
  `Flush => "Couldn’t save pending changes"`, `Silent => None`. Then
  `report_persistence_error` becomes one `if let Some(prefix) = report.user_prefix()`
  branch with the same `format!("{prefix}: {message}")`.
- Add a VistoraView helper:
  ```rust
  fn writable_profile_ctx(&self) -> Option<ProfileContext> {
      (!self.profiles_ctl.writes_blocked())
          .then(|| self.profile_ctx().cloned())
          .flatten()
  }
  ```
  and use it where both checks are consecutive (recents, `persist_downloads`,
  `save_player_settings_quiet`, `persist_settings_quiet`, `record_history_play`,
  `record_viewing_resume`, etc.), preserving callers that intentionally mutate
  before checking.
- Factor a private `schedule_settings_snapshot(&mut self, cx, settings: UserSettings, report: PersistErrorReport)`
  shared by `save_player_settings_quiet` and `persist_settings_quiet`; the latter
  still normalizes and writes back before scheduling.
- `persist_hash_duplicates_setting` / `persist_bookmarks` can call
  `save_player_settings_quiet` directly at their current one call site each
  (`app_loading/library.rs:126`, `app_player/commands/bookmarks.rs:80,120`) or
  keep one semantic method; avoid changing when mutation happens.

**What stays different**
- `PersistErrorReport::Silent` never shows a toast.
- `Flush` is produced for silent write failures on flush; `Downloads` uses
  straight apostrophe, others curly; preserve exact text so UI tests/snapshots
  do not change.
- `Input` vs `Toast` notices and which methods guard before mutation
  (`persist_player_audio_effects` mutates UI prefs before guard) must not be
  normalized into one behavior.
- `persist_settings_quiet` normalizes and assigns settings; quiet player
  settings saves do not; preserve.

**Conservative net lines saved**
~20–30 lines.

**Risk and reason**
Low. No persistence format, queue, or ordering changes; only pure mapping and
identical guard/context duplication removed. Run
`app_persistence/tests.rs`, `app_downloads/tests.rs` quit/profile-switch tests,
and no-VPN settings persistence tests.

**Smallest no-visible-change step + tests**
1. Add `PersistErrorReport::user_prefix` and simplify
   `report_persistence_error`; run persistence tests.
2. Add `writable_profile_ctx` and convert `recents.rs` first.
3. Factor settings scheduling helper, leave `Input`/`Toast` flows untouched.

---

## 13. Player HTML and subtitle temp-path generation duplicate the same counter + timestamp + temp-dir join

**Files / line ranges**
- `services/playback/player_html.rs:10-18` (`PLAYER_HTML_COUNTER`,
  `player_html_path`).
- `services/playback/player_subtitle.rs:11-19` (`PLAYER_SUBTITLE_COUNTER`,
  `player_subtitle_path`).
- Existing shared temp helpers: `services/playback/player_temp.rs:3-37`
  (`write_new_private_file`, `is_managed_temp_path`,
  `cleanup_managed_temp_file`).

**Repeated evidence**
- Identical logic:
  ```rust
  let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
  let nanos = SystemTime::now()
      .duration_since(UNIX_EPOCH)
      .map_or(0, |duration| duration.as_nanos());
  std::env::temp_dir().join(make_name(std::process::id(), nanos, seq))
  ```
  Only the static counter and `playr::backend::temp_names::{player_html_name,
  player_subtitle_name}` differ.

**Existing shared piece / proposed typed helper**
- Add to `services/playback/player_temp.rs`:
  ```rust
  pub(crate) fn unique_temp_path(
      counter: &AtomicUsize,
      make_name: impl FnOnce(u32, u128, usize) -> String,
  ) -> PathBuf
  ```
  (or `next_name_parts(counter) -> (u128, usize)`). Both modules call it with
  their existing counters and name functions. Keep `write_*` / `cleanup_*`
  wrappers and their distinct failure messages unchanged.

**What stays different**
- Naming functions and suffix formats stay owned by `playr::backend::temp_names`.
- Cleanup still refuses paths not directly in `std::env::temp_dir()` and keeps
  existing private-file creation/cleanup logs; only generation is shared.
- `remux_service::create_remux_dir` and `collections_service::generated_collection_id`
  have similar counter+nanos shapes but different uniqueness loops/names and
  are out of this small step; do not force them into the same helper now.

**Conservative net lines saved**
~10–14 lines.

**Risk and reason**
Low. Same atomics, same timestamp fallback (`map_or(0, ...)`), same path join;
behavior unchanged. Existing `player_html/tests.rs` and
`player_subtitle/tests.rs` plus temp cleanup tests validate.

**Smallest no-visible-change step + tests**
1. Add `unique_temp_path` to `player_temp.rs`; rewrite both path functions.
2. Run `services/playback/player_html/tests.rs`,
   `services/playback/player_subtitle/tests.rs`, and player temp tests.

---

## 14. `app_player/episodes.rs` repeats three async episode-lookup spawn scaffolds with the same profile/generation discipline

**Files / line ranges**
- `app_player/episodes.rs:111-137` (`maybe_spawn_episode_nav_flag_resolve`:
  `episode_neighbors`, `this.update`, generation/coords check in
  `apply_episode_nav_flags`).
- `app_player/episodes.rs:191-226` (`navigate_episode`:
  same `episode_neighbors`, `this.update_in`, `nav_completion_media` guard).
- `app_player/episodes.rs:315-360` (`maybe_autoplay_next_episode`:
  `next_episode`, `this.update_in`, `serve_generation_is_current` +
  `autoplay_generation_consumed` + completion/media equality checks).

**Repeated evidence**
- All three repeat:
  ```rust
  let Some(ctx) = self.profile_ctx().cloned() else { return; };
  let title = media.title.clone();
  let (season, episode) = coords;
  let task = cx.spawn(async move |this, cx| {
      let bg_title = title.clone();
      let resolved = cx.background_spawn(async move {
          episode_service::neighbors_or_next(&ctx, &bg_title, season, episode)
      }).await;
      let _ = this.update...(...);
  });
  task.detach();
  ```
  First two are nearly identical (same function, same `episode_neighbors`
  call); third differs only in lookup return type and completion gate.

**Existing shared piece / proposed typed helper**
- Existing `spawn_background_task` in `app_profiles.rs:16-32` handles the
  background+`update_in` detach pattern for two of three (first uses `update`,
  so either change its caller `embedded_html.rs:325` to pass window and use
  `update_in`, or keep a tiny local helper). A local generic helper in
  `app_player/episodes.rs`:
  ```rust
  fn spawn_episode_lookup<T: Send + 'static>(
      cx: &mut Context<Self>,
      work: impl FnOnce() -> T + Send + 'static,
      apply: impl FnOnce(&mut Self, &mut Context<Self>, T) + 'static,
  )
  ```
  plus an update_in variant if needed (or use existing `spawn_background_task`
  where window is available). Keep the lookup work and completion guards in
  the callbacks.

**What stays different**
- First two resolve `episode_neighbors` for manual nav/flag fill; third
  resolves `next_episode` for automatic up-next and additionally checks
  `player_completed`, `autoplay_consumed_generation`, and current media
  identity.
- `navigate_episode` plays the selected next/prev neighbour immediately;
  flag resolve only updates UI flags; autoplay arms up-next/sleep timer.
- `profile_ctx == None` early return and generation semantics stay unchanged.

**Conservative net lines saved**
~18–25 lines.

**Risk and reason**
Medium-low. Async generation/autoplay gates are correctness-sensitive; a
generic spawn helper with explicit callbacks preserves them, but migrate one
call site at a time. Existing tests in `app_events/tests.rs` and
`app_downloads`/`app_playback` integration tests cover episode navigation and
autoplay; add unit assertions for stale generation and missing profile if not
already present.

**Smallest no-visible-change step + tests**
1. Extract local spawn helper; migrate `maybe_spawn_episode_nav_flag_resolve`
   and `navigate_episode` first (identical lookup), then autoplay.
2. Run `app_events/tests.rs`, `app_player`/`player_shell` autoplay tests, and
   any episode navigation tests under `tests/`/`app_events`.

---

## 15. Input/read/clear and single-path picker flows duplicate existing input helpers or each other

**Files / line ranges**
- Existing helpers: `app_profiles.rs:34-50` (`raw_input_value`, `input_value`,
  `clear_input`).
- Duplicated read closure: `app_persistence.rs:487-499` (`save_settings`
  defines `let read = |input, cx| input.read(cx).value().trim().to_string()`
  then clones 10 entities and calls it).
- Inline goto-time read/clear: `app_player/commands.rs:571-574` (read
  trimmed? actually `.value().to_string()`), `559-561`, `577-581`, `595-600`
  (`set_value(String::new(), window, cx)` repeated).
- Inline palette input clear: `app_events/palette.rs:33-35`.
- Duplicate file-picker async scaffold: `app_player/commands.rs:494-522`
  (`pick_player_subtitle_file`, prompt `"Load subtitle"`, updates
  `subtitle_note` + `sync_player_menu`) and
  `app_player/commands/audio_effects.rs:250-291` (`pick_player_audio_file`,
  prompt `"Load audio file"`, updates `audio_note`, validates audio path).

**Repeated evidence**
- `app_persistence.rs:487-489` closure matches
  `app_profiles.rs:38-40::input_value` exactly; 10 `.clone()` + read calls can
  use the existing helper.
- Three `clear_input`-equivalent `set_value(String::new())` call sites in
  `app_player/commands.rs` repeat the exact closure from
  `app_profiles.rs:42-50`.
- Picker flows repeat the same `prompt_for_paths(PathPromptOptions { files: true,
  directories: false, multiple: false, prompt })` → spawn → await →
  match result (`Ok(Ok(Some(paths))) => next`, `Ok(Ok(None)) | Err(_) => return`,
  `Ok(Err(error)) => update note + sync_player_menu + notify`) scaffold.

**Existing shared piece / proposed typed helper**
- Use `Self::input_value` in `app_persistence.rs::save_settings` (and
  `Self::raw_input_value` where untrimmed value is required, e.g. goto input).
- Use `Self::clear_input` for goto/palette clears where mutable context is
  available (watch no-op when entity missing).
- Add a private helper in `app_player` (e.g. in `app_player/commands.rs` or a
  small existing command module):
  ```rust
  fn pick_player_file(
      cx: &mut Context<Self>,
      prompt: &'static str,
      on_pick_error: impl Fn(&mut PlayerUiState, String) + 'static,
      on_pick: impl FnOnce(&mut VistoraView, &Path, &mut Context<VistoraView>) + 'static,
  )
  ```
  or keep two thin wrappers around a shared `spawn_single_path_pick(cx, prompt,
  note_setter, on_pick)`; `on_pick_error` produces the existing distinct
  `"Couldn’t open the subtitle picker: …"` vs
  `"Couldn’t open the audio file picker: …"` messages.

**What stays different**
- Subtitle picker calls `load_subtitle_path` (which handles sidecar
  validation/temp subtitle state); audio picker validates with
  `player_audio::validate_external_audio_path`, clears `audio_note` on success,
  logs rejected path, and sets `"Couldn’t load audio: …."`.
- `input_value` trims; `raw_input_value` does not. Do not replace raw reads
  where whitespace is meaningful (goto-time/user input) with trimming helper.
- Focus/menu sync and error note owners differ (`subtitle_note` vs `audio_note`);
  preserve each callback's side effects.

**Conservative net lines saved**
~15–25 lines (input helper reuse ~8–12 + picker scaffold ~10–15).

**Risk and reason**
Low for input helpers; low-medium for picker helper because of GPUI context
lifetimes and exact note strings. Existing `app_events/tests.rs` /
`app_player` tests cover subtitle/audio pickers and settings save; run them
after each sub-step.

**Smallest no-visible-change step + tests**
1. Replace the `read` closure in `app_persistence.rs::save_settings` with
   `Self::input_value` (same trim semantics) and run settings tests.
2. Replace the three goto input clears with `Self::clear_input`; run player
   command tests.
3. Extract picker scaffold, migrate subtitle picker first, then audio; run
   `app_events/tests.rs`/`pages/player` picker tests and audio validation tests.

---

## Checked but not proposed

- `player_shell` generation `is_current` helpers (`serve_generation_is_current`,
  `subtitle_search_is_current`, `embedded_session_is_current`,
  `feedback_should_clear`) are already tiny pure predicates; a generation
  newtype would touch many public fields/tests for little line savings.
- `state/ui_copy` labels and service error strings are mostly distinct copy;
  do not merge `format_clock` (unpadded minute, f64) with
  `history_service::format_position` (padded minute, option u64) — their
  contexts/tests require different formatting.
- `state/player_ui_state/info.rs::format_file_size` vs
  `services/profile/storage_service.rs::format_bytes` intentionally differ
  (`KB` adaptive precision vs `KiB` fixed tenths); do not merge.
- `pages/player` mostly dispatches `PlayerCommand` through `PlayerHandler` and
  does not duplicate `app_player` command handlers; no command-handling copy
  worth extracting was found there. `pages/player_episodes.rs` has its own
  sheet load generation loop, but it is a distinct feature/view lifecycle, not
  a duplicate of `app_player/episodes.rs` navigation lookups.
- `app_profiles.rs::spawn_background_task`, `app_downloads/ops.rs` completion
  spawn helpers, `persistence` queue/flush, settings_service persistence and
  the existing no-VPN dialog helper are already the shared pieces; findings
  above extend reuse rather than replace them.
