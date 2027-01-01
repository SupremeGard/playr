# Stage 3d verification (2026-12-28)

## Post-Stage 3d removal (2026-12-29)

Removing player hover tooltips deleted the `ShortcutHints` and `ShortcutHintsCache`
implementation, `SettingsFormState::shortcut_hints`, the hint tests, and both ignored hint
benchmarks from the current tree. The Stage 3d hint cache no longer exists. The
measurements and test counts below are historical evidence for the cache while it
existed. The WebView `presentation_visible` sync cache and its tests remain.

Environment: Linux x86_64 (`Linux dev 7.3.10-6-omarchy`), Intel i7-9750H (6 cores,
12 threads), 62 GiB RAM; branch `chore/maintainability-pass` at `058a0b9`; rustc/cargo
1.100.1 (20ddd0171 2026-11-25), Python 3.14.10. Commands ran from the repository root.
Release profile from workspace `Cargo.toml`: `opt-level = "z"`, `lto = true`,
`codegen-units = 1`, `panic = "abort"` (Cargo ignores the panic setting for test
harnesses). Changes are uncommitted in the working tree for the controller.

Scope: `crates/vistora` rendering allocations/update frequency plus the maintainability
records. No UI/visual/message/dependency/vendor/unsafe/FFI changes. H5, H6, M1-M4, and
all other Stage 0 findings remain unfixed per `temp/START.md`; no bug or security fix was
made. No visible output changed; UI integration suites/real-window screenshots were not
run here and are left for the controller.

## Changes

- `crates/vistora/src/state/player_shortcuts.rs`: added `ShortcutHintsCache`, holding the
  last `ShortcutSettings` value and an `Rc<ShortcutHints>`. `get` returns the same `Rc`
  when the current settings compare equal and rebuilds `ShortcutHints::from_settings`
  whenever any setting value differs. Hint content and tooltip formatting are unchanged.
- `crates/vistora/src/state/settings_form_state.rs` and
  `crates/vistora/src/app_boot/controllers.rs`: `SettingsFormState` owns the cache and adds
  `shortcut_hints(&self) -> Rc<ShortcutHints>`.
- `crates/vistora/src/app_render/page_shell.rs`: player and mini-player renders call
  `self.settings_ctl.shortcut_hints()` instead of rebuilding hints on every render.
- `crates/vistora/src/pages/player.rs` (and `pages/player/tests.rs` fixtures):
  `PlayerPresentation::shortcut_hints` is `Rc<ShortcutHints>`; downstream access stays
  through `&ShortcutHints` (`Deref`/`as_ref()`), so render output is unchanged.
- `crates/vistora/src/player_backend/webview.rs`: added
  `WebViewBackend::presentation_visible: Option<bool>`, cleared by
  `reset_synced_bridge_state` (called on `open_surface` and `detach_surface`) so a newly
  created/replaced/dropped surface starts uncached. `sync_presentation_visible` returns
  before cloning/`webview.update` when the cached value already equals the requested one.
  On first call or a changed request it still runs `webview.update`, calls
  `set_visible` only when `view.visible() != visible` (same condition as before), and only
  caches `Some(visible)` after the view already has that state or `set_visible` returns
  `Ok`; a failed `set_visible` keeps the old cache so the next render retries exactly as
  before. Pure helper `should_sync_presentation_visibility(cached, requested)` is
  `cached != Some(requested)`.

## Behavior-pinning tests added

- `state::player_shortcuts::tests::shortcut_hints_cache_reuses_unchanged_settings_and_rebuilds_on_changes`
  (default and `vistora-tests` lib suites): equal `ShortcutSettings` values return the
  same `Rc` pointer and same tooltip/content; a changed binding rebuilds with the new
  hint/tooltip while the previous `Rc` snapshot stays intact; repeating changed settings
  hits the new cache; reverting settings rebuilds fresh hints.
- `state::settings_form_state::tests::apply::settings_shortcut_hints_reuse_cache_until_shortcuts_change`
  (`vistora-tests` lib suite): `SettingsFormState::shortcut_hints` returns the cached
  pointer across calls and updates after `apply_shortcut_chord` changes a binding.
- `player_backend::webview::presentation_visibility_tests::visibility_cache_skips_repeated_values_and_resets_with_surface_lifecycle`
  (default and `vistora-tests` lib suites): first call and changed values need sync,
  repeated same values skip, and `reset_synced_bridge_state`/`detach_surface` clear the
  cached visibility.
- Two ignored release microbenchmarks: `bench_shortcut_hints_from_settings` (added before
  production edits) and `bench_shortcut_hints_cache_hit`; both are `#[ignore]`d so normal
  test runs only report 3 ignored (the pre-existing ignored test plus the two benches).

## Benchmark methodology, before and after

