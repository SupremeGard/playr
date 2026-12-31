# Stage 2 item 3: settings handler reuse and seeding policy cycle

## Summary

- Base commit: `72f2a9d` (`test(vistora): share library and download fixtures`).
- Date: 2026-12-31.
- Scope: Stage 2 item `#3` from `docs/maintainability/evidence/reusability-stage0/state-tasks.md` section 3 and `temp/files/VISTORA_full_fix_plan.md` Stage 2. Reuse the existing settings handler for three save-toggle handlers, add a shortcut action handler helper, and share the seeding-policy cycle between the settings transfer handler and downloads cycle action. No visible behavior, copy, focus, notify-timing, or no-VPN changes. No commit or push.
- Concurrent unrelated working-tree edits were present in other files during commands; this task changed only the source files below plus this evidence file.

## Changed files

| File | Added | Removed | Net | Change |
| --- | ---: | ---: | ---: | --- |
| `crates/vistora/src/app_handlers/settings.rs` | 47 | 94 | -47 | Reuse `settings_handler` for hash-duplicates, quality-cap, and torrent-discovery save toggles; add `shortcut_action_handler` and use it for rebind/unbind/reset; call `settings_service::next_seeding_policy`; drop local cycle copy and unused `SeedingPolicy` import. |
| `crates/vistora/src/app_downloads/seeding.rs` | 2 | 6 | -4 | `cycle_seeding_policy` calls shared `settings_service::next_seeding_policy` instead of an inline three-state match. |
| `crates/vistora/src/services/profile/settings_service/policy.rs` | 21 | 2 | +19 | Add `next_seeding_policy` next to `torrent_vpn_policy`, update module doc, add `seeding_policy_cycles_ask_seed_stop` unit test. |
| `crates/vistora/src/services/profile/settings_service/mod.rs` | 1 | 2 | -1 | Re-export `next_seeding_policy`; remove the now-unused `SeedingPolicy` re-export (only `app_handlers/settings.rs` imported it). |
| `docs/maintainability/evidence/reusability/stage2-settings-handlers.md` | new | - | - | This evidence file. |

Source diff: 4 files, +71 / -104 (net -33 lines). Including this evidence file, 5 files.

## Behavior notes

- `on_toggle_hash_setting`, `on_cycle_quality`, and `on_toggle_torrent_discovery` now use `settings_handler(entity, ...)`. That helper keeps the same order: `writes_blocked()` early return, mutation, `cx.notify()`.
- `on_cycle_quality` retains the exact `None -> Some(720) -> Some(1080) -> Some(2160) -> None` cap cycle, including `_ => None`. It is not merged with the catalog filter `next_quality_floor` cycle (`None -> 720 -> 1080 -> None`).
- `on_toggle_torrent_discovery` retains the exact `Public <-> Local` mapping.
- `shortcut_action_handler` keeps the same sequence: `writes_blocked()` early return, callback, `cx.notify()`. Rebind still calls `begin_shortcut_capture(action)` then `view.focus.focus(window, cx)`; unbind and reset do not focus root.
- `next_seeding_policy` is unchanged (`Ask -> Seed -> Stop -> Ask`) and is now called by both `build_transfer_settings_handlers` and `VistoraView::cycle_seeding_policy`. `apply_seeding_policy`, `persist_settings_quiet`, and notify ordering in `cycle_seeding_policy` are untouched.
- All `writes_blocked()` checks, exact copy strings, focus behavior, notify timing, and no-VPN/security behavior are unchanged.

## Commands and results

All commands ran from `/home/playground/Projects/playr`.

| Command | Result |
| --- | --- |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked -- settings_service::policy` | exit 0; 3 passed, 0 failed, 0 ignored, 0 measured, 1981 filtered out (includes `seeding_policy_cycles_ask_seed_stop`) |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked -- seeding` | exit 0; 11 passed, 0 failed, 0 ignored, 0 measured, 1973 filtered out (includes `seeding_policy_cycles_ask_seed_stop`, `app_downloads::tests::seeding_policy_off_stops_stored_seed_off_ui`, `app_downloads::tests::seeding_policy_seed_auto_start_requires_vpn`, and downloads/settings seeding tests) |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- settings::preferences::settings_transfer_flow` | exit 0; 1 passed, 0 failed, 0 ignored, 0 measured, 105 filtered out |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- settings::shortcuts::shortcuts_accessibility_flow` | exit 0; 1 passed, 0 failed, 0 ignored, 0 measured, 105 filtered out (covers shortcut rebind/capture/unbind/reset/save and accessibility flows) |
| `cargo fmt --all -- --check` | exit 0; no output |
| `rustfmt --edition 2024 --check` on the four changed source files | exit 0; no output |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings |
| `git diff --check` on the four changed source files | exit 0; no output |

Test filtered counts differed between invocations because unrelated tests were being edited concurrently in the shared working tree; the scoped tests themselves all passed.

## UNTESTED

- Full `vistora` library test suite, full `vistora_e2e` suite, `vistora_player_fallback`, `vistora_embedded_open`, `native-player` feature variants, and non-Linux targets were not run for this focused refactor.
- No dedicated UI test clicks the settings hash-duplicates, quality-cap, or torrent-discovery rows. Those closures now route through the existing `settings_handler`, whose guard/notify/mutation contract is covered indirectly by the settings transfer flow and existing settings-handler tests; the three callback bodies are identical to before.
- The `writes_blocked()` blocked path was verified by code inspection of the shared helper guards, not by a new blocked-profile UI test.
- No native-window screenshot was taken; no visible UI change is intended.
