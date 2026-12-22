# Maintainability plan — playr / VISTORA

> Historical loop log (2026-12-19 through 2026-12-22). Each loop records
> the working tree and repository layout at the time. Old paths such as
> `src/vistora/**` and README section references (for example §8.1, §9.1,
> or §10.3) describe that historical layout, not the current tree.
> `/tmp/opencode/**` evidence paths are ephemeral session artifacts; the
> durable measurements and outcomes are summarized in this log. Current
> contributor rules live in `CONTRIBUTING.md` and the current validation
> baseline lives in `docs/VALIDATION.md`.

Goal: improve architecture, code quality, and maintainability without changing
user-facing behavior, using small verified slices delegated to subagents and
reviewed by the controller.

Current baseline (2026-12-19 working tree, before this plan):

- `cargo fmt --all -- --check` passes.
- `cargo clippy` passes with default features, `--no-default-features`, and
  `--features vistora-tests`.
- Tests pass: 508 lib + 99 CLI + doctests, 495 no-default lib tests, 1669
  VISTORA lib tests (1 ignored).
- Size budget passes: 654 files, 4,971 functions.
- Working tree already contains large uncommitted prior work (216 modified
  tracked files, 1 deleted, 138 untracked paths). No commits are made by this
  plan run; commit the green baseline in logical slices before landing these
  changes externally.

## Landing order and dependencies

All slices edit the same working tree, so writers run sequentially. After a
clean baseline commit they can land as separate small commits/PRs in this order.

| Slice | Change | Depends on | Primary files |
| --- | --- | --- | --- |
| S1 | Typed playback outcome | baseline | `src/vistora/services/playback/playback_service.rs`, `playback_service/requests.rs`, `src/vistora/app_playback/external.rs` |
| S2 | Remove dead legacy search paths and reserved helpers | baseline | `src/search.rs`, `src/torrent.rs`, `src/run/find/listing.rs`, `src/vistora/services/catalog/search_service.rs`, `src/vistora/services/playback/title_match.rs`, `src/tvmaze.rs`, `src/vistora/services/mod.rs` |
| S3 | Capture reduce-motion env at boot instead of render | baseline | `src/vistora/components/hero.rs`, `components/hero/render.rs`, `components/hero/layout.rs`, `pages/home/*`, `app_boot/*`, `app_render/page_views.rs` |
| S4 | Architecture boundary guard script + CI | S3 | `scripts/check_architecture.py`, `scripts/test_check_architecture.py`, `.github/workflows/ci.yml` |

S1, S2, and S3 are logically independent; run them one writer at a time so
`cargo` verification sees a consistent tree.

## Deliberate non-goals (decided, not forgotten)

- Keep the `src/vistora/services/mod.rs` facade aliases. They are a curated
  internal service facade; migrating 444+ call sites across ~249 files would
  add high churn and diff noise for little reader-load gain. Remove only
  test-only aliases when a slice already touches them.
- Keep public compatibility labels `Engine::X1337` and `Error::NoMagnetOnPage`.
  Removing them is a public API break with no current payoff; S2 removes only
  the internal `HitSource::Page` production path and dead private helpers.
- Do not change librqbit VPN interface binding, progressive remux architecture,
  or unfinished UI redesign pages here. Those are upstream/product items listed
  in README §10.3.
- Do not rewrite persistence, JSON, or the CLI protocol in this pass.

## S1 — Typed playback outcome

**Depends on:** baseline green tree.

**Files:**

- `[x]` `src/vistora/services/playback/playback_service.rs`
- `[x]` `src/vistora/services/playback/playback_service/requests.rs`
- `[x]` `src/vistora/app_playback/external.rs`
- `[x]` play/back tests under `src/vistora/services/playback/playback_service/tests/`
  and `src/vistora/app_playback/tests.rs` as needed

**One change:** replace the stringly-typed `PlaybackEvent::Finished { outcome:
String }` contract with a typed `PlaybackOutcome`:

- `Finished`
- `PlayerMissing(String)` for `Error::PlayerMissing`, preserving the rendered
  error text
- `Failed(String)` for every other error

Build it with one pure mapping helper next to `play()`. Match the enum in
`app_playback/external.rs`; delete `outcome == "Finished"` and
`outcome.contains("player not found")`.

**Result:** UI failure routing follows the error type, not error text; exact
status messages and history refresh behavior stay unchanged.

**Verification:**

- `[x]` Unit: mapping helper test covers `Ok(())`, `PlayerMissing`, and a
  generic `Err`; existing `app_playback` tests still assert the current user
  messages.
- `[x]` Live: no headless test exists for the external-player failure copy;
  equivalent coverage is the pure mapping test plus unchanged copy in the
  typed match arms. Full redesign UI suite ran for S3/S4 verification.
- `[x]` Perf: no hot-path change; `python3 scripts/size-budget.py` baseline
  654 files / 4,971 functions must not grow beyond +1 function/file change, and
  all three clippy configurations stay clean.

## S2 — Subtract dead legacy search paths and reserved helpers

**Depends on:** S1 (sequential tree).

**Files:**

- `[x]` `src/search.rs`, `src/search/tests.rs`
- `[x]` `src/torrent.rs`, `src/torrent/tests.rs`
- `[x]` `src/run/find/listing.rs` and its tests
- `[x]` `src/vistora/services/catalog/search_service.rs` and tests
- `[x]` `src/vistora/services/playback/title_match.rs`
- `[x]` `src/tvmaze.rs` and `src/tvmaze/tests/search_episodes.rs` / `properties.rs`
- `[x]` `src/vistora/services/mod.rs`, `src/vistora/services/library/library_service/scan/tests.rs` (remove `library_index` test alias)
- `[x]` README/architecture notes mentioning `HitSource::Page`

**One change:** remove production-dead compatibility code:

- Delete internal `HitSource::Page` variant and its match arms. `hits_json`
  keeps the CLI contract field `"page_url": null` for Magnet and Archive hits.
- Delete `torrent::fetch_page` and `torrent::extract_magnet` if `Page` was
  their only production caller, plus tests that only pinned those dead helpers.
- Keep public `Engine::X1337` and `Error::NoMagnetOnPage` in place.
- Delete reserved-unused `tvmaze::season_episode_count` and
  `tvmaze::next_for_title` and their tests. Split TVMaze cache re-exports so
  the default build has no `unused_imports` allow where possible.
- Replace the test-only `services::library_index` alias with the canonical
  module path and delete the `cfg_attr` allow.

**Result:** no internal page-scrape path, no reserved dead helpers, fewer
allow attributes; CLI JSON shape unchanged for real (magnet/archive) hits.

**Verification:**

- `[x]` Unit: `cargo test --locked --lib`; CLI JSON e2e test in
  `tests/cli/find/listing.rs` still asserts `"page_url":null`; add/adjust a
  Magnet/Archive JSON assertion if needed.
- `[x]` Live: run the real CLI fixture test suite (`cargo test --locked --test
  cli`) with pass predicate: find JSON still has `source`/`engine`/`magnet`/
  `identifier`/`page_url: null` and no test constructs a `Page` hit.
- `[x]` Perf: size-budget file/function count decreases or stays flat; clippy
  clean for default, no-default, vistora-tests.

## S3 — Capture reduce-motion environment at the boundary

**Depends on:** S2 (sequential tree).

**Files:**

- `[x]` `src/vistora/components/hero.rs`, `components/hero/render.rs`,
  `components/hero/layout.rs`
- `[x]` `src/vistora/pages/home/render.rs`, `pages/home/tests/ui.rs`,
  `src/vistora/app_render/page_views.rs`
- `[x]` VISTORA boot/app state file that owns boot inputs
  (`src/vistora/app_boot/*` or `app.rs`)
- `[x]` `tests/vistora_redesign_ui/home/reduced_motion.rs` only if compile
  wiring changes

**One change:** stop reading `VISTORA_REDUCE_MOTION` inside
`components/hero/render.rs`. Snapshot it once at VISTORA construction/boot as a
parsed bool, pass it through home/hero render inputs, and keep
`rotation_allowed(app_reduce_motion, env_value)` pure for its unit tests.
`cx.reduce_motion()` continues to work dynamically.

**Result:** render functions do no process-environment reads; environment
parsing stays at the boot boundary; reduced-motion behavior and the existing
process-env UI test stay identical (test sets env before opening a new shell
window).

**Verification:**

- `[x]` Unit: hero rotation unit tests still pass; add a pure boot-input/parse
  test if a parsing helper is introduced.
- `[x]` Live: `tests/vistora_redesign_ui` reduced-motion flow under Xvfb/DISPLAY
  drives the real shell with env set before window open and app reduce-motion
  toggled at runtime; pass predicate: hero stays on slide 0 when reduced, and
  rotates after 8s when allowed.
- `[x]` Perf: no render-time env lookup remains (`grep std::env::
  src/vistora/components src/vistora/pages` clean); size-budget within baseline.

## S4 — Encode architecture boundaries in a checked script

**Depends on:** S3 (env rule must pass first).

**Files:**

- `[x]` `scripts/check_architecture.py`
- `[x]` `scripts/test_check_architecture.py`
- `[x]` `.github/workflows/ci.yml`
- `[x]` `src/vistora/services/catalog/episode_label.rs` (new), `services/catalog/mod.rs`, `services/mod.rs`
- `[x]` `src/vistora/components/poster_card/labels.rs`, `poster_card.rs`, `poster_card/tests.rs`, `components/hero/content.rs`, `components/episode_card.rs`, `pages/tv_shows/rails.rs`, `pages/home/derive.rs`
- `[x]` `README.md` / `docs/vistora-architecture.md` command reference

**One change:** add a dependency-free Python guard that reuses
`scripts/size-budget.py`'s comment/string/test-blanking lexer and enforces:

1. Core modules (outside `src/vistora/` and `src/bin/`) never reference
   `crate::vistora`.
2. `src/vistora/pages/**` and `src/vistora/components/**` never import core
   backend modules (`crate::<core>` paths), except the pure text helper
   `crate::util::normalize`; never call `std::env::`; and never import
   `crate::release` directly. Move `episode_coords`/`format_episode_line` out of
   `components/poster_card/labels.rs` into a service module so release parsing
   stays behind the service layer.
3. Raw `rgb(0x` color literals under `src/vistora/` exist only in `theme.rs`.
4. The script exits non-zero with file:line diagnostics and a short summary;
   CI runs it next to the size-budget step.

Add fixture unit tests (passing tree and one failing tree per rule).

**Result:** architecture rules in README/docs are machine-checked instead of
only prose; future pages/components cannot bypass services or read env in
render.

**Verification:**

- `[x]` Unit: `python3 scripts/test_check_architecture.py` covers clean and
  violating fixtures for every rule.
- `[x]` Live: `python3 scripts/check_architecture.py` on the current tree exits
  0 and prints the checked-file count; a temporary seeded violation exits
  non-zero and names file:line.
- `[x]` Perf: wall time under 2 seconds on the current 654-file tree; size
  budget and cargo gates unchanged.

## Controller review gate

- Review each subagent diff against its file scope; reject edits outside scope.
- Run `comment-sicko` on the final changed scope before handoff.
- Run final verification in the controller:
  `cargo fmt --all`, clippy default / no-default / vistora-tests, `cargo test
  --locked`, no-default lib tests, vistora-tests lib tests, size-budget,
  architecture guard, Python/Lua/shell tests.
- Update README measured counts only after final code is stable.
- Report what shipped, what was skipped, and what stays unproven.

## Outcome (2026-12-19)

All four slices landed in the working tree without commits. Final measured
state:

- `cargo fmt --all -- --check`: pass.
- Clippy default, `--no-default-features`, `--features vistora-tests --all-targets`:
  pass.
- `cargo test --locked`: 505 lib + 99 CLI + 6 doctests pass.
- `cargo test --locked --no-default-features --lib`: 492 pass.
- `cargo test --features vistora-tests --lib --locked`: 1,670 pass, 1 ignored.
- `DISPLAY=:0 cargo test --features vistora-tests --test vistora_redesign_ui --locked`:
  1 pass (156.93s) on the final tree.
- Comment-sicko follow-up applied: 4 dead-code/unused-import suppressions
  removed, `ServeOutcome` test-only title payloads deleted, `has_tmdb_key`
  snapshot naming made explicit, 79 net residual comment lines deleted (3
  compiler-required public docs retained).
- `python3 scripts/size-budget.py`: OK, 655 files / 4,969 functions.
- `python3 scripts/check_architecture.py`: OK, 564 files / 0 violations.
- `python3 scripts/test_check_architecture.py`: 5 tests pass.
- `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked` (default and
  `--features vistora`): pass.
- Python/Lua/shell tests: pass.

Unproven/shared: no dedicated headless UI test drives external-player failure
copy; existing dirty tree still needs the operator's baseline commit strategy.

## Loop 2 — UI-to-backend boundary completion

Goal: finish the architecture-doc invariant that VISTORA services are the only
layer touching backend I/O and domain helpers, without changing behavior.

| Slice | Change | Depends on | Primary files |
| --- | --- | --- | --- |
| S5 | Move remux preflight HTTP/fs/disk/env logic into `remux_service::preflight` | Loop 1 complete | `src/vistora/app_remux/preflight.rs` + tests, `app_remux/stream.rs`, `services/playback/remux_service.rs` |
| S6 | Move player-HTML temp-file naming/write/cleanup into a playback service | S5 sequential tree | `src/vistora/app_helpers/player_wiring.rs`, `app_helpers.rs`, `app_playback/embedded_html.rs`, new `services/playback/player_html.rs` |
| S7 | Route remaining app/state backend helper calls through services and extend the guard rule | S6 sequential tree | `app_profiles/*`, `app_playback/routing.rs`, `state/search_state/*`, `state/profiles_state/boot.rs`, `player_shell/*`, `persistence/payload.rs`, `app_persistence.rs`, `scripts/check_architecture.py` + tests |

### S5 — remux preflight service move

- `[x]` Move `src/vistora/app_remux/preflight.rs` and its `preflight/tests.rs`
  into `src/vistora/services/playback/remux_service/` as `preflight.rs` +
  `preflight/tests.rs`, keeping the test suite and all behavior intact.
- `[x]` Expose only the three functions used by `app_remux/stream.rs` from
  `remux_service::preflight`; delete `mod preflight;` from `app_remux.rs` and
  update imports/docs path references.
- `[x]` Verify with fmt, all three clippy configs, default/no-default/vistora
  tests, architecture guard, and size budget.

### S6 — player HTML service move

- `[x]` Create `src/vistora/services/playback/player_html.rs` owning temp name,
  path generation, owner-only create-new write, managed-path containment check,
  and cleanup; wire through `services/mod.rs` and `playback/mod.rs`.
- `[x]` Remove `player_html_name` / `player_html_path` / `write_player_html` /
  `cleanup_player_html_file` from `app_helpers` and `app_helpers/player_wiring`;
  update `app_playback/embedded_html.rs` and tests to call the service helper
  for managed-path checks, with no direct `std::env::temp_dir`/`std::fs` left.
- `[x]` Verify with fmt, all three clippy configs, default/no-default/vistora
  tests, guard, size budget, and the redesign UI suite if UI paths change.

### S7 — remaining app/state backend calls + guard

- `[x]` Route remaining direct core calls in `app_profiles`, `app_playback`,
  `state`, `player_shell`, `persistence`, and `app_persistence` through service
  helpers where they represent domain work; keep only the documented pure
  `crate::util::normalize` exception.
- `[x]` Extend `scripts/check_architecture.py` and fixture tests so the crate
  path restriction applies to the whole UI layer outside `services/**`
  (including `app*.rs`, `state/**`, `player_shell/**`, `persistence/**`), and
  add an I/O guard against direct `std::fs`, `ureq`, `std::net` in
  `app_remux`/`app_helpers` production code.
- `[x]` Verify with full controller gates and comment-sicko on the new scope.

### Loop 2 outcome

All three slices landed in the working tree without commits:

- S5: remux preflight moved to `services/playback/remux_service/preflight`
  with its tests; app layer no longer performs HEAD/Range HTTP probes, local
  file metadata reads, temp-dir disk checks, or env access there.
- S6: player-HTML temp path/write/cleanup/containment moved to
  `services/playback/player_html`; `app_helpers`, `player_shell/state.rs`, and
  `app_playback/embedded_html.rs` no longer touch temp-dir/fs directly for
  player HTML. Headless `vistora_player_fallback` passed 1 test.
- S7: remaining app/state backend calls routed through services; architecture
  guard now enforces crate paths across all production `src/vistora/**` outside
  `services/**` and bans direct `std::fs`/`std::net`/`ureq` in
  `app_remux`/`app_helpers`. Guard passes 566 files / 0 violations with 8
  fixture tests.

- S8 (comment-sicko follow-up): removed the last three test-only re-export
  suppressions in `remux_service.rs`, returned a typed `CompleteRemuxSpace`
  skip outcome for unavailable loopback source sizes, renamed the async
  embedded-open entry point and cleanup disposition variant, replaced the
  title-token bool with `EpisodeTokenPolicy`, deleted the remaining flagged
  private comments (5 compiler/seam/external docs retained), and fixed README
  file-map drift.

Measured final state: 505 default lib + 99 CLI + 6 doctests, 492 no-default
lib, 1,671 VISTORA lib (1 ignored), size-budget 657 files / 4,975 functions,
architecture guard 566 files / 0 violations with 8 fixture tests, rustdoc
default and `--features vistora` with `-D warnings` pass, and headless
`vistora_player_fallback` + `vistora_redesign_ui` pass on the final tree.

## Loop 3 — async execution and residual allow debt

| Slice | Change | Depends on | Primary files |
| --- | --- | --- | --- |
| S9 | Replace blocking `rx.recv()` waits in GPUI background tasks with `gpui_kit::base::async_util` channels | Loop 2 complete | `app_playback/external.rs`, `app_player/ipc.rs`, `app_playback/embedded_html.rs`, `player_shell/*` |
| S10 | Remove remaining re-export/dead-code allow debt and gate test-only helpers | S9 sequential tree | `history.rs`, `release.rs`, `library.rs`, `tools.rs`, `moderation_provider.rs`, `embedded/session.rs`, `disk_space.rs`, Vistora split-module re-exports |
| S11 | Apply Loop 3 comment-sicko feature gating and comment deletions | S10 sequential tree | `embedded/session*`, `library.rs`, `subprocess.rs`, `disk_space.rs`, `profile_service/store.rs`, `accessors.rs` |

### S9 — async channels instead of blocking GPUI workers

- `[x]` In `app_playback/external.rs`, use `gpui_kit::base::async_util::unbounded::<PlaybackEvent>()`; send with `try_send` in the `play()` callback; await `rx.recv().await` directly in `cx.spawn` with no `background_spawn` blocking wait. Keep exact outcome copy/history behavior.
- `[x]` In `app_player/ipc.rs` / `player_shell`, replace `Arc<Mutex<mpsc::Receiver<String>>>` with the async `Receiver<String>` from `gpui_kit::base::async_util`; change the IPC producer in `embedded_html.rs` to the matching `Sender<String>` via `try_send`; await messages directly in the session task and preserve session/stop semantics and test seams.
- `[x]` Remove now-unused mpsc/Arc/Mutex imports and update unit tests/fixtures constructing receiver fields. No new dependency or comments.
- `[x]` Verify with fmt, all three clippy configs, default/no-default/vistora lib tests, guard, size-budget, rustdoc, and headless UI suites.

### S10 — residual re-export and dead-code allow cleanup

- `[x]` Remove removable `allow(unused_imports)` / `allow(dead_code)` attributes in `history.rs`, `release.rs`, `library.rs`, `tools.rs`, `moderation_provider.rs`, `embedded/session.rs`, `disk_space.rs`, and Vistora split-module re-exports (`search_state.rs`, `collections_service.rs`, `profile_service/store.rs`, `command_palette.rs`, `accessors.rs`) by cfg-gating test-only helpers or deleting stale re-exports; keep intentional feature-gated allows.
- `[x]` Gate test-only `moderation_provider` frame helpers and `library::list_with_report`/`command_palette` test-only branch; adjust unused test-only re-exports without changing behavior.
- `[x]` Verify all clippy feature combinations, test suites, guard, rustdoc, and size-budget.

### Loop 3 outcome

All slices landed in the working tree without commits:

- S9: external-player completion and embedded IPC now await `gpui_kit::base::async_util` channels directly; no blocking `recv()` inside GPUI background work, no `Arc<Mutex<...>>` around the IPC receiver, and no new dependency. All three headless UI suites passed.
- S10: removed all remaining `allow(unused_imports)` under `src/` and `tests/`; removed the `moderation_provider` crate-wide dead-code allow (now feature/test-gated with the production Vistora URL moderation path intact); split test-only core/Vistora re-exports into cfg-gated groups; gated `list_with_report`, frame helpers, `accessors` test impl, and dead palette `Enter`/`Activate` branch; tightened `disk_space` feature cfg. Deleted one dead palette test/branch.

- S11 (comment-sicko follow-up): replaced the 17 remaining feature-gated `dead_code` suppressions in `embedded/session*`, `library.rs`, `subprocess.rs`, and `disk_space.rs` with exact cfg gates, moved the `disk_space` module cfg to `lib.rs`, and deleted 46 flagged internal comment lines in `profile_service/store.rs` and `accessors.rs` (public/seam docs retained).

Final measured state: 505 default lib + 99 CLI + 6 doctests, 492 no-default lib, 1,670 VISTORA lib (1 ignored), size-budget 657 files / 4,975 functions, architecture guard 566 files / 0 violations with 8 fixture tests, rustdoc default and `--features vistora` with `-D warnings` pass, clippy default/no-default/vistora-tests/vistora pass, and all three headless UI suites pass.

## Loop 4 — crate isolation and shared owners

### Isolation decision

The single-crate optional-feature layout keeps GPUI out of default builds, but it
does not create a durable boundary: VISTORA services still reach private core
modules through 272 `crate::` references, 90 `vistora` cfg directives remain
spread across core files, and `vistora-tests` compiles public test hooks into a
normal feature build.

Chosen: Option A, a workspace member at `crates/playr-vistora`.

- The member owns the GPUI stack (`gpui-kit`, `gpui-webview`, `wry`, `argon2`),
  the VISTORA UI and its services, the `vistora` binary, the four headless UI
  test targets, the fonts, and the Windows WebView2 loader build helper.
- Root `playr` keeps the CLI and library, stays free of GPUI and WebView
  dependencies, and exposes a documented `playr::backend` facade for the core
  symbols frontends use. Root never depends on the UI crate, so core cannot
  reference UI at compile time.
- VISTORA services stay private inside the UI crate. The public boundary is the
  curated backend facade, not the roughly 700 service declarations.
- Trade-off: maintainer commands move from root `--features vistora` /
  `--features vistora-tests` to `-p playr-vistora` (with `vistora-tests` for UI
  test support). Default `playr` CLI and library builds, installs, and releases
  are unchanged.

Option B (separate `playr-core`, `playr-services`, and facade crates) was
rejected for now: it triples the public surface and versioning work before a
second frontend exists. Option C (single-crate guard only) was rejected as the
primary answer because it gives no compiler-enforced dependency boundary.

| Slice | Change | Depends on | Primary files |
| --- | --- | --- | --- |
| S12 | Add documented `playr::backend` facade and route VISTORA core calls through it | Loop 3 complete | `src/backend.rs`, `src/lib.rs`, core modules, `src/vistora/**` |
| S13 | Extract `crates/playr-vistora` workspace member; move UI, binary, tests, assets, build helper; update workspace-relative scripts/CI/docs/packaging | S12 sequential tree | `Cargo.toml`, `crates/playr-vistora/**`, `scripts/*`, `.github/workflows/*`, `README.md`, docs, packaging |
| S14 | Shared canonical owners for temp names, video extensions, `format_bytes`, and episode helpers; delete duplicate wrapper/test | S13 sequential tree | core temp/video helpers, `services/**`, `pages/settings/storage.rs` |
| S15 | Invert state/component-to-page ownership types and tighten guard rules for services-to-UI and workspace layout | S14 sequential tree | `state/**`, `pages/**`, `components/**`, `services/**`, guard scripts |
| S16 | Split `progressive/server.rs` and shrink near-limit shell functions; apply comment-sicko findings | S15 sequential tree | `remux_service/progressive/**`, shell functions, changed scope |
| S17 | Harden guard and size-budget test-file classification | S16 sequential tree | `scripts/check_architecture.py`, `scripts/test_check_architecture.py`, `scripts/size-budget.py`, `scripts/test_size_budget.py` |

### S12 — documented backend facade

- `[x]` Add `pub mod backend` in `src/lib.rs` with grouped submodules or
  re-exports covering every core item VISTORA references in production and
  tests, including `normalize`, error/result, CLI, media, player, run, and the
  backend domain modules.
- `[x]` Promote and document only the core items, fields, and variants needed
  by that facade; keep core modules private and avoid widening unrelated
  internals. Keep `missing_docs` and rustdoc `-D warnings` clean.
- `[x]` Route VISTORA references to core backend items through
  `crate::backend` (services and test seams) while leaving UI production
  `util::normalize` on its existing allowed public path. Preserve exact
  behavior and public compatibility labels.
- `[x]` Verify fmt, clippy default/no-default/vistora-tests/vistora, tests,
  rustdoc default and Vistora, architecture guard, and size budget.
- Outcome: `src/backend.rs` exposes grouped documented modules (`backup`, `cli`,
  `disk_space`, `embedded`, `engine`, `error`, `history`, `library`, `media`,
  `media_limit`, `moderation`, `moderation_provider`, `player`, `release`,
  `search`, `subprocess`, `tools`, `tvmaze`, `util`, plus `Result`, `run`, and
  `normalize`). Core items used by VISTORA production/tests were promoted to
  `pub` with rustdoc while core modules stayed private; 75 VISTORA files route
  core calls through `crate::backend` and the guard allows only
  `crate::backend::normalize` outside services. Size budget was 658 files,
  4,975 functions; guard was 567 files, 0 violations with 8 fixture tests.

### S13 — workspace member extraction

- `[x]` Convert the root manifest to a workspace with
  `crates/playr-vistora`, move the UI, services, binary shim, fonts, UI tests,
  and WebView2 build helper into the member, and rewrite crate-boundary paths.
- `[x]` Remove root VISTORA features and optional GUI/PIN dependencies; keep
  member `vistora-tests` gating `gpui-kit/test-support` and required-feature
  test targets.
- `[x]` Update size-budget and architecture guard scripts and fixtures to scan
  and enforce the workspace layout; update CI, release/supply-chain coverage,
  packaging, and maintainer docs.
- `[x]` Verify workspace fmt, clippy (root default/no-default and member normal/
  vistora-tests), root and member tests, docs, architecture guard, size budget,
  Lua/shell checks, and all headless UI suites.
- Outcome: root `playr` exposes `frontend-api` for the documented
  `playr::backend` facade; `crates/playr-vistora` owns the GPUI binary, library,
  assets, build helper, and UI test targets. Workspace-relative size-budget
  (658 files, 4,976 functions) and architecture guard (567 files, 0 violations,
  8 fixture tests) are clean; verification details are in the S13 report.

### S14 — shared canonical owners

- `[x]` One neutral temp-name module owning player/remux/player-HTML prefixes
  and the three-numeric-parts predicate, used by producers and storage sweep.
- `[x]` One video-extension helper used by library walk, torrent pick, and
  VISTORA media-ref/scan paths; delete the stale truncated scan comment.
- `[x]` Delete the thin `pages/settings/storage.rs` `format_bytes` wrapper and
  duplicate test; consolidate `episode_coords`/episode media-ref helpers with
  round-trip tests.
- Outcome: `src/temp_names.rs` owns the plain/remux/player-HTML formatters,
  three-numeric-parts predicates, and temp subdir constants, exposed through
  `playr::backend::temp_names` and used by run/torrent/moderation producers and
  the storage sweep. `media::is_video_extension` is the single 13-extension
  video predicate for library walk, torrent pick, and VISTORA media-ref/scan;
  the stale scan comment is gone. The `format_bytes` wrapper and duplicate test
  are deleted, `episode_coords` is shared across recommender/history, the
  episode media-ref builder lives in `episode_service`, and
  `token_key`/`now_unix_secs` are consolidated in their service owners.
  Workspace-relative size-budget (660 files, 4,974 functions) and architecture
  guard (569 files, 0 violations, 8 fixture tests) are clean; verification
  details are in the S14 report.

### S15 — ownership inversion and guard hardening

- `[x]` Move `SearchState`, `WatchlistTab`/`visible_items`, `EpisodeRenderData`,
  and `StorageConfirm` next to their state owners so pages/components import
  state rather than state depending on pages.
- `[x]` Make services UI-neutral where practical, starting with the command
  palette navigation dependency, and add guard rules for services-to-UI and
  state-to-pages edges; bypass-resistant path checks deferred to a later slice.
- Outcome: `state/search_state/state.rs` owns `SearchState`,
  `state/watchlist_state.rs` owns `WatchlistTab`/`visible_items`,
  `state/details_state.rs` owns `EpisodeRenderData`,
  `state/settings_form_state.rs` owns `StorageConfirm`, and
  `state/home_state/{derive,signals}.rs` own Home derivation with test-only
  re-exports for its existing tests. `services/system/command_palette` owns
  `PaletteDestination` and `navigation.rs` maps it to `Page`; search handler
  aliases live in `components/search_panel.rs`. The guard adds
  `services-to-ui`, `state-to-pages`, and `components-to-pages` rules
  (569 files, 0 violations, 12 fixture tests); size budget is 660 files,
  4,979 functions. Verification details are in the S15 report.

### S16 — file splits and comment review

- `[x]` Split `progressive/server.rs` into request/HTTP and media-process
  modules without changing thread/socket behavior; reduce near-limit shell
  functions where a small extraction adds headroom.
- `[x]` Run comment-sicko on the Loop 4 scope, apply accepted findings, and
  record the final measured state.
- Outcome: `progressive/server.rs` keeps the listener loop, `Config`, and
  connection protocol validation; `server/http.rs` owns request parsing,
  constant-time auth comparison, response writers, and cancellable chunk
  writes; `server/media.rs` owns ffmpeg spawn, stdout/stderr reader threads,
  reaping, first-output wait, GPU-to-CPU fallback, relay, and failure path.
  `app_boot.rs::new` is 100 -> 90 production lines with `ProfilesBoot` and
  `new_profiles_ctl` in `app_boot/controllers.rs`; `routing.rs::play_media`
  is 99 -> 43 with `play_resolved_target` (65); `app_handlers.rs::build_handlers`
  is 99 -> 20 with `build_page_handlers` (86) and `build_details_back_handler`
  in `app_handlers/shell.rs`. Comment-sicko findings applied: cancellable
  torrent/archive search and their backend re-exports are gated by
  `frontend-api` (no `dead_code` allowances); unused `Page::SIDEBAR`,
  `Page::id`, and `Page::canonical_label` are deleted; the profile store
  `delete_in` no longer takes a discarded `canonical_settings` parameter and
  its tests are updated; the dead `let _ = cx;` discard is removed; 43 flagged
  internal comment lines are deleted across temp names, media, the binary
  shim, logging, theme, navigation, search helpers, and test_api (public,
  seam, and SAFETY docs kept); the binary shim carries a one-line crate doc so
  `missing_docs` stays clean without restoring narration. Final measured state
  after S17: size budget
  662 files, 3,967 functions; architecture guard 571 files, 0 violations,
  13 fixture tests. Verification details are in the S16/S17 reports.

### S17 — tooling test-file classification hardening

- `[x]` Classify `*_tests.rs` and `*_fixture.rs` as test-only in
  `scripts/check_architecture.py` and add fixture coverage proving fixture
  files are ignored while similar production names stay guarded.
- `[x]` Measure external `#[cfg(test)]` / `#[cfg(all(test, ...))] mod <stem>;`
  child module files as zero production lines and functions in
  `scripts/size-budget.py` while keeping exported `strip_for_measure`
  unchanged for the architecture guard.
- Outcome: `subtitle_torrent_fixture.rs`, `size_filter_tests.rs`, and
  `loopback_tests.rs` (and other external cfg(test) child modules) measure
  0 production lines / 0 functions; size budget is 662 files, 3,967 functions
  (was 4,983) with 6 fixture tests, and architecture guard is 571 files,
  0 violations with 13 fixture tests. Verified with the full fmt, clippy,
  test, rustdoc, script, headless UI, Lua, and shell checks; details are in
  the S17 report.

## Loop 5 — layer ownership, guard hardening, and copy owners

| Slice | Change | Depends on | Primary files |
| --- | --- | --- | --- |
| S18 | Decouple production state from components, app, navigation, and player_shell; keep compatibility re-exports | Loop 4 complete | `crates/playr-vistora/src/state/**`, moved owners in components/services, `app_loading/search.rs`, `app_render/page_views.rs` |
| S19 | Encode state-to-UI guard rule; harden grouped/aliased imports and declaration-aware test-file classification | S18 sequential tree | `scripts/check_architecture.py`, `scripts/test_check_architecture.py`, `scripts/size-budget.py` |
| S20 | Single owner for filter labels, cycles, and preset copy with exact source-aware behavior | S19 sequential tree | `services/catalog/catalog_service/filters/**`, `components/filter_bar.rs`, `pages/explore_filters/**` |
| S21 | Shared UI copy helpers for watchlist/resume/progress and player tooltip constants | S20 sequential tree | `crates/playr-vistora/src/**` copy call sites and tests |
| S22 | Single owners for cross-crate episode ranking/labels and VISTORA title tokenization | S21 sequential tree | `src/run/find/episode.rs`, `src/search.rs`, `src/backend.rs`, VISTORA catalog/playback services |
| S23 | Workspace/CI/docs hygiene: shared workspace deps/package metadata, missing embedded-open CI step, feature-off member tests, stale count cleanup | S22 sequential tree | `Cargo.toml`, `crates/playr-vistora/Cargo.toml`, `.github/workflows/ci.yml`, `README.md`, docs |
| S24 | Apply Loop 5 comment-sicko cleanup, restore member-only pin rationale, and sync final measured counts | S23 sequential tree | `crates/playr-vistora/src/{state,services,navigation*,app*}.rs`, `.github/workflows/ci.yml`, `Cargo.toml`, `crates/playr-vistora/Cargo.toml`, `docs/dependencies.md`, `docs/maintainability-plan.md` |

Loop 5 backlog: shared search/palette recents store with explicit dedup policy;
guard env/io/theme rule broadening; `app_remux/test_seam.rs` async channel
conversion; further state-to-components imports if any remain.

### S18 — state layer decoupling

- `[x]` Move pure owners out of UI-facing modules: `LoadState`,
  `CollectionSummary`, and `HeroSlide` to state; `media_from_title` to
  `services::catalog::display_title`; `media_ref_from_snapshot` to
  `services::personalization::watchlist_service`; keep compatibility
  re-exports so existing callers and tests stay unchanged.
- `[x]` Move `Page` and its `From<PaletteDestination>` mapping into
  `state::navigation_state` with a public re-export from `navigation.rs`.
  Move pure autoplay episode helpers into `services::library::episode_service`
  and `loaded_series_for` into `state::details_state`, keeping
  `player_shell` re-exports.
- `[x]` Move the two `impl VistoraView` blocks out of state:
  `spawn_title_search` and helpers to `app_loading/search.rs`, and
  `home_derivations` to `app_render/page_views.rs`; widen pure state helpers to
  `pub(crate)` as needed without changing behavior.
- `[x]` Verify production `state/**` references no modules outside state,
  services, and external crates; run fmt, clippy matrix, tests, rustdoc, guard,
  size budget, and headless UI suites.
- Outcome: `LoadState` moved to `state/load_state.rs`; `CollectionSummary`
  (`state/collections_state.rs`) and `HeroSlide` (`state/home_state.rs`)
  state-owned; `media_from_title` (`services/catalog/display_title.rs`) and
  `media_ref_from_snapshot` (`services/personalization/watchlist_service.rs`)
  service-owned with `components`/`app` re-exports preserved. `Page` +
  `From<PaletteDestination>` moved to `state/navigation_state.rs` with public
  `navigation` re-export; autoplay coordinate/nav helpers moved to
  `services/library/episode_service.rs` and `loaded_series_for` to
  `state/details_state.rs` with `player_shell` re-exports intact.
  `spawn_title_search`/apply helpers and `TitleCatalogStage` moved to
  `app_loading/search.rs`; `home_derivations` moved to
  `app_render/page_views.rs`; pure state exports widened to `pub(crate)`.
  Production `state/**` boundary check: 0 forbidden references. Final tree:
  fmt and clippy matrix (5 configs) pass; rustdoc default/frontend-api/member
  `-D warnings` pass; tests 510 lib + 99 CLI + 7 doctests, 497 no-default lib,
  1084 member feature-off lib, 1167 member `vistora-tests` lib (1 ignored);
  headless UI 1 passed each: fallback 11.75s, ui 15.69s, embedded-open 4.84s,
  redesign 164.93s; architecture guard 572 files / 0 violations with 13
  fixture tests; size budget 663 files / 3,966 functions; Lua 99/170 assertions
  and shell syntax pass. README measured counts updated for the size-budget
  change.

### S19 — guard hardening

- `[x]` Add a production state-layer rule rejecting references to components,
  app modules, navigation, player_shell, pages, theme, persistence, and
  accessors, including relative and bare module paths; add fixtures for clean
  state/service/state imports and exempted tests.
- `[x]` Expand guarded `use` paths so grouped braces, split whitespace, and
  `use crate as ...` / `use playr as ...` aliases cannot bypass the service,
  state, component, or UI crate-boundary rules; reject alias forms explicitly
  and cover allowed grouped imports.
- `[x]` Make test-file exemptions declaration-aware by reusing size-budget's
  external `#[cfg(test)] mod <stem>;` detection instead of filename-only
  matching; update fixtures and docs, keeping guard/size-budget tests green.
- Outcome: `state-to-pages` became the strict `state-to-ui` rule (also rejecting
  bare/grouped/split/relative `components`, `app`/`app_*`, `navigation`,
  `theme`, `player_shell`, `player_snapshot`, `persistence`, and `accessors`
  paths while allowing state, services, siblings, and external crates). A
  shared token/path scanner expands grouped/relative use trees, ignores
  whitespace around `::`, rejects root aliases (`crate`, `playr`, `super`,
  including grouped `self as`), bans `gpui_kit`/`gpui_webview`/`wry` paths and
  `extern crate` imports in production services, and keeps only exact
  `playr::backend::normalize` for non-service UI. Test exemptions now come from
  `scripts/size-budget.py`'s tokenized module-declaration decoder including
  `#[cfg(test)]`, `#[cfg(all(test, ...))]`, `#[cfg(feature =
  "vistora-tests")]`, `#[path]` targets, and recursive children of test-only
  modules; filename lookalikes such as `components/foo_test.rs` remain
  guarded. Docs updated (`docs/vistora-architecture.md`, README fixture count).
  Final tree: architecture guard 572 files / 0 violations with 23 fixture
  tests; size budget unchanged at 663 files / 3,966 functions (7 script
  tests); `cargo fmt --all -- --check` clean.

### S20 — filter labels and cycles

- `[x]` Add pure label/next helpers under the catalog filter service:
  `SortOrder::next`, source-aware `sort_label(Option<ExploreSource>, SortOrder)`
  preserving Library/Search (`Relevance`/`Newest`) and Explore
  (`Recently added`/`Trending order`/`Popular order`) strings, `KindFilter::label`,
  quality/year/seeds/genre/rating/watched/toggle/preset labels.
- `[x]` Replace duplicated helpers in `components/filter_bar.rs`,
  `pages/explore_filters/{groups.rs,primary.rs,presets.rs}`, and
  `explore_filters.rs`; move existing tests to canonical imports and pin both
  `None` and `Some(source)` labels and exact cycles.
- Outcome: `services/catalog/catalog_service/filters/labels.rs` owns the pure
  label/copy/next helpers; `SortOrder::next` and `KindFilter::label` live in
  `filters/enums.rs`; all are re-exported through `catalog_service` with exact
  source-aware sort strings, quality floor cycle/label, year/seeds/rating next
  helpers and labels, genre/watched/kind labels, availability toggle names plus
  `On`/`Off` label, and preset copy consts/helper. `components/filter_bar.rs`
  and `pages/explore_filters/{groups.rs,primary.rs,presets.rs}` call canonical
  helpers; local `sort_label`/`next_sort`/`toggle_label`/`kind_label` and inline
  copy/cycles are deleted while element ids, labels, handlers, and Explore
  `Some(source)` labels remain unchanged. Explore sort assertions moved into
  `labels.rs` (9 unit tests pinning `None`/`Some` labels, exact cycles, and
  copy); the panel width test stays in the page module. Final tree: fmt and
  clippy matrix (5 configs) pass; rustdoc default/frontend-api/member
  `-D warnings` pass; tests 510 lib + 99 CLI + 7 doctests, 497 no-default lib,
  1176 member `vistora-tests` lib (1175 passed, 1 ignored); headless UI 1
  passed each: ui 15.42s, redesign 163.91s, fallback 11.41s; architecture guard
  573 files / 0 violations with 23 fixture tests; size budget 664 files /
  3,975 functions; Lua 99/170 assertions and shell syntax pass. README measured
  counts updated.

### S21 — shared UI copy helpers

- `[x]` Add pure shared helpers for watchlist toggle label/icon and
  resume/progress copy (`Resume at …`, `% watched`, shared >3 second threshold)
  and use them in poster/episode cards, details actions, hero, history
  featured, and library highlights without changing exact output or casing.
- `[x]` Move player tooltip/accessibility constants and formatting helpers
  into the player UI state owner for subtitles offset/size, play/pause, seek
  back/forward, buffering, and external-player labels; pin exact strings.
- Outcome: `state/ui_copy.rs` owns `watchlist_toggle_label`,
  `watchlist_toggle_icon`, `resume_at_label`, and `progress_caption`;
  `services/personalization/history_service/progress.rs` owns
  `is_resumable_position` (re-exported through `history_service`) and all
  production `> 3` resume checks use it (poster/episode labels, hero play
  label, details resume filter, embedded pending resume, and internal progress
  helpers), with `3` rejected and `4` accepted pinned by tests.
  `state/player_ui_state/media.rs` owns the subtitle-offset/size, play/pause,
  seek, buffering, and external-player copy constants plus
  `format_subtitle_size_percent` and `play_pause_label`, re-exported through
  `player_ui_state`; settings keeps `sanitize_subtitle_size` before the shared
  percent formatter. Poster/episode watchlist buttons, details actions,
  hero/history/library progress call sites, player controls/mini/transport/
  panels, and settings playback migrated with duplicate literals deleted;
  exact strings/casing (`.to_uppercase()` kept at featured call sites),
  accessibility labels, tooltips, icons, ids, and handlers stay unchanged.
  Added 3 `ui_copy` tests, 1 threshold test, and 3 player copy tests. Final
  tree: fmt and clippy matrix (5 configs) pass; rustdoc default/frontend-api/
  member `-D warnings` pass; tests 510 lib + 99 CLI + 7 doctests, 497
  no-default lib, 1183 member `vistora-tests` lib (1182 passed, 1 ignored);
  headless UI 1 passed each: ui 15.64s, redesign 165.12s, fallback 11.99s,
  embedded-open 4.92s; architecture guard 575 files / 0 violations with 23
  fixture tests; size budget 666 files / 3,984 functions with 7 script tests;
  Lua and shell-syntax commands blocked by the lean-ctx shell allowlist (no
  packaging files changed). README measured counts updated.

### S22 — cross-crate domain helper owners

- `[x]` Move duplicated episode tier/preference ranking into one root owner
  exposed through `playr::backend`; reuse from root `run/find` and VISTORA
  search/playback with stable sort preserved.
- `[x]` Add one VISTORA `episode_label_for` helper reused by media-ref and
  search-service mapping, and share one title tokenizer/year helper between
  `display_title` and `title_match`; do not merge intentionally different
  core release/Hit label semantics.
- Outcome: `src/search.rs` owns `prefer_episode` and `episode_tier`,
  re-exported through `playr::backend::search` under `frontend-api`;
  `run/find` calls `search::prefer_episode`, and VISTORA's `search_service`
  and `title_hits` call the backend functions with duplicate helpers deleted.
  VISTORA `services/catalog/episode_label.rs` owns `episode_label_for` for
  media-ref and search-service labels. `display_title.rs` owns `TitleToken`,
  `title_tokens`, and `four_digit_year` reused by `title_match.rs`, and the
  recommender `episode_coords` wrapper was inlined. Exact tier and label
  mapping tests were added while existing ranking tests stayed unchanged.
  Final tree: fmt and clippy matrix (5 configs) pass; rustdoc default,
  frontend-api, and member `-D warnings` pass; tests 511 lib + 99 CLI + 7
  doctests, 498 no-default lib, 1101 member feature-off lib (1 ignored), 1184
  member `vistora-tests` lib (1 ignored); headless UI 1 passed each: ui
  15.75s, redesign 163.68s, fallback 11.34s, embedded-open 4.81s; architecture
  guard 575 files / 0 violations with 23 fixture tests; size budget 666 files /
  3,979 functions with 7 script tests; README measured counts updated.

### S23 — workspace, CI, and docs hygiene

- `[x]` Centralize shared dependency specs and common package metadata in
  `[workspace.dependencies]` and `[workspace.package]` without changing the
  lockfile graph.
- `[x]` Add CI coverage for `vistora_embedded_open`, member feature-off lib
  tests, and member MSRV checking where the runner supports the required Linux
  GUI packages; update README/architecture command and CI listings.
- `[x]` Reconcile historical test counts where live docs claim current state,
  keep Loop 1-4 outcomes as historical records, and verify metadata/deny/machete
  plus the full final matrix.

- Outcome: root `[workspace.package]` owns shared `version` (`1.9.0`), `edition`
  (`2024`), `rust-version` (`1.100`), `license` (`MIT`), and `repository`; both
  packages inherit them. Shared dependency specs and their rationale comments
  moved to `[workspace.dependencies]`; member-only pinned deps keep their
  version rationale in `crates/playr-vistora/Cargo.toml`. Cargo.lock
  SHA-256 is unchanged
  (`6e56d5a557cd382a4a4d4b0279a1ff0a1a7ac3bc2d8b88c8c69fff1d2efd3166`),
  `cargo metadata --locked` succeeds, and the release version extraction still
  prints `1.9.0`. The `msrv` job now installs minimal Linux GUI build deps and
  checks `playr-vistora --all-targets` at 1.100 (timeout 30); the `vistora` job
  adds feature-off member library tests (`xvfb-run -a cargo test -p
  playr-vistora --locked --lib`, `INSTA_UPDATE=no`) and
  `vistora_embedded_open`. Live docs/CI listings updated in README,
  `docs/vistora-architecture.md`, and `docs/dependencies.md`; measured counts
  refreshed on the final tree. `cargo deny --workspace --all-features check` and
  `cargo machete` (workspace + member) pass; Lua/shell-syntax checks were
  blocked by the lean-ctx shell allowlist (no packaging files changed).

### S24 — Loop 5 comment-sicko cleanup and count sync

- `[x]` Delete the flagged internal comments in `state/ui_copy.rs`,
  `state/player_ui_state/media.rs`, `history_service/progress.rs`,
  `navigation.rs`, `.github/workflows/ci.yml`, and root `Cargo.toml`; keep
  public/seam/SAFETY docs, tests, `#[must_use]`, and `#[expect]` reasons
  including the `float_cmp` cycle-equality reason.
- `[x]` Remove the dead navigation `FocusSearch` action, its
  `on_focus_search` handler/import, and shell registration while keeping
  `focus_search` for palette dispatch.
- `[x]` Replace the hidden `completed_episode_coords` cache-warming call with
  the explicit `refresh_watched_cache` helper shared by both accessors, with
  unchanged rev-based invalidation, empty fallback, and outputs; extend the
  cache test to cover coords-first population and reuse.
- `[x]` Restore concise external pin-rationale comments for `gpui-kit`,
  `gpui-webview`, `wry`, and `argon2` in `crates/playr-vistora/Cargo.toml`;
  align `docs/dependencies.md` and the S23 outcome sentence.
- Outcome: 69 flagged internal comment lines deleted (ui_copy 5, media 37,
  progress 1, navigation 22, CI 2, root manifest 2); no public/seam/SAFETY
  docs or `#[expect]` reasons removed. Dead navigation `FocusSearch` action
  and registration removed; palette `PaletteAction::FocusSearch` still
  dispatches to `focus_search`. `HistoryState` now shares
  `refresh_watched_cache` across `watched_keys` and
  `completed_episode_coords` with output-equivalent cache
  retention/invalidation. Member pin rationale restored and docs reconciled.
  Final measured state: fmt and 5-config clippy matrix pass; rustdoc root
  default/frontend-api/member with `-D warnings` pass; tests 511 lib + 99 CLI
  + 7 doctests, 498 no-default lib, 1,101 member default lib (1 ignored),
  1,184 member `vistora-tests` lib (1 ignored); headless UI 1 pass each (ui
  15.70s, redesign 162.31s, fallback 11.43s, embedded-open 4.83s);
  architecture guard 575 files / 0 violations with 23 fixture tests; size
  budget 666 files / 3,979 functions with 7 script tests; `cargo metadata
  --locked` passes. README counts stay unchanged (test counts, file/function
  totals, and 498-line physical max still match the measured tree).

## Loop 5 final measured-state summary (2026-12-19)

All seven Loop 5 slices (S18-S24) landed in the working tree without commits.
Final measured state on the completed tree:

- `cargo fmt --all -- --check`: pass.
- Clippy default all-targets, `--no-default-features --lib`, `--features
  frontend-api --all-targets`, member default all-targets, and member
  `--features vistora-tests --all-targets` with `-D warnings`: pass.
- `cargo test --locked`: 511 lib + 99 CLI integration + 7 doctests pass.
- `cargo test --locked --no-default-features --lib`: 498 pass.
- `cargo test -p playr-vistora --locked --lib`: 1,101 pass, 1 ignored.
- `cargo test -p playr-vistora --features vistora-tests --lib --locked`:
  1,184 pass, 1 ignored.
- Headless UI suites (1 pass each): `vistora_ui` (15.70s),
  `vistora_redesign_ui` (162.31s), `vistora_player_fallback` (11.43s),
  `vistora_embedded_open` (4.83s).
- `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked` for root default,
  root `frontend-api`, and member: pass.
- `python3 scripts/size-budget.py`: OK, 666 files / 3,979 functions;
  `scripts/test_size_budget.py`: 7 tests pass.
- `python3 scripts/check_architecture.py`: OK, 575 files / 0 violations;
  `scripts/test_check_architecture.py`: 23 tests pass.
- `cargo deny --workspace --all-features check`: pass; `cargo machete` and
  `cargo machete crates/playr-vistora`: pass.
- Cargo.lock checksum unchanged; release version extraction prints `1.9.0`;
  `cargo check -p playr-vistora --all-targets --locked`: pass.
- Lua/shell-syntax checks: not run (lean-ctx shell allowlist blocked `lua` and
  nested `sh`/`bash`; no packaging/script files changed).

## Loop 6 — policy owners, guard scope, and card helpers

| Slice | Change | Depends on | Primary files |
| --- | --- | --- | --- |
| S25 | Shared recents store with typed limit/dedup policy; preserve all module APIs and tests | Loop 5 complete | `crates/playr-vistora/src/services/string_recents.rs`, `services/mod.rs`, `services/catalog/search_recents.rs`, `services/system/command_palette.rs` |
| S26 | Broaden env/IO/theme guard rules; move feature-test hooks into feature-only modules; add fixtures | S25 sequential tree | `scripts/check_architecture.py`, `scripts/test_check_architecture.py`, hook modules, docs |
| S27 | Convert test-only pending stream-remux seam from mpsc polling to `gpui_kit::base::async_util` channel | S26 sequential tree | `crates/playr-vistora/src/app_serve_test.rs`, `app_remux/test_seam.rs`, `app_playback.rs` |
| S28 | Share duplicated poster/episode card helpers and alpha constants while preserving exact visuals and ids | S27 sequential tree | `components/poster_card/**`, `components/episode_card.rs` |
| S29 | Finish `state::ui_copy` copy/format owners and `highlight_meta` headroom; document four-suite UI test roles | S28 sequential tree | `state/ui_copy.rs`, remaining copy call sites, `pages/library/highlights.rs`, README/docs |
| S30 | Apply Loop 6 comment-sicko cleanup: move scripted progressive fixture into service/test-helper ownership, simplify seam, fix README env docs, sync counts | S29 sequential tree | `crates/playr-vistora/src/services/playback/remux_service/progressive.rs`, `crates/playr-vistora/src/app_remux/{progressive_control,test_seam}.rs`, `README.md`, `docs/maintainability-plan.md` |

Loop 6 backlog: `app_remux/test_seam` internal spawn/cleanup duplication;
`app_serve_test` repeated snapshot fixtures; production polling conversions
in serve/progressive/player paths; legacy `vistora_ui` versus
`vistora_redesign_ui` overlap audit and possible rename or merge.

### S25 — shared recents store

- `[x]` Add private `services/string_recents.rs` owning path/list/sanitize/
  record/clear/save helpers parameterized by a typed limit and
  case-insensitive-versus-exact dedup policy; preserve store containment,
  quarantine, atomic-write, and no-op bool behavior.
- `[x]` Keep `search_recents` (limit 20, case-insensitive, `record_explicit`,
  `clear`) and `command_palette` (limit 10, exact dedup) wrappers/test seams
  unchanged for callers; keep palette state-machine and `MAX_RECENT_PLAYS`
  untouched.
- `[x]` Keep existing module tests and add shared policy parity tests for
  limits, casing behavior, clear/no-op, corrupt and partial JSON, symlink
  containment, and profile paths. Verify fmt, clippy, tests, rustdoc, guard,
  size budget, and UI suites.
- Outcome: private `services/string_recents.rs` (declared as `mod
  string_recents;` in `services/mod.rs`, not re-exported) owns
  `DedupPolicy::{CaseInsensitive, Exact}`, `RecentsPolicy { max, dedup }`,
  and shared path/list/record/clear/sanitize/save helpers over the existing
  `guarded_profile_path`, `load_json_from` + `decode_string_array`,
  `save_json_array_to`, and `profile_scoped_path` seam. `search_recents`
  keeps `MAX_RECENTS = 20`, `vistora-search-recents.json`, case-insensitive
  policy, `list`/`record`/`record_explicit`/`clear`/`save`,
  `recents_path_for_profile`, and test-only `list_from`/`save_to`/`sanitize`
  wrappers; `command_palette` keeps `MAX_RECENT_COMMANDS = 10`,
  `MAX_RECENT_PLAYS = 5`, `vistora-command-recents.json`, exact policy,
  palette state machine, `list`/`record_recent`/`save`/
  `recents_path_for_profile` plus test-only `list_from`/`save_to`/`sanitize`
  wrappers (no new clear/record_explicit APIs). The palette test-only
  `sanitize` wrapper has no existing caller and carries a targeted
  `#[expect(dead_code, reason = ...)]`. Added 9 shared parity tests pinning
  trim/prepend/blank/no-op bool behavior, 20/10 record and sanitize limits,
  casing and whitespace dedup rules, clear semantics, policy-specific round
  trips, corrupt/non-array/partial quarantine and list behavior, symlink
  save/list containment, and profile path resolution; all existing module
  tests stayed in place. Final tree: fmt and 5-config clippy matrix pass;
  rustdoc root default/frontend-api and member `-D warnings` pass; tests 511
  lib + 99 CLI + 7 doctests, 498 no-default lib, 1,110 member default lib
  (1 ignored), 1,193 member `vistora-tests` lib (1 ignored); headless UI 1
  pass each: ui 15.58s, redesign 164.67s, fallback 11.30s; architecture
  guard 576 files / 0 violations with 23 fixture tests; size budget 667
  files / 3,987 functions with 7 script tests. README measured counts
  updated; 498-line physical max unchanged.

### S26 — env, IO, and theme guard hardening

- `[x]` Move production-file `vistora-tests` hook implementations in
  `state/search_state/enrichment.rs` and `app_playback/embedded_html.rs` into
  feature-only external modules declared with `#[cfg(feature =
  "vistora-tests")] mod ...;` so production files stay fully guardable while
  integration tests still compile hooks.
- `[x]` Extend `scripts/check_architecture.py` so non-service UI production
  files ban env, fs, net/ureq, process, io, `thread::sleep`, and Path
  `exists/is_file/metadata` probes except the boot boundary
  (`lib.rs` env/io and `app_boot.rs` env). Use path-aware matching for grouped
  imports and fixture cases for direct/grouped paths and declared test
  exemptions.
- `[x]` Replace the `rgb(0x` regex with a token check that flags numeric
  `rgb/rgba/hsl/hsla` arguments and numeric `Rgba`/`Hsla` struct literals
  outside `theme.rs`, case-insensitively, while allowing identifier constants,
  type annotations, imports, and string literals; add passing/failing fixtures
  and update guard docs/counts.
- Outcome: `state/search_state/enrichment_test_hook.rs` (declared under
  `#[cfg(feature = "vistora-tests")]` in `state/search_state.rs`) owns the
  `PLAYR_TEST_ENRICH_HOLD_FILE` wait loop with unchanged env name, cancel,
  poll, and sleep behavior; `enrichment.rs` keeps its cfg-gated call and
  `PathBuf` use. `app_playback/embedded_html_test_hook.rs` (declared under
  `#[cfg(feature = "vistora-tests")]` in `app_playback.rs`) owns
  `PLAYR_TEST_EMBEDDED_HTML_WRITE_ERROR` (`Option<String>` non-empty error)
  and `PLAYR_TEST_EMBEDDED_WEBVIEW_OK` (`bool`) helpers; production keeps the
  exact cfg-gated write-error, tracing message, `BuiltOk`, duplicate-hash
  flag, and `return true` behavior, and the seam impl stays in place.
  `scripts/check_architecture.py` now uses its path scanner for non-service UI
  production bans on `std::env` (except `lib.rs` and `app_boot.rs`),
  `std::fs`/`std::net`/`ureq`/`std::process`/`std::io` (except `std::io` in
  `lib.rs`), `std::thread::sleep`/`thread::sleep`, and token-scanned Path
  `.exists`/`.is_file`/`.metadata` probes; grouped, whitespace-split, and
  aliased paths are covered, while declared test-only modules,
  `services/**`, and core `src/**` stay exempt. Raw color detection reads the
  sanitized token stream for case-insensitive `rgb`/`rgba`/`hsl`/`hsla`
  calls with numeric top-level arguments and `Rgba`/`Hsla` struct literals
  with numeric field values; identifier expressions, imports, type
  annotations, strings, and comments pass, `theme.rs` stays exempt, and
  services/test-only files remain in scope. Fixtures grew from 23 to 31
  covering env/io boot edges, grouped/split/imported paths, sleep, probes,
  raw color pass/fail cases, and theme scope. Removed the unused palette
  `sanitize` test wrapper and its `#[expect(dead_code, ...)]` after confirming
  no test calls it. Final tree: fmt and 5-config clippy matrix pass; rustdoc
  root default/frontend-api and member `-D warnings` pass; tests 511 lib + 99
  CLI + 7 doctests, 498 no-default lib, 1,110 member default lib (1 ignored),
  1,193 member `vistora-tests` lib (1 ignored); headless UI 1 pass each: ui
  15.52s, redesign 166.01s, fallback 11.37s, embedded-open 4.74s;
  architecture guard 578 files / 0 violations with 31 fixture tests; size
  budget 669 files / 3,988 functions with 7 script tests (feature-only hook
  modules were counted as production here; S35 later classifies them as
  zero-production). README measured counts and guard docs updated.

### S27 — test-only stream-remux async seam

- `[x]` Convert the pending stream-remux outcome channel in `app_serve_test`
  and `app_remux/test_seam.rs` to `gpui_kit::base::async_util` sender/receiver
  with `try_send` and awaited receive, preserving stale-generation cleanup and
  dropped-channel failure text. Keep dummy progressive events and serve-test
  mpsc paths unchanged; remove only unused feature re-exports and verify
  member feature-off/vistora-tests tests plus UI suites.
- Outcome: `StreamRemuxOutcome::Pending` and `pending_stream_remux` in
  `app_serve_test.rs` use `gpui_kit::base::async_util` `Receiver`/`Sender`
  channels over `Result<PathBuf, String>` created with `unbounded`; delivery
  uses `try_send`, and reset still clears the pending sender. `spawn_pending`
  in `app_remux/test_seam.rs` checks cancellation before awaiting and otherwise
  awaits `rx.recv().await`, mapping channel close to the exact `"pending stream
  remux dropped"` error; stale-generation cleanup, detach, and debug logging
  are unchanged. Cancellation while awaiting is no longer polled (no test
  asserts it); the await resolves on result or sender drop. Serve mpsc scripts
  and the dummy progressive events mpsc channel are unchanged. Removed the
  unused `SERVE_OUTCOME_POLL_INTERVAL` re-export from `app_playback.rs` and
  made the `serve.rs` constant module-private; production `serve.rs`,
  `progressive_control.rs`, and `app_player/polling.rs` behavior is unchanged.
  Final tree: fmt and 5-config clippy matrix pass; rustdoc root
  default/frontend-api and member `-D warnings` pass; tests 511 lib + 99 CLI +
  7 doctests, 498 no-default lib, 1,110 member default lib (1 ignored), 1,193
  member `vistora-tests` lib (1 ignored); headless UI 1 pass each: fallback
  11.46s, redesign 162.03s, embedded-open 4.76s, ui 15.48s; architecture guard
  578 files / 0 violations with 31 fixture tests; size budget 669 files /
  3,988 functions with 7 script tests. README counts unchanged (no size-budget
  change at the time; reconciled by S35 feature-aware measurement).

### S28 — poster and episode card helper sharing

- `[x]` Share exact card helpers between `poster_card/**` and
  `episode_card.rs`: watchlist/quick-play overlay buttons, progress bar, hover
  overlay with group/size parameters, caption zone, resolved-path artwork
  layer, and alpha constants. Preserve every element id, aria label, tooltip,
  icon, overlay size, and layout class; leave intentionally different artwork
  title and frame/scrim differences parameterized or separate.
- Outcome: `poster_card/card.rs` is the single owner of
  `ARTWORK_SCRIM_ALPHA = 0.82`, `HOVER_BRIGHTEN_ALPHA = 0.08`, and
  `OVERLAY_BACKDROP_ALPHA = 0.66`, re-exported `pub(crate)` via
  `components/poster_card.rs`. `poster_card/artwork.rs` owns shared
  `caption_zone`, `artwork_layer(Option<&PathBuf>, cx)`, `render_progress`,
  and `hover_play_overlay(group, size_rems, cx)`; `poster_card/buttons.rs`
  owns shared `watchlist_button` and `quick_play_button` taking the full
  explicit element id string. Poster passes `media.poster_path.as_ref()`,
  `POSTER_CARD_GROUP`, its existing
  `(width_rems * 0.27).clamp(2.25, 3.25)` size, and `poster-*` ids; episode
  passes `poster_path.or(backdrop_path)`, `EPISODE_CARD_GROUP`, `3.0`, and
  `episode-*` ids, keeping its separate title block and `relative(0.7)` scrim
  (poster keeps `relative(0.55)`). Removed episode duplicate helpers,
  constants, `episode_caption`, and unused imports; ids, copy, aria/tooltips,
  icons, sizes, classes, alphas, gradients, child order, and layout are
  unchanged. Existing `episode_subline` and poster card tests stay; no new
  unit tests were added because the helpers need GPUI app/theme setup and the
  four UI suites cover card ids and behavior. Final tree: fmt and 5-config
  clippy matrix pass; rustdoc root default/frontend-api and member
  `-D warnings` pass; tests 511 lib + 99 CLI + 7 doctests, 498 no-default lib,
  1,110 member default lib (1 ignored), 1,193 member `vistora-tests` lib
  (1 ignored); headless UI 1 pass each: ui 15.44s, redesign 165.13s, fallback
  11.37s, embedded-open 4.75s; architecture guard 578 files / 0 violations
  with 31 fixture tests; size budget 669 files / 3,982 functions with 7
  script tests. README measured counts updated to 3,982; 498-line physical
  max unchanged.

### S29 — remaining copy owners and suite role docs

- `[x]` Complete `state::ui_copy` exact-string owners for tracked plays,
  unique titles, `See all`, `Continue watching`, external-player suffix,
  `{quality}p`, `Nothing to continue`, `Open {title}`, and `Play {title}` plus
  `Play` tooltip; exclude service command labels and filter `Quality: {n}p+`.
  Extract `highlight_meta` from `highlight_card` for function headroom and
  pluralization coverage.
- `[x]` Add a concise architecture-doc explanation of the four headless UI
  suites: sequential harness reason, legacy regression role, redesign
  acceptance role, focused fallback/embedded-open roles, and when to merge or
  rename. Verify full matrix and comment-sicko cleanup.
- Outcome: `state/ui_copy.rs` now owns exact label constants
  `TRACKED_PLAYS_LABEL`, `UNIQUE_TITLES_PLAYED_LABEL`, `SEE_ALL_LABEL`,
  `CONTINUE_WATCHING_LABEL`, `NOTHING_TO_CONTINUE_LABEL`, `PLAY_TOOLTIP`, and
  `EXTERNAL_PLAYER_SUFFIX`, plus `quality_text`, `open_aria_label`, and
  `play_aria_label`. Migrated history, statistics, library highlights, home
  sections/remote, home derivation, profile menu, remux/routing/player panels,
  poster artwork/card/buttons, details, duplicates, and episode card callers
  without changing strings, casing, punctuation, ids, or the excluded filter,
  command-palette, recommender, and generic button labels. Added 4 `ui_copy`
  tests pinning label casing, suffix punctuation, resolution formatting, and
  aria-label formatting. Extracted pure `highlight_meta` from `highlight_card`
  preserving year → genres → progress-or-tracked-plays order and singular/
  plural copy, with 3 tests for progress caption, tracked-play plurality, and
  metadata order. `docs/vistora-architecture.md` now explains the four
  sequential headless harness roles and separate-binary rationale; README
  cross-references it and updates measured counts. Final tree: fmt and
  5-config clippy matrix pass; rustdoc root default/frontend-api and member
  `-D warnings` pass; tests 511 lib + 99 CLI + 7 doctests, 498 no-default lib,
  1,117 member default lib (1 ignored), 1,200 member `vistora-tests` lib
  (1 ignored); headless UI 1 pass each: ui 15.46s, redesign 163.06s, fallback
  11.34s, embedded-open 4.72s; architecture guard 578 files / 0 violations
  with 31 fixture tests; size budget 669 files / 3,986 functions with 7 script
  tests. README measured counts updated to 1,117/1,200 and 3,986; 498-line
  physical max unchanged. Final comment-sicko/controller reconciliation
  remains after this slice.

### S30 — Loop 6 comment-sicko cleanup and count sync

- `[x]` Apply accepted comment-sicko finding by moving the scripted
  progressive fixture into service/test-helper ownership: add
  `ScriptedProgressive` and `scripted_progressive()` in
  `services/playback/remux_service/progressive.rs` under
  `#[cfg(feature = "vistora-tests")]`, returning a `ProgressiveStart` whose
  session carries a valid loopback scripted URL, `GpuBackend::Cpu`, and
  `join: None`, with a disconnected events receiver, preserved input
  `RemuxInput::Url("http://127.0.0.1:1/never.mkv")`, `CopyH264`, default
  options, and 120s/24fps/1280x720/bt709 metadata. Add
  `progressive_control::scripted_progressive_ready(media, mode, subtitles)`
  building `PreparedProgressive`/`ProgressiveReady`. Simplify
  `app_remux/test_seam.rs::spawn_progressive_ready` to destructure the job,
  call that helper, keep the stale-generation check and
  `finish_progressive_stream` spawn, and remove the real `start_progressive`
  call, dummy mpsc channel, and unused imports. Production behavior remains
  unchanged.
- `[x]` Split README §7.2 `PLAYR_TEST_LOG`/`PLAYR_TEST_YTDLP_LOG` into a fake
  player/yt-dlp fixture-script contract bullet and keep only compiled
  `PLAYR_TEST_ARTWORK_DELAY_MS`, `PLAYR_TEST_ARTWORK_HOOK`,
  `PLAYR_TEST_ENRICH_HOLD_FILE`, `PLAYR_TEST_EMBEDDED_HTML_WRITE_ERROR`, and
  `PLAYR_TEST_EMBEDDED_WEBVIEW_OK` hooks in the compiled-flags bullet after
  verifying the remaining listed env vars.
- Outcome: `scripted_progressive` returns `ScriptedProgressive` with a
  `ProgressiveStart` (`http://127.0.0.1:1/s/scripted/stream.mp4`,
  `GpuBackend::Cpu`, disconnected events receiver, `join: None`) plus
  input/plan/options/metadata; `scripted_progressive_ready` owns the
  `PreparedProgressive` fields and URL extraction; `spawn_progressive_ready`
  only handles stale-generation filtering and `finish_progressive_stream`
  spawn/update. Fixture helpers are `vistora-tests`-only; no production code
  changed and no new internal comments. README §7.2 env split verified against
  source consumers (`PLAYR_TEST_LOG`/`PLAYR_TEST_YTDLP_LOG` only in
  `tests/cli/**` fake scripts; remaining listed vars read by compiled code).
  README measured counts updated to 669 files / 3,988 functions; 498-line
  physical max unchanged. Final tree: fmt and 5-config clippy matrix pass;
  rustdoc root default/frontend-api and member `-D warnings` pass; tests 511
  lib + 99 CLI + 7 doctests, 498 no-default lib, 1,117 member default lib
  (1 ignored), 1,200 member `vistora-tests` lib (1 ignored); headless UI 1
  pass each: fallback 11.28s, redesign 160.51s, embedded-open 4.68s, ui
  15.22s; architecture guard 578 files / 0 violations with 31 fixture tests;
  size budget 669 files / 3,988 functions with 7 script tests. Final
  controller reconciliation remains.

## Loop 6 final measured-state summary (2026-12-19)

All six Loop 6 slices (S25-S30) landed in the working tree without commits.
Final measured state on the completed tree:

- `cargo fmt --all -- --check`: pass.
- Clippy default all-targets, `--no-default-features --lib`, `--features
  frontend-api --all-targets`, member default all-targets, and member
  `--features vistora-tests --all-targets` with `-D warnings`: pass.
- `cargo test --locked`: 511 lib + 99 CLI integration + 7 doctests pass.
- `cargo test --locked --no-default-features --lib`: 498 pass.
- `cargo test -p playr-vistora --locked --lib`: 1,117 pass, 1 ignored.
- `cargo test -p playr-vistora --features vistora-tests --lib --locked`:
  1,200 pass, 1 ignored.
- Headless UI suites (1 pass each): `vistora_ui` (15.22s),
  `vistora_redesign_ui` (160.51s), `vistora_player_fallback` (11.28s),
  `vistora_embedded_open` (4.68s).
- `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked` for root default,
  root `frontend-api`, and member: pass.
- `python3 scripts/size-budget.py`: OK, 669 files / 3,988 functions;
  `scripts/test_size_budget.py`: 7 tests pass; 498-line physical max unchanged.
- `python3 scripts/check_architecture.py`: OK, 578 files / 0 violations;
  `scripts/test_check_architecture.py`: 31 fixture tests pass.
- README measured counts match the tree (1,117/1,200 member lib, 669 files /
  3,988 functions, 498 physical max) and §7.2 separates the script-only
  fixture env variables from the five compiled test hooks.

## Loop 7 — seam dedup, reactive channels, and measurement accuracy

| Slice | Change | Depends on | Primary files |
| --- | --- | --- | --- |
| S31 | Deduplicate feature-only test seams in remux and serve test helpers; remove dead seam method | Loop 6 complete | `crates/playr-vistora/src/app_remux/test_seam.rs`, `app_serve_test.rs` |
| S32 | Convert production serve outcome polling to async util channel with exact failure/generation semantics | S31 sequential tree | `app_playback/serve.rs`, `app_serve_test.rs`, related callbacks |
| S33 | Convert progressive failure monitor to awaited async channel fed by a service callback sink | S32 sequential tree | `services/playback/remux_service/progressive*`, `app_remux/stream.rs`, `progressive_control.rs` |
| S34 | Share exact player transport/mini play-seek and time-display helpers | S33 sequential tree | `pages/player_transport.rs`, `pages/player_mini.rs` |
| S35 | Thread feature-only test module classification through size-budget measurement with path-aware targets | S34 sequential tree | `scripts/size-budget.py`, `scripts/test_size_budget.py`, README, plan |

Loop 7 backlog: `player_transport`/`player_mini` remaining layout duplication;
`EpisodeCard::render` artwork block extraction; entity-decode policy helper
(note intentional nbsp/NUL/span differences); UI suite rename or overlap merge
only after explicit assertion ownership; production player polling stays on
bounded async timer slices without a timeout/race primitive.

### S31 — test-seam dedup

- `[x]` In `app_remux/test_seam.rs`, extract private spawn/update and completed
  job helpers for complete, pending, progressive-ready, and progressive-failure
  branches while preserving stale-generation cleanup, exact debug messages,
  cancellation/dropped text, detach behavior, and progressive current checks.
- `[x]` In `app_serve_test.rs`, add a lock helper, shared `polled_snapshot`
  fixture builder, and `apply_polled_snapshot` helper preserving fresh
  `SnapshotTracker` locals and live segment fields; remove dead
  `test_remuxed_player_path`; keep all external seam method names/behavior.
- `[x]` Verify feature-only tests, fmt/clippy/guard/size budget, and UI suites.
- Outcome: `spawn_view_update` owns `cx.spawn`, `this.update_in`, closed-view
  `tracing::debug!`, and `detach` for all four scripted branches with the
  existing log strings; `finish_completed_job` owns stale-generation cleanup
  and the `finish_stream_remux` call; `spawn_pending` clones `job.cancel` and
  keeps awaited `rx.recv()` with exact cancellation and dropped text;
  progressive ready/failure keep current-generation gates and the S30 fixture
  helpers. `lock_state` owns the locked `State` guard with the existing expect
  message; `polled_snapshot` builds the common fixture and
  `apply_polled_snapshot` creates fresh `SnapshotTracker` locals per call; dead
  `test_remuxed_player_path` removed after a repo-wide zero-caller check; all
  external `pub fn test_*` seam signatures unchanged. Final tree: fmt and
  5-config clippy matrix pass; rustdoc root default/frontend-api and member
  `-D warnings` pass; tests 511 lib + 99 CLI + 7 doctests, 498 no-default lib,
  1,117 member default lib (1 ignored), 1,200 member `vistora-tests` lib
  (1 ignored); headless UI 1 pass each: ui 15.65s, redesign 161.44s, fallback
  11.70s, embedded-open 4.78s; architecture guard 578 files / 0 violations
  with 31 fixture tests; size budget 669 files / 3,992 functions with 7 script
  tests. README measured counts updated to 3,992; 498-line physical max
  unchanged. No new internal comments and no production behavior change.

### S32 — serve outcome async channel

- `[x]` Replace `app_playback/serve.rs` std mpsc outcome channel and 20ms
  `try_recv` timer loop with `gpui_kit::base::async_util::unbounded` sender and
  awaited receive; preserve stale generation checks, `ServeCloseHandle` drop
  behavior, exact dropped-channel failure copy, and immediate/pending scripted
  test behavior.
- `[x]` Update serve test seam `activate`/pending sender/delivery to async
  `try_send`; keep `Script::Drop` close-to-failure semantics; reshape
  `apply_serve_outcome` dropped-channel input without changing error text or
  status handling. Remove now-unused poll interval constant.
- `[x]` Verify fmt/clippy/tests/rustdoc/guard/size budget and all UI suites.
- Outcome: `begin_serve` takes an async `Sender<ServeOutcome>`, creates an
  `async_util::unbounded` channel, and awaits `rx.recv().await` with
  channel-close mapped to `Err(())`; `start_serve_play`/`start_serve_title_play`
  callbacks use `try_send` and `playback_service::serve_title` is unchanged.
  `apply_serve_outcome` accepts `Result<ServeOutcome, ()>` and matches
  `Err(())` with the exact `"Torrent engine stopped before “{}” was ready"`
  copy; the generation gate still skips stale outcomes so their
  `ServeCloseHandle` drops, while stale tasks now stay alive until send/drop.
  The serve test seam uses the async `Sender` with `try_send`, keeping
  `Script::Drop` channel-close semantics and all seam signatures. Removed
  `std::sync::mpsc`, `std::time::Duration`, and
  `SERVE_OUTCOME_POLL_INTERVAL`; no production serve/remux timing changes. Final
  tree: fmt and 5-config clippy matrix pass; rustdoc root default/frontend-api
  and member `-D warnings` pass; tests 511 lib + 99 CLI + 7 doctests, 498
  no-default lib, 1,117 member default lib (1 ignored), 1,200 member
  `vistora-tests` lib (1 ignored); headless UI 1 pass each: ui 14.50s,
  redesign 149.47s, fallback 10.39s, embedded-open 4.32s; architecture guard
  578 files / 0 violations with 31 fixture tests; size budget 669 files /
  3,992 functions with 7 script tests; README measured counts unchanged.

### S33 — progressive event callback sink

- `[x]` Extend the service progressive start API with a UI-neutral callback sink
  for `ProgressiveEvent`, keeping existing mpsc-returning
  `start_progressive`/`start_progressive_with_backend` wrappers and tests
  unchanged. Preserve worker-thread timing, server behavior, and `ProgressiveEvent`
  emissions.
- `[x]` In the app layer create `async_util` channels for progressive events,
  pass a `try_send` sink to the service start path, store an async receiver in
  `PreparedProgressive`/monitor, and replace the 100ms `try_recv` loop with
  awaited receive while retaining serve/seek generation checks on failure.
  Keep scripted progressive fixture behavior and adjust only its closed
  receiver construction.
- `[x]` Verify service progressive tests, UI suites, fmt/clippy/rustdoc, guard,
  and size budget; add a focused stale/generation failure test if cheap.
- Outcome: `ProgressiveStartRequest` bundles input/plan/options/cancel so sink
  variants stay within the five-argument budget; `ProgressiveEventSink` is a
  boxed `Fn(ProgressiveEvent) + Send + 'static`, and
  `start_progressive_with_sink`/`start_progressive_with_backend_sink` share
  `start_progressive_with_selection` and return `ProgressiveSession`. The
  existing `ProgressiveStart` mpsc wrappers keep their signatures and bodies
  (passing `let _ = tx.send(event)`) but are `#[cfg(test)]` because only tests
  call them after the app migration. `server::Config.events` and
  `media::notify_failed` use the sink at the same call sites/order.
  `ScriptedProgressive` owns the session directly with no mpsc channel; app
  `scripted_progressive_ready` creates a closed async receiver by dropping the
  sender and preserves the scripted fields. `PreparedProgressive.events` and
  `ProgressiveMonitor.events` are `async_util::Receiver<ProgressiveEvent>`;
  `stream.rs` and `seek_progressive_stream` create `unbounded` channels with
  `try_send` sink closures, and `spawn_progressive_monitor` awaits `recv()` so
  `Failed` runs the existing generation-gated `update_in`/closed-view debug
  log and channel close ends the task. Stale monitors now leave on channel
  close or a failed event instead of a 100ms tick; old sessions shut down so
  their worker exits and drops the sink, while a lingering worker can keep a
  stale monitor awaiting until it exits, with no stale UI update. Added
  service test `progressive_sink_receives_failed_event`; no new app UI seam or
  timing test.
  Final tree: fmt and 5-config clippy matrix pass; rustdoc root
  default/frontend-api and member `-D warnings` pass; tests 511 lib + 99 CLI +
  7 doctests, 498 no-default lib, 1,118 member default lib (1 ignored), 1,201
  member `vistora-tests` lib (1 ignored); headless UI 1 pass each: ui 15.47s,
  redesign 161.20s, fallback 11.25s, embedded-open 4.78s; architecture guard
  578 files / 0 violations with 31 fixture tests; size budget 669 files /
  3,995 functions with 7 script tests. README measured counts updated to
  3,995; physical max remained 498, tied by progressive_stream.rs. No new
  internal comments.

### S34 — player transport/mini shared controls

- `[x]` Share exact play/pause and seek back/forward button builders and
  `time_display_controls` between `player_transport.rs` and `player_mini.rs`,
  preserving ids, labels, icons, tooltips, disabled conditions, commands,
  clock colors/duration omission, and outer layouts. Track function headroom.
- Outcome: `player_transport.rs` owns `pub(crate)` `play_pause_button`,
  `seek_back_button`, `seek_forward_button`, and `time_display_controls` with
  exact static ids passed by callers (`player-*`/`mini-*`), primary/ghost
  styles, Play/Pause and RotateCcw/RotateCw icons, seek tooltips, `can_embed`
  and `seek_controls_enabled` disabled checks, `seek_target` ±10s commands,
  TogglePlay handler, and foreground/muted clock order with duration omitted
  when unknown. `transport_controls` keeps Back, play, seek back, seek
  forward, time display, title, and nav insertion indices 1/3/2 while
  dropping duplicate handler/target locals; `mini_transport_row` keeps play,
  seek back, seek forward, time display, episode nav, buffering label,
  flexible spacer, and expand order with duplicate locals/imports removed.
  Function headroom improved: `transport_controls` 84 -> 46 production lines,
  `mini_transport_row` 93 -> 35. Final tree: fmt and 5-config clippy matrix
  pass; rustdoc root default/frontend-api and member `-D warnings` pass;
  tests 511 lib + 99 CLI + 7 doctests, 498 no-default lib, 1,118 member
  default lib (1 ignored), 1,201 member `vistora-tests` lib (1 ignored);
  headless UI 1 pass each: ui 15.48s, redesign 162.05s, fallback 11.25s,
  embedded-open 4.73s; architecture guard 578 files / 0 violations with 31
  fixture tests; size budget 669 files / 3,998 functions with 7 script tests.
  README measured counts updated to 3,998; 498-line physical max unchanged.
  No new internal comments.

### S35 — feature-aware size-budget measurement

- `[x]` Thread `TEST_FEATURES=("vistora-tests",)` through size-budget
  measurement only, leaving guard behavior and default declaration semantics
  unchanged. Resolve module declarations including `#[path]` targets so
  feature-only hook/seam files measure zero production lines/functions without
  blanking production siblings; add fixture tests.
- `[x]` Reconcile README/plan measured file/function/physical counts and update
  S26/S27 notes that previously called this deferred.
- Outcome: `scripts/size-budget.py` defines `TEST_FEATURES =
  ("vistora-tests",)` for measurement only and adds `TestOnlyModuleIndex`,
  which mirrors the guard's `module_declaration_targets` logic (including
  `#[path]` attributes) and recursively inherits test-only status from a
  declaring source module. `measure_tree` builds the index once per root and
  passes it to `measure_file`, whose optional prebuilt-index argument preserves
  the two-argument fixture behavior; `external_module_declarations` still
  defaults to `test_features=()` and `strip_for_measure` is unchanged.
  Verified declarations/targets blank zero production lines/functions for
  `app_serve_test.rs` (`#[path]` feature-only module from `app_playback.rs`),
  `accessors/test_api.rs`, `app_remux/test_seam.rs`,
  `state/search_state/enrichment_test_hook.rs`,
  `app_playback/embedded_html_test_hook.rs`, `pages/home/tests/ui.rs`, and
  nested children of test-only modules such as `pages/home/tests/derive.rs`,
  `pages/home/tests/recommendations.rs`, `app/tests/playback.rs`, and
  `app/tests/shell.rs`; 80 additional test-only files and 726 functions are
  excluded (109 -> 189 test-only files), while production siblings remain
  measured. `scripts/test_size_budget.py` grew from 7 to 12 tests covering
  feature-only siblings, nested inheritance, `#[path]` targets, similar-named
  production siblings, and unchanged default declaration/lexer behavior.
  Final tree: size budget 669 files / 3,272 functions (was 3,998), guard 578
  files / 0 violations with 31 fixture tests, `cargo fmt --all -- --check` and
  `cargo metadata --locked --format-version 1` pass; README measured counts
  updated to 669 files / 3,272 functions, physical max 498 tied by
  progressive_stream.rs and display_title.rs, with the next-largest list
  reconciled in S36.

### S36 — Loop 7 comment-sicko cleanup and physical-line list

- `[x]` Delete the internal `StreamRemuxOutcome` rustdoc; remove the dead
  `parent_module_sources`/`is_external_test_module` helpers left in
  `scripts/size-budget.py`; reconcile the README physical-line list with the
  tied 498-line maximum (`progressive_stream.rs` + `display_title.rs`) and the
  omitted 456-line history service test list entry; update plan claims.
- Outcome: no internal comments or suppressions remain in the Loop 7 scope;
  size-budget retains only the helpers exercised by tests/measurement; README
  physical-line list matches the measured tree (max 498, tied by
  `progressive_stream.rs` and `display_title.rs`). Final controller matrix:
  511 lib + 99 CLI + 7 doctests, 498 no-default lib, 1,118 member default lib
  with 1 ignored, 1,201 member `vistora-tests` lib with 1 ignored, all four
  headless UI suites pass, rustdoc `-D warnings` pass across root default,
  root `frontend-api`, and member, architecture guard 578 files / 0 violations
  with 31 fixture tests, size budget 669 files / 3,272 functions with 12
  fixture tests, Lua 99 + 170 assertions and shell syntax checks pass.

## Loop 7 final measured-state summary (2026-12-19)

All six Loop 7 slices (S31-S36) landed in the working tree without commits.
Final measured state on the completed tree:

- `cargo fmt --all -- --check`: pass.
- `cargo metadata --locked --format-version 1`: pass.
- `python3 scripts/size-budget.py`: OK, 669 files / 3,272 functions;
  `scripts/test_size_budget.py`: 12 fixture tests pass.
- `python3 scripts/check_architecture.py`: OK, 578 files / 0 violations;
  `scripts/test_check_architecture.py`: 31 fixture tests pass.
- README measured counts match the tree: 669 files / 3,272 functions,
  physical max 498 tied by progressive_stream.rs and display_title.rs, and
  the 456-line history service test entry included; S26/S27 deferral notes
  are reconciled.
- Full controller verification: fmt, five clippy configurations, rustdoc
  `-D warnings` across root default/frontend-api/member, root 511 lib + 99
  CLI + 7 doctests, no-default 498, member default 1,118 passed / 1 ignored,
  member `vistora-tests` 1,201 passed / 1 ignored, all four headless UI
  suites, Lua 99 + 170 assertions, and shell syntax checks pass.

## Loop 8 — docs truth, CI gates, policy owners, and file-shape splits

| Slice | Change | Depends on | Primary files |
| --- | --- | --- | --- |
| S37 | Reconcile stale README test counts and doc inventory; fix `deny.toml` package count and stale VPN boundary claim | Loop 7 complete | `README.md`, `docs/vistora-architecture.md`, `deny.toml` |
| S38 | Gate `test_size_budget.py` and documented frontend-api/default member clippy and rustdoc configs in CI | S37 sequential tree | `.github/workflows/ci.yml` |
| S39 | Convert plain lint allows to cfg-expected expects; remove stale internal comments and obsolete guard/size-budget wording | S38 sequential tree | `src/embedded/session.rs`, `src/util.rs`, `src/embedded/session/start/setup.rs`, `crates/playr-vistora/src/services/profile/mod.rs`, `scripts/check_architecture.py`, `scripts/size-budget.py` |
| S40 | Share subtitle/NFO entity decoding behind an explicit policy owner with behavior-pinning tests | S39 sequential tree | `crates/playr-vistora/src/services/entities.rs`, `subtitle_service/clean.rs`, `library_service/nfo.rs` |
| S41 | Move root release query token/key/year/resolution helpers to a shared owner exposed through the backend facade | S40 sequential tree | `src/release/tokens.rs`, `src/release/query.rs`, `src/backend.rs`, VISTORA `display_title.rs`, `title_match.rs` |
| S42 | Extract `EpisodeCard::artwork` and share exact hover/scrim artwork layers with poster cards | S41 sequential tree | `crates/playr-vistora/src/components/episode_card.rs`, `poster_card/card.rs`, shared artwork leaf |
| S43 | Split details loading methods out of `app_loading/search.rs` into a focused details module | S42 sequential tree | `crates/playr-vistora/src/app_loading/search.rs`, `app_loading/details.rs`, `app_loading.rs` |
| S44 | Split collection editing flows out of `app_loading/collections.rs` and move the single-caller filter preset method next to its caller | S43 sequential tree | `crates/playr-vistora/src/app_loading/collections.rs`, `app_loading/collection_editing.rs`, `app_boot/inputs.rs` |
| S45 | Move inline feature-only embedded test seams into the existing test hook module | S44 sequential tree | `crates/playr-vistora/src/app_playback/embedded_html.rs`, `embedded_html_test_hook.rs` |
| S46 | Inline single-caller serve test wrappers, collapse stream-remux script parsing, and share full snapshot fixtures | S45 sequential tree | `crates/playr-vistora/src/app_serve_test.rs`, `player_snapshot.rs`, `player_shell/tests.rs`, `player_snapshot/tests.rs` |
| S47 | Extract details episode play/row helpers and collection membership/new-collection rows | S46 sequential tree | `crates/playr-vistora/src/pages/details_episodes.rs`, `pages/details/collections.rs` |
| S48 | Remove obsolete hero/player re-exports, share skeleton dimensions, pending-remux copy, and statistics panel surface helper | S47 sequential tree | `components/hero.rs`, `pages/player.rs`, `pages/home_sections.rs`, `pages/tv_shows/rails.rs`, `app_remux*.rs`, `state/ui_copy.rs`, `pages/statistics.rs`, `page_chrome.rs` |

Loop 8 backlog for Loop 9: cancellable pending serve and progressive monitor task
handles; embedded polling/IPC task handles; accepted detached-task lifetime
rationale in architecture docs; `spawn_title_search` stage helpers; optional
remux test-seam wrapper helpers; `PreparedStream`/`LocalPrepared` unification;
facade/test-only frame decision and temp-name export pruning; dashboard panel
and media-cover leaf decisions; UI suite rename/merge only after explicit
assertion ownership.

### S37 — docs truth pass

- [x] Reconcile stale README member test counts with the measured tree:
  default member lib run 1,118 passed / 1 ignored and `vistora-tests` member
  lib run 1,201 passed / 1 ignored across the §8.1 table, raw run output, and
  §8.2 summary; keep measured size-budget/architecture/physical-line facts.
- [x] Add `docs/maintainability-plan.md` to README §9.2 documentation
  inventory and the §12.1 docs tree with an accurate description.
- [x] Reconcile the `deny.toml` package-count comment with `Cargo.lock`
  (1,063 `[[package]]` entries) and distinguish it from the checked graph.
- [x] Rewrite the stale VPN-gate paragraph in `docs/vistora-architecture.md`
  to match current enforcement and module paths (`start_embedded` →
  `ensure_preflight` → `ensure_vpn`; pre-checks in `run::serve::magnet` and
  VISTORA `start_served_magnet`; served re-check; `--allow-no-vpn` bypass),
  and replace the stale `playback_service::serve_magnet` / "no subtitles"
  claim with `serve_title` → `embedded::serve_magnet_subtitled`.
- Outcome: documentation/config-comment-only change, no production behavior.
  README member counts verified by running both library suites (`1118 passed;
  0 failed; 1 ignored` default, `1201 passed; 0 failed; 1 ignored`
  `vistora-tests`). README measured facts unchanged and matching script
  output: size-budget OK 669 files / 3,272 functions; architecture guard OK
  578 files / 0 violations; physical max 498 tied by `progressive_stream.rs`
  and `display_title.rs`. `deny.toml` no longer claims 1061 packages.
  `docs/vistora-architecture.md` states the real fail-closed boundary,
  including enforcement inside embedded starts rather than only CLI callers.
  `cargo metadata --locked --format-version 1` and
  `cargo fmt --all -- --check` pass.

### S38 — CI gate coverage

- [x] Add `python3 scripts/test_size_budget.py` to the `check` job beside the
  size-budget and architecture guard scripts.
- [x] Gate root `frontend-api` clippy
  (`cargo clippy --all-targets --locked --features frontend-api -- -D warnings`)
  and rustdoc
  (`RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked --features frontend-api`)
  in the `check` job.
- [x] Gate default-feature `playr-vistora` clippy
  (`cargo clippy -p playr-vistora --all-targets --locked -- -D warnings`) in the
  `vistora` job before the existing `vistora-tests` clippy step.
- [x] Update README §8.2 CI job descriptions to list the new gates; §8.1 and
  local gate commands remain consistent with CI.
- Outcome: `.github/workflows/ci.yml` adds the size-budget self-tests step,
  root `frontend-api` clippy and docs steps, and the default-feature member
  clippy step with no production behavior changes and no unrelated job/step
  changes. README §8.2 documents the new check-job clippy/rustdoc/size-budget
  self-tests gates and the vistora-job default-feature member clippy gate.
  Verification on this tree: `python3 scripts/test_size_budget.py` passed 12
  tests; size-budget OK 669 files / 3,272 functions; architecture guard OK 578
  files / 0 violations; both new clippy gates, the existing `vistora-tests`
  clippy gate, and `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked
  --features frontend-api` pass; `cargo fmt --all -- --check` and
  `cargo metadata --locked --format-version 1` pass; `ci.yml` parses as YAML
  with `check`, `msrv`, `vistora`, and `windows` jobs.

### S39 — suppression, comment, and guard cleanup

- [x] Convert the plain `clippy::missing_const_for_fn` `#[allow]` attributes
  on `play_magnet`, `serve_magnet`, and `serve_magnet_subtitled` in
  `src/embedded/session.rs` to
  `#[cfg_attr(not(feature = "embedded-torrent"), expect(..., reason = ...))]`
  feature-scoped expects, keeping the no-engine-build reason and placing the
  `serve_magnet_subtitled` expect alongside its existing
  `#[cfg(feature = "frontend-api")]` gate.
- [x] Remove stale internal issue narration and cross-module references in
  `src/util.rs` (retaining the unique temp-path/symlink rationale),
  `src/embedded/session/start/setup.rs` (truncated residual comment), and
  `crates/playr-vistora/src/services/profile/mod.rs` (private module doc).
- [x] Remove the obsolete `src/bin/` exclusion from `is_core_source` in
  `scripts/check_architecture.py`, update both `core-vistora` messages to name
  the VISTORA crate (`playr_vistora` or legacy `crate::vistora`), drop
  `src/bin/vistora.rs` from the clean fixture (expected count 8 -> 7), and add
  a `src/bin/tool.rs` violation to `test_core_referencing_vistora_fails`
  (3 violations, fixture test count stays 31).
- [x] Update current-state `src/bin/` claims in `README.md` and
  `docs/vistora-architecture.md`, and reword `scripts/size-budget.py`'s
  `size-budget.toml` description to recorded over-budget entries (currently
  none).
- Outcome: lint/comment/guard/doc-only cleanup with no production behavior
  changes. `src/embedded/session.rs` uses feature-scoped expects that pass all
  four clippy configurations; stale cross-module and issue narration is gone
  from the touched modules. The architecture guard scans root `src/`
  including `src/bin/`,
  updates both rule messages, passes 31 fixture tests and reports 578 files /
  0 violations; size-budget reports 669 files / 3,272 functions and 12 passing
  self-tests. `cargo test --locked --quiet` passes 511 lib, 99 CLI, and 7
  doctests; `cargo test --locked --no-default-features --lib --quiet` passes
  498 tests. `cargo fmt --all -- --check`, `cargo metadata --locked
  --format-version 1`, and grep checks pass. Member/UI suites were not rerun
  because the member change is comment-only and member clippy passes.

### S40 — shared entity decode policy

- [x] Add `crates/playr-vistora/src/services/entities.rs` with
  `EntityPolicy` (`CUE_TEXT`: decode `&nbsp;`, keep NUL numeric refs, no
  span cap; `XML_TEXT`: literal `&nbsp;`, reject NUL numeric refs, semicolon
  index <= 10) and shared `unescape_entities(raw, policy)` declared privately
  from `services/mod.rs`; keep `decode_entity` private.
- [x] Migrate `services/playback/subtitle_service/clean.rs` and
  `services/library/library_service/nfo.rs` to the shared helper and delete
  their local decoders; update NFO tests to call the shared helper.
- [x] Add 7 shared policy tests plus 2 consumer integration tests (subtitle
  conversion cue policy and NFO metadata XML policy) pinning named entities,
  nbsp/NUL differences, decimal/hex prefixes, invalid scalars, overlong
  leading-zero refs, length boundaries, malformed/missing entities,
  `&&amp;`, no double decode, and plain input.
- [x] Reconcile README §8.1 member counts, §8.2 summary counts, §9.1
  size-budget/architecture counts, README §12.3 tree, and the
  `docs/vistora-architecture.md` service tree; physical max remains 498.
- Outcome: shared pure entity decoding policy with no UI/framework
  dependencies and exact CUE/XML behavior preservation; local
  `unescape_entities`/`decode_xml_entities`/`decode_entity` duplicates are
  gone. Verification: default member lib run 1127 passed / 1 ignored (up 9
  tests); `vistora-tests` member lib run 1210 passed / 1 ignored (up 9);
  member clippy default and `vistora-tests` both `-D warnings` clean;
  `RUSTDOCFLAGS="-D warnings" cargo doc -p playr-vistora --no-deps --locked`
  passes; `cargo fmt --all -- --check` and `cargo metadata --locked
  --format-version 1` pass; `python3 scripts/size-budget.py` OK 670 files /
  3,270 functions (from 669 / 3,272); `python3 scripts/check_architecture.py`
  OK 579 files / 0 violations (from 578 / 0); `python3
  scripts/test_size_budget.py` 12 tests pass and `python3
  scripts/test_check_architecture.py` 31 tests pass. Full headless UI suites
  were not rerun because this service-policy slice changes no UI/render
  behavior; the final controller matrix will rerun them.

### S41 — shared release token helpers

- [x] Add private `src/release/tokens.rs` (`mod tokens;` in `src/release.rs`)
  owning shared `TitleToken` (`text`/`start`/`end` byte spans) plus
  `title_tokens`, `token_key`, `four_digit_year`, and `is_resolution_key`,
  preserving delimiter characters, Unicode byte spans, ASCII alphanumeric
  lowercase keys, 1900..=2099 year bounds, and `4k`/`uhd`/`8k` or 3-4 digit
  `p` height resolution matching.
- [x] Re-export `TitleToken`, `title_tokens`, `token_key`, `four_digit_year`,
  and `is_resolution_key` through `playr::backend::release` under
  `#[cfg(feature = "frontend-api")]`, leaving the default root backend surface
  unchanged while root `release/query.rs` uses `super::tokens` directly.
- [x] Migrate root `release/query.rs` and VISTORA `display_title.rs` and
  `title_match.rs` to shared helpers and delete the duplicate delimiter,
  tokenizer, token-key, year, and resolution definitions; keep root
  `QUERY_RELEASE_MARKERS` (`web`/`dl`/`blu`/`ray` included), VISTORA marker
  list, episode-code grammars, title-cleaning policies, and `query_episode`
  behavior separate.
- [x] Add 6 root unit tests in `src/release/tokens.rs` covering delimiter
  boundaries, empty/delimiter-only/leading/trailing input, Unicode byte spans,
  `token_key` ASCII folding, year bounds, and resolution keys; existing release
  query, display-title, and title-match tests pass unchanged.
- [x] Recompute current-state README counts and physical-line list, add
  `release/tokens.rs` to the README source tree, and update measured root test
  counts.
- Outcome: duplicated release token helpers have one shared root owner exposed
  through the `frontend-api` backend facade with exact behavior preservation.
  Verification: root `cargo test --locked --quiet` passes 517 lib + 99 CLI +
  7 doctests; no-default lib 504 passed; frontend-api lib 517 passed; member
  default lib 1127 passed / 1 ignored and `vistora-tests` lib 1210 passed /
  1 ignored; all four headless UI suites pass; five clippy configs
  (`-D warnings`), three rustdoc builds (`-D warnings`), `cargo fmt --all --
  --check`, and `cargo metadata --locked --format-version 1` pass;
  `python3 scripts/size-budget.py` OK 671 files / 3,264 functions (from 670 /
  3,270); `python3 scripts/check_architecture.py` OK 580 files / 0 violations
  (from 579 / 0); `python3 scripts/test_size_budget.py` 12 tests pass and
  `python3 scripts/test_check_architecture.py` 31 tests pass. Physical max is
  498 `progressive_stream.rs` alone; `display_title.rs` dropped to 432 lines.

### S42 — episode artwork and shared hover/scrim layers

- [x] Add shared `artwork_hover_layer(group, cx)` and
  `artwork_scrim(height_fraction, cx)` helpers in
  `components/poster_card/artwork.rs` using `HOVER_BRIGHTEN_ALPHA` and
  `ARTWORK_SCRIM_ALPHA`, re-export both through `components/poster_card.rs`,
  and switch `PosterCard::artwork` to the shared hover and scrim children with
  identical order, styles, ids, handlers, and layout.
- [x] Extract `EpisodeCard::artwork` before `impl RenderOnce` containing the
  artwork frame, shared hover/scrim layers, episode title, hover play overlay,
  watchlist button, optional quick play button, and optional progress; remove
  the now-unused `label_media` clone from `render` while preserving `open_media`
  and `open` clones, focus key/handle, outer card attributes, caption zone,
  and layout.
- [x] Update README §9.1 measured counts to 671 files / 3,267 functions
  (from 3,264) and confirm the physical-line list still matches the tree
  (maximum 498 in `progressive_stream.rs`).
- Outcome: episode and poster cards share the exact hover-brighten and scrim
  artwork layers with unchanged rendered element style, order, ids, handlers,
  and layout. Verification: default member lib 1,127 passed / 1 ignored
  (7.90s test, 16.66s real); `vistora-tests` member lib 1,210 passed / 1
  ignored (30.24s test, 46.66s real); member clippy default and
  `vistora-tests` `-D warnings` pass (5.20s, 5.60s); rustdoc
  `-D warnings` passes (5.54s); all four headless UI suites pass:
  `vistora_ui` 1 passed (15.55s test, 43.34s real), `vistora_redesign_ui`
  1 passed (161.66s test, 167.32s real), `vistora_player_fallback` 1 passed
  (11.09s test, 15.93s real), `vistora_embedded_open` 1 passed (4.68s test,
  10.93s real); `cargo fmt --all -- --check` and `cargo metadata --locked
  --format-version 1` pass (1.29s); `python3 scripts/size-budget.py` OK 671
  files / 3,267 functions (from 671 / 3,264), `python3
  scripts/test_size_budget.py` 12 tests pass; `python3
  scripts/check_architecture.py` OK 580 files / 0 violations, `python3
  scripts/test_check_architecture.py` 31 tests pass. Physical max remains 498
  `progressive_stream.rs`.

### S43 — details loading module split

- [x] Add `crates/playr-vistora/src/app_loading/details.rs` declared as
  `mod details;` in `app_loading.rs` and move `enrich_from_tmdb`,
  `open_details`, and `spawn_details_episodes_load` into an `impl VistoraView`
  block there with unchanged visibility (`open_details` and
  `spawn_details_episodes_load` `pub(crate)`, `enrich_from_tmdb` private),
  signatures, async tasks, generation/apply behavior, and user-facing copy.
- [x] Trim `app_loading/search.rs` to search-only imports and keep
  `spawn_title_search` and the search apply helpers unchanged.
- [x] Reconcile README §9.1 measured counts to 672 files / 3,267 functions and
  architecture guard 581 files / 0 violations (from 671 / 3,267 and 580 / 0),
  verify the physical-line top list still matches the tree (maximum 498
  `progressive_stream.rs`), and add `app_loading/details.rs` to the README
  source tree.
- Outcome: details loading methods now live in the focused
  `app_loading/details.rs` module with exact behavior preservation; `search.rs`
  keeps only title/direct search wiring and apply helpers. Verification:
  `cargo fmt --all -- --check` and `cargo metadata --locked --format-version 1`
  pass (1.47s, 0.58s); member clippy default and `vistora-tests` `-D warnings`
  pass (4.30s, 4.86s); default member lib 1,127 passed / 1 ignored (7.68s test,
  14.84s real); `vistora-tests` member lib 1,210 passed / 1 ignored (30.90s
  test, 45.54s real); rustdoc `-D warnings` passes (5.01s); all four headless
  UI suites pass: `vistora_ui` 1 passed (15.65s test, 50.06s real),
  `vistora_redesign_ui` 1 passed (160.49s test), `vistora_player_fallback` 1
  passed (11.47s test, 35.97s real), `vistora_embedded_open` 1 passed (4.69s
  test, 9.92s real); `python3 scripts/size-budget.py` OK 672 files / 3,267
  functions (from 671 / 3,267), `python3 scripts/test_size_budget.py` 12 tests
  pass; `python3 scripts/check_architecture.py` OK 581 files / 0 violations
  (from 580 / 0), `python3 scripts/test_check_architecture.py` 31 tests pass.
  Root clippy and tests were not rerun because no root source files changed.

### S44 — collection editing and filter preset move

- [x] Add `crates/playr-vistora/src/app_loading/collection_editing.rs`
  declared as `mod collection_editing;` in `app_loading.rs` and move
  `create_collection_from_input`, `apply_collection_rename`, and
  `confirm_collection_delete` into an `impl VistoraView` block there with
  `pub(super)` visibility and byte-equivalent bodies, signatures, async
  mutation flow, confirmation clearing, status copy, and navigation behavior.
- [x] Expose only `pub(super)` on shared `collections.rs` plumbing called from
  the sibling module (`MutationOutcome` and its fields, `mutate_and_reload`,
  `spawn_collection_mutation`), preserving `handle_collection_action`
  dispatch, membership mutations, and tests, and trim unused imports.
- [x] Move the single-caller `submit_filter_preset_name` from `collections.rs`
  into `app_boot/inputs.rs` beside `new_filter_preset_input` as a private
  method with exact `raw_input_value`/`catalog_filters`/
  `persist_filter_preset`/`clear_input`/`cx.notify()` behavior.
- [x] Reconcile README §9.1 measured counts to 673 files / 3,267 functions and
  architecture guard 582 files / 0 violations (from 672 / 3,267 and 581 / 0),
  verify the physical-line top list still matches the tree (maximum 498
  `progressive_stream.rs`), and add `app_loading/collection_editing.rs` to the
  README source tree.
- Outcome: collection create/rename/delete flows live in the focused sibling
  `app_loading/collection_editing.rs` module with exact behavior preservation;
  `collections.rs` keeps action dispatch, membership mutations, and shared
  mutation plumbing with minimal `pub(super)` visibility; the filter preset
  submit handler sits next to its sole caller in `app_boot/inputs.rs`.
  Verification: `cargo fmt --all -- --check` and `cargo metadata --locked
  --format-version 1` pass (1s, 1s); member clippy default and `vistora-tests`
  `-D warnings` pass (6s, 6s); default member lib 1,127 passed / 1 ignored
  (7.97s test, 18s real); `vistora-tests` member lib 1,210 passed / 1 ignored
  (30.53s test, 46s real); rustdoc `-D warnings` passes (5s); all four headless
  UI suites pass: `vistora_ui` 1 passed (15.51s test, 32s real),
  `vistora_redesign_ui` 1 passed (161.88s test, 169s real),
  `vistora_player_fallback` 1 passed (11.54s test, 23s real),
  `vistora_embedded_open` 1 passed (4.86s test, 10s real); `python3
  scripts/size-budget.py` OK 673 files / 3,267 functions (from 672 / 3,267),
  `python3 scripts/test_size_budget.py` 12 tests pass; `python3
  scripts/check_architecture.py` OK 582 files / 0 violations (from 581 / 0),
  `python3 scripts/test_check_architecture.py` 31 tests pass. Physical max
  remains 498 `progressive_stream.rs`. Root clippy and tests were not rerun
  because no root Rust source files changed.

### S45 — embedded test seam extraction

- [x] Move the `#[cfg(feature = "vistora-tests")] impl VistoraView` block
  out of `crates/playr-vistora/src/app_playback/embedded_html.rs` into the
  existing feature-only `embedded_html_test_hook.rs` module without a
  duplicate cfg attribute, preserving all six public seam signatures,
  modifiers, rustdoc, state mutations, `MediaRef`/`PlayerUiState` fixtures,
  async IPC channel creation, `ServeCloseHandle::none()`, and status/latch
  behavior.
- [x] Add sibling module-relative imports for `VistoraView`, `Page`,
  `MediaRef`, and `PlayerUiState` in `embedded_html_test_hook.rs`, leave
  `write_error_override` and `webview_ok_override` unchanged, and keep all
  existing production imports in `embedded_html.rs` since each remains used
  there (clippy `-D warnings` clean with the feature off and on).
- [x] Reconcile README §9.1 measured counts to 673 files / 3,261 functions
  (from 673 / 3,267; the six feature-only seam methods now measure zero
  production functions) and architecture guard 582 files / 0 violations,
  verify the physical-line top list still matches the tree (maximum 498
  `progressive_stream.rs`), and append this slice section without altering
  earlier plan sections.
- Outcome: the six inline feature-only embedded UI-test seams live in the
  existing `embedded_html_test_hook.rs` test-hook module beside the two
  environment override hooks, leaving production `embedded_html.rs` free of
  the inline test impl with behavior and public seam signatures unchanged.
  Verification: `cargo fmt --all -- --check` and `cargo metadata --locked
  --format-version 1` pass (1s, 0s); member clippy default and `vistora-tests`
  `-D warnings` pass (5s, 10s); default member lib 1,127 passed / 1 ignored
  (7.97s test, 17s real); `vistora-tests` member lib 1,210 passed / 1 ignored
  (29.92s test, 45s real); rustdoc `-D warnings` passes (5s); all four headless
  UI suites pass: `vistora_ui` 1 passed (15.41s test, 53s real),
  `vistora_redesign_ui` 1 passed (161.77s test, 168s real),
  `vistora_player_fallback` 1 passed (11.31s test, 25s real),
  `vistora_embedded_open` 1 passed (4.67s test, 10s real); `python3
  scripts/size-budget.py` OK 673 files / 3,261 functions (from 673 / 3,267),
  `python3 scripts/test_size_budget.py` 12 tests pass; `python3
  scripts/check_architecture.py` OK 582 files / 0 violations (from 582 / 0),
  `python3 scripts/test_check_architecture.py` 31 tests pass. Physical max
  remains 498 `progressive_stream.rs`. Root clippy and tests were not rerun
  because no root Rust source files changed.

### S46 — serve seam and snapshot fixture cleanup

- [x] Inline the six single-caller serve test wrappers (`queue`, `deliver`,
  `reset`, `queue_stream_remux`, `deliver_stream_remux`,
  `stream_remux_result`) into `test_queue_serve_outcome`,
  `test_deliver_pending_serve_outcome`, `test_reset_serve_outcomes`,
  `test_queue_stream_remux_result`, and
  `test_deliver_pending_stream_remux_outcome`, preserving locking, state
  clears, activation, `try_send`, and parse-before-delivery behavior while
  keeping public `test_*` signatures unchanged.
- [x] Collapse `StreamRemuxScript::Ok`/`Err` into
  `Immediate(Result<PathBuf, String>)`, share
  `parse_stream_remux_result(kind, payload)` for `ok`/`error` across
  `parse_stream_remux` and pending delivery with the exact
  `unknown scripted stream-remux kind` and
  `unknown scripted stream-remux result kind` panic strings, map
  `Immediate(result)` directly in `take_stream_remux_outcome`, and delete the
  dead `"failed"` arm / `ServeFailure::other` script use after confirming zero
  callers repo-wide.
- [x] Update public seam docs to list the exact serve kinds (`pending`,
  `serving`, `external_only`, `failed_no_match`, `failed_vpn`, `dropped`) and
  stream-remux kinds (`ok`, `error`, `pending`, `progressive`,
  `progressive-error`), including pending stream-remux `ok`/`error` payloads.
- [x] Add the shared
  `#[cfg(any(test, feature = "vistora-tests"))] pub(crate) const fn
  snapshot_fixture(position, error_code, video_width, video_tracks)` in
  `player_snapshot.rs`, rebuild `app_serve_test::polled_snapshot` from it as a
  `const fn` using local field overrides, remove the local literals from
  `player_shell/tests.rs` and `player_snapshot/tests.rs`, and point
  `player_shell/snapshot.rs`, `player_shell/fallback.rs`, and
  `player_snapshot/tests.rs` at the shared owner.
- [x] Reconcile README §9.1 measured counts to 673 files / 3,262 functions
  (from 673 / 3,261), verify architecture guard 582 files / 0 violations (from
  582 / 0), verify the physical-line top list still matches the tree (maximum
  498 `progressive_stream.rs`), and append this slice section without altering
  earlier plan sections.
- Outcome: serve test seams inline their single-caller wrappers with unchanged
  locking, clearing, activation, and send behavior; stream-remux script parsing
  shares one `ok`/`error` result parser under the collapsed `Immediate` arm and
  the unsupported `failed` kind is gone; one feature/test-gated
  `snapshot_fixture` in `player_snapshot.rs` backs all three full snapshot
  builders and the existing `player_shell` snapshot tests. `polled_snapshot`
  remains `const fn` by constructing the fixture into a mutable local and
  applying field overrides (the FRU form hits E0493 const destructor
  evaluation). Verification: `cargo fmt --all -- --check` and `cargo metadata
  --locked --format-version 1` pass (1.24s, 0.49s); member clippy default and
  `vistora-tests` `-D warnings` pass (5.04s, 4.74s); default member lib 1,127
  passed / 1 ignored (7.97s test, 18.88s real); `vistora-tests` member lib
  1,210 passed / 1 ignored (30.21s test, 46.73s real); rustdoc `-D warnings`
  passes (5.51s); all four headless UI suites pass: `vistora_ui` 1 passed
  (15.67s test, 39.37s real), `vistora_redesign_ui` 1 passed (160.43s test,
  166.14s real), `vistora_player_fallback` 1 passed (11.12s test, 16.40s
  real), `vistora_embedded_open` 1 passed (4.70s test, 9.90s real); `python3
  scripts/size-budget.py` OK 673 files / 3,262 functions (from 673 / 3,261),
  `python3 scripts/test_size_budget.py` 12 tests pass; `python3
  scripts/check_architecture.py` OK 582 files / 0 violations (from 582 / 0),
  `python3 scripts/test_check_architecture.py` 31 tests pass. Physical max
  remains 498 `progressive_stream.rs`. Root clippy and tests were not rerun
  because no root Rust source files changed.

### S47 — details episode and collection row helpers

- [x] Extract private
  `episode_play_button(media, episode, on_play) -> Option<Button>` in
  `crates/playr-vistora/src/pages/details_episodes.rs` containing
  `series_play_enabled`, `episode_play_media`, the `PlayHandler` clone, and the
  exact `episode-play-{season}-{episode}` ghost/small `Play` button with
  `IconName::Play`, preserving condition and order through
  `if let Some(button) = episode_play_button(media, episode, context.on_play)`.
- [x] Extract private `collection_membership_row` and `new_collection_row`
  helpers in `crates/playr-vistora/src/pages/details/collections.rs` preserving
  the exact membership row (`details-collection-{collection.id}`,
  `collection_toggle_label(is_member)`, `ToggleMember(media, collection.id)`)
  and new-collection row (`details-collection-new-name` input,
  `details-collection-create`, `"New collection"`, `CreateAndAdd(media)`),
  including wrappers, styles, child order, cloned handlers/media, and creation
  order while reducing `collections_section`.
- [x] Reconcile README §9.1 measured counts to 673 files / 3,265 functions
  (from 673 / 3,262), verify architecture guard 582 files / 0 violations (from
  582 / 0), verify the physical-line top list still matches the tree (maximum
  498 `progressive_stream.rs`), and append this slice section without altering
  earlier plan sections.
- Outcome: episode rows build their conditional play button through one private
  helper with the same `series_play_enabled` condition, `episode_play_media`
  resolution, handler clone, id, ghost/small style, play icon, label, and click
  action; collection rows build their membership and new-collection rows
  through two private helpers with the same wrappers, styles, ids, labels,
  child order, cloned handlers/media, and actions, and `collections_section`
  keeps its header, empty message, iteration order, and final creation row.
  Production line counts are 22 for `episode_play_button`, 86 for
  `render_episode_row`, 38 for `collection_membership_row`, 34 for
  `new_collection_row`, and 40 for `collections_section` (all with headroom
  below 100). Verification: `cargo fmt --all -- --check` and `cargo metadata
  --locked --format-version 1` pass (1.225s, 0.453s); member clippy default and
  `vistora-tests` `-D warnings` pass (4.068s, 5.489s); default member lib 1,127
  passed / 1 ignored (8.72s test, 16.213s real); `vistora-tests` member lib
  1,210 passed / 1 ignored (30.18s test, 42.430s real); rustdoc `-D warnings`
  passes (5.017s); all four headless UI suites pass: `vistora_ui` 1 passed
  (15.70s test, 58.152s real), `vistora_redesign_ui` 1 passed (160.15s test,
  165.695s real), `vistora_player_fallback` 1 passed (11.18s test, 16.385s
  real), `vistora_embedded_open` 1 passed (4.64s test, 9.628s real); `python3
  scripts/size-budget.py` OK 673 files / 3,265 functions (from 673 / 3,262),
  `python3 scripts/test_size_budget.py` 12 tests pass; `python3
  scripts/check_architecture.py` OK 582 files / 0 violations (from 582 / 0),
  `python3 scripts/test_check_architecture.py` 31 tests pass. Physical max
  remains 498 `progressive_stream.rs`. Root clippy and tests were not rerun
  because no root Rust source files changed.

### S48 — UI leaf cleanup

- [x] Delete the obsolete `progress_caption` re-export from
  `crates/playr-vistora/src/components/hero.rs` and update
  `components/hero/content.rs` and `components/hero/tests.rs` to import
  `crate::state::ui_copy::progress_caption` directly; delete the obsolete
  `render_mini` re-export from `pages/player.rs` and call
  `pages::player_mini::render_mini` directly from `app_render/page_shell.rs`.
- [x] Move the episode-card and skeleton dimensions into
  `crates/playr-vistora/src/components/states.rs` as `pub(crate)` constants
  with `#[must_use] pub(crate) const fn skeleton_dims(narrow: bool) -> (usize, f32)`
  and `episode_card_width_rems(narrow: bool) -> f32`; migrate
  `pages/home_sections.rs` and `pages/tv_shows/rails.rs` to the helpers while
  keeping each module's wrapper markup, ids, and loading copy unchanged.
- [x] Add `state::ui_copy::preparing_for_player_label(title: &str) -> String`
  for the exact `Preparing “<title>” for the built-in player…` copy with a unit
  test pinning `"Arrival"`; replace both duplicate `format!` calls in
  `app_remux.rs` and `app_remux/stream.rs`.
- [x] Add `components::page_chrome::stat_panel(cx: &App) -> gpui_kit::Div` for
  the shared `v_flex().p_4().rounded_lg().bg(secondary).border_1().border_color(border)`
  surface; reuse it in `stat_card`, the statistics completion fallback,
  `breakdown_pair` watched/genres panels, and `monthly_section`/`yearly_section`
  while leaving the `div()`-based `coverage_panel`/`series_panel` and `p_3`
  untracked note unchanged.
- [x] Reconcile README §8.1 member counts (1,127 -> 1,128 default; 1,210 ->
  1,211 `vistora-tests`), §8.2 summary, and §9.1 measured counts (673 files /
  3,265 -> 3,269 functions; architecture 582 files / 0 violations unchanged),
  update the physical-line list's final entry from 446
  `pages/statistics.rs` to 443
  `services/playback/remux_service/progressive.rs` (statistics.rs is now 421
  lines; max remains 498 `progressive_stream.rs`), and append this slice
  without altering earlier plan sections.
- Outcome: no obsolete `hero::progress_caption` or `player::render_mini`
  re-exports remain; both skeleton rails consume one shared dimensions owner
  with exact wide/narrow values (card widths 16.875/13.5, poster widths
  11.875/8.75, counts 4/2) and unchanged wrapper markup; both pending-remux
  status calls share one exact-copy helper including curly quotes and ellipsis;
  the statistics surface helper preserves the same `v_flex` styling surface,
  child order, and layout, with no container conversion for the `div()`-based
  or `p_3` panels. Production behavior and rendered output are unchanged.
  Verification: `cargo fmt --all -- --check` and `cargo metadata --locked
  --format-version 1` pass; member clippy default and `vistora-tests`
  `-D warnings` pass (5.24s, 5.71s); default member lib 1,128 passed / 1 ignored
  (8.13s test); `vistora-tests` member lib 1,211 passed / 1 ignored (30.70s
  test); rustdoc `-D warnings` passes (5.49s); all four headless UI suites pass:
  `vistora_ui` 1 passed (15.66s), `vistora_redesign_ui` 1 passed (166.57s),
  `vistora_player_fallback` 1 passed (11.22s), `vistora_embedded_open` 1 passed
  (4.68s); `python3 scripts/size-budget.py` OK 673 files / 3,269 functions (from
  673 / 3,265), `python3 scripts/test_size_budget.py` 12 tests pass (0.017s);
  `python3 scripts/check_architecture.py` OK 582 files / 0 violations (from
  582 / 0), `python3 scripts/test_check_architecture.py` 31 tests pass (1.998s).
  Root clippy and tests were not rerun because no root Rust source files
  changed.

### S49 — Loop 8 comment-sicko cleanup

- [x] Remove the accepted flagged internal comments in `src/util.rs`
  (private `COMMAND_EXISTS_TIMEOUT` and `TEMP_COUNTER` docs, `PreviewPolicy`
  enum/variant docs, `pub(crate)` `title_score`/`describe` docs, private
  `path_has_command` doc, and `pub(crate)` `windows_program_on_path` doc);
  rewrite `FileMode` rustdoc to keep the public API contract without the
  internal `owner_only` refactor-history clause; retain the module doc,
  public rustdoc, and the retained `unique_temp_path`/`error_line`/
  `is_unsupported`/`known_program_path` rationale docs.
- [x] Delete the private module doc line from `src/release/tokens.rs` while
  keeping all public item/field rustdoc required by re-exported APIs.
- [x] Remove the `let _ = (subtitle_lang, subtitle_error);` cfg-discard
  workaround: gate `SetupArtifacts`'s `subtitle_lang`/`subtitle_error` fields
  and construction on `feature = "frontend-api"`, drop `subtitle_lang` from
  `SelectedMedia` and `resolve_subtitle`/`select_media` tuple plumbing, derive
  it in `setup_session` from the chosen subtitle file's name via
  `crate::embedded::subtitle::subtitle_lang_tag` only under `frontend-api`
  before moving `subtitle` into `fetch_chosen_subtitle`, take only
  `.await.0` without the feature, and cfg-destructure `SetupArtifacts` in
  `start_server_and_session`.
- [x] Reconcile current-state doc trees and claims: add `src/backend.rs` and
  `src/temp_names.rs` plus the six missing member entries
  (`services/string_recents.rs`, `services/catalog/episode_label.rs`,
  `state/load_state.rs`, `state/ui_copy.rs`,
  `app_playback/embedded_html_test_hook.rs`,
  `state/search_state/enrichment_test_hook.rs`) to README §12.2/§12.3; add
  the missing member top-level/state/page/service entries and accurate
  descriptions to `docs/vistora-architecture.md`; state the CI `vistora`
  job's default/`vistora-tests` clippy, rustdoc, xvfb library tests, and four
  xvfb UI suites; replace the stale VLC/mpv-design transport claim with the
  embedded WebView transport plus explicit external-player handoff status.
  Leave historical Loop 1-7 and S37-S48 sections untouched.
- [x] Append this slice without a Loop 8 final summary (controller runs the
  final matrix).
- Outcome: accepted comment-sicko/no-comments findings are applied with no
  runtime behavior changes: flagged internal docs are deleted, `FileMode`
  rustdoc retains only the public contract, the private `tokens.rs` module doc
  is gone, the cfg-discard workaround is replaced by feature-gated artifact
  fields and derivation with identical selected-subtitle language-tag
  behavior, and current-state README/architecture trees and CI/player claims
  match the tree. Verification: grep checks pass (no flagged `util.rs`
  narration, no `tokens.rs` `//!` doc, no discard workaround, all documented
  paths exist); `cargo fmt --all -- --check` and `cargo metadata --locked
  --format-version 1` pass; root clippy `-D warnings` passes default
  all-targets, `--no-default-features --lib`, and `--features frontend-api
  --all-targets`; root tests pass 517 lib + 99 CLI + 7 doctests,
  `--no-default-features --lib` 504, and `--features frontend-api --lib` 517;
  root rustdoc `-D warnings` passes default and `--features frontend-api`;
  `python3 scripts/test_check_architecture.py` 31 tests pass,
  `scripts/check_architecture.py` 582 files / 0 violations,
  `scripts/size-budget.py` 673 files / 3,269 functions, and
  `scripts/test_size_budget.py` 12 tests pass. README live test counts and
  measured counts match. Member/UI suites were not rerun because member Rust
  is untouched; the controller will rerun the full matrix.

## Loop 8 final measured-state summary (2026-12-20)

All thirteen Loop 8 slices (S37-S49) landed in the working tree without
commits. Final measured state on the completed tree:

- `cargo fmt --all -- --check` and `cargo metadata --locked --format-version 1`:
  pass.
- Clippy `-D warnings` passes for root default all-targets, root
  `--no-default-features --lib`, root `--features frontend-api --all-targets`,
  member default all-targets, and member `--features vistora-tests`
  all-targets.
- Tests pass: root 517 lib + 99 CLI + 7 doctests; root no-default lib 504;
  root `frontend-api` lib 517; member default lib 1,128 passed / 1 ignored;
  member `vistora-tests` lib 1,211 passed / 1 ignored.
- Rustdoc `-D warnings` passes for root default, root `--features frontend-api`,
  and member `playr-vistora`.
- `python3 scripts/check_architecture.py`: OK, 582 files / 0 violations;
  `scripts/test_check_architecture.py`: 31 fixture tests pass.
- `python3 scripts/size-budget.py`: OK, 673 files / 3,269 functions;
  `scripts/test_size_budget.py`: 12 fixture tests pass. README measured
  counts and physical-line list match the tree: max 498
  (`progressive_stream.rs`), followed by 493, 491, 487, 476, 471, 458, 456,
  450, 450, 448, 443.
- Headless UI suites all pass one test each: `vistora_ui` 15.94s,
  `vistora_redesign_ui` 162.87s, `vistora_player_fallback` 11.52s,
  `vistora_embedded_open` 4.90s.
- VLC Lua tests pass 99 + 170 assertions; `scripts/install.sh` and
  `packaging/vlc/install.sh` pass `sh -n`.

## Loop 9 — async task lanes, cancellable serve, and remaining seam owners

| Slice | Change | Depends on | Primary files |
| --- | --- | --- | --- |
| S50 | Store and drop player polling/IPC task handles in player shell state; cancel on terminate/install/replacement; update fixtures and lifecycle tests | Loop 8 complete | `app_player/polling.rs`, `app_player/ipc.rs`, `player_shell/mod.rs`, `player_shell/state.rs`, fixtures/tests |
| S51 | Store and drop progressive monitor task handle; cancel on cleanup/end/replacement; update fixtures and tests | S50 sequential tree | `app_remux/progressive_control.rs`, `player_shell/mod.rs`, `player_shell/state.rs`, fixtures/tests |
| S52 | Make pending serve work cooperatively cancellable and promptly release its task/receiver on supersede/close; stop further candidate/engine phases; close any late served handle | S51 sequential tree | `app_playback/serve.rs`, `services/playback/playback_service/{serve,requests,attempts}.rs`, `services/playback/playback_service.rs`, scripted seam/tests |
| S53 | Split `spawn_title_search` async stages into focused helpers preserving cancellation, revision, and apply semantics | S52 sequential tree | `app_loading/search.rs`, search state tests/UI search flows |
| S54 | Unify duplicate remux prepared-result enums in `app_remux/stream.rs` | S53 sequential tree | `app_remux/stream.rs`, `app_remux.rs`, remux tests |
| S55 | Decide and encode remaining root facade/test-only surface: gate unused moderation frame helpers as tests-only and prune unconsumed temp-name facade exports with docs/count reconciliation | S54 sequential tree | `src/moderation_provider.rs`, `src/moderation_provider/frames.rs`, `src/backend.rs`, README/docs/tests |
| S56 | Record accepted detached-task lifetime rationale in architecture docs and reconcile live README/doc claims and the physical-line list | S55 sequential tree | `docs/vistora-architecture.md`, README/plan |
| S57 | Apply Loop 9 comment-sicko findings: remove flagged private docs and false ratchet claim, correct architecture task-lifetime policy details, and reconcile stale README current-state claims | S56 sequential tree | `app_playback/embedded.rs`, `player_shell/tests/lifecycle/reset_inventory.rs`, `docs/vistora-architecture.md`, README/plan |

Loop 9 backlog for Loop 10: shared portrait/media-cover fallback leaf; remaining
near-cap production function helpers (`pages/collection.rs::member_tile`,
`components/search_panel.rs::render_query_body`, `app_persistence.rs` worker
spawn duplication); UI suite rename/merge only after explicit assertion
ownership; final polish only where it earns its place.

### S50 — player task handles

- [x] Add `pub(crate)` `player_poll_task: Option<gpui_kit::Task<()>>` and
  `player_ipc_task: Option<gpui_kit::Task<()>>` fields to `PlayerShellState`
  and initialize both to `None` in `new_player_ctl` and
  `player_shell_state_fixture`.
- [x] Store the poll task in `start_player_polling` and the IPC task in
  `start_player_ipc_task` instead of detaching them, preserving the exact
  polling cadence, snapshot application, session-generation checks, IPC
  message handling, session rejection, `keep_running` loop, and receiver
  `take()` behavior.
- [x] Clear and drop both task handles in `terminate_embedded_session` and
  `install_webview` before installing a new WebView/IPC receiver, covering
  reset, supersede, present-not-embeddable, failure, and replacement teardown
  paths through `terminate_embedded_session`.
- [x] Update lifecycle and reset-inventory state tests to seed and assert both
  task handles clear, add `vistora-tests` GPUI coverage proving replacing a
  stored task cancels the previous task, terminate cancels both stored tasks,
  and `start_player_polling` / `start_player_ipc_task` store handles until
  terminate drops the IPC receiver, and reconcile README §8.1/§8.2 member test
  counts.
- Outcome: polling and IPC tasks are owned by `PlayerShellState` instead of
  running detached; replacing a handle, terminating a session, or installing a
  new WebView drops the GPUI `Task`, cancelling the task future promptly and
  releasing the IPC receiver/timer. Polling interval, snapshot parsing and
  application, generation checks, and `player_polling` flag semantics are
  unchanged; IPC dispatch, stale-session rejection, `keep_running`, and
  `player_ipc_rx.take()` are unchanged. `install_webview` clears previous task
  handles before installing the new WebView/IPC receiver; direct unit testing of
  `install_webview` is impractical without constructing an `Entity<WebView>`
  (requires a real Wry build), so state fixture and GPUI tests cover
  terminate/reset/supersede/present-not-embeddable and replacement cancellation,
  and the headless embedded-open suite passes. Measured production size
  unchanged at 673 files / 3,269 functions; architecture guard unchanged at 582
  files / 0 violations. Verification: `cargo fmt --all -- --check` and
  `cargo metadata --locked --format-version 1` pass; member clippy `-D warnings`
  passes default all-targets (5.14s) and `--features vistora-tests
  --all-targets --locked` (5.50s); default member lib 1,128 passed / 1 ignored
  (10.00s test, 17.10s real); member `vistora-tests` lib 1,213 passed / 1
  ignored (30.87s test, 48.73s real); member rustdoc `-D warnings` passes
  (5.54s); all four headless UI suites pass under `DISPLAY=:0`: `vistora_ui`
  1 passed (15.31s), `vistora_redesign_ui` 1 passed (172.94s test, 181.08s
  real), `vistora_player_fallback` 1 passed (11.33s), `vistora_embedded_open`
  1 passed (4.77s); `python3 scripts/test_check_architecture.py` 31 pass
  (2.063s), `python3 scripts/check_architecture.py` 582 files / 0 violations,
  `python3 scripts/size-budget.py` 673 files / 3,269 functions,
  `python3 scripts/test_size_budget.py` 12 pass (0.020s). Root Rust source files
  untouched; root clippy/tests not rerun. README §8.1/§8.2 member test counts
  updated 1,211 -> 1,213 (`vistora-tests`); default 1,128 unchanged.

### S51 — progressive monitor task handle

- [x] Add `pub(crate)` `progressive_monitor_task: Option<gpui_kit::Task<()>>`
  to `PlayerShellState` and initialize it to `None` in `new_player_ctl` and
  `player_shell_state_fixture`.
- [x] Change `spawn_progressive_monitor` to return the spawned
  `gpui_kit::Task<()>` without detaching, preserving the exact event receive,
  `ProgressiveEvent::Failed` handling, `update_in`, serve+seek generation
  guard, closed-view debug message, and `fail_progressive_stream` call; store
  the handle in `finish_progressive_stream` and `seek_progressive_stream` so
  assignment replaces and drops any old task. Explicitly clear the old handle
  when `seek_progressive_stream` takes and shuts down the old stream before
  starting the replacement, covering replacement startup failure paths.
- [x] Clear and drop the handle in `cleanup_tracked_remux` (inherited by
  `fail_progressive_stream`), `finish_progressive_at_end`, `reset_session`,
  and `supersede_previous`. Leave `terminate_embedded_session` and
  `install_webview` unchanged after tracing the async
  `spawn_open_embedded_player_url`/`finish_embedded_open` flow: on a
  successful open, `finish_embedded_open` and `install_webview` run after
  `finish_progressive_stream` stores the current monitor, so clearing there
  would cancel the live monitor; on HTML-write failure,
  `fail_embedded_html_prepare` calls `terminate_embedded_session` after the
  monitor starts, so blanket clearing there would also drop the live monitor.
- [x] Update lifecycle, reset-inventory, and embedded fixtures/tests for the
  new field; add GPUI coverage proving replacing, cleanup, reset, and
  supersede cancel a stored pending progressive monitor task and proving a
  stale seek-generation failure is ignored while a current-generation failure
  still surfaces; extend the progressive fallback UI flows to assert monitor
  handle presence and clearing on end/replay/Back; reconcile README §8.1/§8.2
  member test counts.
- Outcome: progressive monitor tasks are owned by `PlayerShellState` instead
  of running detached, so cleanup, end-of-stream, seek/replacement, reset, and
  supersede promptly drop the GPUI `Task` and cancel the monitor future without
  waiting for the old progressive server thread to drop its event sender. The
  monitor logic and generation guard are unchanged. `terminate_embedded_session`
  and `install_webview` were deliberately left without blanket monitor
  clearing after tracing the async embedded-open path. Tests: default member
  lib 1,128 passed / 1 ignored (7.79s test, 8.67s real); member `vistora-tests`
  lib 1,215 passed / 1 ignored (31.05s test, 32.01s real); all four headless
  UI suites pass under `DISPLAY=:0`: `vistora_ui` 1 passed (15.57s),
  `vistora_redesign_ui` 1 passed (160.45s test, 169.84s real),
  `vistora_player_fallback` 1 passed (11.34s), `vistora_embedded_open`
  1 passed (4.74s). Measured production size unchanged at 673 files / 3,269
  functions; architecture guard unchanged at 582 files / 0 violations.
  Verification: `cargo fmt --all -- --check` and `cargo metadata --locked
  --format-version 1` pass; member clippy `-D warnings` passes default
  all-targets (4.59s) and `--features vistora-tests --all-targets --locked`
  (4.52s); member rustdoc `-D warnings` passes (4.94s);
  `python3 scripts/test_check_architecture.py` 31 pass (1.951s),
  `python3 scripts/check_architecture.py` 582 files / 0 violations,
  `python3 scripts/size-budget.py` 673 files / 3,269 functions,
  `python3 scripts/test_size_budget.py` 12 pass (0.017s). Root Rust source
  files untouched; root clippy/tests not rerun. README §8.1/§8.2 member test
  counts updated 1,213 -> 1,215 (`vistora-tests`); default 1,128 unchanged.

### S52 — cancellable pending serve

- [x] Add cloneable `ServeCancel` (`Arc<AtomicBool>` with `new`, `cancel`,
  `is_cancelled`, and a `pub(super)` `flag` accessor for the root cancellable
  engine calls) in `playback_service/requests.rs` and re-export it through
  `playback_service.rs`; keep `ServeTitleRequest`'s fields, derive, and equality
  semantics unchanged by passing cancellation separately to `serve_title`.
- [x] Thread cancellation through `serve_title`/`serve_title_on_thread`,
  `run_attempt_sequence`, `run_candidates`, `search_title_hits`, and
  `run_archive_fallback`: use `search_torrent_group_cancellable` and
  `search_archive_cancellable` for both archive fallback paths, check the token
  at entry, before and after searches, before/after archive fallback, between
  candidates, and before emitting any outcome; stop without delivering
  failure/success when cancelled, close any late `AcceptedHit::Served` handle,
  and skip `hold_served` when already cancelled. Preserve all non-cancelled
  logs, errors, fallback/too-large/VPN semantics, and `hold_served` close/recheck
  behavior.
- [x] Add `serve_cancel: Option<playback_service::ServeCancel>` and
  `serve_pending_task: Option<gpui_kit::Task<()>>` to `PlayerShellState` and
  initialize both to `None` in `new_player_ctl` and
  `player_shell_state_fixture`. Add `cancel_pending_serve` (cancels/takes the
  token and drops the stored task handle) and call it on every serve-generation
  bump path: `reset_session`, `supersede_previous`, `present_not_embeddable`,
  and `open_embedded_player`. In `begin_serve`, create/store the token before
  starting work, pass the token to the start closure, and store the rx await
  task in `serve_pending_task` without detaching. Route worker outcomes through
  `forward_serve_outcome`, which closes a late `ServeOutcome::Serving` close
  handle and drops the outcome without sending when cancelled; clear the token
  and detach the finished task when a current outcome is applied. Preserve the
  scripted seam (`test_serve::activate(script, tx)`), including current pending
  delivery. Add `impl Drop for PlayerShellState` to cancel pending serve on view
  drop; the build has no partial-move conflicts.
- [x] Update lifecycle, reset-inventory, embedded, and fixture state tests for
  the new fields; add GPUI coverage proving reset, supersede,
  present-not-embeddable, and state drop cancel the stored token and task.
  Add service tests for a pre-cancelled `serve_title` (no callback) and
  cancellation between candidates, plus a callback-forwarding test proving
  cancelled outcomes are not sent and current outcomes are. Extend the scripted
  `tv_details` UI flow to deliver a late serving outcome after Back, assert
  Details/player state is unaffected with no live served session, and confirm a
  current pending serving outcome still applies; keep all existing scripted
  serve flows passing.
- [x] Reconcile README §8.1/§8.2 member test counts (default 1,128 -> 1,131;
  `vistora-tests` 1,215 -> 1,219), §9.1 measured counts (673 files / 3,269 ->
  3,280 functions), and the physical-line list (lifecycle.rs 461 enters top
  list; max remains 498). Append this slice without altering earlier sections.
- Outcome: pending serve is cooperatively cancellable end to end, and
  supersede/reset/close/view-drop cancel pending searches/candidates, drop the
  stored rx task to release its receiver promptly, and close late served
  handles without leaking a session or surfacing stale outcomes. Existing
  non-cancelled serve behavior and scripted seam signatures are unchanged.
  Measured production size 673 files / 3,280 functions (from 673 / 3,269);
  architecture guard 582 files / 0 violations. Verification: `cargo fmt --all
  -- --check` and `cargo metadata --locked --format-version 1` pass; member
  clippy `-D warnings` passes default all-targets (3.98s) and `--features
  vistora-tests --all-targets --locked` (4.41s); default member lib 1,131
  passed / 1 ignored (8.27s test); member `vistora-tests` lib 1,219 passed / 1
  ignored (31.49s test); member rustdoc `-D warnings` passes (6.24s); all four
  headless UI suites pass under `DISPLAY=:0`: `vistora_ui` 1 passed (15.80s),
  `vistora_redesign_ui` 1 passed (164.56s), `vistora_player_fallback` 1 passed
  (11.52s), `vistora_embedded_open` 1 passed (4.82s); `python3
  scripts/test_check_architecture.py` 31 pass (2.070s), `python3
  scripts/check_architecture.py` 582 files / 0 violations, `python3
  scripts/size-budget.py` 673 files / 3,280 functions, `python3
  scripts/test_size_budget.py` 12 pass (0.018s). Root Rust source files
  untouched; root clippy/tests not rerun. README §8.1/§8.2 member test counts
  updated 1,128 -> 1,131 and 1,215 -> 1,219; §9.1 counts updated 3,269 ->
  3,280.

### S53 — title search stage helpers

- [x] Split `spawn_title_search` into focused private helpers for the local,
  catalog, and enrichment background stages plus local-hit application
  (`run_title_search_local_stage`, `run_title_search_catalog_stage`,
  `run_title_enrichment_stage`, `apply_local_title_hits`) while preserving all
  `Arc::clone`/query/dir cloning and move semantics, every cancellation check
  position, `had_local`/`local_for_merge`, catalog stage update/early returns,
  enrichment `None` handling, and apply ordering with no logging, copy, or
  outcome changes. Keep `spawn_title_search` `pub(crate)` and `task.detach()`.
- [x] Reconcile README §9.1 measured counts (673 files / 3,280 -> 3,284
  functions); physical-line top list remains accurate (search.rs now 343
  lines; max remains 498). Append this slice without altering earlier sections.
- Outcome: `spawn_title_search` is a 65-line orchestrator over four private
  helpers (local stage 20 lines; catalog stage 14; enrichment stage 17; local
  apply 21) with `TitleEnrichmentStage` keeping enrichment-stage arguments
  within budget and all existing apply methods unchanged. Measured production
  size 673 files / 3,284 functions (from 673 / 3,280); architecture guard 582
  files / 0 violations. Verification: `cargo fmt --all -- --check` and `cargo
  metadata --locked --format-version 1` pass; member clippy `-D warnings`
  passes default all-targets (6.37s) and `--features vistora-tests
  --all-targets --locked` (6.92s); default member lib 1,131 passed / 1 ignored
  (8.36s test); member `vistora-tests` lib 1,219 passed / 1 ignored (31.76s
  test); member rustdoc `-D warnings` passes (5.83s); all four headless UI
  suites pass under `DISPLAY=:0`: `vistora_ui` 1 passed (15.62s),
  `vistora_redesign_ui` 1 passed (161.58s), `vistora_player_fallback` 1
  passed (11.28s), `vistora_embedded_open` 1 passed (4.77s); `python3
  scripts/test_check_architecture.py` 31 pass (1.929s), `python3
  scripts/check_architecture.py` 582 files / 0 violations, `python3
  scripts/size-budget.py` 673 files / 3,284 functions, `python3
  scripts/test_size_budget.py` 12 pass (0.017s). Root Rust source files
  untouched; root clippy/tests not rerun. README §9.1 counts updated 3,280 ->
  3,284.

### S54 — unified remux prepared result

- [x] Replace the duplicate `PreparedStream` and `LocalPrepared` enums in
  `app_remux/stream.rs` with one shared `pub(super) enum PreparedRemux` using
  the existing `Complete(PathBuf)` and `Progressive(Box<PreparedProgressive>)`
  variants; update `LocalPrepareOutcome`, `prepare_local`, `prepare_stream`,
  and `start_stream_remux_job` matches in `stream.rs` and `start_local_remux`
  matches in `app_remux.rs` with no type alias, preserving variants, payload
  boxing, return contracts, stale-generation cleanup (`Complete` path cleanup
  and `Progressive` `cleanup_path` cleanup), success/failure handling,
  logging, and ordering with no other remux or test changes.
- [x] Verify size-budget/guard and physical-line list: production size stays at
  673 files / 3,284 functions and architecture guard at 582 files / 0
  violations, so live README counts remain unchanged; top line list matches
  the tree (max 498 `progressive_stream.rs`, `lifecycle.rs` 461; `stream.rs`
  is 379 lines). Append this slice without altering earlier sections.
- Outcome: `app_remux/stream.rs` defines one `pub(super) enum PreparedRemux`:
  `Complete(PathBuf)` and `Progressive(Box<PreparedProgressive>)`; the
  duplicate private `PreparedStream` and `pub(super) LocalPrepared` enums are
  removed with no alias. `LocalPrepareOutcome`, `prepare_local`,
  `prepare_stream`, and `start_stream_remux_job` in `stream.rs` plus
  `start_local_remux` in `app_remux.rs` match the shared enum. Behavior is
  unchanged across complete and progressive returns, payload boxing,
  stale-generation cleanup, success/failure handling, logging, and ordering;
  no other remux logic, copy, or tests changed. Measured production size
  unchanged at 673 files / 3,284 functions; architecture guard unchanged at
  582 files / 0 violations; physical-line top list matches README (max 498
  `progressive_stream.rs`, followed by 493, 491, 487, 476, 471, 461, 458,
  456, 450, 450, 448; `stream.rs` 379 lines); README counts unchanged.
  Verification: `cargo fmt --all -- --check` and `cargo metadata --locked
  --format-version 1` pass; member clippy `-D warnings` passes default
  all-targets (5.07s) and `--features vistora-tests --all-targets --locked`
  (5.57s); default member lib 1,131 passed / 1 ignored (7.90s test); member
  `vistora-tests` lib 1,219 passed / 1 ignored (31.88s test); member rustdoc
  `-D warnings` passes (5.62s); all four headless UI suites pass under
  `DISPLAY=:0`: `vistora_ui` 1 passed (16.04s), `vistora_redesign_ui` 1 passed
  (162.29s), `vistora_player_fallback` 1 passed (11.28s),
  `vistora_embedded_open` 1 passed (4.69s); `python3
  scripts/test_check_architecture.py` 31 pass (2.157s), `python3
  scripts/check_architecture.py` 582 files / 0 violations, `python3
  scripts/size-budget.py` 673 files / 3,284 functions, `python3
  scripts/test_size_budget.py` 12 pass (0.021s). Root Rust source files
  untouched; root clippy/tests not rerun.

### S55 — backend temp facade pruning

- [x] Verify every external/member consumer of `playr::backend::temp_names`
  (`services/profile/storage_service.rs`, `storage_service/tests.rs`,
  `services/playback/player_html.rs`, `services/playback/remux_service/paths.rs`,
  `app/tests/shell.rs`) and prune the five unconsumed facade re-exports
  (`MODERATION_TEMP_SUBDIR`, `REMUX_TEMP_SUBDIR`, `TORRENT_TEMP_SUBDIR`,
  `is_three_numeric_parts`, `temp_leaf_name`) from `src/backend.rs`; keep
  `KNOWN_TEMP_SUBDIRS`, `is_player_html_name`, `is_remux_session_dir_name`,
  `is_temp_leaf_name`, `player_html_name`, and `remux_dir_name`, leave
  `src/temp_names.rs` implementation and `src/lib.rs` module visibility
  unchanged, and keep root internal callers on direct `crate::temp_names::...`
  paths.
- [x] Verify `moderation_provider/frames` helpers are already test-only with
  `#[cfg(test)] mod frames;`, `#[cfg(test)] use frames::format_seek;`, and
  `#[cfg(test)] pub(crate) use frames::{extract_frame, frame_command,
  verdict_for_video_frame};`, with no production caller or facade export; make
  no code change there and update README §12.2's `moderation_provider.rs` and
  `moderation_provider/frames.rs` descriptions to say test-only.
- [x] Confirm measured/guard/test counts stay unchanged (size-budget 673 files /
  3,284 functions; architecture guard 582 files / 0 violations; root 517 lib +
  99 CLI + 7 doctests, 504 no-default lib, 517 frontend-api lib; member 1,131
  default / 1,219 `vistora-tests`, 1 ignored each), so live README counts remain
  accurate; append this slice without altering earlier sections.
- Outcome: `playr::backend::temp_names` now exposes only the six items member
  code consumes: `KNOWN_TEMP_SUBDIRS`, `is_player_html_name`,
  `is_remux_session_dir_name`, `is_temp_leaf_name`, `player_html_name`, and
  `remux_dir_name`. The five pruned re-exports are absent from `src/backend.rs`
  while `src/temp_names.rs` still owns their implementations and root callers
  use `crate::temp_names::...` directly. `moderation_provider/frames.rs` needed
  no change because its module declaration, `format_seek` import, and three
  function re-exports were already `#[cfg(test)]`-gated with no production
  reference; README §12.2 now marks the frame helpers test-only. Measured
  production size and guard counts are unchanged at 673 files / 3,284 functions
  and 582 files / 0 violations, and all root/member test counts match README
  unchanged. Verification: `cargo fmt --all -- --check` and `cargo metadata
  --locked --format-version 1` pass; root clippy `-D warnings` passes default
  all-targets (1.67s), `--no-default-features --lib` (0.80s), and `--features
  frontend-api --all-targets` (1.68s); root tests pass: 517 lib + 99 CLI + 7
  doctests, 504 no-default lib, 517 frontend-api lib; member clippy `-D
  warnings` passes default all-targets (5.04s) and `--features vistora-tests
  --all-targets --locked` (5.43s); default member lib 1,131 passed / 1 ignored
  (8.06s test); member `vistora-tests` lib 1,219 passed / 1 ignored (31.51s
  test); member UI suites were not rerun because no member UI behavior changed
  and the controller reruns the final matrix; rustdoc `-D warnings` passes root
  default (1.58s), root `--features frontend-api` (1.64s), and member (5.50s);
  `python3 scripts/test_check_architecture.py` 31 pass (1.875s), `python3
  scripts/check_architecture.py` 582 files / 0 violations, `python3
  scripts/size-budget.py` 673 files / 3,284 functions, and `python3
  scripts/test_size_budget.py` 12 pass (0.018s).

### S56 — detached task lifetime rationale

- [x] Add an “Async task lifetime policy” subsection to
  `docs/vistora-architecture.md` under “Proposed GPUI architecture (as
  implemented)” before the redesign sections, recording the stored/cancellable
  handles (`search_debounce_task`, `status_task`, `player_poll_task`,
  `player_ipc_task`, `progressive_monitor_task`, `serve_pending_task` +
  `serve_cancel`), the current `PlayerShellState` teardown and replacement
  paths, and the accepted intentionally detached task categories (persistence
  queue/writer/flush, boot temp sweep, profiles/storage/PIN operations,
  external player wait, library scan/hash progress pollers, hero rotation, and
  feeds/details/episodes/search/remux/embedded background work) with their
  exact stale-state and teardown guards. State that the architecture document,
  not inline code comments, is the source of truth for accepted task-lifetime
  rationale, matching the stripped-code policy.
- [x] Reconcile live README/doc claims and the physical-line list against the
  post-S50-S55 tree: size-budget 673 files / 3,284 functions; architecture
  guard 582 files / 0 violations; root 517 lib + 99 CLI + 7 doctests, 504
  no-default lib, 517 frontend-api lib; member default 1,131 and
  `vistora-tests` 1,219 with 1 ignored each; physical max 498
  `progressive_stream.rs`, 461 `lifecycle.rs`, and the documented next-largest
  entries. No stale live README claims were found, so no current README text
  or historical Loop 1-8 snapshot was changed.
- Outcome: docs-only change; no Rust source or internal comments were
  modified. Every file, field, and function referenced by the new architecture
  subsection was verified against the current tree; architecture rationale now
  lives in `docs/vistora-architecture.md` before the redesign sections.
  Verification: `python3 scripts/check_architecture.py` 582 files / 0
  violations; `python3 scripts/size-budget.py` 673 files / 3,284 functions;
  `python3 scripts/test_check_architecture.py` 31 pass (1.932s); `python3
  scripts/test_size_budget.py` 12 pass (0.017s); `cargo fmt --all -- --check`
  and `cargo metadata --locked --format-version 1` pass; README grep/physical
  line checks match the expected tree (673/3,284, 582/0, 517/99/7/504,
  1,131/1,219, max 498 `progressive_stream.rs`, 461 `lifecycle.rs`). The
  controller will run the Loop 9 comment-sicko review, apply accepted findings,
  run the full controller matrix, and add the Loop 9 final measured-state
  summary.

### S57 — Loop 9 comment-sicko cleanup

S57 supersedes the deferred comment-sicko cleanup, controller matrix, and
Loop 9 summary clause from the S56 table row; S56's outcome text remains as
recorded.

- `[x]` Remove the flagged private module/function docs in
  `crates/playr-vistora/src/app_playback/embedded.rs` (module doc,
  `open_embedded_player`, `start_local_direct_probe`, `loaded_resume_position`,
  `eval_player_js`, `player_viewport_fill`, `sync_player_viewport_fill`),
  keeping the externally constrained `close_player` doc (gpui-webview/Windows
  surface + issue #34) and leaving logic/signatures unchanged.
- `[x]` Keep the `#[expect(clippy::too_many_lines, ...)]` on
  `reset_inventory.rs` but replace the false size-budget ratchet claim with the
  truthful reason that one test inventories the full reset surface field by
  field.
- `[x]` Correct `docs/vistora-architecture.md` async task lifetime policy:
  `search_debounce_task` set/replaced in `on_search_text_changed` and
  taken/dropped in `cancel_search_debounce`; `spawn_progressive_monitor` returns
  the task stored/replaced in `finish_progressive_stream` and
  `seek_progressive_stream` (seek explicitly clears on old-stream shutdown),
  with explicit clears in `reset_session`, `cleanup_tracked_remux`,
  `supersede_previous`, and `finish_progressive_at_end` and
  `fail_progressive_stream` clearing via cleanup; pending serve
  `cancel_pending_serve` runs on reset, supersede, not-embeddable presentation,
  `open_embedded_player` before its generation bump, and `impl Drop for
  PlayerShellState`, while `finish_pending_serve` clears `serve_cancel` and
  detaches the finished task. Also reconciled the current compatibility note
  and magnet-coordinate wording for `serve_magnet`/`serve_title`.
- `[x]` Reconcile current-state README claims: shell flow names `serve_title`
  with title/magnet via `preferred_magnet` (no member `serve_magnet`);
  `cli_for_request` attributed to `playback_service.rs`, not `requests.rs`;
  `serve.rs` lists `serve_title`/`serve_title_on_thread`; conventions describe
  self-explanatory code/naming with rationale in architecture docs, public/API
  rustdoc, seam docs, and external-constraint rationale only, with no internal
  historical code comments; `player_shell/mod.rs` and `state.rs` descriptions
  place pending-serve cancel/finish in `state.rs`; root
  `embedded/session.rs` lists `play_magnet`.
- `[x]` Verify comments/docs-only change: `cargo fmt --all -- --check` and
  `cargo metadata --locked --format-version 1` pass; member clippy `-D warnings`
  passes default all-targets (4.97s) and `--features vistora-tests --all-targets
  --locked` (5.55s); member lib tests pass default 1,131 passed / 1 ignored
  (8.36s) and `vistora-tests` 1,219 passed / 1 ignored (31.53s); member rustdoc
  `-D warnings` passes (5.49s); `python3 scripts/test_check_architecture.py` 31
  pass (1.979s), `python3 scripts/check_architecture.py` 582 files / 0
  violations, `python3 scripts/size-budget.py` 673 files / 3,284 functions,
  `python3 scripts/test_size_budget.py` 12 pass (0.018s); README live counts
  and physical-line list still match the tree (max 498
  `progressive_stream.rs`, 461 `lifecycle.rs`). No UI suites or root
  clippy/tests/rustdoc/Lua/shell runs were needed for this comments/docs-only
  slice; the controller reruns the full matrix including those.
- Outcome: all accepted comment-sicko findings are applied without runtime
  behavior changes. The flagged private docs in `embedded.rs` and the false
  ratchet reason in `reset_inventory.rs` are gone while the `close_player`
  external-constraint doc and `#[expect]` remain; `docs/vistora-architecture.md`
  now matches the exact task-lifetime call/storage/clear paths and current
  serve-function ownership; README current-state flow, doc-comment policy, and
  source-tree attributions are reconciled with no stale `serve_magnet` /
  `cli_for_request` claims in current-state lines. Measured production size and
  guard counts are unchanged at 673 files / 3,284 functions and 582 files / 0
  violations; member test counts remain 1,131/1,219 with 1 ignored each. S57
  supersedes the deferred comment-sicko/matrix/summary clause; the controller
  will run the final Loop 9 matrix (including root tests/clippy/rustdoc, Lua,
  shell, and UI suites) and add the Loop 9 measured-state summary.

## Loop 9 final measured-state summary (2026-12-20)

All eight Loop 9 slices (S50-S57) landed in the working tree without commits.
Final measured state on the completed tree:

- `cargo fmt --all -- --check` and `cargo metadata --locked --format-version 1`:
  pass.
- Clippy `-D warnings` passes for root default all-targets, root
  `--no-default-features --lib`, root `--features frontend-api --all-targets`,
  member default all-targets, and member `--features vistora-tests`
  all-targets.
- Tests pass: root 517 lib + 99 CLI + 7 doctests; root no-default lib 504;
  root `frontend-api` lib 517; member default lib 1,131 passed / 1 ignored;
  member `vistora-tests` lib 1,219 passed / 1 ignored.
- Rustdoc `-D warnings` passes for root default, root `--features frontend-api`,
  and member `playr-vistora`.
- `python3 scripts/check_architecture.py`: OK, 582 files / 0 violations;
  `scripts/test_check_architecture.py`: 31 fixture tests pass.
- `python3 scripts/size-budget.py`: OK, 673 files / 3,284 functions;
  `scripts/test_size_budget.py`: 12 fixture tests pass. README measured
  counts and physical-line list match the tree: max 498
  (`progressive_stream.rs`), then 461 `player_shell/tests/lifecycle.rs` and
  the remaining listed entries unchanged.
- Headless UI suites all pass one test each: `vistora_ui` 15.80s,
  `vistora_redesign_ui` 162.96s, `vistora_player_fallback` 11.36s,
  `vistora_embedded_open` 4.85s.
- VLC Lua tests pass 99 + 170 assertions; `scripts/install.sh` and
  `packaging/vlc/install.sh` pass `sh -n`.
- Stored cancellation handles now cover search debounce/status, player
  polling/IPC, progressive failure monitors, and pending serve; accepted
  detached-task lifetimes and guards are documented in
  `docs/vistora-architecture.md`.

## Loop 10 — remaining leaf owners, persistence/tooling dedup, and final cleanup

| Slice | Change | Depends on | Primary files |
| --- | --- | --- | --- |
| S58 | Share exact media-cover/fallback artwork layer between portrait artwork and library highlight cards | Loop 9 complete | `components/page_chrome.rs`, `pages/library/highlights.rs` |
| S59 | Extract near-cap UI helper leaves in collection member tile and search query body without changing DOM/ids/actions | S58 sequential tree | `pages/collection.rs`, `components/search_panel.rs` |
| S60 | Deduplicate persistence worker spawn/error-report path shared by state writes and history play recording | S59 sequential tree | `app_persistence.rs`, persistence tests/UI flows |
| S61 | Reuse size-budget `TestOnlyModuleIndex` in the architecture guard so test-only module resolution has one owner | S60 sequential tree | `scripts/check_architecture.py`, guard/size fixtures and docs |
| S62 | Run Loop 10 comment-sicko cleanup, apply accepted findings, run full controller matrix, and add Loop 10 measured-state summary | S61 sequential tree | Loop 10 scope docs/plan |

Loop 10 closeout note: after S62, remaining backlog is deliberate non-goals or
low-value polish (service facade aliases, compatibility labels, UI suite
rename/merge pending explicit assertion ownership); stop only after the final
matrix and plan summary are green.

### S58 — shared media cover layer

- `[x]` Extract the duplicated media-cover/fallback artwork layer into
  `pub(crate) fn media_cover_layer(media: &MediaRef, line_clamp: usize, cx: &mut App) -> AnyElement`
  in `crates/playr-vistora/src/components/page_chrome.rs`, preserving the exact
  180-degree sidebar-to-secondary fallback gradient, flex centering, `px_3`
  padding, base semibold centered foreground title clamp, title clone, and
  `ObjectFit::Cover` image branch. `portrait_artwork` now calls
  `media_cover_layer(media, 3, cx)` and keeps its outer portrait frame
  (10x15 rem, flex-shrink-0, border, background) unchanged with no extra
  wrapper container.
- `[x]` Update `highlight_card` in
  `crates/playr-vistora/src/pages/library/highlights.rs` to import and call
  `media_cover_layer(&media, 2, cx)`, keeping its outer cover frame
  (`w_full`, 11.25 rem height, rounded, overflow hidden, secondary background),
  sibling/child order, id `library-highlight-{id}`, click handler, meta text,
  and styles unchanged; removed the now-unused `StyledImage` import only.
- `[x]` Reconcile README §9.1 measured counts for the added shared helper:
  673 files / 3,285 functions (from 673 / 3,284); architecture guard remains
  582 files / 0 violations; physical-line top list still matches the tree
  (max 498 `progressive_stream.rs`, with the full ordered top list matching
  README §9.1).
- `[x]` Verify: `cargo fmt --all -- --check` and
  `cargo metadata --locked --format-version 1` pass; member clippy
  `-D warnings` passes default all-targets (5.36s) and
  `--features vistora-tests --all-targets --locked` (10.70s); member lib tests
  pass default 1,131 passed / 1 ignored (7.94s) and `vistora-tests`
  1,219 passed / 1 ignored (31.62s); member rustdoc `-D warnings` passes
  (5.68s); `python3 scripts/test_check_architecture.py` 31 pass (1.904s),
  `python3 scripts/check_architecture.py` 582 files / 0 violations,
  `python3 scripts/size-budget.py` 673 files / 3,285 functions,
  `python3 scripts/test_size_budget.py` 12 pass (0.018s); headless UI suites
  pass one test each: `vistora_ui` 15.55s, `vistora_redesign_ui` 159.88s,
  `vistora_player_fallback` 11.12s, `vistora_embedded_open` 4.65s. Root files
  are untouched so root clippy/tests/rustdoc were not rerun.
- Outcome: one shared `media_cover_layer` helper in
  `components/page_chrome.rs` owns the exact cover/fallback artwork layer;
  `portrait_artwork` calls it with line clamp 3 and `highlight_card` with
  line clamp 2 while both frames, ids, click actions, meta, and styles remain
  identical. Measured production size is 673 files / 3,285 functions (+1
  helper from the Loop 9 baseline of 3,284), architecture guard 582 files / 0
  violations, member test counts remain 1,131 / 1,219 with 1 ignored each,
  all verification and UI suites pass, and README §9.1 counts match the tree.

### S59 — collection and search helper leaves

- `[x]` Extract `member_action_row(collection, member, stored_index, on_action) -> impl IntoElement`
  in `crates/playr-vistora/src/pages/collection.rs`, moving `at_top`/`at_bottom`
  computation, the nine handler/id clones, and the `h_flex().gap_1()` action row
  with its UP/DOWN/REMOVE buttons (`collection-move-up-{member.id}`,
  `collection-move-down-{member.id}`, `collection-remove-{member.id}`; labels
  `UP`/`DOWN`/`REMOVE`; disabled `at_top || stored_index.is_none()` /
  `at_bottom || stored_index.is_none()`; click actions
  `MoveMember(..., MoveDirection::Up/Down)` and `RemoveMember(...)`) into the
  helper. `member_tile` keeps its `v_flex().gap_1()` wrapper, `poster_card`
  call/order, and `member_action_row` child, dropping from 92 to 30 physical
  lines; helper is 73 lines.
- `[x]` Extract three focused helpers from `render_query_body` in
  `crates/playr-vistora/src/components/search_panel.rs`:
  `append_direct_link_prompt` (24 lines) appends the exact
  `search-panel-play-link` primary button and truncated query note;
  `render_non_ready_body` (42 lines) owns local matches, `"In your library"`,
  failed-state early return, and status copy (`"Searching your library and
  catalog…"` / `"Searching all sources…"`); `render_ready_body` (28 lines)
  owns the direct/non-direct empty-results returns, `"Results"` label, and
  `MAX_RESULTS` rows with `is_direct = direct && media.play_target.as_deref()
  == Some(query)`. `render_query_body` drops from 88 to 19 lines and returns
  the same `panel` with exact child order, labels, copies, and early returns;
  no wrapper element was added.
- `[x]` Reconcile README §9.1 measured counts: 673 files / 3,289 functions
  (from 673 / 3,285; +4 helpers); architecture guard remains 582 files / 0
  violations; physical-line top list updated for `search_panel.rs` at 478
  lines (reordered ahead of 476 `tests_state.rs`) with every listed
  number/path verified against the tree.
- `[x]` Verify: `cargo fmt --all -- --check` and
  `cargo metadata --locked --format-version 1` pass; member clippy
  `-D warnings` passes default all-targets (5.17s) and
  `--features vistora-tests --all-targets --locked` (5.64s); member lib tests
  pass default 1,131 passed / 1 ignored (7.90s) and `vistora-tests`
  1,219 passed / 1 ignored (31.75s); member rustdoc `-D warnings` passes
  (5.72s); `python3 scripts/test_check_architecture.py` 31 pass (1.942s),
  `python3 scripts/check_architecture.py` 582 files / 0 violations,
  `python3 scripts/size-budget.py` 673 files / 3,289 functions,
  `python3 scripts/test_size_budget.py` 12 pass (0.079s); headless UI suites
  pass one test each: `vistora_ui` 16.40s, `vistora_redesign_ui` 159.73s,
  `vistora_player_fallback` 11.28s, `vistora_embedded_open` 4.67s. Root files
  are untouched so root clippy/tests/rustdoc were not rerun.
- Outcome: `member_tile` and `render_query_body` are small dispatch functions
  over focused leaf helpers (`member_action_row`; `append_direct_link_prompt`,
  `render_non_ready_body`, `render_ready_body`) with identical elements, ids,
  labels, actions, disabled conditions, copies, early returns, and child
  order. Measured production size is 673 files / 3,289 functions (+4 helpers
  from the S58 tree of 3,285), architecture guard 582 files / 0 violations,
  member test counts remain 1,131 / 1,219 with 1 ignored each, all
  verification and UI suites pass, and README §9.1 counts and physical-line
  list match the tree.

### S60 — persistence worker helper

- `[x]` Extract private
  `spawn_persistence_worker(&self, cx, key: PersistKey, on_finished: impl
  FnOnce(&mut Self, &mut Context<Self>, Option<(PersistErrorReport, String)>)
  + 'static)` in `crates/playr-vistora/src/app_persistence.rs`: clone the queue,
  spawn and detach the async worker, await
  `background_spawn(queue.run_worker(&key))`, update the view via `this.update`,
  and hand `outcome.last_report` to the finish callback; keep `PersistKey`
  imported from `super::persistence`.
- `[x]` Rewire `schedule_state_write` and `record_history_play` to use the
  helper. `schedule_state_write` reports `PersistErrorReport` errors and calls
  `cx.notify()` only when `last_report` is `Some`; `record_history_play` reports
  when present and then sets `history_ctl.history_state = LoadState::Loading`,
  calls `load_history(cx)`, and calls `cx.notify()`. All early returns, queue
  scheduling order, silent history reports, message borrow/report ownership,
  error copy, reload ordering, and detached task lifetime stay unchanged.
- `[x]` Add focused GPUI tests in `app_persistence/tests.rs` for watchlist
  write-failure status reporting and history play persistence with reloaded
  `HistoryState`, and reconcile README §8.1/§8.2 member counts (default 1,131
  unchanged; `vistora-tests` 1,219 -> 1,221) and §9.1 measured counts (673
  files / 3,289 -> 3,290 functions; architecture guard 582 files / 0 violations;
  physical-line top list unchanged).
- `[x]` Verify: `cargo fmt --all -- --check` and `cargo metadata --locked
  --format-version 1` pass; member clippy `-D warnings` passes default
  all-targets (4.53s) and `--features vistora-tests --all-targets --locked`
  (5.20s); default member lib 1,131 passed / 1 ignored (7.89s test, 15.10s
  real); member `vistora-tests` lib 1,221 passed / 1 ignored (32.99s test,
  33.89s real); member rustdoc `-D warnings` passes (5.09s); `python3
  scripts/test_check_architecture.py` 31 pass (3.300s), `python3
  scripts/check_architecture.py` 582 files / 0 violations, `python3
  scripts/size-budget.py` 673 files / 3,290 functions, `python3
  scripts/test_size_budget.py` 12 pass (0.018s); all four headless UI suites
  pass under `DISPLAY=:0`: `vistora_ui` 1 passed (15.57s test, 53.04s real),
  `vistora_redesign_ui` 1 passed (161.61s test, 167.17s real),
  `vistora_player_fallback` 1 passed (11.57s test, 29.83s real),
  `vistora_embedded_open` 1 passed (4.66s test, 9.80s real). Root Rust source
  files are untouched so root clippy/tests were not rerun.
- Outcome: both state-write and history-play persistence paths share one
  private detached worker helper with callback-driven finish handling,
  preserving exact persistence scheduling, error reporting/notify semantics,
  and history reload ordering. Two focused tests pin watchlist write-failure
  reporting and history persistence/reload. Measured production size is 673
  files / 3,290 functions (+1 helper from the S59 tree of 3,289), architecture
  guard 582 files / 0 violations, member test counts are 1,131 default / 1,221
  `vistora-tests` with 1 ignored each, README §8.1/§8.2/§9.1 counts and
  physical-line list match the tree, and all verification and UI suites pass.

### S61 — single test-only module index

- `[x]` Delete the guard's local `module_declaration_targets` helper and
  duplicated `TestOnlyIndex` body in `scripts/check_architecture.py`; keep
  `TEST_FEATURES = ("vistora-tests",)` aligned with size-budget and define
  `TestOnlyIndex(SIZE_BUDGET.TestOnlyModuleIndex)` whose
  `__init__(self, files: list[Path])` calls
  `super().__init__(files, test_features=TEST_FEATURES)`, preserving the
  `check_file`/`check_tree` call sites and type hints and delegating
  `is_test_only` resolution to `scripts/size-budget.py::TestOnlyModuleIndex`.
- `[x]` Update the guard module docstring to state it reuses size-budget's
  lexer, declaration decoder, and test-only module index. Existing fixture
  coverage already pins feature-only, `#[path]`, and nested test-module
  exemptions
  (`test_declaration_aware_exemptions_cover_feature_path_and_nested_modules`
  and `test_ui_env_io_sleep_and_probes_skip_services_tests_and_core`), so no
  test was added or removed; README §9.1 and `docs/vistora-architecture.md`
  describe current behavior accurately and stay unchanged.
- `[x]` Verify: `python3 -m py_compile scripts/check_architecture.py
  scripts/size-budget.py` passes; `python3
  scripts/test_check_architecture.py` 31 pass (1.962s), `python3
  scripts/check_architecture.py` 582 files / 0 violations, `python3
  scripts/size-budget.py` 673 files / 3,290 functions, `python3
  scripts/test_size_budget.py` 12 pass (0.017s); the temporary read-only
  parity check confirms guard and size-budget indices agree on all 673 files
  (189 test-only, diff 0) both before and after the change with aligned
  `("vistora-tests",)` features; `cargo fmt --all -- --check` and
  `cargo metadata --locked --format-version 1` pass (no Rust files touched).
- Outcome: `scripts/size-budget.py::TestOnlyModuleIndex` is the single owner
  of test-only module resolution; the guard's `TestOnlyIndex` is a thin
  subclass passing `("vistora-tests",)` and `module_declaration_targets` no
  longer exists in `scripts/check_architecture.py`. Guard behavior and counts
  are unchanged: 582 files / 0 violations with 31 fixture tests; size-budget
  stays 673 files / 3,290 functions with 12 fixture tests; README §9.1 counts
  (582/0 guard, 31 guard fixtures, 673/3,290 tree) and member test counts
  (1,131 default / 1,221 `vistora-tests`) remain accurate, and all listed
  verification passes.

### S62 — Loop 10 comment-sicko cleanup

- `[x]` Run the Loop 10 comment-sicko review over S58-S61 scope (shared media
  cover, collection/search helpers, persistence helper/tests, guard dedupe,
  current-state docs). No internal code comments, workarounds, or missed lint
  suppressions remained; retained skips were existing seam rustdoc, the
  shell-harness `significant_drop_tightening` expect, and tool docs.
- `[x]` Reconcile the three stale docs claims it found:
  `docs/vistora-architecture.md` now attributes ignored/logged closed-view
  persistence updates to `spawn_persistence_worker` and
  `switch_profile_flushing_pending`; README §12.3's `components/page_chrome.rs`
  entry includes the shared media cover/portrait artwork helpers; the S58
  plan note now points at the full ordered README physical-line list instead of
  claiming only 461 follows the max.
- `[x]` Run the final controller matrix across fmt, metadata, five clippy
  configurations, root/member tests, three rustdoc builds, guard/size-budget
  scripts and fixtures, Lua/shell checks, and all four headless UI suites.
- Outcome: no code changes were needed for the Loop 10 review; all three
  current-state attributions match the tree. Final matrix: root 517 lib + 99
  CLI + 7 doctests, no-default 504, `frontend-api` lib 517; member default
  1,131 passed / 1 ignored and `vistora-tests` 1,221 passed / 1 ignored;
  rustdoc `-D warnings` pass for root default/frontend-api/member; architecture
  guard 582 files / 0 violations with 31 fixture tests; size budget 673 files /
  3,290 functions with 12 fixture tests; README physical-line list matches the
  tree (max 498 `progressive_stream.rs`, then 493, 491, 487, 478, 476, 471,
  461, 458, 456, 450, 448); headless UI suites pass 1 test each (`vistora_ui`
  15.78s, `vistora_redesign_ui` 163.86s, `vistora_player_fallback` 11.53s,
  `vistora_embedded_open` 4.81s); VLC Lua tests pass 99 + 170 assertions;
  install shell syntax checks pass.

## Loop 10 final measured-state summary (2026-12-20)

All five Loop 10 slices (S58-S62) landed in the working tree without commits.
Final measured state on the completed tree:

- `cargo fmt --all -- --check` and `cargo metadata --locked --format-version 1`:
  pass.
- Clippy `-D warnings` passes for root default all-targets, root
  `--no-default-features --lib`, root `--features frontend-api --all-targets`,
  member default all-targets, and member `--features vistora-tests`
  all-targets.
- Tests pass: root 517 lib + 99 CLI + 7 doctests; root no-default lib 504;
  root `frontend-api` lib 517; member default lib 1,131 passed / 1 ignored;
  member `vistora-tests` lib 1,221 passed / 1 ignored.
- Rustdoc `-D warnings` passes for root default, root `--features frontend-api`,
  and member `playr-vistora`.
- `python3 scripts/check_architecture.py`: OK, 582 files / 0 violations;
  `scripts/test_check_architecture.py`: 31 fixture tests pass.
- `python3 scripts/size-budget.py`: OK, 673 files / 3,290 functions;
  `scripts/test_size_budget.py`: 12 fixture tests pass. README measured
  counts and physical-line list match the tree: max 498
  (`progressive_stream.rs`), followed by 493, 491, 487, 478, 476, 471, 461,
  458, 456, 450, 448.
- Headless UI suites all pass one test each: `vistora_ui` 15.78s,
  `vistora_redesign_ui` 163.86s, `vistora_player_fallback` 11.53s,
  `vistora_embedded_open` 4.81s.
- VLC Lua tests pass 99 + 170 assertions; `scripts/install.sh` and
  `packaging/vlc/install.sh` pass `sh -n`.
- Shared media cover/portrait artwork, collection/search helper leaves,
  persistence worker spawning, and test-only module resolution now have single
  owners; the remaining backlog is deliberate non-goals or low-value polish.

## Loop 11 — lifecycle correctness, temp cleanup, reliability, and tooling truth

| Slice | Change | Depends on | Primary files |
| --- | --- | --- | --- |
| S63 | Make accepted external playback supersede active embedded/pending-serve/remux work through one teardown path, rejecting late outcomes and preserving history/return page | Loop 10 complete | `app_playback/{external,routing}.rs`, `app_playback/embedded_html.rs`, `app_player/commands.rs`, player shell/tests |
| S64 | Complete failed embedded-open teardown so HTML-write failure closes served sessions, cleans progressive/remux/timeline/monitor/temp state, bumps generation, and rejects stale snapshots | S63 sequential tree | `app_playback/embedded_html.rs`, `app_playback/serve.rs` if shared cleanup, embedded-open tests |
| S65 | Cancel the previous library scan token before replacing it in `begin_scan`; fix the no-video snapshot copy whitespace with a rendered-note regression test | S64 sequential tree | `state/library_state.rs`, `player_shell/snapshot.rs` and snapshot tests |
| S66 | Honor `--dry-run` for merge playback without downloading/creating temp dirs; add RAII temp-dir cleanup for merged play/serve error paths and tests | S65 sequential tree | `src/run/playback.rs`, `src/run/serve.rs`, CLI tests |
| S67 | Clean embedded session temp dirs on setup/server/print failures and make `ServedMagnet`/session drop cleanup explicit; close served session on serve-line print failure | S66 sequential tree | `src/embedded/session/{start,start/setup,start/start}.rs`, `src/embedded/session.rs`, `src/run/serve/magnet.rs`, tests |
| S68 | Harden child-process timeout/cancel/reap/reader cleanup in subprocess/ytdlp helpers and remove executable-busy fixture flake by deterministic invocation/retry | S67 sequential tree | `src/subprocess.rs`, `src/ytdlp/output.rs`, subprocess/ytdlp test helpers and timing tests |
| S69 | Teach size-budget/guard to blank declaration-aware inline test-only cfg modules/items with feature/all/any fixtures and recompute measured counts/docs | S68 sequential tree | `scripts/size-budget.py`, `scripts/check_architecture.py`, script fixture tests, README/plan |
| S70 | Remove dead script helpers and add CLI fixture coverage for over-budget exit, malformed baseline, `--update --issue`, stale entries, and summary output; reuse shared lexer constants | S69 sequential tree | `scripts/size-budget.py`, `scripts/check_architecture.py`, `scripts/test_*.py` |
| S71 | Reconcile docs/config truth: README member source tree paths/entries, CHANGELOG workspace-split API, `wry` exact pin/lock/docs decision, VLC README positioning, CI env comment | S70 sequential tree | `README.md`, `CHANGELOG.md`, `crates/playr-vistora/Cargo.toml`, `Cargo.lock`, `docs/dependencies.md`, `docs/vistora-architecture.md`, `packaging/vlc/README.md`, CI comment |
| S72 | Add CI gates for Lua/shell installer checks, root `frontend-api` test execution, and no-default+frontend-api clippy/check; update README CI summary | S71 sequential tree | `.github/workflows/ci.yml`, README |
| S73 | Run Loop 11 comment-sicko cleanup, apply accepted findings, run full controller matrix, and add Loop 11 measured-state summary | S72 sequential tree | Loop 11 scope docs/plan |

Loop 11 backlog for Loop 12: root policy dedupe (VPN preflight single owner,
dry-run/play-options/override builders, canonical archive video extensions,
remove stale dead-code allows/redundant cfgs, prune unconsumed facade exports,
shared catalog moderation/traversal/history-shape helpers); VISTORA near-cap
extractions (serve entry sharing, progressive seek planning, TV season section,
episode code formatter, subtitle track helper, hero re-export, stale expect
reasons/public issue refs, UI test-seam helper dedup).

### S63 — external playback teardown

- `[x]` Extract private view helper `teardown_player_session(cx)` in
  `app_playback/embedded.rs` that calls `PlayerShellState::reset_session`,
  closes the returned served handle, clears the duplicate-hash playback block,
  runs `cleanup_tracked_remux`, and cleans tracked player HTML; rewire
  `close_player`, `on_quit`, and `play_external` onto it while keeping
  `close_player`'s volume persistence and `record_session_facts` behavior.
  In `play_external`, claim `begin_external_launch()` before any history,
  fallback-position, or session mutation; release it on the unchanged missing
  `play_target` error status/notify; then record outgoing facts once, capture
  the pending fallback/resume start position, run shared teardown, and keep the
  request copy, detached wait task, status/error messages, history reload, and
  `finish_external_launch()` completion behavior. Update the
  `embedded_html.rs` WebView-build-failure `AlwaysExternal` branch to defer
  served cleanup to `play_external` while preserving non-AlwaysExternal flow.
- `[x]` Update `player_command_open_external` to keep restore-page and volume
  persistence behavior, stash the fallback position only for an accepted
  handoff, and delegate teardown/history to `play_external` once without a
  second `close_player` teardown or double history record.
- `[x]` Add scripted external-outcome seams in `app_serve_test.rs` and four GPUI
  tests in `app_playback/tests/external.rs` / `app_playback/tests.rs`: an
  accepted `AlwaysExternal` launch from a mini-player page with live embedded,
  served, progressive, remux, HTML, poll/IPC, and pending-serve state clears
  and cancels all resources, bumps serve generation once, rejects a late
  `Serving` outcome, records outgoing history once, copies request fields and
  fallback start position, and stays in progress until completion reloads
  history; blocked re-entry leaves resources/history/status untouched and
  starts no worker; missing `play_target` releases the guard with the unchanged
  error status and leaves the session untouched with no history; `OpenExternal`
  restores the return page, persists volume, records history once with a single
  generation bump, and reloads without a second row.
- `[x]` Update README §8.1/§8.2 member `vistora-tests` count 1,221 -> 1,225 and
  §9.1 measured counts 673 files / 3,290 functions -> 674 files / 3,291
  functions (one shared helper plus one test-only file), architecture guard
  582 -> 583 files / 0 violations, and physical-line list to insert 481-line
  `app_playback/tests/external.rs` after 487 `pin.rs` (dropping 448 `error.rs`).
- `[x]` Verify: `cargo fmt --all -- --check` and
  `cargo metadata --locked --format-version 1` pass; member clippy
  `-D warnings` passes default all-targets (5.03s) and
  `--features vistora-tests --all-targets --locked` (5.59s); member lib tests
  pass default 1,131 passed / 1 ignored (7.70s test, 14.46s real) and
  `vistora-tests` 1,225 passed / 1 ignored (36.23s test, 44.87s real); member
  rustdoc `-D warnings` passes (5.06s); `python3 scripts/test_check_architecture.py`
  31 pass (1.962s), `python3 scripts/check_architecture.py` 583 files / 0
  violations, `python3 scripts/size-budget.py` 674 files / 3,291 functions,
  `python3 scripts/test_size_budget.py` 12 pass (0.024s); all four headless UI
  suites pass under `DISPLAY=:0`: `vistora_ui` 1 passed (15.70s test, 31s
  elapsed), `vistora_redesign_ui` 1 passed (164.74s test, 177s elapsed),
  `vistora_player_fallback` 1 passed (11.84s test, 24s elapsed),
  `vistora_embedded_open` 1 passed (4.90s test, 11s elapsed). Root files are
  untouched so root clippy/tests/rustdoc were not rerun.
- Outcome: accepted external playback now flows through one shared
  `teardown_player_session` helper and supersedes active embedded, served,
  progressive, remux, pending-serve, player-HTML, and webview/poll/IPC work
  before launching, with guard-first ordering, target validation, late-outcome
  rejection, single history recording, and preserved return-page/volume
  behavior. Four focused GPUI tests and scripted seams cover the accepted,
  blocked, missing-target, and `OpenExternal` paths. Measured production size
  is 674 files / 3,291 functions (+1 helper and +1 test-only file from the S62
  tree of 673 files / 3,290 functions), architecture guard 583 files / 0
  violations, member test counts are 1,131 default / 1,225 `vistora-tests`
  with 1 ignored each, README §8.1/§8.2/§9.1 counts and physical-line top list
  match the tree, and all listed verification and UI suites pass.

### S64 — failed embedded-open teardown

- `[x]` Complete `fail_embedded_html_prepare` cleanup in
  `app_playback/embedded_html.rs` so HTML-write failure cancels pending serve,
  bumps `serve_generation`, closes the served handle and clears live stats,
  terminates the embedded session, runs `cleanup_tracked_remux`, cleans tracked
  player HTML, clears the duplicate-hash block, and keeps the existing error
  UI copy/status/notify without replacing the session with a full reset. Clean
  tracked player HTML on the non-AlwaysExternal `ensure_embedded_webview`
  build-failure path after `show_reason`; keep the S63 AlwaysExternal
  `play_external` delegation unchanged.
- `[x]` Add feature-gated embedded-open seams in
  `app_playback/embedded_html_test_hook.rs` for failure-resource seeding, the
  real async open entry, and cleanup/generation queries; add a focused
  `tests/vistora_embedded_open/teardown.rs` flow invoked by the sequential
  embedded-open harness. It proves HTML-write failure with live progressive
  stream/timeline/monitor, remux temp output/cancel, served session/live stats,
  pending serve task/token, tracked HTML, and polling/IPC clears all state,
  removes temp paths, cancels tokens, bumps serve generation once, rejects a
  stale poll snapshot, records no history for the failed media, and lets Retry
  start a fresh embedded session. It also proves the WebView-build failure
  branch completes the same cleanup while preserving fallback/status copy.
- `[x]` Update README §9.1 measured counts 674 files / 3,291 functions -> 675
  files / 3,291 functions (one test-only embedded-open teardown module) and
  reorder the physical-line list to place 460-line
  `crates/playr-vistora/tests/vistora_embedded_open.rs` before 458
  `app_profiles/tests.rs` and 456 `history_service/tests.rs`.
- `[x]` Verify: `cargo fmt --all -- --check` and
  `cargo metadata --locked --format-version 1` pass; member clippy
  `-D warnings` passes default all-targets (4.18s / 4.27s real) and
  `--features vistora-tests --all-targets --locked` (0.80s cached / 0.88s
  real); member lib tests pass default 1,131 passed / 1 ignored (7.81s test,
  17.27s real) and `vistora-tests` 1,225 passed / 1 ignored (36.69s test,
  51.29s real); member rustdoc `-D warnings` passes (5.11s / 5.18s real);
  `python3 scripts/test_check_architecture.py` 31 pass (2.23s),
  `python3 scripts/check_architecture.py` 583 files / 0 violations, `python3
  scripts/size-budget.py` 675 files / 3,291 functions, `python3
  scripts/test_size_budget.py` 12 pass (0.02s); all four headless UI suites pass
  under `DISPLAY=:0`: `vistora_ui` 1 passed (15.58s test, 20.83s real),
  `vistora_redesign_ui` 1 passed (164.43s test, 171.96s real),
  `vistora_player_fallback` 1 passed (11.63s test, 16.64s real),
  `vistora_embedded_open` 1 passed (5.59s test, 6.53s real). Root Rust files are
  untouched so root clippy/tests/rustdoc were not rerun.
- Outcome: failed embedded-open HTML-write and non-AlwaysExternal WebView-build
  paths now tear down served sessions, pending serve work, progressive
  stream/timeline/monitor, remux cancel/output, stale tracked HTML, and bumped
  generations while preserving the error/fallback UI and Retry behavior;
  successful embedded-open ordering is unchanged. Measured production size is
  675 files / 3,291 functions (+1 test-only file from S63's 674 files / 3,291
  functions), architecture guard 583 files / 0 violations, member test counts
  remain 1,131 default / 1,225 `vistora-tests` with 1 ignored each, README
  §9.1 counts and physical-line top list match the tree, and all listed
  verification and UI suites pass.

### S65 — scan cancellation and snapshot copy fix

- `[x]` Cancel the previous library scan token before replacing it in
  `LibraryState::begin_scan` (`if let Some(previous) =
  self.library_scan_cancel.take() { previous.cancel(); }`), keeping generation
  increment, `LoadState::Loading`, progress reset, and returned
  `(generation, cancel)` unchanged. Add focused
  `library_scan_begin_scan_cancels_previous_token` test asserting the first
  token is cancelled after a second `begin_scan`, the second token stays
  uncancelled, generation increments 1 -> 2, and state remains loading;
  `cancel_scan` semantics are unchanged.
- `[x]` Replace the no-video snapshot copy in `player_shell/snapshot.rs` with
  the exact single-space sentence `"The integrated player is playing audio
  but no video track could be decoded."` and add focused
  `player_shell_state_apply_snapshot_no_video_latches_exact_audio_only_copy`
  regression test asserting the exact latched `embed_note` and
  `FallbackReason::UnsupportedMedia` reason with and without the fallback
  offer, audio-only target exemption, and unchanged temporary-error path.
- `[x]` Update README §8.1/§8.2 member library test counts 1,131 -> 1,133
  default and 1,225 -> 1,227 `vistora-tests` plus raw-output and summary
  claims. §9.1 measured counts are unchanged at 675 files / 3,291 functions
  and guard 583 files / 0 violations; the physical-line top list still matches
  the tree.
- `[x]` Verify: `cargo fmt --all -- --check` and
  `cargo metadata --locked --format-version 1` pass; member clippy
  `-D warnings` passes default all-targets (5.26s) and
  `--features vistora-tests --all-targets --locked` (5.82s); member lib tests
  pass default 1,133 passed / 1 ignored (7.88s test, 20s real) and
  `vistora-tests` 1,227 passed / 1 ignored (37.01s test, 54s real); member
  rustdoc `-D warnings` passes (6.14s / 7s real); `python3
  scripts/test_check_architecture.py` 31 pass (2.122s), `python3
  scripts/check_architecture.py` 583 files / 0 violations, `python3
  scripts/size-budget.py` 675 files / 3,291 functions, `python3
  scripts/test_size_budget.py` 12 pass (0.017s); all four headless UI suites
  pass under `DISPLAY=:0`: `vistora_ui` 1 passed (16.42s test, 43s real),
  `vistora_redesign_ui` 1 passed (164.94s test, 171s real),
  `vistora_player_fallback` 1 passed (11.63s test, 35s real),
  `vistora_embedded_open` 1 passed (5.83s test, 12s real). Root files are
  untouched so root clippy/tests/rustdoc were not rerun.
- Outcome: a superseded library scan now observes cancellation before its
  token is replaced, so it stops filesystem walking/index writes, while
  `cancel_scan` and scan generation/progress/state behavior stay unchanged.
  The no-video audio-only fallback note now renders as exact single-space
  copy, pinned by a regression test that also covers fallback-offer,
  audio-only exemption, and temporary-error behavior. Measured production
  size is 675 files / 3,291 functions (unchanged from S64), architecture
  guard 583 files / 0 violations, member test counts are 1,133 default /
  1,227 `vistora-tests` with 1 ignored each, README §8.1/§8.2/§9.1 counts
  and physical-line top list match the tree, and all listed verification and
  UI suites pass.

### S66 — merge dry-run and temp cleanup guard

- `[x]` Add `TempDirGuard` in `src/run/temp.rs` that creates a unique
  owner-only temp dir through `temp_dir`/`create_temp_dir`, exposes `path()`,
  and removes it on `Drop` unless `keep` is true, logging cleanup failure at
  `debug!` with the existing message and fields; add unit tests for drop
  cleanup, `keep`, and early-error drop using isolated temp bases.
- `[x]` Honor merge `--dry-run`: non-pipe playback prints
  `play merged download of {target} (would fetch to a temp file and play it)`
  and returns `Ok(None)` without player setup, fetch, temp dirs, or extra
  download; `--pipe --dry-run` keeps the producer | consumer path;
  `--download --dry-run` skips `--to` directory creation. Route `play_merged`
  and `serve_direct_run_with_signals` merged temp dirs through the guard while
  preserving `--keep`.
- `[x]` Add CLI regression tests for download/merge/pipe dry-run (isolated
  `TMPDIR`, fetch marker absent, no temp dirs), play/serve fetch-error
  cleanup, play/serve `--keep` preservation, and the defensive `play_merged`
  dry-run early return.
- `[x]` Verify: fmt and metadata pass; root clippy `-D warnings` passes default
  all-targets, `--no-default-features --lib`, and `--features frontend-api
  --all-targets`; root tests 522 lib + 106 CLI + 7 doctests, no-default lib
  509, frontend-api lib 522; rustdoc `-D warnings` passes default and
  frontend-api; architecture 583 files / 0 violations with 31 fixture tests;
  size budget 675 files / 3,307 functions with 12 fixture tests. Member/UI
  suites are not required for these root-only changes.
- Outcome: merge playback dry-run no longer fetches or creates temp dirs,
  merged play/serve temp directories are cleaned on success and all
  error/early-return paths unless `--keep` is set, and existing `--keep`
  retention is unchanged. README counts/history were intentionally left
  untouched.

### S67 — embedded session failure and drop cleanup

- Outcome: embedded torrent session-start failures (setup and range-server
  bind/auth/spawn) now stop the torrent session, drop the runtime, and
  remove the session directory unless `keep` is set, with cleanup logging
  accurate for every failure; `EmbeddedSession::Drop` cancels/stops the
  session and removes the directory idempotently with `close()` while
  preserving `keep`; `serve_magnet_run` closes the served session when
  serve-line printing fails; range-server shutdown is idempotent. Tests
  cover keep=false/true drop and server-start cleanup, drop after close,
  and close-on-serve-print-error behavior. README counts/history were
  intentionally left untouched.

### S68 — child-process cleanup and executable-busy fixtures

- Outcome: `subprocess::run_with_cancel` and yt-dlp `run_child` now poll
  timeout/cancellation/status errors without early returns and apply
  deadline/inactivity expiry even after the direct child exits while a
  descendant keeps pipes open; cleanup kills and waits the direct child only
  when still unreaped, detaches blocked reader threads on abnormal paths, and
  preserves timeout/cancel/reader error kinds and messages while normal
  completion still joins readers for exact output/status. `spawn_readers` has
  one cleanup owner on failure, shared wait/activity/child-stop helpers remove
  subprocess/yt-dlp drift, and yt-dlp stderr forwarding no longer holds the
  global stderr lock across blocking reads. Direct-exec script fixtures are
  invoked through `/bin/sh` or created by a child writer so no test thread holds
  a script write fd, eliminating the ETXTBSY flake, including CLI `--ytdlp-bin`
  helpers. Tests cover descendant-held-pipe deadline/inactivity/cancel cleanup
  and reaping plus reader-setup failure cleanup. README counts/history were
  intentionally left untouched.

### S69 — declaration-aware inline test-only cfg blanking

- Outcome: `scripts/size-budget.py::strip_for_measure` now uses the
  declaration tokenizer and cfg predicate parser to blank inline test-only
  `#[cfg(...)]` modules and items (`test`, `"vistora-tests"`, and `all`/`any`
  combinations) while preserving production-feature and `not(test)` code,
  comments, string literals, and line counts. `scripts/check_architecture.py`
  reuses the same sanitizer, so guard rules skip those inline test-only items.
  Fixture tests cover inline feature/all/any modules and items, production cfg
  siblings, top-level item kinds, and guard exemptions: size-budget 16 tests,
  guard 32 tests. Verification: size-budget 675 files / 3,219 functions (was
  3,322), guard 583 files / 0 violations; `py_compile`,
  `cargo fmt --all -- --check`, and `cargo metadata --locked --format-version 1`
  pass. Live `crates/playr-vistora/src/lib.rs` measurement omits `test_api`
  items and `ensure_tls_provider_for_test` while keeping production functions.
  README counts/history were intentionally left untouched.

### S70 — script helper cleanup and size-budget CLI fixture tests

- Outcome: removed dead/redundant declaration helpers from
  `scripts/size-budget.py` while keeping `external_module_declarations`
  default semantics intact. `scripts/check_architecture.py` now reuses
  size-budget's `TEST_FEATURES`, `TOKEN_RE`, and shared line-aware tokenizer
  instead of duplicating token/feature config. Added CLI/fixture tests for
  over-budget file and function failures, malformed baselines,
  `--update --issue` issue preservation and missing-issue errors, stale/ratchet
  suggestions, and GitHub summary append/missing-env behavior: size-budget 22
  tests, guard 32 tests. Verification: size-budget 675 files / 3,219
  functions, guard 583 files / 0 violations, `py_compile`,
  `cargo fmt --all -- --check`, and `cargo metadata --locked --format-version 1`
  pass. README counts/history were intentionally left untouched.

### S71 — current-state docs, dependency pin, and CI comment reconciliation

- Outcome: exact-pinned `wry = "=0.57.4"` in `crates/playr-vistora/Cargo.toml` to
  match the already-locked 0.57.4 and the sibling GPUI exact pins, and updated
  `docs/dependencies.md` and `docs/vistora-architecture.md` to the exact
  `=0.57.4` wording; also corrected the manifest-location wording in
  `docs/dependencies.md` (`[workspace.dependencies]` shared deps,
  `[dependencies]` direct pins, `[workspace.package]` metadata). Updated the
  `CHANGELOG.md` `[Unreleased]` block for the workspace split and current paths:
  member `playr_vistora` (`vistora` binary), root `playr::backend` with
  `frontend-api` facade gating, `crates/playr-vistora/src/...` paths, and no
  stale `playr::vistora`, `src/vistora/...`, or `src/bin/vistora.rs` claims;
  fixed the stale README section pointer. Rewrote `packaging/vlc/README.md` to
  describe the optional in-VLC search extension and reference README section 3
  and `playr --serve`. Corrected the `.github/workflows/ci.yml`
  `CARGO_BUILD_WARNINGS` comment to state both stable and MSRV 1.100 honor
  `build.warnings` / `CARGO_BUILD_WARNINGS`. `README.md` and historical plan
  content were intentionally left untouched. Verification:
  `cargo metadata --locked --format-version 1` passes with `Cargo.lock` sha256
  unchanged; `cargo tree -p playr-vistora -i wry --locked` shows wry v0.57.4;
  `cargo fmt --all -- --check` passes; member clippy `-D warnings` passes for
  default features and `--features vistora-tests` with `--all-targets --locked`;
  guard tests 32 pass and guard reports 583 files / 0 violations; size-budget
  tests 22 pass and budget reports 675 files / 3,219 functions.

### S72 — packaging and feature-combination CI gates

- Outcome: `.github/workflows/ci.yml` `check` now gates VLC Lua tests
  (`lua5.4 packaging/vlc/test_json.lua` and `packaging/vlc/test_extension.lua`,
  with an explicit `lua5.4` apt install step), shell syntax checks
  (`sh -n scripts/install.sh` and `sh -n packaging/vlc/install.sh`), root
  `cargo test --locked --features frontend-api --lib`, and
  `cargo clippy --no-default-features --features frontend-api --all-targets
  --locked -- -D warnings`; the `check` timeout rises 10 -> 15 minutes to cover
  the added gates. Scoped the no-engine `ServedMagnet::recheck_vpn` lint
  expectation to non-`frontend-api` builds so the new combination passes without
  warnings; no other Rust, dependency, or lockfile changes. Verification:
  `cargo fmt --all -- --check` and `cargo metadata --locked --format-version 1`
  pass; root `frontend-api` library tests pass 532; all four root clippy
  configurations pass; Lua tests pass 99 + 170 assertions locally (Lua 5.5.1)
  and both installer `sh -n` checks pass; `python3
  scripts/test_check_architecture.py` 32 pass, `check_architecture.py` 583 files
  / 0 violations, `test_size_budget.py` 22 pass, `size-budget.py` 675 files /
  3,219 functions; workflow parses via PyYAML. README counts/history were
  intentionally left untouched. Member/UI suites were not rerun because only the
  workflow and one cfg attribute changed.

### S73 — Loop 11 comment-sicko cleanup

- Outcome: removed the stale internal `close_player` doc block and replaced
  the historical `LibraryState` `struct_field_names` reason with the current
  `library_` prefix invariant; cfg-gated `ServeSubtitleOptions` with
  `frontend-api` and removed its dead-code allow; replaced the 100 ms
  sleep/`try_current` torrent shutdown workaround with graceful
  `EmbeddedSession::close` (token cancel, `Session::stop().await` through the
  session runtime handle on a scoped thread, directory cleanup unless `keep`,
  background runtime shutdown) and non-blocking idempotent `Drop` cleanup;
  added a loopback close-from-tokio-runtime test; reconciled
  `docs/vistora-architecture.md` task-lifetime, close/Drop, navigation, and
  mini-player rationale (S63/S64/S65) plus `CHANGELOG.md` supply-chain
  exception count and `url` 2.5.9 note. Verification: `cargo fmt` and
  `cargo metadata --locked` pass; all four root clippy configurations pass;
  root tests pass 533 lib (+1 new loopback test), 106 CLI, 7 doctests,
  no-default lib 517, frontend-api lib 533; root rustdoc `-D warnings` passes
  default and frontend-api; member clippy `-D warnings` passes default and
  `vistora-tests`, member rustdoc passes, member lib tests 1,133 default /
  1,227 `vistora-tests` (1 ignored each); architecture tests 32 pass with 583
  files / 0 violations; size-budget tests 22 pass with 675 files / 3,219
  functions. README counts/history were intentionally left untouched; UI
  suites are deferred to the controller.

## Loop 12 — shared policy owners, hardening, facade/traversal dedup, and VISTORA helper cleanup

### S74 — root VPN gate ownership, dry-run/session option builders, tool override table, and canonical Archive extensions

- Outcome: `src/run/serve/magnet.rs` maps `--allow-no-vpn` through one
  `vpn_policy(cli)` helper and leaves the engine VPN gate to
  `start_embedded`/`ensure_preflight`; no-engine builds keep the VPN-before-
  `EmbeddedTorrentDisabled` check under explicit `cfg`, with unit coverage for
  policy mapping, no-engine precedence, and a CLI warning-once check on
  play. The duplicate play/serve dry-run preview moved to `DryRunPreview`.
  `src/embedded/session.rs` shares `magnet_play_options` between
  `serve_magnet` and `serve_magnet_subtitled` with only subtitle/limit
  overrides differing. `src/tools/spec.rs` uses one `OverrideSpec` table and
  helper for yt-dlp/ffmpeg environment overrides and fallbacks, with a partial
  ffmpeg override test. `src/search/archive.rs` drops its local extension list
  for `media::is_video_extension`, with Archive tests for `.flv`, `.wmv`,
  `.m2ts`, and case-insensitive selection. Verification:
  `cargo fmt --all -- --check` and
  `cargo metadata --locked --format-version 1` pass; all four root clippy
  configurations pass; root tests pass 538 lib, 108 CLI, 7 doctests,
  no-default lib 522, frontend-api lib 538; root rustdoc `-D warnings` passes
  default and frontend-api; architecture tests 32 pass with 583 files / 0
  violations; size-budget tests 22 pass with 675 files / 3,221 functions.
  README counts/history were intentionally left untouched; member/UI suites
  were not rerun for these root-only changes.

### S75 — root dead-code suppression cleanup, redundant feature gates, no-engine ServedMagnet parity, and magnet parser test parity

- Outcome: removed all root `dead_code` suppressions (none remain). The CLI-live
  history containment helpers stay ungated; frontend/test-only items
  (`validate_profile_containment`, `resolve_profile_strict`, `sha256_hex`,
  `cache_dir`, `is_episode_cache_file_name`) are gated to
  `frontend-api`/`test`, and the mpv/VLC/VPN parsers use exact OS/test cfgs.
  The no-engine `src/embedded.rs` module allow was replaced with per-module or
  per-item gates (`pick`, `range`, `subtitle_pick`, engine-only subtitle/range
  helpers, session constants, and `MagnetPlayOptions`), and the no-engine
  `play_magnet` stub was removed so `src/run/serve/magnet.rs` returns
  `EmbeddedTorrentDisabled` after magnet parsing and the VPN gate. Removed
  redundant nested `embedded-torrent` gates under `session/start` and
  `range/server` (server module now gated once); aligned the no-engine
  `ServedMagnet` stub with `EmbeddedSession` (`subtitle_path` on
  `frontend-api`/`test`, `subtitle_lang`/`subtitle_error` on `frontend-api`)
  and added a stub test; made the magnet name assertion run in both parser
  builds. Verification: `cargo fmt --all -- --check` and
  `cargo metadata --locked --format-version 1` pass; all four root clippy
  configurations pass; root tests pass 538 lib, 108 CLI, 7 doctests,
  no-default lib 523, frontend-api lib 538, no-default+frontend-api lib 523;
  root rustdoc `-D warnings` passes default and frontend-api; architecture
  tests 32 pass with 583 files / 0 violations; size-budget tests 22 pass with
  675 files / 3,221 functions. README counts/history were intentionally left
  untouched; member/UI suites were not rerun for these root-only changes.

### S76 — shared SSRF guard hardening, VISTORA DNS-answer coverage, and single VPN gate ownership

- Outcome: `src/moderation_provider/ssrf.rs` rejects control/whitespace/
  backslash URL differentials, malformed authorities/brackets/ports, IPv6 zone
  IDs, invalid host labels and special-use hostnames, and numeric/hex IPv4
  obfuscations while preserving public URLs; `ip_is_blocked` adds reserved
  IPv4/IPv6 ranges and handles IPv4-mapped, well-known NAT64, and 6to4
  transition forms by embedded IPv4 with public docs updated. Expanded table
  tests in `src/moderation_provider/tests.rs` and VISTORA artwork DNS-answer
  tests cover the new blocked/allowed ranges, transition embeds, and parser
  differentials. Removed VISTORA's duplicate pre-call `ensure_vpn` and
  `vpn_checked` plumbing so root `start_embedded`/`ensure_preflight` is the
  single VPN gate; malformed magnets still return `Retry`, `TorrentVpnDown`
  still maps to fatal VPN-down, and VPN iface/policy still reach
  `MagnetServeOptions`. `docs/vistora-architecture.md` VPN paragraph
  reconciled. Verification: `cargo fmt --all -- --check` and
  `cargo metadata --locked --format-version 1` pass; all four root clippy
  configurations pass; root tests pass 543 lib, 108 CLI, 7 doctests,
  no-default lib 528, frontend-api lib 543, no-default+frontend-api lib 528;
  root rustdoc `-D warnings` passes default and frontend-api; member clippy
  `-D warnings` passes default and `vistora-tests`, member rustdoc passes,
  member lib tests 1,134 default / 1,228 `vistora-tests` (1 ignored each);
  architecture tests 32 pass with 583 files / 0 violations; size-budget tests
  22 pass with 675 files / 3,224 functions. README counts/history were
  intentionally left untouched; UI suites are deferred to the controller.

### S77 — shared history shape validation, unified library traversal, and catalog screening/fallback provenance

- Outcome: `src/history.rs` re-exports `has_supported_shape` as `pub(crate)`
  and `src/backup.rs::valid_history` delegates to it instead of duplicating
  the version/entries shape check. `src/library.rs` uses one private
  `WalkVisitor` with `walk_dirs`/`walk_dir` for `collect`, `list`,
  `list_with_report`, and `list_scanned_with_progress`, plus shared
  `finish_listed`/`dedup_keep_first` handling; report, missing-dir, depth,
  hidden, symlink, progress, cancellation, preview, dedup, and sort behavior
  are preserved. Added `src/run/catalog.rs` for shared catalog screening with
  explicit log context and usage-error policy, shared archive-fallback search,
  and a pure provenance decision; `search_hits` returns `SearchHits` with
  `PrimarySource` so archive-primary results skip the duplicate fallback
  search while existing error classification and log text remain unchanged.
  Added focused catalog and library parity tests. Verification: `cargo fmt
  --all -- --check` and `cargo metadata --locked --format-version 1` pass; all
  four root clippy configurations pass; root tests pass 546 lib, 108 CLI, 7
  doctests, no-default lib 531, frontend-api lib 546, no-default+frontend-api
  lib 531; root rustdoc `-D warnings` passes default and frontend-api;
  architecture tests 32 pass with 584 files / 0 violations; size-budget tests
  22 pass with 676 files / 3,244 functions. README counts/history were
  intentionally left untouched; member/UI suites are not affected by this
  root-only slice and were not rerun.

### S78 — VISTORA helper-dedup slice, stale-reference cleanup, and test-seam fixture consolidation

- Outcome: `app_playback/serve.rs` routes both serve entries through one
  `start_serve_title_play_with_status` helper preserving status copy, guard
  behavior, request fields, and launch wiring. `stream_format_service` owns
  `file_url_for_path` and `SubtitleTrack::from_path` (URL encoding, language
  label copy, clamped size), used by serve, progressive, and stream-remux
  sites. `ProgressiveTimeline::plan_seek`/`ProgressiveSeekPlan` owns the
  ignore/end/restart seek decision. `pages/tv_shows/local.rs` shares
  `tv_poster_card` between `poster_grid` and a `season_section` helper, and
  `episode_label::episode_code` is reused by details, episode, history, and
  metadata resolution labels while lowercase play targets stay unchanged.
  Removed the `components::hero::HeroSlide` re-export in favor of the
  `state::home_state` owner; refreshed history/trending `struct_field_names`
  expect reasons and removed historical issue-number references from public
  rustdoc and test diagnostics. UI test seams now share `pending_task` and
  `scripted_progressive_timeline` in `app_playback::test_serve` (including the
  player-shell lifecycle/session tests) and `profile_ctx` in
  `app_profiles::test_support` without changing public `test_*` methods.
  Added focused formatter, subtitle-track, and timeline plan tests.
  Verification: `cargo fmt --all -- --check` and
  `cargo metadata --locked --format-version 1` pass; member clippy
  `-D warnings` passes default all-targets and `--features vistora-tests
  --all-targets --locked`; member rustdoc `-D warnings` passes default and
  `vistora-tests`; member lib tests pass 1,137 default and 1,231
  `vistora-tests` (1 ignored each); architecture tests 32 pass with 584
  files / 0 violations; size-budget tests 22 pass with 676 files / 3,250
  functions. README/history untouched; root unchanged; UI integration suites
  deferred to the controller.

### S79 — backend facade pruning and docs reconciliation

- Outcome: pruned twelve unconsumed re-exports from `src/backend.rs`
  (`backup::{ExportSummary, ImportSummary}`,
  `embedded::{ParsedMagnet, ensure_vpn}`,
  `engine::{search_archive, search_torrent_group}`,
  `library::{ScanProgress, ScanReport, ScannedFile}`,
  `moderation_provider::ImageModerator`, `search::Source`,
  `tvmaze::ShowRef`) after confirming the workspace member has no production
  or test reference to them; retained every consumed export including
  `history::{History, load, save}` and
  `subprocess::{Output, run, run_with_cancel}`. Gated the internal
  `ensure_vpn` re-export in `src/embedded.rs` to
  `#[cfg(not(feature = "embedded-torrent"))]` for its remaining no-engine CLI
  caller, removing the default/frontend-api unused-import warning. Updated the
  `docs/vistora-architecture.md` VPN paragraph to state that `ensure_vpn` lives
  in `src/embedded/vpn.rs` and embedded preflight enforces it. Verification:
  `cargo fmt --all -- --check` and `cargo metadata --locked --format-version 1`
  pass; all four root clippy configurations pass; root tests pass 546 lib, 108
  CLI, 7 doctests, no-default lib 531, frontend-api lib 546,
  no-default+frontend-api lib 531; root rustdoc `-D warnings` passes default
  and frontend-api; member clippy `-D warnings` passes default all-targets and
  `--features vistora-tests --all-targets --locked`; member rustdoc
  `-D warnings` passes default and `vistora-tests`; member lib tests pass 1,137
  default and 1,231 `vistora-tests` (1 ignored each); architecture tests 32
  pass with 584 files / 0 violations; size-budget tests 22 pass with 676
  files / 3,250 functions. README/history untouched; UI integration suites
  deferred to the controller.

## Loop 12 final measured-state summary (2026-12-20)

All six Loop 12 slices (S74-S79) landed in the working tree without commits
and with README historical counts left untouched. The loop consolidated root
VPN/magnet dry-run/option/tool overrides and canonical Archive extensions
(S74), removed root dead-code suppressions and redundant feature gates with
no-engine `ServedMagnet` parity (S75), hardened the shared SSRF guard and
single-owned the VPN gate in embedded preflight (S76), unified library
traversal and catalog screening/fallback provenance while sharing history
shape validation with backup (S77), extracted VISTORA serve/subtitle/
progressive-seek/TV/episode helpers with stale-expect/doc cleanup and UI
fixture dedup (S78), and pruned twelve unconsumed `playr::backend` exports with
doc reconciliation (S79). The comment/workaround review follow-up accepted
four small fixes: refreshed the current playback architecture bullet,
inlined the leftover `play_magnet` wrapper (updating the loopback fixture
call), corrected the `live_stats` expect reason, and removed the dry-run
`"magnet link"` sentinel ambiguity with a regression assertion. No internal
code comments remain in the reviewed scope.

Controller verification on the final tree:
- `cargo fmt --all -- --check` and `cargo metadata --locked --format-version 1`
  pass.
- Root clippy `-D warnings` passes all four configurations (default
  all-targets, no-default lib, frontend-api all-targets, no-default +
  frontend-api all-targets); member clippy passes default and `vistora-tests`
  all-targets.
- Root tests: 546 lib + 108 CLI + 7 doctests; no-default lib 531;
  frontend-api lib 546; no-default + frontend-api lib 531. Member lib tests:
  1,137 passed / 1 ignored default; 1,231 passed / 1 ignored with
  `vistora-tests`.
- Root rustdoc `-D warnings` passes default and frontend-api; member rustdoc
  passes default and `vistora-tests`.
- All four headless UI suites pass: `vistora_ui` (16.27s),
  `vistora_redesign_ui` (165.74s), `vistora_player_fallback` (11.54s), and
  `vistora_embedded_open` (5.75s).
- Architecture guard: 32 tests pass, 584 files / 0 violations. Size budget:
  22 tests pass, 676 files / 3,249 functions. Lua extension tests pass 99 +
  170 assertions and both installer `sh -n` checks pass.

## Loop 13 — current-app hardening, native-player feasibility, backend boundary, and cross-platform proof

### S80 — durable atomic writes

- `atomic_write_unique` now syncs file contents with `File::sync_all()` before
  rename and syncs the parent directory on Unix after rename (documented no-op
  on non-Unix), with replacement/failure-cleanup and parent-sync tests. The
  artwork cache write migrated to the shared helper and its duplicate temp
  helpers/tests were deleted.

### S81 — cross-process state lock

- Added a std `File::try_lock` state lock (`<state-root>/playr/playr-state.lock`,
  owner-only create, never unlinked, process-reentrant registry, explicit
  unlock on last drop). VISTORA acquires it at boot before reads and holds it
  for the view/process lifetime (including boot-error/PIN views); boot-blocked
  runs skip background state loads. CLI backup export/import and history
  recording hold it through their critical sections, and history recording
  reloads/merges under the lock. Added busy/IO/symlink/reentrant/lifecycle
  tests.

### S82 — backup coverage v2

- Backup export is version 2 and covers history, watchlist, settings, search
  recents, collections, ratings, command recents, and allowlisted profile
  metadata (`display_name`, `avatar`, `created_at`; secret fields stripped).
  Import accepts v1/v2, validates shapes before writes, refuses malformed
  existing profile targets, and preserves local `pin_phc` verbatim while
  applying sanitized fields. VISTORA flushes pending writes before export and
  imports and reloads all imported state (including profile/list, settings
  inputs, Explore query, library, trending, history, recents, collections,
  ratings); absent settings are left untouched.

### S83 — route-verified VPN gate

- VPN gating now verifies active egress routes in `VpnGateStatus`/`ensure_vpn`
  instead of interface presence: Linux longest-prefix-match over `/proc` IPv4
  and IPv6 routes (split defaults, metric ties, IPv6 leaks, fail-closed
  unreadable/malformed data), Windows combined adapter+active-route PowerShell
  query with metric/truncation/parse guards, macOS fail-closed, and Tailscale
  treated as a VPN only when traffic exits it. Added `TorrentVpnNotRouted`,
  doctor/diagnostic/settings truth, `probe_failed` propagation, safe GUI detail
  classification, and tests.

### S84 — shared media byte budget and range-server cap

- Added `MediaByteBudget` atomic reserve/refund primitive to `media_limit`
  (re-exported through the backend facade) and enforced one cumulative
  per-session payload budget on the embedded torrent range server across
  repeated/partial/suffix/overlapping/concurrent requests, with 503 before
  headers when exhausted and zero-cost HEAD/416. Added boundary/concurrency
  loopback tests and docs.

### S85 — vendored offline hls.js

- Vendored exact `hls.js` 1.5.13 `hls.min.js` (413,181 bytes, SHA-256
  `e5753b10...`), upstream Apache-2.0 LICENSE, and provenance under
  `crates/playr-vistora/assets/vendor/hls/`; HLS pages now inline the pinned
  bundle with a license banner and no cdnjs/runtime script fetch. Added digest,
  size, breakout, license, provenance, and generated-HTML tests.

### S86 — direct-source capability proxy, HLS rewriting, and hardening reviews

- Added loopback capability-token `range_proxy` with exact Host/token auth,
  CORS/OPTIONS, GET/HEAD/Range/206/416 forwarding, manual validated redirects
  (loopback redirect rejection), strict loopback numeric/mapped/DNS-connect
  rejection, per-read/resolve timeouts, accumulated actual-byte budget,
  deduplicated source registry, RFC 3986 dot-segment resolution, BOM-safe HLS
  playlist rewriting (URI lines and `URI="..."` attributes, final-URL
  resolution, loopback reference refusal, Range retry for playlists), and
  non-blocking shutdown. Direct remote WebView playback runs direct-size
  preflight (known over-cap rejected, unknown allowed under proxy cap) and owns
  `source_proxy` through open/teardown/failure paths; local/loopback paths stay
  sync and unproxied. Review follow-ups fixed redirect/DNS loopback bypasses,
  timeout slot leaks, zero-budget/unknown-length responses, HLS edge cases,
  profile/import reloads, storage-operation write barrier, binary/export
  symlink guards, and stale docs/tests.

### S87 — remote remux and progressive budget reuse

- Remote non-loopback remux/progressive inputs run strict size preflight first,
  then wrap in one budgeted `RangeProxySession` for codec/metadata probes,
  complete remux, progressive ffmpeg, GPU-to-CPU fallback, and every seek
  restart; complete remux drops the proxy after output, progressive keeps
  `source_proxy` in the shell with replay retention/cleanup. Added helper,
  redaction, fixture probe/remux budget, and shell lifecycle tests.

### S88 — PlayerBackend boundary

- Added object-safe typed `PlayerBackend` and `WebViewBackend`
  (`player_backend.rs`, `player_backend/webview.rs`,
  `webview/scripts.rs`). `WebViewBackend` owns the WebView entity, IPC command
  stream, build outcome, progressive stream/timeline, all bridge JS formatting,
  prefs batch order, polling state script/decode, loop/resume scripts, and
  progressive snapshot/seek/load-source operations. The shell retains
  routing/serve/remux/external handoff, fullscreen, episodes/autoplay,
  history/persistence, task/generation/HTML-write lifecycle, and `source_proxy`.
  Added 11 backend/script contract tests; migrated callers and deleted old
  JS/prefs/loop/ipc helpers.

### S89 — libmpv + GPUI dynamic-texture spike (prototype, outside repo)

- Standalone Linux spike under `/tmp/opencode/gpui-mpv-spike` (no repo code
  changes) used libmpv 2.6 SW render into a 64-byte-aligned `bgr0` buffer and
  `gpui-fast 0.1.22` dynamic textures with a custom `Element` plus normal GPUI
  overlay. All core gates passed: 1080p60 ~60.0 fps with paint p95 ~17.3 ms,
  real `grim` overlay screenshot, non-silent PCM audio (with hardware A/V sync
  unproven), subtitle cue/toggle pixel proof, ~49 ms seek to
  `PLAYBACK_RESTART`, and local HLS. Recommends GO for a native prototype with
  `hwdec=no` baseline while keeping WebView default; zero-copy GPU texture
  interop, `gpui-fast` migration, libmpv packaging/licenses, real audio
  sync, X11/resize/soak, and macOS/Windows remain unproven. Detailed report:
  `docs/libmpv-gpui-spike.md`.

### S90 — macOS/Windows VISTORA CI and cross-platform packaging proof

- Added `vistora-macos` (native clippy/rustdoc/lib/four UI suites/release
  build) and `vistora-windows` (check/clippy/test-compile/release build; no
  Windows headless UI run, manual GUI capture remains) jobs to
  `.github/workflows/ci.yml`. Added `.github/workflows/vistora-package.yml`
  for Linux x86_64, macOS arm64, and Windows x86_64 native release archives with
  SHA-256 sidecars (no signing/notarization, macOS `.app`, or Windows installer;
  no fake packaging claims). Updated `packaging/README.md` and architecture/CI
  docs; workflows locally YAML-parsed and bash logic harnessed, but runner jobs
  have not executed in this session.

### S91 — final quality and comment review fixes

- Fixed live served-session teardown/facts on fallback, propagated VPN
  `probe_failed` through doctor/diagnostics/settings, hardened backup reads and
  profile import with no-follow helper (`O_NOFOLLOW` Unix), reset refetched
  remote Explore after settings import/no-key paths, removed bare backend
  `allow(dead_code)` via cfg gating, fixed exact-budget playlist boundary,
  extended storage write barrier to rescans/filter mutation, added remux
  completion cleanup drop guard for closed views, deleted obsolete test-only
  `ServeRequest`/adapter, and updated stale DTO/error/CI/packaging docs and test
  SAFETY comments.

### S92 — final cleanup (thread-local test state override and dead-path removal)

- Replaced member lib tests' process-env mutation in `StateHomeGuard` with a
  thread-local state-home override read by `ProfileContext` under `cfg(test)`,
  removing the unsound env-lock/SAFETY rationale; converted `app_serve_test`
  shared scripted state to thread-local after parallel tests exposed a race.
  Removed the dead `copied_vtt` cleanup fallback, extracted shared
  `start_library_rescan`, and fixed the last SAFETY-comment rationales and
  documentation wording (v1 absent-section sentence, core-tool/doctor help,
  backup export error contract).

## Loop 13 final measured-state summary (2026-12-20)

All thirteen Loop 13 slices (S80-S92) landed in the working tree without
commits; README and historical plan sections were left untouched. Two focused
Rust+GPUI skill reviews and three comment/workaround reviews drove accepted
fixes; the first review exposed the missing GPUI skill gating, after which
every GPUI-touching worker was required to load and report the relevant GPUI
skills plus `rust-best-practices`.

Controller verification on the final tree:
- `cargo fmt --all -- --check` and `cargo metadata --locked --format-version 1`
  pass; `git diff --check` passes; workflow YAML parses for `ci.yml`,
  `vistora-package.yml`, `release.yml`, and `supply-chain.yml`.
- Root clippy `-D warnings` passes all four configurations (default
  all-targets, no-default lib, frontend-api all-targets, no-default +
  frontend-api all-targets); member clippy passes default and `vistora-tests`
  all-targets.
- Root tests: 591 lib + 110 CLI + 7 doctests; no-default lib 573; frontend-api
  lib 591; no-default + frontend-api lib 573. Member lib tests: 1,205 passed /
  1 ignored default; 1,315 passed / 1 ignored with `vistora-tests`.
- Root rustdoc `-D warnings` passes default and frontend-api; member rustdoc
  passes default and `vistora-tests`.
- All four headless UI suites pass: `vistora_ui` (14.80s),
  `vistora_redesign_ui` (153.04s), `vistora_player_fallback` (10.56s), and
  `vistora_embedded_open` (10.01s).
- Architecture guard: 32 tests pass, 608 files / 0 violations. Size budget:
  22 tests pass, 701 files / 3,503 functions. Lua extension tests pass 99 + 170
  assertions and both installer `sh -n` checks pass.
- Native spike: 1080p60 succeeds with documented caveats and unproven
  zero-copy/packaging/platform items; WebView remains default. macOS/Windows
  CI/package workflow jobs are validated statically but not executed on those
  runners in this session.

## Loop 14 — GPUI Fast backend migration and runtime proof

### S93 — matched feature selection, backend guard, and docs

- Switched `crates/playr-vistora` from default `gpui-pre` to GPUI Fast
  0.1.22 with paired `default-features = false` and `gpui-fast` feature
  pins on `gpui-kit` (`gpui-fast`, `component`, `assets`, `x11`,
  `web-threads`) and `gpui-webview` (`gpui-fast`). `Cargo.lock` changes only
  the `gpui-kit-assets` engine edge (`gpui-pre` to `gpui-fast`); the resolved
  normal graph has no `gpui-pre` engine while the `gpui-pre-*` utility and
  macro crates remain through the Kit facade. Added the crate-root
  compile-time `gpui_kit::GPUI_FAST` guard. Updated
  `docs/vistora-architecture.md`, `docs/dependencies.md`, and the dated
  follow-up section in `docs/libmpv-gpui-spike.md`; comment review deleted
  two manifest narration comments. `README.md` and historical plan text were
  left untouched.

### S94 — real-window runtime proof and controller matrix

- A scratch-copy migration followed by the landed tree passed member
  clippy in both configurations, both member library test runs, and all four
  headless UI suites with no source changes beyond the feature pins and
  backend guard. A real X11/XWayland window smoke on this host rendered the
  shell, mounted the WebView on GPUI Fast's window composition surface, and
  played a local H.264 MP4 through the composed WebView with progress moving
  from 0:02 to 0:05 and changing video frames. The smoke used
  `GPUI_X11_SCALE_FACTOR=randr` because this host sets `GDK_SCALE=2` over a
  1.5 compositor; default GPUI Fast follows `GDK_SCALE` and no app-level
  override was added. macOS/Windows runner execution remains unverified.

## Loop 14 final measured-state summary (2026-12-20)

Both Loop 14 slices (S93-S94) landed in the working tree without commits;
README and historical plan sections were left untouched.

Controller verification on the final tree:
- `cargo fmt --all -- --check` and `cargo metadata --locked --format-version 1`
  pass; `git diff --check` passes; workflow YAML parses for `ci.yml`,
  `vistora-package.yml`, `release.yml`, and `supply-chain.yml`.
- Root clippy `-D warnings` passes all four configurations; member clippy
  passes default and `vistora-tests` all-targets.
- Root tests: 591 lib + 110 CLI + 7 doctests; no-default lib 573; frontend-api
  lib 591; no-default + frontend-api lib 573. Member lib tests: 1,205 passed /
  1 ignored default; 1,315 passed / 1 ignored with `vistora-tests`.
- Root rustdoc `-D warnings` passes default and frontend-api; member rustdoc
  passes default and `vistora-tests`.
- GPUI Fast graph: `gpui-fast v0.1.22` is selected and no `gpui-pre` engine
  is present in the normal graph; `Cargo.lock` changes only the
  `gpui-kit-assets` engine edge.
- All four headless UI suites pass: `vistora_ui` (16.31s),
  `vistora_redesign_ui` (168.69s), `vistora_player_fallback` (11.34s), and
  `vistora_embedded_open` (10.73s).
- Architecture guard: 32 tests pass, 608 files / 0 violations. Size budget:
  22 tests pass, 701 files / 3,503 functions. Lua extension tests pass 99 + 170
  assertions and both installer `sh -n` checks pass.
- Native-player status: GPUI Fast migration is verified on Linux at build,
  headless-suite, and real-window composed-WebView levels; zero-copy GPU
  texture interop, libmpv packaging/licenses, real audio A/V sync, X11
  resize/soak, macOS/Windows runner execution, and the native backend
  implementation remain open.

## Loop 15 — opt-in native libmpv backend and real-window proof

### S95 — native-player backend, shared progressive state, direct-media seam

- Added the Linux-only `native-player` Cargo feature to
  `crates/playr-vistora` with no new crate dependency. `player_backend.rs`
  now models `SurfaceKind` (`HtmlPage`/`DirectMedia`) and `SurfaceSource`
  (`HtmlPage`/`Media`), parses `PLAYR_VISTORA_NATIVE_PLAYER` at the
  `app_boot.rs` boundary, and selects `NativeBackend` only on Linux with the
  feature enabled; unavailable requests warn and fall back to WebView.
  Extracted shared `ProgressiveState`
  (`player_backend/progressive_state.rs`) from WebViewBackend so both
  backends own identical progressive lifecycle/snapshot rules.
- Added `player_backend/native/` with isolated libmpv FFI, a worker that
  loads sources and answers state polls, an SW `bgr0` render thread (64-byte
  aligned 1920x1080 buffer, stride 7680, mailbox alpha forced to 255, 10 ms
  condvar fallback, coalesced foreground signals), snapshot/property mapping,
  and a `NativeSurface` entity that updates a GPUI Fast dynamic texture with
  coalesced frame signals and paints through a custom `Element`. Detach stops
  and joins the worker; the worker joins the render thread before terminating
  the mpv core; Drop removes the texture. `hwdec=no` remains the SW baseline,
  audio output is not forced, and no unsafe code sits outside the narrow FFI
  expectation boundary.
- The shell direct-media open path skips building and writing temp HTML,
  checks the session generation in its foreground completion, and shares the
  post-open tail with the HTML path; the default HtmlPage/WebView path keeps
  its async write, cleanup, and test seams. Added file-URL path decoding for
  local mpv sources. Added native pure tests (state mapping, errors, track
  summary, conversions, frame mailbox, source mismatch) and parser/source
  tests; comment-sicko found no deletions or code findings. Controller review
  moved the native flag read out of `stream_format_service` to the boot
  boundary and removed the stale `start_embedded` size-budget entry while
  recording the two GPUI `Element` trait signature baseline entries
  (`paint`/`prepaint`, issue #128). Linux CI now installs `libmpv-dev` and
  runs native-player clippy, rustdoc, and library tests; macOS/Windows jobs
  and release archives remain WebView without linking libmpv.

### S96 — real-window native playback proof and docs

- Built `target/debug/vistora` with
  `cargo build -p playr-vistora --features native-player --locked` and ran it
  on the X11/XWayland host with `PLAYR_VISTORA_NATIVE_PLAYER=1`,
  `GPUI_X11_SCALE_FACTOR=randr`, and the existing 1920x1080 48 fps 10 s
  H.264/AAC odyssey clip. The log recorded `native libmpv player selected`
  and `native libmpv player surface ready` with no WebView startup. The real
  VISTORA window mounted the dynamic texture, changed video frames, advanced
  UI progress from `0:00` to `0:08` to `0:10 / 0:10`, and reached the
  ended/PLAY state. Evidence is under `/tmp/opencode/vistora-native-smoke/`
  (`shots/home.png`, `details.png`, `player_t2.png`, `player_t6.png`,
  `after.png`, `app.log`, `EVIDENCE.md`); the `0:00` and `0:08` video crops
  differed by 102,537 pixels. No temp player HTML file was created.
- Updated `docs/vistora-architecture.md`, `docs/dependencies.md`,
  `docs/libmpv-gpui-spike.md`, and `.github/workflows/ci.yml`; validated all
  four workflow YAML files. WebView remains the default and fallback; native
  backend controls/subtitles/seek, hardware audio A/V sync, zero-copy GPU
  interop, libmpv packaging/licenses, X11 resize/soak, and macOS/Windows
  native builds remain open.

## Loop 15 final measured-state summary (2026-12-21)

Both Loop 15 slices (S95-S96) landed in the working tree without commits;
README and historical plan sections were left untouched.

Controller verification on the final tree:
- `cargo fmt --all -- --check` and `cargo metadata --locked --format-version 1`
  pass; `git diff --check` passes; workflow YAML parses for `ci.yml`,
  `vistora-package.yml`, `release.yml`, and `supply-chain.yml`.
- Root clippy `-D warnings` passes all four configurations; member clippy
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests` all-targets.
- Root tests: 591 lib + 110 CLI + 7 doctests; no-default lib 573;
  frontend-api lib 591; no-default + frontend-api lib 573. Member lib tests:
  1,210 passed / 1 ignored default; 1,320 passed / 1 ignored with
  `vistora-tests`; 1,220 passed / 1 ignored with `native-player`; 1,330
  passed / 1 ignored with `native-player,vistora-tests`.
- Root rustdoc `-D warnings` passes default and frontend-api; member rustdoc
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests`.
- All four headless UI suites pass: `vistora_ui` (15.65s),
  `vistora_redesign_ui` (167.74s), `vistora_player_fallback` (11.28s), and
  `vistora_embedded_open` (10.57s). The native-feature
  `vistora_embedded_open` run also passes (10.81s).
- Architecture guard: 32 tests pass, 615 files / 0 violations. Size budget:
  22 tests pass, 708 files / 3,682 functions, baseline 2 GPUI `Element`
  signature entries. Lua extension tests pass 99 + 170 assertions and both
  installer `sh -n` checks pass.
- Native-player status: the opt-in Linux libmpv dynamic-texture backend builds
  and runs in a real X11 VISTORA window with changing frames and advancing
  progress/ended state; WebView remains the production default. Zero-copy GPU
  texture interop, libmpv packaging/licenses, real hardware audio A/V sync,
  X11 resize/soak, real-window native control/subtitle/seek proof,
  macOS/Windows runner execution, and native cross-platform builds remain
  open.

## Loop 16 — local direct sidecar subtitles and native interaction proof

### S97 — local direct sidecar selection, managed WebVTT temp, and cleanup

- Wired `MediaRef.subtitle_sidecars` into local direct embedded opens.
  `subtitle_service::select_local_sidecar` selects a same-stem sidecar with
  the configured `subtitle_lang` (case-insensitive matching tag, then untagged
  sidecar, otherwise none; trimmed `none` disables selection). Selected SRT /
  ASS / VTT sidecars convert through the existing WebVTT pipeline and
  materialize into owner-only managed `vistora-subtitle-{pid}-{nanos}-{seq}.vtt`
  temp files via the new `player_subtitle` service. Remux/external/remote
  paths do not select local sidecars, and local `.mkv` remux sidecar wiring
  remains an open gap.
- Added `player_subtitle_name` / `is_player_subtitle_name` to root temp
  naming and the `playr::backend::temp_names` facade; VISTORA's aged temp sweep
  recognizes the subtitle family and skips directories. `PlayerShellState`
  now tracks `tracked_player_subtitle_path` with managed-path cleanup and
  replaces/cleans previous subtitle temps on open/teardown/failure/supersede
  paths off-thread, while stale HTML completions only clean their own HTML
  path. Updated the Settings subtitle help to describe local direct sidecar
  matching, untagged fallback, and no-match behavior. Comment-sicko flagged one
  stale test-seam doc clause (tracked resources now include the subtitle temp);
  the controller updated it. No code or comment deletions were required.

### S98 — native real-window interaction, subtitle, seek, and soak proof

- Rebuilt the `native-player` binary and ran the real X11/XWayland VISTORA
  window with `PLAYR_VISTORA_NATIVE_PLAYER=1`, `GPUI_X11_SCALE_FACTOR=randr`,
  the 10 s 1920x1080 48 fps H.264/AAC odyssey clip with a same-stem `.en.srt`,
  and a 30 s soak clip with its own `.en.srt`. The state index recorded both
  sidecars, and opening materialized managed temp VTT files.
- Native-proof measurements: both subtitle cues rendered in the dynamic
  texture (`shots/seek_paused.png`, `sub_off.png`, `sub_on_again.png`); CC off
  changed 2,961 video-region pixels and CC on restored an identical frame
  (`compare AE 0`); paused captures were byte-identical; digit-key `5` seeked
  the paused `0:07` frame to `0:05` with the matching cue; subtitle offset-plus
  and size-cycle buttons updated the UI to `+0.5s` and `125%`
  (`shots/soak_sub_adjust.png`); the 30 s clip reached `0:30 / 0:30` ended/PLAY
  with RSS `499,532 -> 502,104 -> 502,228 -> 502,224 kB` (stable tail, ~2.7 MB
  high-water variance); and Back/close removed the tracked temp subtitle.
  Evidence is under `/tmp/opencode/vistora-native-loop16/` (`shots/`,
  `app.log`, `EVIDENCE.md`).
- Client resize requests (`XResizeWindow`) and the fullscreen key were not
  applied by the tiling Hyprland XWayland window (geometry stayed `888x1044` at
  root origin `987,18`), so X11 live resize and fullscreen transition remain
  open. Updated `docs/vistora-architecture.md` and appended the dated Loop 16
  follow-up to `docs/libmpv-gpui-spike.md`; `README.md` and historical plan
  text were left untouched.

## Loop 16 final measured-state summary (2026-12-21)

Both Loop 16 slices (S97-S98) landed in the working tree without commits;
README and historical plan sections were left untouched.

Controller verification on the final tree:
- `cargo fmt --all -- --check` and `cargo metadata --locked --format-version 1`
  pass; `git diff --check` passes; workflow YAML parses for `ci.yml`,
  `vistora-package.yml`, `release.yml`, and `supply-chain.yml`.
- Root clippy `-D warnings` passes all four configurations; member clippy
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests` all-targets.
- Root tests: 591 lib + 110 CLI + 7 doctests; no-default lib 573;
  frontend-api lib 591; no-default + frontend-api lib 573. Member lib tests:
  1,219 passed / 1 ignored default; 1,330 passed / 1 ignored with
  `vistora-tests`; 1,229 passed / 1 ignored with `native-player`; 1,340
  passed / 1 ignored with `native-player,vistora-tests`.
- Root rustdoc `-D warnings` passes default and frontend-api; member rustdoc
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests`.
- All four headless UI suites pass: `vistora_ui` (15.72s),
  `vistora_redesign_ui` (167.84s), `vistora_player_fallback` (11.40s), and
  `vistora_embedded_open` (10.54s). The native-feature
  `vistora_embedded_open` run also passes (10.75s).
- Architecture guard: 32 tests pass, 618 files / 0 violations. Size budget:
  22 tests pass, 711 files / 3,697 functions, baseline 2 GPUI `Element`
  signature entries. Lua extension tests pass 99 + 170 assertions and both
  installer `sh -n` checks pass.
- Native-player status: local direct sidecar subtitles and real-window native
  controls/subtitle toggling/seek/30 s soak/cleanup are verified on Linux;
  WebView remains the production default. Zero-copy GPU texture interop,
  libmpv packaging/licenses, real hardware audio A/V sync, X11 live resize and
  fullscreen transition, long soak, local `.mkv` remux sidecars,
  macOS/Windows runner execution, and native cross-platform builds remain
  open.

## Loop 17 — local remux sidecar parity and real-window proofs

### S99 — shared local sidecar preparation and complete/progressive remux wiring

- Consolidated local sidecar preparation into typed
  `player_subtitle::LocalSidecarOutcome::{None, Ready, Failed}` and
  `prepare_local_sidecar`, and one shell `LocalPlaybackSubtitles` /
  `local_playback_subtitles` mapping shared by local direct opens, complete
  local remux, and progressive local remux. It preserves the Loop 16 language
  matching/materialization rules, warning copy, chosen language on failure,
  and `; playing without subtitles` error suffix.
- Complete local remux (`apply_remux_success`) now selects/materializes the
  local sidecar and passes track/language/error/temp path through
  `EmbeddedOpenArgs`; existing tracked player-asset cleanup owns failure,
  teardown, and replacement. Progressive local remux now carries a managed
  temp in `PreparedProgressive.local_subtitle_temp` alongside `copied_vtt`,
  applies language/error to `StreamRemuxSubtitles`, and passes the temp as
  `EmbeddedOpenArgs.subtitle_temp_path` in `finish_progressive_stream`.
  `cleanup_prepared_remux` removes a managed local subtitle temp on stale/drop
  while remote/served progressive paths keep `local_subtitle_temp: None` and
  their remux-owned `copied_vtt` cleanup. Settings subtitle help now covers
  direct and remuxed local videos.
- Added service and remux tests for Ready/Failed/None/none outcomes, complete
  and progressive wiring, stale/drop temp cleanup, remote/served preservation,
  and the existing direct-local test. Comment-sicko found zero comments,
  suppressions, stale docs, or workaround code in scope. The worker reported
  one unrelated root state-lock parallel-test flake that passed isolated and
  in the final controller matrix.

### S100 — real-window Matroska complete and progressive remux proofs

- Rebuilt the native feature binary and ran two real X11/XWayland VISTORA
  sessions with `PLAYR_VISTORA_NATIVE_PLAYER=1` and `GPUI_X11_SCALE_FACTOR=randr`:
  - Complete remux: `Remux Test (2026).mkv` (real Matroska, 1920x1080
    H.264/AAC, 10 s) plus `Remux Test (2026).en.srt`. One remux temp dir and
    one managed subtitle temp existed during playback; the native surface
    advanced `0:02 / 0:10` with `LOOP17 REMUX SUBTITLE PROOF ONE` rendered;
    Back removed both (1 -> 0 remux dir, 1 -> 0 subtitle temp).
  - Progressive remux: `Progressive Test (2026).mkv` (Matroska, 640x360
    HEVC/AAC, 5 s) plus `Progressive Test (2026).en.srt`. The log recorded
    `progressive stream plan=TranscodeHevc ... backend=cpu-libx264` (NVENC
    probe fell back to libx264) then native surface ready; playback advanced
    `0:02 / 0:05` with `LOOP17 PROGRESSIVE SUBTITLE PROOF` rendered over the
    test pattern; Back removed the tracked subtitle temp (1 -> 0) and left no
    remux dir.
- Evidence is under `/tmp/opencode/vistora-native-loop17/` (`shots_complete/`,
  `shots_progressive/`, `app_complete.log`, `app_progressive.log`,
  `EVIDENCE.md`). Updated `docs/vistora-architecture.md` and appended the
  dated Loop 17 follow-up to `docs/libmpv-gpui-spike.md`; `README.md` and
  historical plan text were untouched.

## Loop 17 final measured-state summary (2026-12-21)

Both Loop 17 slices (S99-S100) landed in the working tree without commits;
README and historical plan sections were left untouched.

Controller verification on the final tree:
- `cargo fmt --all -- --check` and `cargo metadata --locked --format-version 1`
  pass; `git diff --check` passes; workflow YAML parses for `ci.yml`,
  `vistora-package.yml`, `release.yml`, and `supply-chain.yml`.
- Root clippy `-D warnings` passes all four configurations; member clippy
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests` all-targets.
- Root tests: 591 lib + 110 CLI + 7 doctests; no-default lib 573;
  frontend-api lib 591; no-default + frontend-api lib 573. Member lib tests:
  1,222 passed / 1 ignored default; 1,338 passed / 1 ignored with
  `vistora-tests`; 1,232 passed / 1 ignored with `native-player`; 1,348
  passed / 1 ignored with `native-player,vistora-tests`.
- Root rustdoc `-D warnings` passes default and frontend-api; member rustdoc
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests`.
- All four headless UI suites pass: `vistora_ui` (16.08s),
  `vistora_redesign_ui` (169.59s), `vistora_player_fallback` (11.40s), and
  `vistora_embedded_open` (10.60s). The native-feature
  `vistora_embedded_open` run also passes (11.03s).
- Architecture guard: 32 tests pass, 618 files / 0 violations. Size budget:
  22 tests pass, 711 files / 3,700 functions, baseline 2 GPUI `Element`
  signature entries. Lua extension tests pass 99 + 170 assertions and both
  installer `sh -n` checks pass.
- Native-player status: local direct and complete/progressive local remux
  sidecar subtitles are verified in the real Linux native window with managed
  temp cleanup; WebView remains the production default. Zero-copy GPU texture
  interop, libmpv packaging/licenses, real hardware audio A/V sync, X11 live
  resize and fullscreen transition, long soak, macOS/Windows runner execution,
  and native cross-platform builds remain open.

## Loop 18 — native hardware audio, A/V sync, and volume parity

### S101 — early SW render timing, audio diagnostics, mixer identity, and linear volume

- Native `SwRenderContext::render` now passes
  `MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME=0` (FFI constant 12) so
  `mpv_render_context_render` returns after drawing into the SW buffer instead
  of waiting until target display time before the frame mailbox/GPUI
  upload/paint queue. Existing SW checks and cleanup are unchanged.
- Wrapped `mpv_request_log_messages` and added `Mpv::request_log_messages`;
  `create_mpv()` requests `"info"` logs after initialize and routes mpv
  `fatal`/`error`/`warn` levels to `tracing::warn` (lower levels stay debug)
  through `mpv_log_level_is_warn`. Native workers set
  `audio-client-name = "VISTORA"` so PipeWire/OS mixer streams identify the
  app, and `create_mpv()` is exposed `pub(super)` for the native test seam.
- `volume_to_mpv` now maps the normalized UI linear fraction through the cube
  root into mpv's cubic volume percentage, and `mpv_volume_to_fraction`
  applies the cubic inverse in `NativeObservations::payload_json`; `SetVolume`
  and `apply_prefs` share the forward helper. This matches WebView's linear
  `el.volume` instead of the previous cubic attenuation (UI 80% was 51.2%
  amplitude).
- Added native tests for mpv log-level classification, a headless
  libmpv-backed `audio-client-name`/info-log request check, and forward/inverse
  volume roundtrip/clamping assertions; updated `full_observations()` to use
  the forward helper and still assert UI 0.8. Comment-sicko found zero comments,
  suppressions, or stale in-scope claims; it noted libmpv's caution about
  disabling target-time waiting, which the real-window steady-state sync proof
  in S102 resolves.

### S102 — real-window hardware audio, A/V sync, track, volume, and mute proof

- Rebuilt `target/debug/vistora` with `native-player` and ran the final
  Linux/XWayland proof with `PLAYR_VISTORA_NATIVE_PLAYER=1` and
  `GPUI_X11_SCALE_FACTOR=randr` against `Audio Sync (2026).mp4` (40 s
  1920x1080 30 fps H.264, two 48 kHz stereo AAC tracks with 1 s white flashes
  and 1200 Hz / 1800 Hz beep markers).
- Logs recorded native selection and surface ready, then mpv info
  `AO: [pipewire] 48000Hz stereo 2ch floatp` and
  `VO: [libmpv] 1920x1080 yuv420p`; no desync, AO init, or no-sound warnings
  appeared (only two benign fixture UDTA parse warnings). The PipeWire stream
  on hardware Sink #2492 reported 48 kHz float32 stereo, uncorked/unmuted,
  `node.name`/`application.name` = `VISTORA`. ALSA
  `/proc/asound/card0/pcm0p/sub0/status` was `RUNNING` with `hw_ptr`
  64,328 -> 83,680 over 0.403 s (48,000 frames/s), `MMAP_INTERLEAVED S32_LE
  2ch 48000`, period 1024, buffer 32768.
- Direct X11 pixel/60 Hz + 48 kHz monitor-capture probe (`av_sync_probe.py`)
  measured track 1 offsets of 58.97/59.04/75.83 ms on the first three startup
  warmup pulses then 9.17/9.22/9.30/9.38/9.45 ms steady (mean 9.30 ms, spread
  0.28 ms); track 2 after switching measured 22.65/22.76/6.14/6.24 ms (max
  22.76 ms). Pre-fix baseline was 39.4-56.2 ms (mean 54.0 ms) versus reference
  `mpv --vo=x11` 0.33-0.56 ms (mean 0.41 ms) on the same path.
- UI `AUDIO 1/2` -> `2/2` switched aid 1 -> 2 and monitor spectra changed
  from 1200 Hz peak 2,074,215 / 1800 Hz 53 to 1200 Hz 0.35 / 1800 Hz
  1,218,731. Windows of raw monitor capture gave UI 100% RMS 0.18660/peak
  0.71987, UI 80% RMS 0.148998/peak 0.57602 (RMS ratio 0.7985, peak ratio
  0.8002, delta -1.955 dB versus -1.938 dB expected), mute RMS/peak 0.0, and
  unmute RMS 0.148998/peak 0.57609. Live UI screenshots confirmed `AUDIO 2/2`,
  held `80%`, `Muted`, and restored `80%`; host sink mute/volume were
  unchanged after teardown.
- Evidence is under `/tmp/opencode/vistora-native-loop18/` (`EVIDENCE.md`,
  `app.log`, `final_sync_track1.json`, `final_sync_track2.json`,
  `final_sink_inputs.txt`, `final_pcm_*.txt`, `volume_*.raw`, `muted.raw`,
  `unmuted.raw`, `track*_spectrum.json`, `shots_final/`). Updated
  `docs/vistora-architecture.md` and appended the dated Loop 18 follow-up to
  `docs/libmpv-gpui-spike.md`; `README.md` and historical plan text stayed
  untouched.

## Loop 18 final measured-state summary (2026-12-21)

Both Loop 18 slices (S101-S102) landed in the working tree without commits;
README and historical plan sections were left untouched.

Controller verification on the final tree:
- `cargo fmt --all -- --check` and `cargo metadata --locked --format-version 1`
  pass; `git diff --check` passes; workflow YAML parses for `ci.yml`,
  `vistora-package.yml`, `release.yml`, and `supply-chain.yml`.
- Root clippy `-D warnings` passes all four configurations; member clippy
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests` all-targets.
- Root tests: 591 lib + 110 CLI + 7 doctests; no-default lib 573;
  frontend-api lib 591; no-default + frontend-api lib 573. Member lib tests:
  1,222 passed / 1 ignored default; 1,338 passed / 1 ignored with
  `vistora-tests`; 1,234 passed / 1 ignored with `native-player`; 1,350
  passed / 1 ignored with `native-player,vistora-tests`.
- Root rustdoc `-D warnings` passes default and frontend-api; member rustdoc
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests`.
- All four headless UI suites pass: `vistora_ui` (15.75s),
  `vistora_redesign_ui` (168.51s), `vistora_player_fallback` (11.46s), and
  `vistora_embedded_open` (10.82s). The native-feature
  `vistora_embedded_open` run also passes (10.84s).
- Architecture guard: 32 tests pass, 618 files / 0 violations. Size budget:
  22 tests pass, 711 files / 3,703 functions, baseline 2 GPUI `Element`
  signature entries. Lua extension tests pass 99 + 170 assertions and both
  installer `sh -n` checks pass.
- Native-player status: hardware audio and steady-state A/V sync are verified
  in the real Linux native window on the PipeWire/ALSA sink (track 1 9.2-9.5
  ms, track 2 6.1-6.2 ms after first-three-pulse startup warmup 59-76 ms;
  `AO: [pipewire]`, ALSA PCM RUNNING at 48 kHz, VISTORA stream identity,
  track switch, digital mute silence, and UI 80% -> 0.800 linear amplitude).
  WebView remains the production default. Zero-copy GPU texture interop,
  libmpv packaging/licenses, X11 live resize and fullscreen transition, long
  soak, macOS/Windows runner execution, and native cross-platform builds
  remain open.

## Loop 19 — native viewport, fullscreen transition, and long-soak proof

### S103 — native aspect fit, fullscreen overlay layout, and fullscreen state reconciliation

- Added `contain_video_bounds` in
  `crates/playr-vistora/src/player_backend/native/surface.rs` to center a
  16:9 (1920x1080) box inside arbitrary `Bounds<Pixels>` with
  zero/negative/non-finite guards. `VideoSurfaceElement::prepaint` computes
  fitted bounds and `paint` draws the dynamic texture at those bounds while
  the element still fills its slot, so non-16:9 windows letterbox or
  pillarbox with the theme background instead of stretching. Added five unit
  tests: exact 16:9, wide, tall, fractional 888x641, and invalid containers.
- Added typed `PlayerLayout { Windowed, Fullscreen }` in
  `crates/playr-vistora/src/pages/player.rs` and a stable `player-video` test
  id. Windowed keeps the flex flow. Fullscreen keeps the video full-page and
  positions the up-next card and chrome/control bar as an absolute bottom
  overlay so chrome animation and hide do not resize or rescale the video.
  `crates/playr-vistora/src/app_render/page_shell.rs` passes `PlayerLayout`
  from cached fullscreen state.
- Changed `set_player_fullscreen` in
  `crates/playr-vistora/src/app_events/player.rs` to toggle the platform
  window only when `window.is_fullscreen() != value`, then stamp cached
  `apply_fullscreen_toggle`. This prevents cached-flag and window inversion
  on compositor exit within the 750 ms grace or external entry.
- Added `crates/playr-vistora/tests/vistora_redesign_ui/player_fullscreen.rs`
  and wired it in `crates/playr-vistora/tests/vistora_redesign_ui/main.rs`
  with three sequential headless UI flows: fullscreen layout/resize/exit,
  compositor-exit inversion, and external-entry inversion. Comment-sicko
  deleted a stale module comment in `main.rs` and found no other scoped
  comment or suppression issues.
- Verification reported by the implementation owner:
  `cargo fmt --all -- --check`; member lib tests with
  `native-player,vistora-tests` 1,356 passed / 1 ignored;
  `vistora_redesign_ui` 1 passed (242.06 s); member clippy clean for both
  feature configurations; architecture guard 618 files / 0 violations; size
  budget 0 over-budget with 2 recorded overrides.

### S104 — rebuilt-binary real-window proof and final 600 s soak

- Rebuilt debug `target/debug/vistora` with `native-player` (sha256
  `8e813c748973d8f0a41266f21afa32e9cff97dfe7e31ccc6bdbdf4db4bd3efbb`,
  mtime `2026-12-21 14:04:51 +0100`) and ran the real X11/XWayland proof with
  `PLAYR_VISTORA_NATIVE_PLAYER=1` and `GPUI_X11_SCALE_FACTOR=randr`.
- Contain-fit changed the real window from stretched video to centered 16:9
  content with theme-black bars: tiled 888x1044 bbox 888x500 at y=198..697
  (ratio 1.7760; old binary 888x692 at 1.2832); floating 1920x1080 bbox
  1528x860 at 1.7767 with 196 px side bars; large 2520x1380 bbox 2062x1160 at
  1.7776 with 229 px side bars (old 2520x1160 at 2.1724); small 1620x780 bbox
  996x560 at 1.7786 with 312 px side bars (old 1620x560 at 2.8929). Outside
  samples were `rgb(8,7,6)`.
- Fullscreen entered via the player button with `_NET_WM_STATE_FULLSCREEN`,
  X11 geometry `0 0 1920 1080`, Hyprland `fullscreen: 2` /
  `fullscreenClient: 2`, and no header/titlebar. Chrome visible kept the
  video at full 1920 width from y=0 with the bottom bar overlaying
  y=962..1079 (118 px); 4.6 s idle gave 1920x1080 at ratio 1.7778; pointer
  movement returned chrome. The in-video brown bar stayed 159x777 at
  y=122..898 across visible, idle, and return captures (the old chrome-visible
  capture squashed it to 159x693 at y=108..800). Escape restored tiled
  987 18 888 1044, focused-only state, and continuing audio/ALSA. Hyprland
  refused resize while fullscreen and `XResizeWindow(1600,900)` was ignored;
  synthetic 1024x640 fullscreen resize is covered by the headless UI test.
- Live windowed resize ran floating 1920x1080 -> 2520x1380 -> 1620x780 ->
  restore tiled 987 18 888 1044 with contained content, moving bar, correct
  timers, and continuing ALSA. External Hyprland fullscreen entry while
  cached windowed kept the windowed layout (1528x860 bbox); pressing `f`
  stayed fullscreen and adopted fullscreen layout (1920x1080 bbox, header
  gone), and Escape exited to tiled 987 18 888 1044.
- 10 s sync probes on the rebuilt binary measured tiled 888x1044 mean
  33.44/median 8.52 ms (8.38-108.44) and mean 34.04/median 14.56 ms
  (12.18-81.25), quiet-host tiled 13.08-13.33 ms spread 0.25, fullscreen
  1920x1080 mean 7.08/median 8.97 ms (-7.80 to 9.10; 9/10 pairs 8.9-9.1),
  large 2520x1380 mean 105.94/median 103.58 ms (85.65-138.01), and small
  1620x780 mean 56.87 ms on the first 10 s then mean 40.63/median 34.18 ms
  (17.44-84.18) after settling. Another session's recursive grep used about
  90% CPU during part of the probes and inflated tiled/small bursts; large
  stayed about 106-117 ms. Reference `mpv --vo=x11` on the same path
  measured -0.73/-9.82 ms means with 2.3-2.6 ms spread, versus -13.3..+6.7
  ms across exact geometries in the earlier pre-fix proof. Source audit
  points to per-frame `window.refresh()` full-tree/GPU redraws in
  `update_dynamic_texture`, roughly three 8.29 MB CPU copies per frame, and
  X11 Vulkan FIFO (`desired_maximum_frame_latency: 2`) / XWayland compositor
  queuing; the exact split is not proven, so large-windowed debug-build
  latency stays an open caveat.
- Final 600 s soak on the rebuilt binary (`Viewport Soak (2026).mp4`,
  720.07 s fixture) ran from 14:30:51.866 to close at 14:41:18 (~626 s
  continuous; final sample at 600.031 s). RSS went 450,868 -> 456,248 kB
  (+5,380 kB, +1.19%), front-loaded (+928 kB first 40 s), with one
  +3,156 kB step at 270.5-316.1 s around the mid probe/screenshot, then
  +408 kB over the remaining 284 s (1.44 kB/s), plateau-like rather than
  linear. ALSA was `RUNNING` at all 15 samples; `hw_ptr` advanced
  423,096 -> 28,904,432 over 593.36 s (48,000.09 fps) and the full span was
  28,910,376 frames / 602.3005 s (47,999.92 fps). PipeWire sink-input `#5427`
  on sink 2492 was present at every sample as the only stream, `float32le
  2ch 48000Hz`, stream volume 100%, unmuted, with VISTORA identity. Threads
  stayed at 70; render thread averaged 0.881 core and process 1.737 cores.
  Mid 3 s markers were 29.44/27.16/29.57 ms (mean 28.72, spread 2.41) and
  late markers 33.61/31.34/50.43 ms (median 33.61). Logs had only 3 font
  warnings plus info lines and zero mpv warn, error, fatal, desync, or panic
  lines. Host sink mute/volume were identical before, at all 15 samples, and
  after (`Mute: no`, 5% / -78.06 dB); `wireplumber/default-routes` mtime was
  unchanged. The earlier pre-fix soak also passed audio and RSS but another
  actor changed host sink volume 30% -> 5% at 13:50:40; this run started at
  that 5% baseline and recorded no app sink mutation. Clean
  `WM_DELETE_WINDOW` close took about 0.2 s with 0 sink-inputs, no
  `vistora`/`mpv`/`vlc` processes, state holding only library index and lock,
  empty temp scan, PCM `closed` after drain, and sink `SUSPENDED`.
- Evidence is under `/tmp/opencode/vistora-native-loop19/` (`EVIDENCE.md`,
  `final2/`). Updated `docs/vistora-architecture.md` and appended the dated
  Loop 19 follow-up to `docs/libmpv-gpui-spike.md`; `README.md` and historical
  plan text stayed untouched.

## Loop 19 final measured-state summary (2026-12-21)

Both Loop 19 slices (S103-S104) landed in the working tree without commits;
README and historical plan sections were left untouched.

Controller verification on the final tree
(`/tmp/opencode/loop19-final-tree-matrix.log`, ending
`LOOP19_FINAL_TREE_MATRIX_OK`):
- `cargo fmt --all -- --check`,
  `cargo metadata --locked --format-version 1`, and `git diff --check` pass;
  workflow YAML parses for `ci.yml`, `vistora-package.yml`, `release.yml`,
  and `supply-chain.yml`.
- Root clippy `-D warnings` passes all four configurations; member clippy
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests` all-targets. One initial matrix failure came
  from comment-sicko deleting the crate-level doc comment in
  `tests/vistora_redesign_ui/main.rs`; restoring an accurate one-line crate
  doc comment fixed it, and all four member clippy configurations reran clean.
- Root tests: 591 lib + 110 CLI + 7 doctests; no-default lib 573;
  frontend-api lib 591; no-default + frontend-api lib 573. The known root
  state-lock parallel-test flake
  (`record_play_skips_save_when_state_lock_is_busy`) failed transiently twice
  during matrix confirmation, then passed isolated, earlier full reruns, 20
  consecutive full local reruns, and the final matrix rerun 573/0.
- Member lib tests: default 1,223 passed / 1 ignored (1,224 total);
  `vistora-tests` 1,339 passed / 1 ignored (1,340); `native-player` 1,240
  passed / 1 ignored (1,241); `native-player,vistora-tests` 1,356 passed / 1
  ignored (1,357).
- Root rustdoc passes default and frontend-api; member rustdoc passes default,
  `vistora-tests`, `native-player`, and `native-player,vistora-tests` with
  `RUSTDOCFLAGS=-D warnings` (six configurations total).
- UI suites pass: `vistora_ui` 17.94 s test (23 s wall),
  `vistora_redesign_ui` 195.55 s initial and 195.76 s final confirmation
  (202 s wall), `vistora_player_fallback` 12.41 s test (18 s wall),
  `vistora_embedded_open` 11.90 s test (18 s wall), and native-feature
  `vistora_embedded_open` 11.99 s test (84 s wall).
- Architecture guard: 32 tests pass, 618 files / 0 violations. Size budget:
  22 tests pass, 712 files / 3,717 functions, baseline 0 files / 2 functions
  (2 recorded overrides). Lua extension tests pass 99 + 170 assertions and
  both installer `sh -n` checks pass.
- Final proof binary was restored after the UI tests: `target/debug/vistora`
  sha256 `8e813c748973d8f0a41266f21afa32e9cff97dfe7e31ccc6bdbdf4db4bd3efbb`,
  mtime `2026-12-21 14:04:51 +0100`, matching the real-window and soak proof
  hash.
- Native-player status: Loop 19 verified native 16:9 contain-fit with theme
  letterbox and pillarbox bars, fullscreen overlay chrome with no video
  rescale, fullscreen state reconciliation against actual window state, live
  windowed resize and restore, and real fullscreen enter, chrome hide, return,
  and exit (Hyprland refused resize while fullscreen; the synthetic headless
  1024x640 fullscreen resize covers that path). The final 600 s soak on the
  rebuilt binary held ALSA at 48,000 fps with the VISTORA PipeWire stream,
  unchanged host sink, clean close, and RSS +1.19% with one warmup step then a
  plateau. WebView remains the production default and release archives do not
  link libmpv. Large-windowed debug-build A/V latency (~85-138 ms at 2520x1380
  versus ~9 ms fullscreen and reference mpv within -13 to +7 ms) remains
  open; the exact split among per-frame full-tree redraw, software copies, and
  X11/XWayland present queueing is not proven. Zero-copy GPU texture interop,
  libmpv packaging/licenses, macOS/Windows runner execution, and native
  cross-platform builds remain open.

## Loop 20 — Wayland default launch for the native player (2026-12-21)

Loop 20 closes the large-windowed native-player A/V latency opened in Loop 19.
It has one slice, S105. The working tree stayed uncommitted; `README.md` and
historical plan text were left untouched.

### S105 — platform-default windowing for native-player mode and latency proof

- Read-only investigation first measured the limiter on the Loop 19 binary:
  X11 large 2520x1380 grim mean 119.88 ms (7 pairs, 82.32-156.58) against a
  reference `mpv --vo=x11` grim calibration of 27.51 ms large and 24.65 ms
  tiled. Wayland large measured 53.23 ms mean (7 pairs, 44.05-63.03), while
  main-thread CPU stayed similar. X11 FIFO queued 2-3 frames behind the
  full-tree refresh and upload load; Wayland Mailbox did not.
- `crates/playr-vistora/src/lib.rs` gained `LaunchWindowing { X11,
  PlatformDefault }` and pure `launch_windowing(env)`. Non-empty
  `PLAYR_VISTORA_WAYLAND` selects platform default. In a Linux
  `native-player` build, truthy `PLAYR_VISTORA_NATIVE_PLAYER` selects platform
  default (Wayland when available, X11 fallback). Otherwise non-empty
  `DISPLAY` selects X11 so WebView stays on XWayland, and no display selects
  platform default. Six tests cover these cases across default and
  `native-player` library runs.
- Settings help (`pages/settings/playback.rs`, `pages/settings.rs`) and Linux
  diagnostics (`services/system/diagnostics_service.rs` and tests) now
  describe the WebView X11 requirement and the native-player Wayland default
  without claiming Wayland always lacks the integrated player.
- Real-window proof on the rebuilt debug binary
  (`sha256 1a6791dff772519a47a615dd50add8810e36abe1e126ddcbde27e3f0248d7ece`,
  mtime `2026-12-21 16:14:53 +0100`, size `1,154,551,312` bytes) opened a
  native Wayland window (`xwayland: false`) with no `PLAYR_VISTORA_WAYLAND`.
  Keyboard-started playback showed VISTORA PipeWire identity and ALSA
  `RUNNING`. Tiled 888x1044 probes measured mean 39.508 ms, median 36.136 ms
  (28.009-70.057, 8 pairs, spread 42.048); large 2520x1380 measured mean
  48.448 ms, median 41.255 ms (29.062-86.668, 8 pairs, spread 57.606). Large
  minus tiled was +8.940 ms mean and +5.119 ms median, inside probe spread.
  Main/render thread CPU moved 0.478/0.881 core tiled to 0.485/0.867 large.
  Fullscreen `f` reached 1920x1080 full-viewport video and Escape restored
  tiled. A fresh WebView launch stayed XWayland (`xwayland: true`) with no
  native-player lines. Both sessions closed cleanly with 0 sink-inputs and
  processes, no temp files, and unchanged host sink mute/volume. Evidence is
  under `/tmp/opencode/vistora-native-loop20/` (`EVIDENCE.md`, `final/`).
- Residual work: X11-only desktops still use X11 FIFO, the software copies
  and full-tree refresh remain, and zero-copy GPU interop, packaging and
  licenses, and macOS/Windows native builds remain open under
  `docs/best-of-two-plan.md`.

## Loop 20 final measured-state summary (2026-12-21)

Loop 20 slice S105 landed in the working tree without commits; README and
historical plan text stayed untouched. Comment-sicko review accepted one
finding: the private `launch_application` doc block in
`crates/playr-vistora/src/lib.rs` was deleted because it duplicated settings
copy, diagnostics text, and tests. The final tree rebuild after that
comment-only cleanup is `target/debug/vistora` sha256
`3d4ea0bba9e94931c65cafa4ad68e317cebb297cf8df48652380493b0cb7af38`
(mtime `2026-12-21 16:41:16 +0100`, size `1,154,551,312` bytes); the
real-window proof above ran on the preceding rebuild
`1a6791dff772519a47a615dd50add8810e36abe1e126ddcbde27e3f0248d7ece` with
identical code and only the removed private doc block differing.

Controller verification on the final tree
(`/tmp/opencode/loop20-final-tree-matrix.log`, ending
`LOOP20_FINAL_TREE_MATRIX_OK`):
- `cargo fmt --all -- --check`, `cargo metadata --locked --format-version 1`,
  and `git diff --check` pass; workflow YAML parses for `ci.yml`,
  `vistora-package.yml`, `release.yml`, and `supply-chain.yml`; Lua extension
  tests and both installer `sh -n` checks pass.
- Root clippy `-D warnings` passes all four configurations; member clippy
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests` all-targets.
- Root tests: 591 lib + 110 CLI + 7 doctests; no-default lib 573;
  frontend-api lib 591; no-default and frontend-api lib 573. Member lib
  tests: default 1,229 passed and 1 ignored (1,230 total); `vistora-tests`
  1,345 passed and 1 ignored (1,346); `native-player` 1,246 passed and 1
  ignored (1,247); `native-player,vistora-tests` 1,362 passed and 1 ignored
  (1,363). The six new `launch_windowing` tests run in all four member lib
  configurations. Matrix UI tests replaced `target/debug/vistora` with the
  test-feature artifact
  `e6624feb17adeb3ad07430550922a66d4f3d39507e37318a4c309b96b1b46151`;
  rebuilding with `cargo build -p playr-vistora --features native-player
  --locked` restored the normal binary hash
  `3d4ea0bba9e94931c65cafa4ad68e317cebb297cf8df48652380493b0cb7af38`.
- Root rustdoc passes default and frontend-api; member rustdoc passes default,
  `vistora-tests`, `native-player`, and `native-player,vistora-tests` with
  `RUSTDOCFLAGS=-D warnings` (six configurations).
- UI suites pass: `vistora_ui` 16.02 s, `vistora_redesign_ui` 175.73 s,
  `vistora_player_fallback` 11.55 s, `vistora_embedded_open` 10.83 s, and
  native-feature `vistora_embedded_open` 10.63 s.
- Architecture guard: 32 tests pass, 618 files and 0 violations. Size budget:
  22 tests pass, 712 files and 3,718 functions, baseline 0 files and 2
  function overrides.
- Transient flake report: the first final-matrix attempt failed
  `cargo test --locked --no-default-features --features frontend-api --lib`
  at the known root parallel-test flake
  `run::record::tests::record_play_skips_save_when_state_lock_is_busy`. The
  isolated test passed, the full 573-test configuration passed immediately
  after, and the fresh full matrix rerun passed all 39 commands. The matrix
  log is `/tmp/opencode/loop20-final-tree-matrix.log`.
- Native-player status: Wayland default launch verified on the real window
  with tiled/large A/V probes flat within spread, fullscreen enter and exit,
  WebView X11 proof, clean close, zero leftovers, and unchanged host sink.
  X11-only large-window latency, software frame copies and full-tree refresh,
  zero-copy GPU interop, libmpv packaging and licenses, and macOS/Windows
  native builds remain open under `docs/best-of-two-plan.md`.

## Loop 21 — native video surface cost and GPU-written dynamic texture (2026-12-21)

Loop 21 lands slices S106 and S107 in the working tree without commits;
README and historical plan text stayed untouched.

### S106 — mailbox handoff and fused frame copy

- `player_backend/native/render.rs`: `FrameMailbox` now stores a latest
  snapshot plus spare buffers. `fill_bgr0_frame` fuses the 7680-byte row copy
  and alpha=255 fill in one `u32` pass outside the lock.
  `publish_bgr0(seq, Vec<u8>)` swaps under a short lock and recycles replaced
  buffers; `take_latest_after` skips stale sequences and recycles them;
  `recycle` returns upload buffers to the pool. Render-thread buffer
  acquisition happens outside the lock. The foreground upload in
  `surface.rs` holds no mailbox lock during `update_dynamic_texture`, recycles
  the snapshot on both success and failure, and no longer calls `cx.notify()`.
- Three mailbox tests cover alpha/color preservation and wrong sizes, latest
  and recycled buffer reuse, and stale sequence recycling.
- Measured together with S107, the render thread did not fall below the
  planned 0.70 core target (0.885 tiled, 0.897 large), but the lock handoff
  and buffer reuse removed per-frame allocation and lock wait without a new
  path. The main-thread gain came from S107.

### S107 — GPU-written dynamic texture with CPU fallback

- `crates/playr-vistora/Cargo.toml` enables optional
  `gpui-fast-wgpu = "=0.1.22"` from `native-player`; `Cargo.lock` changed only
  the member dependency list. `docs/dependencies.md` records the direct
  dependency.
- New `player_backend/native/gpu_texture.rs` holds `GpuVideoTexture`: a
  `WgpuDynamicTexture` from `wgpu_context().create_dynamic_texture`, a
  reusable 1920x1080 staging texture with `COPY_DST | TEXTURE_BINDING`, a
  `Nearest` sampler, and a full-screen triangle blit pipeline. `fs_bgra`
  outputs `rgb, 1.0`; `fs_rgba` swaps channels for the Rgba8Unorm fallback.
  Uploads use `queue.write_texture` then draw into the target inside
  `WgpuDynamicTexture::render`, which calls `refresh_dynamic_texture` so the
  directly painted video sprite presents without full-tree `window.refresh()`.
  Creation clears opaque black once.
- `surface.rs` exposes one `NativeTexture` contract (`Gpu(Rc<GpuVideoTexture>)`
  or `Cpu(DynamicTexture)`) with `new`, `upload`, `paint`, and `release`.
  `NativeTexture::new` logs `gpu-written` on success or `cpu-fallback (...)`.
  `mod.rs` constructs `NativeTexture::new(window)` and releases it on session
  spawn failure. Existing contain-fit tests stay green.
- Four GPU tests cover format entry-point selection, shader entry points,
  frame extent/length validation, and opaque initial CPU bytes.

Real-window proof on the rebuilt debug binary
(`sha256 41b9c9a6d80a7b7f4a35a1747f502e5789fe3dd2ceebb12f05d306d607f1c0c1`,
mtime `2026-12-21 17:29:34 +0100`, size `1,157,500,824` bytes):
- Wayland default launch logged `native video texture path: gpu-written`,
  red/green orientation passed without flip or channel swap, fullscreen `f`
  and Escape worked, and clean close left 0 processes/sink-inputs/temp files.
- Thread CPU tiled/large: process 1.497/1.485 cores, main 0.180/0.172,
  render 0.885/0.897 versus Loop 20 baseline 1.744/1.706, 0.478/0.485,
  0.881/0.867. Main target below 0.25 core passed; render remains limiter.
- A/V probes were noisy under host load 0.44 to 2.7: tiled mean 36.560 and
  late tiled 75.644; large combined 16 pairs mean 59.768, median 61.718.
  No large-window latency win claimed from this noisy run.
- X11-only launch (`WAYLAND_DISPLAY` unset) logged `gpu-written` but kept the
  large-window latency residual: tiled mean 84.742, large mean 126.068 ms.
- Host sink mute stayed `no`; volume changed 5% to 20% during the X11 phase
  with no app sink-volume write, recorded as external interference.
- Residual: true zero-copy GPU decode and hardware decode, render-thread
  cost, X11 large-window latency, libmpv packaging and licenses, and
  macOS/Windows native builds remain open under `docs/best-of-two-plan.md`.
  Evidence is under `/tmp/opencode/vistora-native-loop21/`.

## Loop 21 final measured-state summary (2026-12-21)

Loop 21 slices S106 and S107 landed in the working tree without commits;
README and historical plan text stayed untouched. Comment-sicko review found
one plain comment in `crates/playr-vistora/Cargo.toml`; it was deleted.

Controller verification on the final tree
(`/tmp/opencode/loop21-final-tree-matrix.log`, ending
`LOOP21_FINAL_TREE_MATRIX_OK`):
- `cargo fmt --all -- --check`, `cargo metadata --locked --format-version 1`,
  and `git diff --check` pass; workflow YAML parses for `ci.yml`,
  `vistora-package.yml`, `release.yml`, and `supply-chain.yml`; Lua extension
  tests and both installer `sh -n` checks pass.
- Root clippy `-D warnings` passes all four configurations; member clippy
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests` all-targets.
- Root tests: 591 lib + 110 CLI + 7 doctests; no-default lib 573;
  frontend-api lib 591; no-default and frontend-api lib 573. Member lib
  tests: default 1,229 passed and 1 ignored (1,230 total); `vistora-tests`
  1,345 passed and 1 ignored (1,346); `native-player` 1,252 passed and 1
  ignored (1,253); `native-player,vistora-tests` 1,368 passed and 1 ignored
  (1,369). Six new Loop 21 native tests (two mailbox plus four GPU/texture
  helpers) run in the `native-player` configurations.
- Root rustdoc passes default and frontend-api; member rustdoc passes default,
  `vistora-tests`, `native-player`, and `native-player,vistora-tests` with
  `RUSTDOCFLAGS=-D warnings` (six configurations).
- UI suites pass: `vistora_ui` 15.76 s, `vistora_redesign_ui` 179.75 s,
  `vistora_player_fallback` 11.35 s, `vistora_embedded_open` 10.66 s, and
  native-feature `vistora_embedded_open` 10.85 s.
- Architecture guard: 32 tests pass, 619 files and 0 violations. Size budget:
  22 tests pass, 713 files and 3,740 functions, baseline 0 files and 2
  function overrides. `docs/dependencies.md` records the optional direct
  `gpui-fast-wgpu = "=0.1.22"` dependency added under `native-player`.
- Matrix UI tests replaced `target/debug/vistora` with the test-feature
  artifact
  `cb8bd3094ed4392c9bbe83dd747554b7f0df1a34279b37903c5622087929cb0e`;
  rebuilding with `cargo build -p playr-vistora --features native-player
  --locked` restored the normal proof binary hash
  `41b9c9a6d80a7b7f4a35a1747f502e5789fe3dd2ceebb12f05d306d607f1c0c1`
  (mtime `2026-12-21 17:29:34 +0100`, size `1,157,500,824` bytes), matching
  the real-window proof hash.
- Native-player status: Wayland default launch and GPU-written dynamic texture
  path verified on the real window with main-thread cost down to
  0.180/0.172 core at tiled/large, orientation and channel order correct,
  fullscreen enter/exit, X11-only GPU path logging, clean close, zero
  processes/sink-inputs/temp files. Render thread remains limiting near 0.9
  core, A/V probes were noisy, X11-only large-window latency stays high, and
  true zero-copy GPU decode, hardware decode, libmpv packaging and licenses,
  and macOS/Windows native builds remain open under
  `docs/best-of-two-plan.md`.

## Loop 22 — packaging and license records (2026-12-21)

Loop 22 lands slices S110 and S111 in the working tree without commits;
README and historical plan text stayed untouched. No runtime source changed.

### S110 — packaging and license records

- New `docs/PACKAGING.md` documents the default WebView Linux archive and the
  optional native-player Linux archive, build and runtime libmpv packages,
  archive members, verifier commands, current limitations, and GPL/LGPL
  obligations for system-linked libmpv and FFmpeg. It states that the text is
  not legal advice.
- New root `THIRD_PARTY_NOTICES.md` lists project MIT license, direct Rust
  dependencies for `playr` and `playr-vistora` with versions and SPDX
  identifiers from `cargo metadata --locked`, vendored hls.js 1.5.13
  Apache-2.0, bundled Fraunces and Manrope fonts SIL OFL 1.1, optional
  native-player libmpv/FFmpeg notes, and the transitive notice gap.
- `packaging/README.md` links the new docs, lists `THIRD_PARTY_NOTICES.md` in
  each archive, and documents the separate native Linux archive and its
  system libmpv runtime dependency. `docs/vistora-architecture.md` and
  `docs/dependencies.md` reflect the optional `gpui-fast-wgpu` dependency and
  the two Linux channels.
- New `scripts/verify-vistora-archive.py` checks archive layout and path
  safety, required binary/license/notices files, desktop metadata for Linux
  WebView, MIT license text, third-party notice markers, forbidden bundled
  libmpv/FFmpeg library files, and optional `ldd` linkage. New
  `scripts/test_packaging.py` adds 23 tests.

### S111 — package build and archive verification

- `.github/workflows/vistora-package.yml` includes `THIRD_PARTY_NOTICES.md`
  in Linux, macOS, and Windows WebView archives, verifies each archive with
  the script, captures and checks Linux `ldd`, and adds a separate
  `native-linux-x86_64` job that installs `libmpv-dev`, builds the native
  release, stages `vistora-native-<version>-linux-x86_64.tar.gz`, checks
  `ldd` has libmpv, and uploads the artifact. `.github/workflows/ci.yml`
  runs the packaging verifier tests.
- Local release verification under
  `/tmp/opencode/vistora-native-loop22/package-test/` built both release
  binaries: WebView archive 12,823,396 bytes, SHA-256
  `6e438df890736966fa07b5a6aa84f4f953561860a0b08be8ce5107023f21e91c`,
  145 ldd resolved lines and 0 libmpv lines; native archive 12,880,119 bytes,
  SHA-256 `37699f10a436102ae4dfa703446f5ad46f51642285de6fad3cccb80b57caa5df`,
  264 ldd resolved lines and one `libmpv.so.2` line. Both passed the verifier
  on their channel. Workflow YAML parses and 23 packaging tests pass.
- Unproven/open: no remote GitHub Actions run; no clean-machine install and
  playback smoke of the native archive; full transitive crate notices and
  complete third-party license text bundles (Apache-2.0, OFL font texts) are
  not generated yet.

## Loop 22 final measured-state summary (2026-12-21)

Loop 22 slices S110 and S111 landed in the working tree without commits;
README and historical plan text stayed untouched. Comment-sicko review led to
deleting the duplicated workflow header comment, two build-dependency
narration comment blocks, and Python internal docstrings while keeping the
one-line CLI docstring; inline action-pin version labels were kept as existing
repository-wide workflow provenance.

Controller verification on the final tree
(`/tmp/opencode/loop22-final-tree-matrix.log`, ending
`LOOP22_FINAL_TREE_MATRIX_OK`):
- `cargo fmt --all -- --check`, `cargo metadata --locked --format-version 1`,
  and `git diff --check` pass; workflow YAML parses for `ci.yml`,
  `vistora-package.yml`, `release.yml`, and `supply-chain.yml`; Lua extension
  tests, both installer `sh -n` checks, `python3 scripts/test_packaging.py`
  (23 tests), and the archive verifier help check pass.
- Root clippy `-D warnings` passes all four configurations; member clippy
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests` all-targets.
- Root tests: 591 lib + 110 CLI + 7 doctests; no-default lib 573;
  frontend-api lib 591; no-default and frontend-api lib 573. Member lib
  tests: default 1,229 passed and 1 ignored (1,230 total); `vistora-tests`
  1,345 passed and 1 ignored (1,346); `native-player` 1,252 passed and 1
  ignored (1,253); `native-player,vistora-tests` 1,368 passed and 1 ignored
  (1,369).
- Root rustdoc passes default and frontend-api; member rustdoc passes default,
  `vistora-tests`, `native-player`, and `native-player,vistora-tests` with
  `RUSTDOCFLAGS=-D warnings` (six configurations).
- UI suites pass: `vistora_ui` 16.79 s, `vistora_redesign_ui` 186.96 s,
  `vistora_player_fallback` 12.48 s, `vistora_embedded_open` 11.63 s, and
  native-feature `vistora_embedded_open` 11.98 s.
- Architecture guard: 32 tests pass, 619 files and 0 violations. Size budget:
  22 tests pass, 713 files and 3,740 functions, baseline 0 files and 2
  function overrides.
- Matrix UI tests replaced `target/debug/vistora` with the test-feature
  artifact
  `cb8bd3094ed4392c9bbe83dd747554b7f0df1a34279b37903c5622087929cb0e`;
  rebuilding with `cargo build -p playr-vistora --features native-player
  --locked` restored the normal proof binary hash
  `41b9c9a6d80a7b7f4a35a1747f502e5789fe3dd2ceebb12f05d306d607f1c0c1`.
- Packaging status: WebView and native Linux release archives built and
  verified locally with `ldd` linkage checks; default WebView archives stay
  free of libmpv; notice and license records added. Remote Actions execution,
  clean-machine install/playback smoke, full transitive notice aggregation,
  complete third-party license text bundles, true zero-copy/hardware decode,
  and macOS/Windows native builds remain open under `docs/best-of-two-plan.md`.

## Loop 23 — native renderer handoff without per-frame copy (2026-12-21)

Loop 23 lands slice S108a in the working tree without commits; README and
historical plan text stayed untouched. Comment-sicko found no comments in the
changed scope.

### S108a — Vec-backed RenderBuffer and buffer handoff

- `player_backend/native/ffi.rs`: `RenderBuffer` is now a safe Vec-backed
  aligned buffer (`bytes`, `offset`, `len`) with `new_zeroed` validating
  non-zero length and power-of-two alignment and safe `as_slice`,
  `as_mut_slice`, `as_mut_ptr`, `len`. Removed `std::alloc` imports and the
  custom `Drop`. `SwRenderContext::render` keeps the 64-byte alignment check.
- `player_backend/native/render.rs`: `FrameSnapshot.pixels` and spare pool
  hold `RenderBuffer`. `acquire_buffer` returns `Result`; `publish` swaps a
  buffer into `latest` and moves the replaced buffer to `spare`;
  `take_latest_after`/`recycle` recycle `RenderBuffer`. Removed
  `fill_bgr0_frame`; added `force_opaque_alpha` for the CPU fallback only.
  `run_render_thread` renders libmpv SW directly into the mailbox-owned
  buffer and hands it off with no copy.
- `player_backend/native/surface.rs`: `NativeTexture::upload` takes mutable
  `RenderBuffer`; GPU path uploads raw bgr0 while its shader forces alpha 1.0;
  CPU fallback forces alpha 255 in place; `initial_frame_bytes` reuses
  `force_opaque_alpha`. `upload_latest` recycles the buffer on success or
  failure. Existing GPU blit, contain-fit, and mailbox tests remain green.
- Tests added/updated: RenderBuffer alignment/zeroing/invalid arguments,
  opaque-alpha helper RGB preservation, mailbox pointer-identity zero-copy
  handoff, wrong-size rejection, buffer reuse, stale sequence recycling.
  Native-player lib tests: 1,254 passed, 1 ignored; default 1,229.
- Real-window Wayland proof on the rebuilt debug binary
  (`sha256 436afa907c147ea092034e977e695b73cdeda4545d3754d8ba8b76b11ef0401b`,
  mtime `2026-12-21 18:41:17 +0100`, size `1,157,377,416` bytes):
  render thread 0.885 -> 0.044 core tiled and 0.897 -> 0.040 core large;
  process 1.497 -> 0.580 and 1.485 -> 0.513; main 0.148/0.138 core.
  Orientation passed, fullscreen `f`/Escape passed, clean close left 0
  processes/sink-inputs/temp files, host sink unchanged at 20% / mute false.
  A/V probes: tiled mean -12.181 ms, median -12.464 (8 pairs, -29.920 to
  3.969); large mean -10.687 ms, median -9.599 (8 pairs, -19.122 to -8.631);
  video about 10-12 ms early under grim timing, inside one 30 fps frame.
- Residual: S108b hardware decode plus true GPU zero-copy presentation,
  X11 large-window latency, packaging license gaps, and macOS/Windows
  native builds remain open under `docs/best-of-two-plan.md`. Evidence is
  under `/tmp/opencode/vistora-native-loop23/`.

## Loop 23 final measured-state summary (2026-12-21)

Loop 23 slice S108a landed in the working tree without commits; README and
historical plan text stayed untouched.

Controller verification on the final tree
(`/tmp/opencode/loop23-final-tree-matrix.log`, ending
`LOOP23_FINAL_TREE_MATRIX_OK`):
- `cargo fmt --all -- --check`, `cargo metadata --locked --format-version 1`,
  and `git diff --check` pass; workflow YAML parses for `ci.yml`,
  `vistora-package.yml`, `release.yml`, and `supply-chain.yml`; Lua extension
  tests, installer `sh -n` checks, packaging tests (23), and verifier help
  check pass.
- Root clippy `-D warnings` passes all four configurations; member clippy
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests` all-targets.
- Root tests: 591 lib + 110 CLI + 7 doctests; no-default lib 573;
  frontend-api lib 591; no-default and frontend-api lib 573. Member lib
  tests: default 1,229 passed and 1 ignored (1,230 total); `vistora-tests`
  1,345 passed and 1 ignored (1,346); `native-player` 1,254 passed and 1
  ignored (1,255); `native-player,vistora-tests` 1,370 passed and 1 ignored
  (1,371).
- Root rustdoc passes default and frontend-api; member rustdoc passes default,
  `vistora-tests`, `native-player`, and `native-player,vistora-tests` with
  `RUSTDOCFLAGS=-D warnings` (six configurations).
- UI suites pass: `vistora_ui` 15.87 s, `vistora_redesign_ui` 173.93 s,
  `vistora_player_fallback` 11.39 s, `vistora_embedded_open` 10.71 s, and
  native-feature `vistora_embedded_open` 10.66 s.
- Architecture guard: 32 tests pass, 619 files and 0 violations. Size budget:
  22 tests pass, 713 files and 3,740 functions, baseline 0 files and 2
  function overrides.
- Transient flake report: the first Loop 23 matrix attempt failed
  `vistora_redesign_ui` at `vistora_redesign_shell_and_home`
  (`instant local Harbor match on Player`, search-panel row not visible at
  that frame) after 29.53 s. The failed log is preserved at
  `/tmp/opencode/loop23-final-tree-matrix-attempt1.log`; the same suite
  passed isolated in 186.49 s, and the fresh full matrix rerun passed all 41
  commands.
- Matrix UI tests replaced `target/debug/vistora` with the test-feature
  artifact
  `ff65ae9c560df501dd97fbb7d839238be2c47f89fc664b3b4889340141d566eb`;
  rebuilding with `cargo build -p playr-vistora --features native-player
  --locked` restored the normal proof binary hash
  `436afa907c147ea092034e977e695b73cdeda4545d3754d8ba8b76b11ef0401b`
  (mtime `2026-12-21 18:41:17 +0100`, size `1,157,377,416` bytes).
- Native-player status: render handoff copy removed; render thread 0.044/0.040
  core tiled/large, process 0.580/0.513, main 0.148/0.138; orientation and
  fullscreen pass; A/V about 10-12 ms early under grim timing. Hardware
  decode and true GPU zero-copy presentation (S108b), X11 large-window
  latency, packaging license gaps, and macOS/Windows native builds remain
  open under `docs/best-of-two-plan.md`.

## Loop 24 — reproducible playback benchmark tooling (2026-12-21)

Loop 24 lands slice S109 in the working tree without commits; README and
historical plan text stayed untouched; no runtime Rust code changed.

- New `scripts/av_sync_probe.py`: grim logical-pixel capture plus parec
  monitor audio; pure parsing, Goertzel beep detection, bright onset
  interpolation, audio timestamp model, pair/stat helpers.
- New `scripts/thread_sample.py`: Linux `/proc` CPU/RSS sampler with pure
  stat/RSS parsing and process/main/render/top-thread summary.
- New `scripts/make_playback_fixture.py`: ffmpeg argv builders and CLI for
  the 120 s Viewport Test fixture and red/green Orientation Test fixture;
  dry-run support.
- New `scripts/test_playback_tools.py`: 16 stdlib unit tests; `.github/workflows/ci.yml`
  runs them in the static checks.
- Real-window benchmark proof on the debug binary
  (`sha256 436afa907c147ea092034e977e695b73cdeda4545d3754d8ba8b76b11ef0401b`)
  and release binary (`target/release/vistora`, 31,174,096 bytes, sha256
  `d013beb2ad27225e8ee7e8e66de762c4da8b09136bee1ebe5bc2dc681ab27294`,
  built in 3m 16s):
  - Release vs debug thread CPU at tiled/large: process 0.542/0.504 vs
    0.591/0.570, main 0.106/0.104 vs 0.158/0.154, render 0.038/0.040 vs
    0.046/0.044, RSS 361,164/361,844 kB vs 437,900/438,316 kB.
  - A/V means (8 pairs each): debug -23.259/-12.917 ms, release
    -14.274/-17.649 ms; spreads 26.4-33.4 ms debug and 9.5-10.8 ms release.
  - Wayland native window, gpu-written logs, sink-input/PCM RUNNING,
    fullscreen `f`/Escape, exact large 2520x1380, clean close, zero leftovers,
    and unchanged host sink (20% / mute false) all passed.
- Caveats: one sample per geometry/profile, host load 0.67-1.39, no CI
  real-window playback job; unit tool tests only in CI.
- Residual: S108b hardware decode and true GPU zero-copy presentation, X11
  large-window latency, packaging license gaps, and macOS/Windows native
  builds remain open under `docs/best-of-two-plan.md`. Evidence is under
  `/tmp/opencode/vistora-native-loop24/`.

## Loop 24 final measured-state summary (2026-12-21)

Loop 24 slice S109 landed in the working tree without commits; README and
historical plan text stayed untouched. Comment-sicko found no findings.

Controller verification on the final tree
(`/tmp/opencode/loop24-final-tree-matrix.log`, ending
`LOOP24_FINAL_TREE_MATRIX_OK`):
- `cargo fmt --all -- --check`, `cargo metadata --locked --format-version 1`,
  and `git diff --check` pass; workflow YAML parses for `ci.yml`,
  `vistora-package.yml`, `release.yml`, and `supply-chain.yml`; Lua extension
  tests, installer `sh -n` checks, packaging tests (23), archive verifier
  help, playback tool tests (16), and playback tool help checks pass.
- Root clippy `-D warnings` passes all four configurations; member clippy
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests` all-targets.
- Root tests: 591 lib + 110 CLI + 7 doctests; no-default lib 573;
  frontend-api lib 591; no-default and frontend-api lib 573. Member lib
  tests: default 1,229 passed and 1 ignored (1,230 total); `vistora-tests`
  1,345 passed and 1 ignored (1,346); `native-player` 1,254 passed and 1
  ignored (1,255); `native-player,vistora-tests` 1,370 passed and 1 ignored
  (1,371).
- Root rustdoc passes default and frontend-api; member rustdoc passes default,
  `vistora-tests`, `native-player`, and `native-player,vistora-tests` with
  `RUSTDOCFLAGS=-D warnings` (six configurations).
- UI suites pass: `vistora_ui` 16.16 s, `vistora_redesign_ui` 175.58 s,
  `vistora_player_fallback` 11.23 s, `vistora_embedded_open` 10.66 s, and
  native-feature `vistora_embedded_open` 10.82 s.
- Architecture guard: 32 tests pass, 619 files and 0 violations. Size budget:
  22 tests pass, 713 files and 3,740 functions, baseline 0 files and 2
  function overrides.
- Matrix UI tests replaced `target/debug/vistora` with the test-feature
  artifact
  `ff65ae9c560df501dd97fbb7d839238be2c47f89fc664b3b4889340141d566eb`;
  rebuilding with `cargo build -p playr-vistora --features native-player
  --locked` restored the normal proof binary hash
  `436afa907c147ea092034e977e695b73cdeda4545d3754d8ba8b76b11ef0401b`.
- Benchmark tooling status: repo probe/fixture/thread scripts and 16 tests
  wired into CI; debug and release real-window benchmarks passed with
  release CPU and RSS lower than debug. Remaining open under
  `docs/best-of-two-plan.md`: S108b hardware decode and true GPU zero-copy,
  X11 large-window latency, packaging license gaps, and macOS/Windows native
  builds.

## Loop 25 — complete third-party license texts in archives (2026-12-21)

Loop 25 closes the Loop 22 license-text bundle gap in the working tree
without commits; README and historical plan text stayed untouched; no runtime
Rust code changed.

- Added canonical `licenses/Apache-2.0.txt` (host SPDX copy, sha256
  `074e6e32...15ff`), `licenses/Fraunces-OFL.txt` (Google Fonts OFL, sha256
  `6732d6cc...3d48`), and `licenses/Manrope-OFL.txt` (Google Fonts OFL,
  sha256 `d6a309fc...12ac`). The existing vendored
  `crates/playr-vistora/assets/vendor/hls/LICENSE` is copied into archives as
  `licenses/hls.js-LICENSE.txt` instead of duplicating its text.
- `scripts/verify-vistora-archive.py` now requires the four license members
  for every platform/channel and validates their content markers.
  `scripts/test_packaging.py` grew from 23 to 26 tests covering missing and
  wrong license members and canonical repo paths.
- `.github/workflows/vistora-package.yml` stages the four license files into
  all archives (Linux WebView, macOS, Windows, native Linux).
  `THIRD_PARTY_NOTICES.md`, `docs/PACKAGING.md`, and `packaging/README.md`
  point to the shipped texts; remaining gap narrowed to full transitive crate
  notices/texts and release-specific libmpv/FFmpeg terms.
- Local re-stage proof under `/tmp/opencode/vistora-native-loop25/`:
  WebView archive 12,829,061 bytes, sha256 `77fa5dcfa491ee1ed1c2505541784c5dac2449bf2ee628c6077422ab42fdd887`,
  10 members, 0 libmpv ldd lines, verifier OK; native archive 12,885,761
  bytes, sha256 `329cd460571919b5623414027db503ee557acaa879d192c47d0c3d3b995a5416`,
  10 members, one libmpv ldd line, verifier OK. Workflow YAML parses; 26
  packaging tests pass; no remote Actions run.
- Remaining: full transitive crate notices/license texts, release-specific
  libmpv/FFmpeg license review, S108b hardware/true GPU zero-copy, X11
  large-window latency, and macOS/Windows native builds.

## Loop 25 final measured-state summary (2026-12-21)

Loop 25 landed its license-text bundle in the working tree without commits;
README and historical plan text stayed untouched; comment-sicko found no
issues.

Controller verification on the final tree
(`/tmp/opencode/loop25-final-tree-matrix.log`, ending
`LOOP25_FINAL_TREE_MATRIX_OK`):
- `cargo fmt --all -- --check`, `cargo metadata --locked --format-version 1`,
  and `git diff --check` pass; workflow YAML parses for `ci.yml`,
  `vistora-package.yml`, `release.yml`, and `supply-chain.yml`; Lua extension
  tests, installer `sh -n` checks, packaging tests (26), archive verifier
  help, playback tool tests (16), and playback tool help checks pass.
- Root clippy `-D warnings` passes all four configurations; member clippy
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests` all-targets.
- Root tests: 591 lib + 110 CLI + 7 doctests; no-default lib 573;
  frontend-api lib 591; no-default and frontend-api lib 573. Member lib
  tests: default 1,229 passed and 1 ignored (1,230 total); `vistora-tests`
  1,345 passed and 1 ignored (1,346); `native-player` 1,254 passed and 1
  ignored (1,255); `native-player,vistora-tests` 1,370 passed and 1 ignored
  (1,371).
- Root rustdoc passes default and frontend-api; member rustdoc passes default,
  `vistora-tests`, `native-player`, and `native-player,vistora-tests` with
  `RUSTDOCFLAGS=-D warnings` (six configurations).
- UI suites pass: `vistora_ui` 15.70 s, `vistora_redesign_ui` 178.69 s,
  `vistora_player_fallback` 11.14 s, `vistora_embedded_open` 10.50 s, and
  native-feature `vistora_embedded_open` 10.67 s.
- Architecture guard: 32 tests pass, 619 files and 0 violations. Size budget:
  22 tests pass, 713 files and 3,740 functions, baseline 0 files and 2
  function overrides.
- Matrix UI tests replaced `target/debug/vistora` with the test-feature
  artifact
  `ff65ae9c560df501dd97fbb7d839238be2c47f89fc664b3b4889340141d566eb`;
  rebuilding with `cargo build -p playr-vistora --features native-player
  --locked` restored the normal proof binary hash
  `436afa907c147ea092034e977e695b73cdeda4545d3754d8ba8b76b11ef0401b`
  (mtime `2026-12-21 18:41:17 +0100`, size `1,157,377,416` bytes).
- Packaging/license status: all archives now carry LICENSE,
  THIRD_PARTY_NOTICES.md, and `licenses/{Apache-2.0.txt,Fraunces-OFL.txt,
  Manrope-OFL.txt,hls.js-LICENSE.txt}`; local re-staged WebView and native
  archives passed verifier and ldd checks. Remaining blockers/decisions:
  full transitive crate notice aggregation, release-specific libmpv/FFmpeg
  license review, S108b hardware decode and true GPU zero-copy (X11 needs
  vendor-patch approval; Wayland EGL subsystem is large), and
  macOS/Windows native builds needing real platform hardware.

## Loop 26 — test reliability and README cleanup (2026-12-21)

Loop 26 fixes the two flaky tests at their root causes and cleans up the
README files. Work stays uncommitted; historical plan text and docs were
preserved.

### S117 — state-lock test release race

- Root cause: `record_play_skips_save_when_state_lock_is_busy` in
  `src/run/record/tests.rs` and `try_acquire_reports_busy_when_another_process_holds_os_lock`
  in `src/state_lock.rs` released a held OS lock only by dropping the file.
  Under parallel tests, child processes briefly inherit the open file
  description before `exec` closes it, so closing the parent descriptor did
  not immediately drop the `flock`. Production `StateLockGuard::drop`
  already calls `file.unlock()`.
- Fix: call `held.unlock()` explicitly before dropping the descriptor in both
  tests. Before fix: 2 failures across 66 full runs plus a reproduction.
  After fix: 120/120 consecutive full `--no-default-features --features
  frontend-api --lib` runs, then 10/10 final runs.

### S118 — local library moderation false positive

- Root cause: `VisibilityPolicy::media_ref_is_visible` and
  `play_path_allowed` passed full local filesystem paths to moderation.
  Moderation tokenization split the random temp directory `.tmpOrnWpr` into
  a token containing the strong substring `porn` (from `.tmp` + `OrnWpr`),
  filtering clean local library rows and causing the intermittent
  `vistora_redesign_ui` failure (`instant local Harbor match on Player`).
- Fix: `visibility_service::moderation_target_text` moderates local file and
  poster basenames while preserving full URL and magnet strings. Applied to
  play-path checks, media refs, watchlist items, and rating items. Regression
  test covers the exact `.tmpOrnWpr` path, an adult local filename with a
  clean title, and an adult URL. `vistora_redesign_ui` passed once on the
  fixed tree in 212.16 s; member lib tests: `vistora-tests` 1,346 passed and
  1 ignored; `native-player` 1,255 passed and 1 ignored.
- README cleanup: rewrote root `README.md` from 2,803 to 330 lines with
  current features, installation, CLI reference, VISTORA backends,
  configuration, architecture links, development commands, packaging,
  limitations, and license. Removed historical QA logs, review notes, stale
  counts, and folder dumps. Updated `packaging/vlc/README.md` main README
  link; checked `packaging/README.md`. Relative links, code fences,
  `RUSTDOCFLAGS=-D warnings cargo doc --no-deps --locked`, and
  `git diff --check` pass.
- Evidence: `/tmp/opencode/loop26-flake1-dbg-FAIL.log`; tests above.

## Loop 26 final measured-state summary (2026-12-21)

Loop 26 landed in the working tree without commits; historical plan text
stayed untouched, comment-sicko found no issues, and the README rewrite is
recorded above.

Controller verification on the final tree
(`/tmp/opencode/loop26-final-tree-matrix.log`, ending
`LOOP26_FINAL_TREE_MATRIX_OK`):
- `cargo fmt --all -- --check`, `cargo metadata --locked --format-version 1`,
  and `git diff --check` pass; workflow YAML parses for `ci.yml`,
  `vistora-package.yml`, `release.yml`, and `supply-chain.yml`; Lua extension
  tests, installer `sh -n` checks, packaging tests (26), archive verifier
  help, playback tool tests (16), and playback tool help checks pass.
- Root clippy `-D warnings` passes all four configurations; member clippy
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests` all-targets.
- Root tests: 591 lib + 110 CLI + 7 doctests; no-default lib 573;
  frontend-api lib 591; no-default and frontend-api lib 573. Member lib
  tests: default 1,230 passed and 1 ignored (1,231 total); `vistora-tests`
  1,346 passed and 1 ignored (1,347); `native-player` 1,255 passed and 1
  ignored (1,256); `native-player,vistora-tests` 1,371 passed and 1 ignored
  (1,372). The new visibility regression test accounts for the +1 in each
  member lib configuration.
- Root rustdoc passes default and frontend-api; member rustdoc passes default,
  `vistora-tests`, `native-player`, and `native-player,vistora-tests` with
  `RUSTDOCFLAGS=-D warnings` (six configurations). The rewritten 330-line
  README builds cleanly as root crate docs; relative links and fences are
  balanced.
- UI suites pass: `vistora_ui` 15.74 s, `vistora_redesign_ui` 175.58 s,
  `vistora_player_fallback` 11.37 s, `vistora_embedded_open` 10.93 s, and
  native-feature `vistora_embedded_open` 10.96 s.
- Architecture guard: 32 tests pass, 619 files and 0 violations. Size budget:
  22 tests pass, 713 files and 3,738 functions, baseline 0 files and 2
  function overrides.
- Matrix UI tests replaced `target/debug/vistora` with the test-feature
  artifact
  `43af9c1821390de7db45ad52808096ee621c24c0a78f40eba164a4530290e4d8`;
  rebuilding with `cargo build -p playr-vistora --features native-player
  --locked` produced the normal binary sha256
  `3a32f4a2b45f9e925c86e73ab5469328f45050f2db4e051be8e0f5fa05949098`
  (mtime `2026-12-21 21:02:35 +0100`, size `1,158,206,368` bytes). Loop 26
  changed moderation path scoping, not native rendering or launch code; the
  matching verification was the UI suite and filesystem presence checks.
  Open decisions remain S108b hardware/true GPU decode, transitive license
  text files, native libmpv/FFmpeg release license review, and macOS/Windows
  native builds.

## Loop 27 — generated transitive crate notices (2026-12-21)

Loop 27 adds slice S119 in the working tree without commits; README
historical text stayed untouched except updating the packaging limitation
line.

- New `scripts/generate_third_party_notices.py`: reads
  `cargo metadata --locked --format-version 1`, excludes workspace members,
  sorts by `(name, version, license)` with distinct rows for duplicate crate
  versions, escapes `|`, rejects packages missing license metadata, and
  replaces content between `<!-- BEGIN GENERATED TRANSITIVE CRATES -->` and
  `<!-- END GENERATED TRANSITIVE CRATES -->`. CLI supports `--check`,
  `--output`, and `--metadata`; no timestamps or environment paths.
- `THIRD_PARTY_NOTICES.md` grew to 1,103 lines with a 1,033-row transitive
  crate table; all packages had license metadata. Existing markers (`libmpv`,
  `GPL`, `LGPL`, `hls.js`, `Apache`) remain for archive verification.
- `scripts/test_packaging.py` grew to 31 tests (generator rendering,
  duplicates, missing-license failure, marker replacement, drift/CLI check);
  `.github/workflows/ci.yml` runs `generate_third_party_notices.py --check`.
  `docs/PACKAGING.md` and `packaging/README.md` update the notice description.
- Re-staged archives under `/tmp/opencode/vistora-native-loop27/` verified:
  WebView archive 12,843,016 bytes, verifier OK with clean ldd; native
  archive 12,897,291 bytes, verifier OK with one libmpv ldd line.
- Remaining gaps: archives do not yet bundle full license text files for
  every transitive SPDX family; native libmpv/FFmpeg release terms still need
  review; generated table covers the full resolved graph, not a per-archive
  inventory. S108b hardware/true GPU decode and macOS/Windows native builds
  remain open.

## Loop 27 final measured-state summary (2026-12-21)

Loop 27 slice S119 landed in the working tree without commits; README and
historical plan text stayed untouched except the packaging limitation line
updated to match the generated notices. Comment-sicko found no issues.

Controller verification on the final tree
(`/tmp/opencode/loop27-final-tree-matrix.log`, ending
`LOOP27_FINAL_TREE_MATRIX_OK`):
- `cargo fmt --all -- --check`, `cargo metadata --locked --format-version 1`,
  and `git diff --check` pass; workflow YAML parses for `ci.yml`,
  `vistora-package.yml`, `release.yml`, and `supply-chain.yml`; Lua extension
  tests, installer `sh -n` checks, packaging tests (31), archive verifier
  help, `generate_third_party_notices.py --check`, playback tool tests (16),
  and playback tool help checks pass.
- Root clippy `-D warnings` passes all four configurations; member clippy
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests` all-targets.
- Root tests: 591 lib + 110 CLI + 7 doctests; no-default lib 573;
  frontend-api lib 591; no-default and frontend-api lib 573. Member lib
  tests: default 1,230 passed and 1 ignored (1,231 total); `vistora-tests`
  1,346 passed and 1 ignored (1,347); `native-player` 1,255 passed and 1
  ignored (1,256); `native-player,vistora-tests` 1,371 passed and 1 ignored
  (1,372).
- Root rustdoc passes default and frontend-api; member rustdoc passes default,
  `vistora-tests`, `native-player`, and `native-player,vistora-tests` with
  `RUSTDOCFLAGS=-D warnings` (six configurations).
- UI suites pass: `vistora_ui` 15.69 s, `vistora_redesign_ui` 178.97 s,
  `vistora_player_fallback` 11.52 s, `vistora_embedded_open` 10.58 s, and
  native-feature `vistora_embedded_open` 10.77 s.
- Architecture guard: 32 tests pass, 619 files and 0 violations. Size budget:
  22 tests pass, 713 files and 3,738 functions, baseline 0 files and 2
  function overrides.
- Matrix UI tests replaced `target/debug/vistora` with the test-feature
  artifact
  `43af9c1821390de7db45ad52808096ee621c24c0a78f40eba164a4530290e4d8`;
  rebuilding with `cargo build -p playr-vistora --features native-player
  --locked` restored the normal binary hash
  `3a32f4a2b45f9e925c86e73ab5469328f45050f2db4e051be8e0f5fa05949098`
  (mtime `2026-12-21 21:20:21 +0100`, size `1,158,206,368` bytes).
- Packaging/notice status: 1,033-row transitive crate table generated and
  drift-checked in CI; re-staged archives verify; READMEs cleaned and crate
  docs build. Remaining blockers/decisions: full license text files for every
  transitive SPDX family, release-specific libmpv/FFmpeg terms, S108b
  hardware/true GPU zero-copy, X11 large-window latency, and macOS/Windows
  native builds requiring real platform hardware.

## Loop 28 — real-content performance gate (2026-12-21)

Loop 28 measured the release native-player binary on realistic high-bitrate
content and selected S108b hardware decode plus true GPU zero-copy for the
next loop. No runtime source changed; docs and evidence updated.

- Release binary: target/release/vistora 31,174,480 bytes, sha256
  `f4550ab14b3b11650b40bebe94953f66c366de495ed403c7c9e1db4bbd8ae8c6`.
- Stress fixtures: 1080p60 H.264 20.353 Mbps (50,883,385 bytes) and 4K30
  H.264 40.737 Mbps (76,382,339 bytes), both with AAC stereo, white flashes
  and 1200 Hz beeps.
- Thread CPU tiled/large: 1080p60 process 0.985/1.245 cores, main
  0.226/0.218, render 0.070/0.102; 4K30 process 1.163/1.181 cores, main
  0.104/0.106, render 0.080/0.078, RSS 640,396/696,940 kB. Low-bitrate release
  baseline was 0.542/0.504 cores and 361 MB RSS.
- A/V probes (8 pairs): 1080p60 tiled +5.342 ms mean, large +36.596 mean
  with one unreproduced outlier (+2.987 ms diagnostics); 4K30 tiled
  -5.002 ms, large +3.288 ms.
- Wayland native window, gpu-written log, sink-input/PCM RUNNING, timer
  progress, fullscreen, clean close, zero leftovers, host sink unchanged.
- Decision: proceed S108b with targets 4K30 process <=0.60 core and RSS
  <=450,000 kB, 1080p60 process <=0.80 core, A/V within one source frame,
  hardware/GPU counters, forced-software fallback proof. Evidence under
  `/tmp/opencode/vistora-native-loop28/`.

## Loop 28 final measured-state summary (2026-12-21)

Loop 28 was a docs and measurement loop with no runtime source changes;
comment-sicko scope had no code comments. Controller verification on the
final tree (`/tmp/opencode/loop28-final-tree-matrix.log`, ending
`LOOP28_FINAL_TREE_MATRIX_OK`) passed all 44 commands with member library
counts 1,230 / 1,346 / 1,255 / 1,371 and 1 ignored, architecture 619 files
0 violations, size budget 713 files 3,738 functions, UI suites 15.86 s /
181.50 s / 11.26 s / 10.84 s / 10.61 s, packaging 31 tests, playback 16
tests, and generated notices drift check OK. Normal debug binary was
restored to sha256
`3a32f4a2b45f9e925c86e73ab5469328f45050f2db4e051be8e0f5fa05949098`
(mtime `2026-12-21 21:20:21 +0100`, size `1,158,206,368` bytes). S108b is
selected for Loop 29.

## Loop 29 — Wayland GPU zero-copy presentation and hardware decode (2026-12-21)

Loop 29 lands S108b in the working tree without commits; README and
historical plan text stayed untouched.

- New `player_backend/native/wayland_video.rs` (373 lines): foreign Wayland
  connection from GPUI raw handles; binds compositor/subcompositor/viewporter;
  child wl_surface + viewport + desync subsurface below parent; covering
  geometry; main-thread place/resize/opaque region/map/unmap; commit mutex
  shared with EGL swaps.
- New `player_backend/native/egl_video.rs` (415 lines): runtime `libEGL.so.1`
  + `libwayland-egl.so.1` loader, EGL display/platform/config/context,
  wl_egl_window, swap interval 0, teardown order.
- `ffi.rs` adds `GlRenderContext` using libmpv OpenGL API (`OPENGL_INIT_PARAMS`,
  `WL_DISPLAY`, `OPENGL_FBO`, `FLIP_Y=1`, block=0); render thread supports SW
  and GL backends; GPU uses `hwdec=auto-safe` and `opengl-pbo=yes`, software
  uses `hwdec=no`. Logs identify presentation and `hwdec-current`.
- `player_backend.rs` adds `PresentationMode { Auto, Software, Gpu }`,
  `plan_gpu_presentation`, `NativeBackend` mode and `uses_native_underlay`;
  `app_boot.rs` parses `PLAYR_VISTORA_PRESENTATION`; `lib.rs` selects
  transparent window background only when native GPU Wayland is likely.
- UI: `VideoBackdrop::{Paint,NativeUnderlay}`, `PlayerPresentation`,
  `MiniRenderInputs`; ancestor backgrounds omit paint while underlay visible;
  video element paints theme bands and leaves fitted rect transparent until
  first frame; `theme::set_root_underlay` updates `gpui_base::Root` style to
  transparent only during underlay and restores plugin background otherwise
  (fixes the component Root wrapper hiding the subsurface).
- Optional deps added under `native-player` (all in lock): wayland-client
  0.31.15, wayland-backend 0.3.17, wayland-protocols 0.32.12,
  raw-window-handle 0.6.2, libloading 0.8.9; docs/dependencies and
  THIRD_PARTY_NOTICES direct table updated. One `size-budget.toml` trait
  signature exemption for `Dispatch::event` (6 args, issue 128 baseline).
- Proof: release binary sha256
  `3a6e70adf402fa029a78b444e07c281e838d0ff3a4bccc9fc974de66cc87837a`
  (31,246,584 bytes), debug
  `c89cf1fc7eca226715b327d4405fb61cc63486dd036b2f4f153379c89755f6b9`
  (1,160,451,840 bytes). EGL 1.5 / OpenGL 3.2 core / hwdec vaapi; orientation
  split 0.501 at 888x500 ratio 1.776; tiled/large/fullscreen/mini placement
  exact; palette/search/mini controls above video. Stress release CPU:
  1080p60 0.060/0.064 cores, 4K30 0.046/0.048 cores with 357,696/385,632 kB
  RSS, all targets passed. A/V means within one source frame. Forced
  software, X11 auto, and X11 forced-gpu fallback pass; all 9 sessions clean
  close/0 leftovers/host sink unchanged.
- Caveats: full Ctrl+K palette squeezes video on narrow tiled window;
  missing-EGL setup fallback not simulated live; runtime EGL swap failure does
  not hot-swap to SW; single samples/host load 0.8-1.3. Remaining open: X11
  large-window latency, full transitive license text files, native
  libmpv/FFmpeg release terms, macOS/Windows native builds. Evidence under
  `/tmp/opencode/vistora-native-loop29/` (`EVIDENCE.md`, `final/`,
  `final2/`).

## Loop 29 final measured-state summary (2026-12-21)

Loop 29 slice S108b landed in the working tree without commits; README and
historical plan text stayed untouched. Comment-sicko found no issues after
the Root underlay fix; the one flagged Cargo.toml comment was deleted.

Controller verification on the final tree
(`/tmp/opencode/loop29-final-tree-matrix.log`, ending
`LOOP29_FINAL_TREE_MATRIX_OK`):
- `cargo fmt --all -- --check`, `cargo metadata --locked --format-version 1`,
  and `git diff --check` pass; workflow YAML parses for `ci.yml`,
  `vistora-package.yml`, `release.yml`, and `supply-chain.yml`; Lua extension
  tests, installer `sh -n` checks, packaging tests (31), archive verifier
  help, generated notices drift check, playback tool tests (16), and playback
  tool help checks pass.
- Root clippy `-D warnings` passes all four configurations; member clippy
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests` all-targets.
- Root tests: 591 lib + 110 CLI + 7 doctests; no-default lib 573;
  frontend-api lib 591; no-default and frontend-api lib 573. Member lib
  tests: default 1,234 passed and 1 ignored (1,235 total); `vistora-tests`
  1,350 passed and 1 ignored (1,351); `native-player` 1,264 passed and 1
  ignored (1,265); `native-player,vistora-tests` 1,380 passed and 1 ignored
  (1,381).
- Root rustdoc passes default and frontend-api; member rustdoc passes default,
  `vistora-tests`, `native-player`, and `native-player,vistora-tests` with
  `RUSTDOCFLAGS=-D warnings` (six configurations).
- UI suites pass: `vistora_ui` 16.06 s, `vistora_redesign_ui` 174.83 s,
  `vistora_player_fallback` 11.44 s, `vistora_embedded_open` 10.65 s, and
  native-feature `vistora_embedded_open` 10.88 s.
- Architecture guard: 32 tests pass, 621 files and 0 violations. Size budget:
  22 tests pass, 715 files and 3,807 functions, baseline 0 files and 3
  function overrides (new `Dispatch::event` trait-signature exemption in
  `size-budget.toml`).
- Matrix UI tests replaced `target/debug/vistora` with the test-feature
  artifact
  `639ffa7ffeeba340adb180c6bd8a3e4963dcc2a91c81001964bac97202b499fb`;
  rebuilding with `cargo build -p playr-vistora --features native-player
  --locked` restored the normal proof binary hash
  `c89cf1fc7eca226715b327d4405fb61cc63486dd036b2f4f153379c89755f6b9`
  (size `1,160,451,840` bytes), matching the Loop 29 proof binary.
- Native-player status: Wayland GPU zero-copy presentation and hardware
  decode complete and proven; all stress performance targets passed. Remaining
  open decisions/blockers: X11 large-window latency (shared-texture vendor
  patch decision), full license text files for transitive SPDX families,
  release-specific libmpv/FFmpeg terms, macOS/Windows native builds requiring
  hardware, missing-EGL live simulation, and full palette squeeze on narrow
  tiled video.

## Loop 30 — native-player polish (2026-12-22)

Loop 30 closes the two Loop 29 native-player caveats and records the runtime
EGL swap-failure decision.

- Palette layout fix: added
  `theme::layout_row_panel_max_height_rems(viewport_height_px)` with a shared
  `LAYOUT_ROW_PANEL_MAX_HEIGHT_FRACTION = 1/3` cap. The palette remains a
  shell layout row (never overlay over a WebView rect), keeps its input fixed,
  and scrolls command rows in one `flex_1 min_h_0` list tracked by
  `PaletteShellState::palette_scroll`; open, filter, and arrow selection call
  `scroll_to_item` so the selected row stays visible. No duplicate palette
  path was added. New 592x696 regression test
  `narrow_tiled_palette_keeps_player_video_height` fails before the fix with
  palette `557.5px`, video `0px`, visible `false`, and passes after the fix.
- EGL fallback verification: `Libraries::load_using` tests missing
  `libEGL.so.1` and `libwayland-egl.so.1`; `SwapFailure` pins the one-time
  warning latch; `EglPresenter::present` returns swap success and
  `GpuFrameGate` marks the first frame only after a successful swap, so a
  failed first swap keeps the opaque background instead of exposing a
  transparent underlay hole. Runtime hot-swap is not attempted because the
  libmpv render API and GPUI surface content are fixed at session creation;
  the no-hot-swap decision is documented in the method contract and
  `docs/libmpv-gpui-spike.md`.
- Live proof on the rebuilt release binary (sha256
  `d0c667bead9ed2dfa0e440b7f248f469ae61a80af996f096af71821cb2ecfb88`,
  31,247,352 bytes): at 592x696 tiled Wayland, the full unfiltered Ctrl+K
  palette is capped while Orientation Test video stays visible (physical
  x 1125..1736, y 468..811; red 172 rows, green 171 rows; palette surface
  210,674 px); closing restores the 888x500 rect. Preload simulation covered
  normal GPU, missing libEGL, missing libwayland-egl, EGL initialize failure,
  and runtime swap failure; fallback scenarios logged software presentation
  with red/green video pixels, swap failure logged once and left the video
  rect at theme background, and all five sessions exited 0 with zero residual
  VISTORA sink inputs. Evidence: `/tmp/opencode/vistora-native-loop30/`
  (`results.json`, `logs/`, `final/shots/`).
- Stress evidence on the same release binary, single 5 s samples, host load
  0.95-1.18: 1080p60 tiled 0.054 cores, RSS 309,876 kB, large 0.088 cores,
  RSS 315,660 kB; 4K30 tiled 0.040 cores, RSS 357,992 kB, large 0.042 cores,
  RSS 386,012 kB. Targets pass (4K30 <= 0.60 core and <= 450,000 kB, 1080p60
  <= 0.80 core); A/V means/medians stayed inside one source frame; clean close
  left zero VISTORA sink inputs and new temp entries and the host sink was
  unchanged. Loop 28/29 measurements remain intact.
- Code review: comment-sicko flagged one rationale paragraph on
  `EglPresenter::present`; the paragraph was deleted and the return-contract
  doc line kept.

## Loop 30 final measured-state summary (2026-12-22)

Controller verification on the final tree
(`/tmp/opencode/loop30-final-tree-matrix.log`, ending
`LOOP30_FINAL_TREE_MATRIX_OK`) passed all 44 commands:
- `cargo fmt --all -- --check`, `cargo metadata --locked --format-version 1`,
  and `git diff --check` pass; workflow YAML parses for `ci.yml`,
  `vistora-package.yml`, `release.yml`, and `supply-chain.yml`; Lua extension
  tests, installer `sh -n` checks, packaging tests (31), archive verifier
  help, generated notices drift check, playback tool tests (16), and playback
  tool help checks pass.
- Root clippy `-D warnings` passes all four configurations; member clippy
  passes default, `vistora-tests`, `native-player`, and
  `native-player,vistora-tests` all-targets.
- Root tests: 591 lib + 110 CLI + 7 doctests; no-default lib 573;
  frontend-api lib 591; no-default and frontend-api lib 573. Member lib
  tests: default 1,234 passed and 1 ignored; `vistora-tests` 1,350 passed and
  1 ignored; `native-player` 1,266 passed and 1 ignored;
  `native-player,vistora-tests` 1,382 passed and 1 ignored.
- Root rustdoc passes default and frontend-api; member rustdoc passes default,
  `vistora-tests`, `native-player`, and `native-player,vistora-tests` with
  `RUSTDOCFLAGS=-D warnings` (six configurations).
- UI suites pass: `vistora_ui` 17.08 s, `vistora_redesign_ui` 176.98 s,
  `vistora_player_fallback` 11.39 s, `vistora_embedded_open` 10.61 s, and
  native-feature `vistora_embedded_open` 11.07 s.
- Architecture guard: 32 tests pass, 621 files and 0 violations. Size budget:
  22 tests pass, 715 files and 3,812 functions, baseline 0 files and 3
  function overrides.
- Matrix UI tests replaced `target/debug/vistora` with the test-feature
  artifact
  `5a874ff3452c720b30a9596712e693b5409b4ec71bf804a3a5948b6afab74a80`;
  rebuilding with `cargo build -p playr-vistora --features native-player
  --locked` restored the normal proof binary hash
  `5dbb6fac11721146f8003bdfbec23d8ecdd0e7566c1f6361d7929e0bca8a407d`
  (size `1,159,994,120` bytes).
- Native-player status: palette layout, missing-EGL/EGL-init/swap-failure
  coverage, and release stress targets are complete and proven. Remaining
  open decisions/blockers: X11 large-window latency (shared-texture vendor
  patch decision), full license text files for transitive SPDX families,
  release-specific libmpv/FFmpeg terms, and macOS/Windows native builds
  requiring hardware.
