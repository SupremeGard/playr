# Stage 3f verification evidence (2026-12-28)

Scope: read-only PIN security audit for Stage 3f. No Rust code, tests, Cargo files,
dependencies, `vendor/`, `temp/`, or unsafe/FFI were modified. Only
`docs/maintainability/STATUS.md` and this file changed. All findings remain proposals and
approval-gated per `temp/START.md`.

Repository: `/home/playground/Projects/playr`, branch `chore/maintainability-pass`.

## Repository state before edits

```text
$ git status --short --branch
## chore/maintainability-pass...origin/chore/maintainability-pass [ahead 13]
?? temp/
```

## Source checks

### H4: `read_metadata`/boot fail-open

```text
$ rg -n "fn read_metadata|Metadata::default\(\)|quarantine_corrupt\(|unwrap_or_else\(\|_\| Profile::new|requires_unlock\(\)" \
  crates/vistora/src/services/profile/profile_service/store/metadata.rs \
  crates/vistora/src/state/profiles_state/boot.rs
crates/vistora/src/state/profiles_state/boot.rs:24:            .unwrap_or_else(|_| Profile::new(&slug));
crates/vistora/src/state/profiles_state/boot.rs:69:        let pin_gate = if profile_boot_error.is_none() && boot_profile.pin_status.requires_unlock()
crates/vistora/src/services/profile/profile_service/store/metadata.rs:85:        return Metadata::default();
crates/vistora/src/services/profile/profile_service/store/metadata.rs:154:pub(crate) fn read_metadata(path: &Path) -> Metadata {
crates/vistora/src/services/profile/profile_service/store/metadata.rs:159:                history::quarantine_corrupt(path);
crates/vistora/src/services/profile/profile_service/store/metadata.rs:160:                Metadata::default()
crates/vistora/src/services/profile/profile_service/store/metadata.rs:164:            history::quarantine_corrupt(path);
crates/vistora/src/services/profile/profile_service/store/metadata.rs:167:        Err(_) => Metadata::default(),
```

Direct read confirms `metadata.rs:154-169` has no `NotFound` branch: malformed/non-object
JSON (`158-161`), invalid UTF-8/`InvalidData` (`163-166`) and all other read errors (`167`)
return `Metadata::default()` with `PinCredential::None` (`pin.rs:138-141`,
`model.rs:189-197`), which maps to `PinStatus::Unprotected` (`pin.rs:160-167`), so
`boot.rs:69-83` creates no gate. `store/pin_store.rs:41-53` returns `PinVerify::Unprotected`
from the same read; `app_profiles/pin_gate.rs:76-78` treats `Correct | Unprotected` as
successful unlock. `playr/src/history/persistence.rs:16-61,45-54` moves a corrupt file aside
to `.corrupt-*.bak`, removing the original path.

### PIN hashing, length, PHC bounds, redaction, throttling

```text
$ rg -n "PIN_MIN_CHARS|PIN_MAX_CHARS|MAX_PIN_|PIN_INCORRECT_MESSAGE|struct PinThrottle|fn hash_pin|fn pin_phc_is_valid|fn verify_pin_phc|Argon2::default|impl std::fmt::Debug for PinCredential" \
  crates/vistora/src/services/profile/profile_service/pin.rs
8:pub(crate) const PIN_MIN_CHARS: usize = 4;
10:pub(crate) const PIN_MAX_CHARS: usize = 64;
15:pub(crate) const PIN_INCORRECT_MESSAGE: &str = "Incorrect PIN";
22:const MAX_PIN_M_COST: u32 = 262_144;
23:const MAX_PIN_T_COST: u32 = 20;
24:const MAX_PIN_P_COST: u32 = 16;
150:impl std::fmt::Debug for PinCredential {
203:pub(super) fn hash_pin(pin: &str) -> Result<String> {
206:    argon2::Argon2::default()
215:pub(super) fn pin_phc_is_valid(phc: &str) -> bool {
244:pub(super) fn verify_pin_phc(pin: &str, phc: &str) -> bool {
252:    argon2::Argon2::default()
```

- Redacted `Debug` at `pin.rs:148-158`: `Valid(<redacted>)`, `Corrupt(<redacted>)`.
- Argon2 dependency pinned at `crates/vistora/Cargo.toml:62` (`argon2 = "=0.6.0"`;
  documented at `docs/dependencies.md:121`).
