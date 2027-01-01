# Stage 7 #13: shared No-VPN predicates and unprotected registry helpers

## Goal and scope

- Goal: share the pure No-VPN policy predicates and unprotected registry
  mutations across downloads, playback, rendering and test hooks. Preserve
  manual vs automatic VPN policy, share start strictness, playback stop and
  allow behavior, unprotected registry cleanup, and header/player indicator
  semantics.
- Base commit: `4687f67` (`refactor(vistora): share named profile path checks`).
- Date: 2026-12-31.
- In scope: `crates/vistora/src/services/profile/settings_service/{policy.rs,mod.rs}`,
  `app_downloads/policy.rs`, `app_downloads/{actions.rs,seeding.rs,share.rs,poll.rs,test_support.rs}`,
  `app_playback/serve.rs`, `state/downloads_state.rs`, `app.rs`,
  `app_render/page_shell.rs`, directly related tests, and this evidence file.
- No commit or push. `temp/` was already untracked. Out-of-scope
  `services/downloads_service/runtime/protection.rs` keeps its local
  `matches!` checks in runtime id enumeration.

## Helpers and migrated callers

`services/profile/settings_service/policy.rs` adds:

- `is_unprotected(protection: Option<&VpnProtection>) -> bool` matches only
  `Some(VpnProtection::Unprotected)`.
- `must_stop_unprotected(protection, allow_torrents_without_vpn) -> bool`
  is `!allow_torrents_without_vpn && is_unprotected(protection)`.
- `must_stop_share_start(protection, allow_torrents_without_vpn) -> bool`
  is `!allow_torrents_without_vpn && !matches!(protection, Some(Protected { .. }))`.

`settings_service/mod.rs` re-exports all three. `app_downloads/policy.rs`
removed its duplicate predicate functions and moved its predicate tests to
`settings_service::policy`.

`state/downloads_state.rs` adds:

- `set_entry_unprotected(&mut self, id: &str, unprotected: bool)`
- `set_share_unprotected(&mut self, id: &str, unprotected: bool)`

Both insert or remove only the given id. `remove_entry`, `remove_share`, and
terminal `apply_entry_status_progress` cleanup call them. All production
registry mutations now use them except the opt-out clear-all pair in
`app_downloads/policy.rs`. `app_downloads/test_support.rs` uses `is_unprotected`
and the typed setters while keeping its existing conditional insert behavior
and handle insertion order.

Predicate and registry migrations:

- `app_downloads/actions.rs`: active start uses `is_unprotected` and
  `must_stop_unprotected`; entry registry writes use `set_entry_unprotected`.
- `app_downloads/seeding.rs`: stored seed start uses `is_unprotected` and
  `must_stop_unprotected`; entry registry writes use `set_entry_unprotected`.
- `app_downloads/share.rs`: share start uses `is_unprotected` and
  `must_stop_share_start`; share registry writes use `set_share_unprotected`.
- `app_downloads/poll.rs`: cancelled, stopped, missing-entry, missing-path and
  terminal seed paths clear entries through `set_entry_unprotected`; terminal
  shares clear through `set_share_unprotected`.
- `app_playback/serve.rs`: serving outcome gate and live opt-out stop use
  `must_stop_unprotected`.
- `app.rs` and `app_render/page_shell.rs`: served unprotected checks use
  `is_unprotected`.
- `app_downloads/policy.rs`: unprotected stop paths use the typed registry
  setters. The `clear()` calls after stopping all work remain.

## Policy differences preserved

- Manual vs automatic intent mapping stays in `torrent_vpn_policy`: manual
  starts with profile opt-in map to `AllowNoVpn`; automatic starts always map
  to `Required`.
- Share start stays stricter than active and seed starts when opt-out is off:
  active and seed stops trigger only for explicit `Unprotected`, while share
  start requires `Protected` and rejects `Unprotected` and unknown (`None`).
  With opt-out on, both predicates allow the operation.
- Playback stop path closes the served session and records the existing
  `STOPPED_TORRENT_PLAYBACK_WITHOUT_VPN` failure through the same functions.
  `stop_unprotected_playback_if_needed` keeps its early return when opt-in is
  on, its pending `AllowNoVpn` serve cancellation branch, and its
  `serve_generation` increment.