Claim under test: on unchanged default shortcut settings, one hint lookup in the render
path drops from rebuilding all hints (tens of microseconds) to a cached `Rc` lookup
(under a microsecond) in a release microbenchmark. This is a microbenchmark of hint
derivation only, not an end-to-end GPUI frame-time measurement.

Method:

- Both benchmarks use 100,000 iterations and `std::hint::black_box` on the settings input
  and result so the call cannot be constant-folded or discarded.
- `bench_shortcut_hints_from_settings` creates `ShortcutSettings::default()` once outside
  the timer and times `ShortcutHints::from_settings(black_box(&settings))` per iteration.
  It was added and run before any production code changed.
- `bench_shortcut_hints_cache_hit` warms `ShortcutHintsCache::get` once outside the timer,
  then times `cache.get(black_box(&settings))` per iteration, including the `Rc` clone,
  `ShortcutSettings` equality comparison, and drop per lookup, matching repeated player
  and mini-player renders with unchanged settings.
- Exact per-run commands (each repeated 5 times sequentially; the shell loop only added
  `echo`/`grep`/`tee`):
  - Before raw: `cargo test -p vistora --release --locked --lib bench_shortcut_hints_from_settings -- --ignored --nocapture`
  - After raw control: same command on the final tree
  - After cached lookup: `cargo test -p vistora --release --locked --lib bench_shortcut_hints_cache_hit -- --ignored --nocapture`
- Release build times: before `Finished release profile [optimized] target(s) in 6m 44s`;
  after final tree `Finished ... in 3m 20s` (dependencies cached).
- Host load average around the runs: before loop 3.81 (1 min), after loop 3.89; final runs
  3.85 before and 3.61 after (12 threads, shared host; not isolated).
- Limiter (inferred from the code path, not profiler-sampled): before, each call runs
  `ShortcutSettings::sanitized()` (rebuild preset bindings, parse/validate/dedup 41
  actions), allocates strings/BTreeMap/Vec join; cached hits traverse `ShortcutSettings`
  equality over the 41-entry binding map plus `RefCell` borrow and `Rc` clone.
- Limits: single test-process harness, no allocation counter, no per-frame GPUI
  profiler, no miss-path benchmark; `panic = "abort"` is ignored by the test harness.

Exact before output (before production edits):

```text
$ cargo test -p vistora --release --locked --lib bench_shortcut_hints_from_settings -- --ignored --nocapture
     Running unittests src/lib.rs (target/release/build/vistora/9987990cc1629add/out/vistora-9987990cc1629add)
running 1 test
bench_shortcut_hints_from_settings iterations=100000 elapsed_ns=4805592125 ns_per_iter=48055
test state::player_shortcuts::tests::bench_shortcut_hints_from_settings ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1634 filtered out; finished in 4.81s

# 5 run loop, exact timing lines:
=== before run 1 ===
bench_shortcut_hints_from_settings iterations=100000 elapsed_ns=4621692576 ns_per_iter=46216
=== before run 2 ===
bench_shortcut_hints_from_settings iterations=100000 elapsed_ns=4713896829 ns_per_iter=47138
=== before run 3 ===
bench_shortcut_hints_from_settings iterations=100000 elapsed_ns=4845873321 ns_per_iter=48458
=== before run 4 ===
bench_shortcut_hints_from_settings iterations=100000 elapsed_ns=4811349768 ns_per_iter=48113
=== before run 5 ===
bench_shortcut_hints_from_settings iterations=100000 elapsed_ns=4827823165 ns_per_iter=48278
```

Exact after output on the final tree:

```text
$ cargo test -p vistora --release --locked --lib bench_shortcut_hints_cache_hit -- --ignored --nocapture
    Finished `release` profile [optimized] target(s) in 3m 20s
     Running unittests src/lib.rs (target/release/build/vistora/9987990cc1629add/out/vistora-9987990cc1629add)
running 1 test
bench_shortcut_hints_cache_hit iterations=100000 elapsed_ns=69545603 ns_per_iter=695
test state::player_shortcuts::tests::bench_shortcut_hints_cache_hit ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1637 filtered out; finished in 0.07s

# 5 run loop alternating raw control and cache, exact timing lines:
=== final round 1 raw ===
bench_shortcut_hints_from_settings iterations=100000 elapsed_ns=4774540905 ns_per_iter=47745
=== final round 1 cache ===
bench_shortcut_hints_cache_hit iterations=100000 elapsed_ns=78378136 ns_per_iter=783
=== final round 2 raw ===
bench_shortcut_hints_from_settings iterations=100000 elapsed_ns=5065895175 ns_per_iter=50658
=== final round 2 cache ===
bench_shortcut_hints_cache_hit iterations=100000 elapsed_ns=66740140 ns_per_iter=667
=== final round 3 raw ===
bench_shortcut_hints_from_settings iterations=100000 elapsed_ns=4958877156 ns_per_iter=49588
=== final round 3 cache ===
bench_shortcut_hints_cache_hit iterations=100000 elapsed_ns=107241667 ns_per_iter=1072
=== final round 4 raw ===
bench_shortcut_hints_from_settings iterations=100000 elapsed_ns=4814288100 ns_per_iter=48142
=== final round 4 cache ===
bench_shortcut_hints_cache_hit iterations=100000 elapsed_ns=93820735 ns_per_iter=938
=== final round 5 raw ===
bench_shortcut_hints_from_settings iterations=100000 elapsed_ns=4950767513 ns_per_iter=49507
=== final round 5 cache ===
bench_shortcut_hints_cache_hit iterations=100000 elapsed_ns=95129112 ns_per_iter=951
```