- Dependency source checked under
  `~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/argon2-0.6.0/`:
  `src/params.rs:48,58,67` defaults `m_cost = 19 * 1024` (19456 KiB), `t_cost = 2`,
  `p_cost = 1`; `Cargo.toml` default features are `alloc`, `getrandom`,
  `password-hash` (no `zeroize`). `password-hash-0.6.1/src/lib.rs:107-110` generates the
  salt with `try_generate_salt` (`lib.rs:243-246` uses `getrandom::fill`);
  `src/lib.rs:201-216` verifies using the PHC's parsed parameters
  (`T::Params::try_from(hash)?`) and compares outputs.
- `PinThrottle` is `Instant`-based in-memory state (`pin.rs:87-132`); fresh
  `PinThrottle::new()` in boot (`state/profiles_state/boot.rs:76`). No persistence path.
- Panel operations only guard with `pin_panel_busy`:

```text
$ rg -n "Ok\(PinVerify::Correct \| PinVerify::Unprotected\)|change_pin\(|set_pin\(|remove_pin\(|begin_pin_panel_op|pin_panel_busy" \
  crates/vistora/src/app_profiles/pin_gate.rs crates/vistora/src/app_profiles/pin_panel.rs
crates/vistora/src/app_profiles/pin_gate.rs:76:            Ok(PinVerify::Correct | PinVerify::Unprotected) => {
crates/vistora/src/app_profiles/pin_panel.rs:103:        if self.profiles_ctl.pin_panel_busy {
crates/vistora/src/app_profiles/pin_panel.rs:113:        if !self.profiles_ctl.begin_pin_panel_op() {
crates/vistora/src/app_profiles/pin_panel.rs:129:                PinPanelOp::Change => profile_service::change_pin(root, slug, &current, &new_pin),
crates/vistora/src/app_profiles/pin_panel.rs:130:                PinPanelOp::Set => profile_service::set_pin(root, slug, &new_pin),
crates/vistora/src/app_profiles/pin_panel.rs:140:        if !self.profiles_ctl.begin_pin_panel_op() {
crates/vistora/src/app_profiles/pin_panel.rs:149:            move |root, slug| profile_service::remove_pin(root, slug, &current),
```

`PinThrottle` has no callers in `app_profiles` or `profile_service/store`; grep for
`PinThrottle` showed it only in `pin.rs`, `profile_service/mod.rs`, `state/profiles_state.rs`,
`boot.rs`, and tests (`state/profiles_state/tests.rs`, `app_events/tests.rs`).

### Masking / logs / zeroization

```text
$ rg -n "masked\(true\)|raw_input_value" crates/vistora/src/app_boot/inputs.rs \
  crates/vistora/src/app_profiles.rs crates/vistora/src/app_profiles/pin_gate.rs \
  crates/vistora/src/app_profiles/pin_panel.rs
crates/vistora/src/app_boot/inputs.rs:294:                .masked(true)
crates/vistora/src/app_boot/inputs.rs:299:                .masked(true)
crates/vistora/src/app_boot/inputs.rs:304:                .masked(true)
crates/vistora/src/app_boot/inputs.rs:392:        let name = Self::raw_input_value(&self.explore_ctl.filter_preset_name.clone(), cx);
crates/vistora/src/app_boot/inputs.rs:477:            cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("PIN"));
crates/vistora/src/app_profiles.rs:34:    pub(crate) fn raw_input_value(input: &Entity<InputState>, cx: &mut Context<Self>) -> String {
crates/vistora/src/app_profiles/pin_gate.rs:50:        let pin = Self::raw_input_value(&self.profiles_ctl.pin_gate_input.clone(), cx);
crates/vistora/src/app_profiles/pin_panel.rs:106:        let new_pin = Self::raw_input_value(&self.profiles_ctl.profile_pin_new.clone(), cx);
crates/vistora/src/app_profiles/pin_panel.rs:107:        let confirm = Self::raw_input_value(&self.profiles_ctl.profile_pin_confirm.clone(), cx);
crates/vistora/src/app_profiles/pin_panel.rs:119:                Self::raw_input_value(&self.profiles_ctl.profile_pin_current.clone(), cx)
crates/vistora/src/app_profiles/pin_panel.rs:143:        let current = Self::raw_input_value(&self.profiles_ctl.profile_pin_current.clone(), cx);
```