- Download and seed stops keep their `Failed`/`Completed` status updates,
  persist and notify calls. Share stops keep stored-torrent cleanup, export
  dialog close, and feedback copy.
- `DownloadsState` cleanup still removes only the targeted id, keeps orphan ids,
  and cleans entries/shares on removal and terminal status as before.
- `has_active_unprotected_torrents` keeps both active id sets plus served
  unprotected playback. `no_vpn_indicator_visible` keeps the additional
  opt-in plus diagnostics-disconnected branch. Player chrome/mini-strip still
  use only the served-session protected check.

## Tests first

Added behavior-pinning tests before production edits, then ran them on base
`4687f67` with only test files changed:

- `services::profile::settings_service::policy::tests` (existing manual vs
  automatic tests): 3 passed, 0 failed, 2058 filtered, 0.00s.
- `app_downloads::policy::tests` (existing predicate test plus new full
  protection/opt-in matrix and share strictness assertion): 2 passed, 0 failed,
  2059 filtered, 0.00s.
- `state::downloads_state::tests` (5 existing plus new removal cleanup test):
  6 passed, 0 failed, 2055 filtered, 0.00s.
- `app_playback::tests::protected_served_playback_survives_opt_out` and
  `unprotected_served_playback_stops_on_opt_out_with_message`: 2 passed, 0
  failed, 2059 filtered, 0.94s.
- `app_downloads::tests::attach_test_hooks_track_only_unprotected_torrents_and_shares`:
  1 passed, 0 failed, 2060 filtered, 0.91s.
- `app_downloads::tests::h5::` new share strictness tests
  (`protected_share_start_is_allowed_without_opt_in_and_not_tracked_as_unprotected`,
  `unprotected_share_start_is_allowed_and_tracked_when_opt_out_is_on`,
  `unprotected_share_start_is_stopped_when_opt_out_is_off`): 3 passed, 0 failed,
  2058 filtered, 1.16s.

`app_downloads/policy.rs` predicate tests and the new full matrix moved to
`settings_service::policy` with the helpers. Added
`is_unprotected_matches_only_explicit_unprotected` there. The new hook test
pins the test-support registry behavior for active, seed and share attach
helpers; the new state test pins removal cleanup and orphan retention; the new
h5 tests pin share start strictness plus unprotected share success tracking.

## Changed files and net lines

Measured with `git diff --numstat` against `4687f67`:

| File | Production added | Production removed | Test added | Test removed | Net |
| --- | ---: | ---: | ---: | ---: | ---: |
| `crates/vistora/src/app.rs` | 2 | 5 | 0 | 0 | -3 |
| `crates/vistora/src/app_downloads/actions.rs` | 6 | 6 | 0 | 0 | 0 |
| `crates/vistora/src/app_downloads/policy.rs` | 4 | 21 | 0 | 33 | -50 |
| `crates/vistora/src/app_downloads/poll.rs` | 6 | 6 | 0 | 0 | 0 |
| `crates/vistora/src/app_downloads/seeding.rs` | 8 | 10 | 0 | 0 | -2 |
| `crates/vistora/src/app_downloads/share.rs` | 6 | 10 | 0 | 0 | -4 |
| `crates/vistora/src/app_downloads/test_support.rs` | 0 | 0 | 11 | 18 | -7 |
| `crates/vistora/src/app_downloads/tests.rs` | 0 | 0 | 79 | 0 | +79 |
| `crates/vistora/src/app_downloads/tests/h5.rs` | 0 | 0 | 105 | 0 | +105 |
| `crates/vistora/src/app_playback/serve.rs` | 9 | 7 | 0 | 0 | +2 |
| `crates/vistora/src/app_render/page_shell.rs` | 2 | 5 | 0 | 0 | -3 |
| `crates/vistora/src/services/profile/settings_service/mod.rs` | 4 | 1 | 0 | 0 | +3 |
| `crates/vistora/src/services/profile/settings_service/policy.rs` | 22 | 5 | 73 | 0 | +90 |
| `crates/vistora/src/state/downloads_state.rs` | 19 | 3 | 58 | 0 | +74 |
| **Total** | **88** | **79** | **326** | **51** | **+284** |