Summary (5 runs per side, ns per lookup):

| Measurement | Median | Range | Notes |
| --- | --- | --- | --- |
| Before raw `from_settings` | 48113 | 46216-48458 | median of 5; 4.8113 s per 100k |
| After raw control `from_settings` | 49507 | 47745-50658 | unchanged path; +2.9% median drift |
| After cached `ShortcutHintsCache::get` | 938 | 667-1072 | median of 5; 0.0938 s per 100k |

Verdict: faster. Cached lookups are 51.3x faster than the before median (52.8x against
the after raw control); the gap (~47.2 µs saved per lookup at medians) is far larger than
run-to-run spread (~2-5% for raw, 667-1072 ns for cache). All 100,000 iterations
completed and test results passed; the after raw control confirms the unchanged build
path still performs the same work.

## Verification checks (final tree)

| Command | Result | Evidence |
| --- | --- | --- |
| `cargo fmt --all -- --check` | PASS | exit 0, no output |
| `cargo clippy -p vistora --all-targets --locked -- -D warnings` | PASS | `Finished dev profile ... in 8.95s` |
| `cargo clippy -p vistora --features vistora-tests --all-targets --locked -- -D warnings` | PASS | `Finished dev profile ... in 10.46s` |
| `INSTA_UPDATE=no cargo test -p vistora --locked --lib` | PASS | `test result: ok. 1635 passed; 0 failed; 3 ignored; ... finished in 13.29s` |
| `INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked` | PASS | run 1: `FAILED. 1856 passed; 1 failed; 3 ignored` on pre-existing timing-sensitive `app_remux::stream::tests::dropping_wrapped_proxy_closes_session_listener` (unrelated untouched code); 5 isolated reruns passed 5/5; full rerun 2: `test result: ok. 1857 passed; 0 failed; 3 ignored; ... finished in 44.71s` |
| `RUSTDOCFLAGS="-D warnings" cargo doc -p vistora --no-deps --locked` | PASS | generated `target/doc/vistora/index.html` |
| `python3 scripts/check_architecture.py` | PASS | `architecture: OK`; `checked: 737 file(s), 0 violation(s)` |
| `python3 scripts/test_check_architecture.py` | PASS | `Ran 40 tests ... OK` (4.050s) |
| `python3 scripts/size-budget.py` | PASS | `size-budget: OK`; `baseline: 0 file(s), 3 function(s); measured: 837 file(s), 6009 function(s)` |
| `python3 scripts/test_size_budget.py` | PASS | `Ran 27 tests ... OK` (0.593s) |
| `git diff --check` | PASS | exit 0, no output |

Size-budget function count went 6005 -> 6009 because the cache adds 4 production
functions (`ShortcutHintsCache::new`, `ShortcutHintsCache::get`,
`SettingsFormState::shortcut_hints`, `should_sync_presentation_visibility`). No file or
function exceeds its default budget; `size-budget.toml` is unchanged.

Controller follow-up: `vistora_ui` PASS (1 passed, 177.06 s) and `vistora_player_fallback`
PASS (1 passed, 33.27 s) under Xvfb. Not run: `vistora_redesign_ui`/`vistora_embedded_open`
(untouched paths), real-window launch/screenshots (no visible behavior changed),
macOS/Windows runners, GitHub Actions. No new bug or security findings; all prior findings
remain unfixed and approval-gated.

## Skipped candidates

- `shortcut_overlay_groups` still rebuilds from `settings.sanitized()` when the shortcuts
  overlay is rendered; overlay-only rare path and outside the player/mini render path,
  left unchanged.
- `ShortcutHints::tooltip` still formats a `String` per call; changing the return
  type/call sites across player transport is broader and the dynamic labels (`Play`/
  `Pause`, mute, recording) stay exact, so it was not folded into this cache.
- `ShortcutHints::from_settings` still collects labels into a `Vec` before joining, but
  it now only runs on a cache miss/settings change; not worth extra code.
- Other M6 items (player poll notify/JSON allocations, downloads poll shell rerenders,
  per-render handler rebuilds, pointer-move notify, memo clones, render-time state
  mutation) were not touched: broad behavior/timing changes outside this safe slice and
  remain recorded as unfixed M6.