```text
$ rg -n -i "(tracing::|debug!|info!|warn!|error!|println!|eprintln!)[^\n]*\b(pin|phc|pin_phc)\b|\b(pin|phc|pin_phc)\b[^\n]*(tracing::|debug!|info!|warn!|error!|println!|eprintln!)" \
  crates/vistora/src crates/playr/src
crates/vistora/src/app_profiles/pin_gate.rs:64:                tracing::debug!("PIN gate completion ignored: view closed");
```

No project matches for `zeroize`:

```text
$ rg -n "zeroize" Cargo.toml crates/vistora/Cargo.toml crates/playr/Cargo.toml crates/vistora/src crates/playr/src
(no output; exit 1)
```

### Backup `pin_phc` handling

```text
$ rg -n "SECRET_PIN_KEY|PROFILE_SAFE_KEYS|prepare_profile_import|pin_phc|O_NOFOLLOW" \
  crates/playr/src/backup.rs crates/vistora/src/services/profile/storage_service/backup.rs \
  crates/vistora/src/app_profiles/storage.rs
80:const SECRET_PIN_KEY: &str = "pin_phc";
81:const PROFILE_SAFE_KEYS: [&str; 3] = ["display_name", "avatar", "created_at"];
118:        object.remove(SECRET_PIN_KEY);
130:            .filter(|(key, _)| PROFILE_SAFE_KEYS.contains(&key.as_str()))
157:    options.read(true).custom_flags(libc::O_NOFOLLOW);
482:fn prepare_profile_import(state_dir: &Path, sanitized: &Value) -> Result<Value> {
488:                invalid(format!("cannot parse existing {}: {error}", path.display()))
496:            if let Some(pin) = object.get(SECRET_PIN_KEY) {
497:                fields.insert(SECRET_PIN_KEY.to_string(), pin.clone());
```

VISTORA storage actions pass `ctx.state_dir()` (`app_profiles/storage.rs:283-296`) into
`storage_service::export_to`/`import_overwrite` (`storage_service/backup.rs:51-97`).
Export strips `pin_phc` from settings and profile allowlist; import under `Overwrite`
preserves the existing profile's `pin_phc` verbatim and refuses malformed/non-object existing
`profile.json` before writes (`backup.rs:449-512`).

Existing backup/PIN tests:

```text
crates/vistora/src/services/profile/storage_service/tests.rs:364 fn gui_backup_roundtrip_strips_secrets
crates/vistora/src/services/profile/storage_service/tests.rs:440 fn gui_backup_roundtrip_reports_all_section_counts_and_strips_secrets
crates/vistora/src/app_profiles/storage/tests.rs:899 fn import_reloads_all_profile_state_and_profile_metadata
crates/vistora/src/app_profiles/storage/tests.rs:924 fn import_reloads_profile_metadata_and_keeps_local_pin_status
crates/playr/src/backup.rs tests include export_strips_pin_material_from_settings_and_profile_json,
  profile_import_preserves_existing_pin_verbatim_while_updating_metadata,
  malformed_existing_profile_refuses_import_before_any_write
```

## Documentation and configuration lines checked

```text
docs/REFERENCE.md:335: Profiles: PINs lock the UI only; JSON state is not encrypted and filesystem access can bypass the lock. Throttling is in memory.
docs/vistora-architecture.md:302-318: state lock acquired at boot before settings/profile/state reads; held for view lifetime
docs/vistora-architecture.md:319-341: backup export/import sanitization and pin_phc preservation
crates/vistora/src/pages/settings/profiles.rs:17: PINs hashed with Argon2id; wrong PINs throttled with growing wait that resets on restart; filesystem access can remove PIN
crates/vistora/src/pages/settings/pin.rs:124: corrupt gate message references removing/fixing pin_phc or unlocking another profile and resetting from Settings
```

Related code inspected without new PIN bypass found: `persistence/payload.rs:45-54` (no PIN
payload variant), `settings_service/store.rs:142-179` (settings JSON omits `pin_phc`),
`services/profile/profile_service/mod.rs:7-21` (service surface), `store.rs:27-117`,
`services/dto.rs:94-149` (state root/context), `crates/playr/src/history/profile.rs:4-45`
(`PLAYR_PROFILE`), `crates/playr/src/history/paths.rs:69-87` (absolute `XDG_STATE_HOME`
only), `state/profiles_state.rs:147-284` pin/lock state helpers,
`app_profiles/actions.rs:8-70` profile actions/PIN lock guard, `app_persistence.rs:147-196`
profile switch, `app_profiles/pin_panel.rs:21-152`, `app_profiles/pin_gate.rs:18-189`,
`state/profiles_state/tests/pin.rs`, `state/profiles_state/tests/boot.rs:1-390`,
`tests/vistora_ui/pin.rs:1-133`.