Production net is **+9 lines** (new predicates and typed registry methods
minus removed duplicate predicates, inline mutations, and comment lines).
Test-support net is **-7 lines**. Test and test-support net is **+275 lines**
(tests themselves +282). `test_support.rs` is the test-only support module
(`cfg(all(test, feature = "vistora-tests"))`). This evidence file is not
counted.

## Comment review

Deleted 4 internal doc-comment lines in `settings_service/policy.rs` above
`TorrentStartIntent`, its `Manual` and `Automatic` variants, and
`torrent_vpn_policy`. These were pre-existing `pub(crate)` docs that restated
the names and were already covered by tests; no `missing_docs` requirement
applies. Code is unchanged. The file is now 158 lines. Tests and clippy ran
before this comment-only deletion; `cargo fmt --all -- --check` and
`git diff --check` were rerun after it.

## Commands and results

All commands ran in `/home/playground/Projects/playr` at base `4687f67` plus
these changes. Logs are in `target/stage7-no-vpn-predicates-logs/`.

| Command | Result |
| --- | --- |
| `cargo test -p vistora --features vistora-tests --lib --locked -- services::profile::settings_service::policy::tests` (final) | exit 0; 6 passed, 0 failed, 0 ignored, 2056 filtered out; 0.00s |
| `cargo test -p vistora --features vistora-tests --lib --locked -- services::profile::settings_service::` | exit 0; 62 passed, 0 failed, 0 ignored, 2000 filtered out; 0.02s |
| `cargo test -p vistora --features vistora-tests --lib --locked -- app_downloads::tests::` (final) | exit 0; 45 passed, 0 failed, 0 ignored, 2017 filtered out; 9.97s |
| `cargo test -p vistora --features vistora-tests --lib --locked -- app_playback::tests::` | exit 0; 31 passed, 0 failed, 0 ignored, 2031 filtered out; 5.71s |
| `cargo test -p vistora --features vistora-tests --lib --locked -- app_events::no_vpn` | exit 0; 11 passed, 0 failed, 0 ignored, 2051 filtered out; 4.81s |
| `cargo test -p vistora --features vistora-tests --lib --locked -- state::downloads_state::tests` | exit 0; 6 passed, 0 failed, 0 ignored, 2056 filtered out; 0.01s |
| `cargo test -p vistora --features vistora-tests --lib --locked -- state::settings_form_state::tests` | exit 0; 19 passed, 0 failed, 0 ignored, 2043 filtered out; 0.01s |
| `cargo test -p vistora --features vistora-tests --lib --locked -- pages::downloads::tests` | exit 0; 16 passed, 0 failed, 0 ignored, 2046 filtered out; 0.84s |
| `cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- settings::profiles` | exit 0; 4 passed, 0 failed, 0 ignored, 102 filtered out; 8.31s |
| `cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- downloads_restore_` | exit 0; 2 passed, 0 failed, 0 ignored, 104 filtered out; 2.91s |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings; 8.60s; first run failed on `clippy::assert_is_empty` in the new h5 test (`assert!(...share_ids().is_empty())`), fixed with `assert_eq!(..., Vec::<String>::new())` |
| `cargo fmt --all -- --check` | exit 0; no output |
| `python3 scripts/size-budget.py` | `size-budget: OK`; baseline 0 files / 3 functions; measured 875 files / 6375 functions; file <= 1000 production lines, function <= 100 lines, args <= 5 |
| `python3 scripts/check_architecture.py` | `architecture: OK`; checked 769 files, 0 violations |
| `git diff --check` | exit 0; no output |

## Untested

- Full `vistora` library and e2e suites, default-feature-only builds,
  `native-player` and other feature combinations, and other workspace crates
  were not run.
- macOS and Windows were not run. No real-window launch or screenshot checks
  were run because the change is behavior-preserving with no visual change.
- `services/downloads_service/runtime/protection.rs` was left unchanged per
  scope, so its runtime enumeration still carries local `matches!` checks.
- No test covers a concurrent mutation between reading protection and
  inserting/removing an unprotected id; call ordering is unchanged from base.