## Existing PIN test coverage (unit/lib)

```text
crates/vistora/src/services/profile/profile_service/pin.rs:
  276 pin_hash_roundtrip_unlocks_and_wrong_pin_fails_without_plaintext
  311 metadata_without_pin_is_unprotected_legacy_compat
  335 corrupt_pin_block_fails_closed_for_that_profile_only
  385 absurd_phc_params_are_corrupt_and_never_attempted
  416 pin_policy_rejects_short_overlong_and_control_pins_without_echoing_them
  442 pin_backoff_is_exponential_capped_and_resets_on_success
crates/vistora/src/services/profile/profile_service/store/tests.rs:
  184 corrupt_profile_json_is_quarantined_not_overwritten
  314 change_and_remove_pin_require_the_current_pin
  352 pin_is_preserved_across_rename_and_avatar_changes
crates/vistora/src/state/profiles_state/tests/pin.rs: 6 pin gate state tests
crates/vistora/src/state/profiles_state/tests/boot.rs: boot gate/lock tests (incl. 95 corrupt status)
crates/vistora/src/app_profiles/tests.rs: 433 pin_unlock_loads_profile_state_off_thread_then_unlocks
crates/vistora/tests/vistora_ui/pin.rs: 7-101 pin_gate_flow (wrong/throttle/unlock/UI visibility)
```

Gaps covered by proposed tests in `STATUS.md`: malformed/non-object/UTF-8/permission/directory
metadata, symlinked metadata, post-boot gate deletion/corruption (`Unprotected` unlock),
boot load-error fail-closed behavior, unlock reload profile mismatch, PHC boundary values,
Debug redaction, panel throttling/restart persistence, and corrupt-gate recovery/switch.

## Commands run and results

```text
$ cargo test -p vistora --features vistora-tests --lib pin --locked
test result: ok. 61 passed; 0 failed; 0 ignored; 0 measured; 1799 filtered out; finished in 9.30s

$ cargo test -p vistora --features vistora-tests --lib profile_service --locked
test result: ok. 25 passed; 0 failed; 0 ignored; 0 measured; 1835 filtered out; finished in 8.95s

$ cargo test -p playr --lib backup --locked
test result: ok. 23 passed; 0 failed; 0 ignored; 0 measured; 640 filtered out; finished in 0.03s
```

The filtered `pin` run includes the six `profile_service::pin::tests`, `profiles_state`
pin/boot gate tests, `pin_unlock_loads_profile_state_off_thread_then_unlocks`,
`import_reloads_profile_metadata_and_keeps_local_pin_status`, and `services::system::error`
PIN message tests (some unrelated names containing `pin` also matched). The `profile_service`
run includes the full `profile_service::{model,pin,store::tests}` suite. The `playr` backup
filter includes `export_strips_pin_material_from_settings_and_profile_json`,
`profile_import_preserves_existing_pin_verbatim_while_updating_metadata`,
`malformed_existing_profile_refuses_import_before_any_write`, and quarantine tests.

Not run: VISTORA UI integration suites (`vistora_ui` etc.), real-window launch, macOS/Windows
runners, GitHub Actions, and Rust format/clippy (no Rust or Cargo files changed). `pin_gate_flow`
in `crates/vistora/tests/vistora_ui/pin.rs` was read but not executed in this audit.

## Final repository checks

```text
$ git diff --check
(passed; exit 0)

$ git status --short --branch
## chore/maintainability-pass...origin/chore/maintainability-pass [ahead 13]
 M docs/maintainability/STATUS.md
?? docs/maintainability/evidence/stage3f/
?? temp/

$ git diff --stat
 docs/maintainability/STATUS.md | 218 +++++++++++++++++++++++++++++++++++++++--
 1 file changed, 211 insertions(+), 7 deletions(-)
```

Only `docs/maintainability/STATUS.md` and
`docs/maintainability/evidence/stage3f/verification.md` are changed/added by this audit
(plus pre-existing untracked `temp/`). No commits or pushes were made.
