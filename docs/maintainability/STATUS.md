# Production readiness & maintainability status

Repository: `playr` (CLI + core library `playr` in `crates/playr`, desktop crate `vistora` in `crates/vistora` / binary `vistora`)
Branch: `chore/maintainability-pass` (starting commit `66eb66d`)
Plan: `temp/playr-production-readiness.md`, operating rules: `temp/START.md`
Last updated: 2026-12-31

## Decisions taken without approval (START.md safe choices)

- Bug and security fixes, including Stage 0.5, are **not implemented**, except the explicitly
  approved H4 fix (implemented 2026-12-28; see Stage 3f H4 and
  `docs/maintainability/evidence/h4/verification.md`), approved H4 lockout follow-up
  (implemented 2026-12-28; see Stage 3f H4 lockout and
  `docs/maintainability/evidence/h4-lockout/verification.md`), approved H3 fix and
  `--list-formats` follow-up (implemented 2026-12-28; see High H3,
  `docs/maintainability/evidence/h3/verification.md`, and
  `docs/maintainability/evidence/h3-list-formats/verification.md`), approved
  H2 fix (implemented 2026-12-28; see High H2 and
  `docs/maintainability/evidence/h2/verification.md`), and approved H1 fix (implemented
  2026-12-28; see High H1 and `docs/maintainability/evidence/h1/verification.md`). Every
  other finding below is recorded with a proposed fix; none is an approved fix yet.
- Optional no-VPN torrent feature approved and implemented on 2026-12-30 (commits
  `c0aba8b`, `5bfd9e4`, `d254656`, `e41793f`, `7c176eb`, `9b6f9f2`, `149652e`, `ee54d5f`).
  See `## Optional torrent use without a VPN` below.
- Dependency advisory update committed separately as `fb68491`
  (`fix(deps): update zbus and zvariant for advisories`): `crates/vistora/Cargo.toml:73`
  pins `zbus = "=5.19.2"`. See Verification and open failures for the version set,
  `deny.toml`, and matrix evidence.
- No new dependencies or extra crates. No scope expansions, behavior, message, or UI changes
  outside the approved fixes and the optional no-VPN feature; `vendor/` is unchanged.
- Stage 3.5 rename to `visto` is **plan only**; keeping `playr`. Availability is not confirmed
  free everywhere the project publishes/references (npm/GitHub users/domains taken or unclear),
  and no alias binary/shim, env alias layer, or state migration implementation/tests exist yet.
  Plan: `docs/maintainability/rename-plan.md`; availability evidence:
  `docs/maintainability/evidence/stage3.5/availability.txt`.
- Stage 5 changes are documentation/evidence only (`README.md`, `docs/screenshots/` copies,
  `docs/maintainability/evidence/stage5/`). No production source, behavior, error-message, UI,
  dependency, vendor, or `temp/` changes. First-run proposals FR-1 to FR-11 are approval-gated.
- No push, PR, history rewrite or user-data deletion.
- User instruction (2026-12-28): operate as controller and delegate execution work to
  `poteto-agent` subagents by default. Recorded in both project and global `AGENTS.md`.

## Pstack skills and conflicts (session start report)

- Available pstack skills: poteto-mode and its playbooks (`autonomous-run`, `multi-phase-plan`,
  etc.), leaf principles, `no-comments`, `unslop`, `technical-writing`, plus project skills
  `rust-best-practices`, `gpui-kit`, `gpui-kit-design-guides`.
- Used this session: `poteto-mode` (`~/.config/opencode/pstack/skills/poteto-mode/SKILL.md`),
  playbooks `autonomous-run` and `multi-phase-plan`, `rust-best-practices`, `gpui-kit`,
  `gpui-kit-design-guides`; principles applied by delegates: Boundary Discipline,
  Outcome-Oriented Execution, Sequence Work into Verifiable Units, Provenance/Verification.
- Requested/unavailable: `deslop`, `control-ui`, `control-cli` (cursor-team-kit plugin not
  installed); Cursor `/loop` and cloud agents (OpenCode has no equivalent) — skipped with
  replacement by background subagent notifications and local execution.
- Project-vs-general conflicts: `multi-phase-plan` says stop after writing a plan; `START.md`
  overrides and requires continuing stage by stage. `START.md` also overrides the plan's
  "wait for approval" gates. `rust-best-practices` says no `unsafe`; existing FFI/signal
  `unsafe` is preserved because behavior/FFI must not change. `AGENTS.md` prefers lean-ctx,
  but native tools are allowed for Cargo/Git/tests/builds; this session used native tools for
  exact verification and read-only audit subagents. All three GPUI/rust skills were read.

## Stage progress

| Stage | Status | Notes |
| --- | --- | --- |
| 0 Audit | **DONE** | No code changes (only this record + user-requested AGENTS.md note). |
| 0.5 Urgent fixes | **SKIPPED per START.md** | No approved fixes; all Critical/High findings recorded with proposed fixes below. |
| 1 Separate architecture | **DONE** | `crates/playr` + `crates/vistora`; root workspace manifest only; evidence in Stage 1 section and `docs/maintainability/evidence/stage1/verification.md`. |
| 2a / 2b / 2c CLI cleanup | **DONE** | 2a help/dead-code cleanup, 2b security review (no fixes implemented per START.md), 2c deduplication/tests/docs; evidence in `docs/maintainability/evidence/stage2a/`, `stage2b/`, `stage2c/`. |
| 3a–3f VISTORA cleanup | 3a **DONE**; 3b-1 **DONE**; 3b-2 **DONE**; 3c **DONE (review + docs only)**; 3d **DONE**; 3e **DONE**; 3f **DONE (audit + proposals only)** | 3a moved inline player tests to `crates/vistora/src/pages/player/tests.rs`; 3b-1 extracted downloads helpers and tests; 3b-2 extracted remux/storage helpers and tests; 3c inventoried `.detach()` sites, verified lifecycle/cancellation/error findings, and updated architecture and created evidence only (no production code or fixes); 3d cached `ShortcutHints` (`Rc`) and skipped redundant WebView visibility updates with release microbenchmark before/after (the hint cache was removed on 2026-12-29 when player hover tooltips were removed); 3e moved inline tests out of seven more oversized files, inspected dead-code allowances (none removed), and deferred boundary tightening; 3f re-verified H4/M5 and added PIN audit findings with no source changes; evidence in `docs/maintainability/evidence/stage3a/`, `stage3b-1/`, `stage3b-2/`, `stage3c/`, `stage3d/`, `stage3e/`, and `stage3f/`; H4 **FIXED** 2026-12-28 (evidence in `docs/maintainability/evidence/h4/verification.md`); H4 lockout follow-up (corrupt boot-gate profile switching and confirmed corrupt PIN reset) **FIXED** 2026-12-28 (evidence in `docs/maintainability/evidence/h4-lockout/verification.md`). |
| 3.5 Rename to Visto | **PLAN WRITTEN — NOT CARRIED OUT (keeping `playr`)** | [rename-plan.md](rename-plan.md); [availability evidence](evidence/stage3.5/availability.txt); [grep inventory](evidence/stage3.5/inventory.txt). Availability not free everywhere (npm/GitHub users/domains) and alias/migration tests absent, so safe choice per `temp/START.md` is to keep `playr`. |
| 4 Prove it works | **DONE (Linux evidence recorded with corrected scope; macOS/Windows UNTESTED)** | Checklist `verification-checklist.md`; scripts `scripts/verify_runtime.py`, `scripts/runtime_benchmark.py`, `scripts/test_runtime_scripts.py`; Linux evidence `docs/maintainability/evidence/stage4/`; corrected Linux matrix (scoped PASS, UNTESTED, BLOCKED) in `evidence/stage4/matrix.md` and `matrix-correction.md`; see Stage 4 section. |
| 5 Make it easy to try | **DONE (Linux docs/install/launch smoke verified; macOS/Windows UNTESTED; first-run message/behavior fixes approval-gated)** | `README.md` rewrite, clean screenshots in `docs/screenshots/`, per-OS installation guidance (Linux install commands verified, macOS/Windows UNTESTED), first-run review with live probes; evidence in `docs/maintainability/evidence/stage5/`. Documentation/evidence only: no production source, message, dependency, vendor or `temp/` changes. Feature status claims match the corrected Stage 4 matrix. |

## Stage 1: Separate architecture (DONE 2026-12-28)

Completed without behavior, UI, message, exit-code, dependency, vendor or unsafe/FFI
changes. This resolves findings H7-H10 from the Stage 0 audit.

- Moved root `src/` and `tests/` to `crates/playr/` and split package-only manifest
  tables into `crates/playr/Cargo.toml`. Root `Cargo.toml` is now workspace-only
  (`members = ["crates/playr", "crates/vistora"]`, `default-members = ["crates/playr"]`,
  shared packages/dependencies/lints/profiles/patches retained).
- Kept root README/LICENSE/THIRD_PARTY_NOTICES/licenses canonical and added
  `crates/playr/{README.md,LICENSE,THIRD_PARTY_NOTICES.md,licenses}` symlinks so
  `include_str!("../README.md")` and `cargo package` include rules still work.
- Renamed `crates/playr-vistora` to `crates/vistora`, package and library crate name
  `vistora` (`playr = { path = "../playr", ... }`). Binary name `vistora`, desktop and
  AppStream identity, `CFBundleIdentifier` (`com.playr.vistora`), state paths under
  `<state-root>/playr/`, `PLAYR_*` env vars, and archive names/paths are unchanged.
  `crates/vistora/build.rs` still resolves the workspace root with two ancestors.
- Updated CI/release workflows, architecture guard and self-tests, size-budget fixtures,
  packaging scripts/tests, installer hints, packaging/docs active references, and
  regenerated `Cargo.lock` with Cargo. Historical `CHANGELOG.md` and dated validation-log
  paths remain as history.
- Verification evidence (all PASS unless noted) is recorded in
  `docs/maintainability/evidence/stage1/verification.md`: workspace metadata/fmt,
  `playr` clippy matrix, `playr` lib/CLI/doc tests (661/110/7), `vistora` clippy
  default and `vistora-tests`, `vistora` dev build, GUI-dependency isolation trees,
  rustdoc `-D warnings` for both crates, `cargo package --list -p playr`, Python
  guard/size/packaging/installer/notices/playback-tools tests, `sh -n scripts/install.sh`,
  and `cargo install --path crates/playr --locked` into `/tmp`.
- Not run in this stage: VISTORA library/UI test suites and real-window launch (import
  rename only; clippy compiled all targets), macOS/Windows runners, GitHub Actions,
  Lua tests (`lua5.4` still absent), and `cargo install --git` against the remote URL
  (network/uncommitted tree; local path install and the updated `--package playr`
  hint were verified).

## Stage 2a: CLI cleanup (DONE 2026-12-28)

Scope was `crates/playr` only. No behavior, parsing, exit-code, runtime message, public API,
dependency, vendor or unsafe/FFI changes; the only message change is the approved
`--allow-adult` help text.

- `--allow-adult` help (`crates/playr/src/cli.rs`): now states the enforced rule: adult titles
  and sources pass moderation only when the operator has set `PLAYR_MODERATION_ADMIN=1`
  (`effective_allow_adult = requested && admin_override`); otherwise moderation stays strict.
  Behavior is unchanged. Updated `crates/playr/tests/snapshots/cli__help_output.snap` and added
  a help predicate in `crates/playr/tests/cli/classify.rs`. `docs/REFERENCE.md` already
  documented the same gate. `crates/playr/src/embedded/pick.rs` still consults
  `admin_override()` only and ignores `--allow-adult` for torrent file selection; left
  unchanged and recorded for approval (L9).
- Unused dependencies: `cargo machete crates/playr` found none; no manifest changes.
- Dead code removed (`crates/playr/src/download/share/{worker.rs,handle.rs}`):
  `ShareWorkerParams.vpn_iface`/`vpn_policy` were only forwarded to `start_share_worker` for
  the initial VPN gate and were never read by the worker after startup. Removed the two
  startup-only fields and the two owned-string assignments; `start_share_worker` now receives
  `options.vpn_iface`/`options.vpn_policy` directly from `ShareStartOptions`, preserving the
  same initial `ensure_vpn` check, order, error text and public API. No VPN recheck was added
  (H2 remains approval-gated).
- Dead code kept with reason:
  - `Engine::X1337` and `Error::NoMagnetOnPage`: public API (`pub mod error`,
    `non_exhaustive`); kept for public API compatibility.
  - `crates/playr/src/moderation_provider/frames.rs`: `#[cfg(test)]` module used by tests.
  - `crates/playr/src/download.rs` `#![cfg_attr(not(feature = "frontend-api"), expect(dead_code,
    unused_imports, ...))]`: kept. Inspected by temporarily removing the attribute and running
    `cargo clippy -p playr --all-targets --locked` (default features): it surfaced 12 warnings
    (2 unused-import groups plus 10 dead-code items) all on `pub` frontend-API items re-exported
    through `playr::backend::download` (for example `DeletionPlan::files`,
    `DeletionPlan::is_empty`, `ShareFile::source_path`, `ShareError::EngineDisabled`,
    `TorrentSummary::piece_length`, `TorrentShareHandle` accessors, `share_trackers_for_mode`).
    These are not private dead code; they are frontend/VISTORA public API or test-used
    interfaces, so the attribute was restored unchanged.
- Verification: see `docs/maintainability/evidence/stage2a/verification.md` and
  `docs/maintainability/evidence/stage2a/help-output.txt` (actual `playr --help` output).
  All required checks PASS: fmt; three `playr` clippy matrices; `INSTA_UPDATE=no cargo test
  -p playr --locked` (661 lib + 110 CLI + 7 doc); frontend-api lib tests (661);
  `cargo build -p playr --locked`; architecture guard (736 files, 0 violations); size-budget
  (0/3 baseline, 836 files/5974 functions); notices check; `cargo machete`; `git diff --check`.
- Not run in this stage: VISTORA tests/clippy/UI (scope is `crates/playr` only; no VISTORA
  files touched), macOS/Windows, GitHub Actions; Stage 2b/2c untouched.
- Waiting for user decision: the `pick.rs` torrent-file moderation inconsistency (L9).
  Next per plan: **Stage 2b** downloads/file-deletion/security review (no behavior changes
  without approval).

## Stage 2b: Downloads/security review (DONE 2026-12-28; no fixes at review time; N1 fixed 2026-12-30 by `1f31d78`; N2 fixed 2026-12-29 by `7016563`; N3 fixed 2026-12-30 by `e1f74e9`; no Stage 2b findings remain open)

Split into **2b-1** (paths, temp files, deletion, backup, network/loopback boundaries) and
**2b-2** (downloads, torrent sessions, VPN gate, cleanup/error paths). Per `START.md`,
no bug or security fix was implemented; every finding was re-verified against current
`crates/playr/src` and recorded as a proposed fix. No source code changed in Stage 2b.
Evidence: `docs/maintainability/evidence/stage2b/verification.md`, `verification.txt`,
`manual-cli.txt`.

- 2b-1 verified/adjusted: M9 temp dirs (`embedded/session/dir.rs:12-20`,
  `embedded/session/start/setup.rs:158-164`, `embedded/session.rs:74-84`, `run/temp.rs:23-34`,
  `download/share/worker.rs:149-155`); L2 history modes (`history/persistence.rs:168-191`);
  L3 protected path canonicalization (`download/delete.rs:179-192`, callers 298/356);
  L4 lexical SSRF (`moderation_provider/ssrf.rs:27-44,92-130`,
  `moderation_provider.rs:120-158`); L5 relative `XDG_DATA_HOME` (`tools/paths.rs:11-35`);
  L6 share tracker validation (`download/share/plan.rs:437-449`, encode 345-368, magnet 53-65);
  L7 share spawn error variant (`download/share/handle.rs:343-349`); L8 backup import
  (`backup.rs:449-451,95-111,281-354,584-644`); M13 tracker URL hosts/infohash
  (`torrent/trackers.rs:31-58,101-123,256-299,358-363`, `torrent.rs:31-42`,
  `embedded/session/start/probe.rs:12-24`, `embedded/magnet.rs:17-38`, `knaben.rs:100-116`);
  M14 state lock thread ownership (`state_lock.rs:49-52,99-104,129-138`); L10 `is_local_host`
  (`media.rs:185-230`); L11 duplicate bencode keys
  (`download/share/validation.rs:123-145,157-159,445-476`); L1 token in player argv
  (`embedded/range/auth.rs:35-43`, `embedded/session/start/setup.rs:344-354`,
  `embedded/session.rs:117-126`, `run/serve/magnet.rs:204-215`). L1/L11/L3 impact adjusted
  (range auth itself is strong; L3 narrower; duplicate-key parser behavior clarified).
- 2b-2 verified: H1 (`embedded/session.rs:109-132,299-301`,
  `embedded/session/start/setup.rs:136-146`), H2 (`download/share/handle.rs:316-351`,
  `download/share/worker.rs:11-21,263-436`; Stage 2a dead-variable removal confirmed), H3
  (`run/moderation.rs:265-267`, `run/playback.rs:67-97,164-172,188-227,248-266`,
  `run/pipe.rs:48`, `run/serve.rs:338-346`), M10 (`embedded/session.rs:309-339`), M11
  (`subprocess.rs:297-302`, `subprocess/runner.rs:119-148`, `download/link.rs:281-337`,
  `ytdlp/output.rs:65-111`), M12 (`download/link.rs:419-451`,
  `ytdlp/commands.rs:218-242`), L9 (`embedded/pick.rs:16-74`, callers
  `embedded/session/start/selection.rs:39-62`). Existing tests and gaps recorded in the
  Stage 2b review (no source edits).
- New findings from 2b-2 (recorded 2026-12-28; N1 fixed 2026-12-30, N2 fixed 2026-12-29, N3 fixed 2026-12-30):
  - **N1 (Medium, FIXED 2026-12-30 by `1f31d78`):** torrent download setup window
    (metadata probe, list, add, init) had no VPN recheck before the monitor started;
    bounded by the 300 s metadata timeout. Fixed by `1f31d78` (`fix(playr): recheck VPN
    during torrent download setup`).
    - Status: `download/torrent.rs` passes `&params.vpn` into `DownloadSetupOptions`.
      `embedded/session/start/download.rs` checks `VpnWatch::recheck()` at setup start,
      after the metadata probe, before and after torrent add, immediately after the
      existing `cfg(test)` download test hook, and before returning. Rate-limited
      `VpnWatch::recheck_due` ticks run during probe, add, and
      `wait_until_initialized` metadata awaits. `embedded/session/start/helpers.rs`
      tick callbacks return `Result<()>` and propagate errors, and `probe.rs` adds
      `probe_torrent_with_cancel_and_tick` while playback probe behavior is unchanged.
      On VPN loss, setup returns the VPN error. The existing `run_worker` setup failure
      path stops the session and runtime, removes the session directory, and marks
      `Failed` with the VPN error; the monitor never starts. Existing partial-output
      preservation on setup failure remains, and no completed output is asserted. The
      post-setup monitor keeps its 2 s recheck cadence. Manual no-VPN `Unprotected` sessions keep the no-probe
      behavior (`recheck()` returns `Ok` and `recheck_due` returns `None`), and
      `allow_no_vpn_without_vpn_download_starts_unprotected_and_completes` still passes.
    - Regression test:
      `download::tests::torrent_tests::vpn_loss_during_download_setup_fails_before_monitor`
      in `crates/playr/src/download/tests.rs`. The test uses the existing
      `download_test_hook` after torrent add, a connected `TestVpnGate`, and a slow
      loopback download. It loops over `VpnPolicy::Required` and
      `VpnPolicy::AllowNoVpn`; both start `Protected` while the VPN is connected. It
      disconnects the gate, releases the hook, and asserts the final state is `Failed`
      with `VPN not detected`. Snapshots never include `Downloading`, `Seeding`, or
      `Completed`; no session directories remain; no completed output file exists.
      Before the fix the test failed with
      `panicked at crates/playr/src/download/tests.rs:1745:13: VPN loss during setup must fail before monitor states: [Resolving, Downloading, ... Failed ...]`
      and `0 passed; 1 failed` after 3.11 s. After the fix it passed
      (`1 passed; 0 failed`) in about 3.16 s.
  - **N2 (Medium/High, FIXED 2026-12-29):** link-download API
    (`download/link.rs:76-141,152-214,419-451`) had no resolved moderation and its
    synthesized `Cli` always had `allow_adult=false`. Proposed fix: define allow-adult
    semantics and moderate resolved metadata/output; add probe-failure/adult-resolution
    tests.
    - Status: fixed by `7016563` (`fix(playr): moderate resolved link downloads`).
      `LinkDownloadOptions` and VISTORA `LinkStartRequest` gained `allow_adult`, and
      VISTORA forwards `visibility.allow_adult()` for direct and title-resolved links. The
      synthesized CLI gets `--allow-adult`, and two-key `PLAYR_MODERATION_ADMIN=1` semantics
      are preserved. The link worker runs a cancellable yt-dlp metadata probe with the
      download selector before spawning the download. It resolves the URL and title and
      gates both. Probe failure, timeout, cancellation, empty probe output, outdated
      yt-dlp, unsupported output, or an `Uncertain` title fail closed with `Failed` and no
      download command. Both allow keys (`--allow-adult` and
      `PLAYR_MODERATION_ADMIN=1`) still run the probe, and probe failure still blocks.
      Output must be a regular non-symlink file
      contained in the canonical `output_dir`. Relative output resolves against
      `output_dir`. Outside paths, absolute paths, cwd paths, traversal, symlinks, and
      directories are rejected. Output title and filename are moderated relative to
      `output_dir`. When moderation rejects a contained output file, the worker removes it
      after containment checks and before failing.
    - Tests: N2 tests are in `crates/playr/src/download/tests.rs`. The VISTORA visibility
      forwarding test is in `crates/vistora/src/app_downloads/tests/h5.rs`.
      `cargo test -p playr --lib download::tests::link_tests` failed before the fix with 7
      passed and 13 failed on pre-N2 HEAD. The same command passed after with 22 passed,
      together with the VISTORA visibility forwarding test and the full `playr` matrix.
  - **N3 (Low, FIXED 2026-12-30):** link cancel/completion race (`download/link.rs:167-191`,
    `download.rs:310-321`) could mark completed after cancel. Fixed by `e1f74e9`
    (`fix(playr): make link cancel and completion atomic`).
    - Status: `DownloadShared::request_cancel` now stores the cancel flag under the progress
      mutex, and `complete_link_unless_cancelled` checks cancellation and writes the terminal
      state under that same lock. `finish_success` uses it. `LinkDownloadHandle::cancel_and_join`
      joins the worker, then calls `finish_cancelled`, so a cancel that wins after the
      completion linearization point still leaves the download `Cancelled`. Torrent
      completion semantics are unchanged.
    - Regression test:
      `download::tests::link_tests::link_cancel_while_completion_paused_stays_cancelled`
      pauses the link worker before final completion through a `cfg(test)` hook, requests
      cancel, releases the worker, joins, and asserts `Cancelled`. Before the fix the test
      failed with `assertion failed: cancel requested before completion must win  left: Completed right: Cancelled`.
      After the fix the test passes. Link tests: 23 passed. Full default lib: 690 passed.
      No-default: 644. Frontend-api: 690. No-default+frontend-api: 644. `vistora-tests` lib:
      1902 passed and 1 ignored.
- Checks during Stage 2b: full `playr` lib 661 passed, CLI 110 passed, loopback 10, range 13,
  backup 21, state_lock 6. Filtered parallel `download::` run hit one failure
  (`torrent_download_pauses_and_resumes`, 41/42); 3 isolated reruns passed and full lib suite
  passed — recorded as existing flaky test under filtered parallel load, not a code change.
  Manual CLI checks passed: backup export (v2 envelope), dry-run download (no destination
  created), empty history, dry-run serve.
- Update 2026-12-28: the approved H3 fix was implemented separately in `crates/playr`
  (moderation probe gates now fail closed; dry-run probe-skipping paths unchanged). The
  approved H2 fix was also implemented separately in `crates/playr` (share/seed workers now
  recheck the VPN gate throughout verification and seeding on the served interval, stopping
  the session and setting `ShareState::Failed` on loss; initial startup gate and
  `AllowAbsent` behavior preserved). The approved H1 fix was implemented separately in
  `crates/playr` (CLI magnet playback now rechecks the VPN gate on the served interval,
  stops the player and session on loss, and returns the VPN error; `AllowAbsent` and
  `Player::play_from` behavior preserved). N1-N3 and all other Stage 2b findings remained
  unfixed at that time. Evidence: `docs/maintainability/evidence/h1/verification.md`,
  `docs/maintainability/evidence/h3/verification.md`,
  `docs/maintainability/evidence/h2/verification.md`.
- Update 2026-12-29: N2 was fixed by `7016563` (`fix(playr): moderate resolved link
  downloads`). See the N2 entry above for behavior and tests. N1 and N3 remained open at
  that time. N2 did not resolve N3: `finish_success` still calls `shared.complete` without
  an atomic cancellation recheck, so a cancel between the pre-attempt check and completion
  can still mark the download `Completed`.
- Update 2026-12-30: N3 was fixed by `e1f74e9` (`fix(playr): make link cancel and completion
  atomic`). See the N3 entry above for behavior and tests.
- Update 2026-12-30: N1 was fixed by `1f31d78` (`fix(playr): recheck VPN during torrent
  download setup`). See the N1 entry above for behavior and tests. N1, N2, and N3 are
  fixed; no Stage 2b findings remain open.
- Remaining: no Stage 2b findings remain open.

## Stage 2c: CLI duplication, tests, and docs (DONE 2026-12-28)

Scope `crates/playr` only. No behavior, CLI flag/output/error/exit-code, public API,
configuration, dependency, vendor, or unsafe/FFI changes. Evidence:
`docs/maintainability/evidence/stage2c/verification.md`.

- Shared `delta_bps` moved to `download.rs` as a private embedded-torrent helper used by
  `download/torrent.rs` and `download/share/worker.rs`; both local copies removed, rustdoc
  added, and the helper pinned by
  `delta_bps_converts_byte_deltas_to_whole_bytes_per_second` (floor division, zero elapsed,
  saturation).
- Removed duplicate `ShareState`, `ShareProgress`, and `ShareStartOptions` stub/real
  definitions in `download/share/handle.rs` by defining them once unconditionally; engine-only
  items stay feature-gated. `ShareStartOptions::initial_peers` doc now states it is ignored
  when the embedded engine is unavailable. No API change.
- Extracted the shared archive fallback screening loop into
  `run/catalog.rs::screen_archive_fallback` (`ScreenedArchive`); `run/find.rs` and
  `run/serve.rs` now use it, preserving skip, usage-error propagation, and last-error
  behavior. Added `archive_screening_skips_blocked_hits_and_returns_the_first_allowed`.
- Extracted common `--next`/`--continue` catalog handoff into `run/record.rs`
  (`Resume`/`resume_find`), preserving messages, history handoff, and search parameters.
  Existing CLI tests for both flags pass.
- Added module-level docs to the touched modules (`download/torrent.rs`,
  `download/share/worker.rs`, `download/share/handle.rs`, `run/catalog.rs`, `run/find.rs`,
  `run/serve.rs`, `run/record.rs`). `docs/REFERENCE.md` and `CONTRIBUTING.md` needed no
  update.
- Skipped candidates with reason:
  - `RateTracker` vs `ShareRateTracker`: different tracked fields and update conditions
    (upload-only seeding vs download+upload torrent tracker with `finished` flush); only the
    shared rate math (`delta_bps`) was deduplicated.
  - `embedded/session/options.rs` `ServedMagnet`: engine build is a type alias to
    `EmbeddedSession`; no-engine build needs its own stub methods. Merging would change the
    public type/API.
  - `media_limit.rs::parse_size_text` vs `download/parse.rs::parse_size_token`: intentionally
    different unit sets, grouping, and rounding (advertised sizes vs yt-dlp progress tokens);
    deduplicating would change parsing.
  - `VerdictCache` (`moderation.rs` vs `moderation_provider/cache.rs`): raw moderation keys
    vs SHA-256 URL keys, different verdict types and poison handling; skipped to avoid
    moderation behavior risk.
- Verification (all PASS): fmt; required `playr` clippy matrices plus no-default-features +
    frontend-api all-targets; `INSTA_UPDATE=no cargo test -p playr --locked` (663 lib + 110
    CLI + 7 doc); frontend-api lib (663); no-default lib (621); no-default+frontend-api lib
    (621); rustdoc `-D warnings`; architecture guard (736 files, 0 violations); size-budget
    (0/3 baseline, 836 files/5975 functions); guard and size-budget self-tests (40/27);
    `cargo build -p playr --locked`; isolated-XDG `playr --continue` smoke (exit 2, unchanged
    no-history message); `git diff --check`.
- Not run: VISTORA tests/UI (scope is `crates/playr` only), macOS/Windows runners, GitHub
  Actions.
- No new bug or security findings in Stage 2c. Prior Stage 2b findings (including N1-N3)
  remained unfixed and awaiting approval at that time.

## Stage 3a: Move inline player tests out of `pages/player.rs` (DONE 2026-12-28)

Scope `crates/vistora` only. No UI, behavior, message, dependency, vendor, or unsafe/FFI
changes. Evidence: `docs/maintainability/evidence/stage3a/verification.md`.

- Moved the feature-gated inline `mod tests` from `crates/vistora/src/pages/player.rs` to
  `crates/vistora/src/pages/player/tests.rs`. `player.rs` now declares
  `#[cfg(all(test, feature = "vistora-tests"))] mod tests;` so production builds neither
  compile nor expose tests. Module path stays `pages::player::tests`; all 56 tests and helper
  fixtures are unchanged in logic and assertions (rustfmt line-wrapping only after dedent).
  `player.rs` lines: 5173 -> 482; `player/tests.rs`: 4660 lines; `#[test]` count: 56.
- Architecture guard and size-budget test-only exemption: the external declaration matches
  the existing declaration-aware `TestOnlyModuleIndex` rules in `scripts/size-budget.py` and
  `scripts/check_architecture.py` (documented in `docs/vistora-architecture.md` 416-427); no
  script or architecture-doc changes needed.
- Verification (all PASS): `cargo fmt --all -- --check`; clippy default and `vistora-tests`;
  default lib tests (1627 passed, 1 ignored); `vistora-tests` lib tests (1848 passed, 1
  ignored); filtered `pages::player::tests` (56 passed, 1793 filtered); rustdoc `-D warnings`;
  architecture guard (737 files, 0 violations); guard self-tests (40); size-budget (0/3
  baseline, 837 files/5975 functions); size-budget self-tests (27); `git diff --check`.
- No visible UI change; screenshots are not applicable and none were reused. Not run:
  VISTORA UI integration suites and real-window launch (test-only move, no production code
  change), macOS/Windows runners, GitHub Actions. No new bug or security findings. Next per
  plan: **Stage 3b** (reduce `VistoraView` complexity, starting with downloads).

## Stage 3b-1: Downloads complexity extraction (DONE 2026-12-28)

Scope `crates/vistora` downloads slice plus maintainability records. No UI, behavior, timing,
message, dependency, vendor, or unsafe/FFI changes. Evidence:
`docs/maintainability/evidence/stage3b-1/verification.md`.

- Extracted pure helpers in `services/downloads_service.rs`: `non_empty_error_message` for
  download and share failure fallbacks, `apply_loaded_seeding_action` with
  `LoadedSeedingUpdate` for the loaded-seeding transition, and made `limit_option` `pub(crate)`
  for reuse by the view. Added behavior tests for all three.
- Split `app_downloads/poll.rs` poll logic into `poll_active_download`, cancelled and stopped
  handlers, `apply_active_download_progress`, `poll_active_seed`, `stop_active_seed`, and
  `PollUpdate::record_change_and_persist`.
- Split `seeding.rs::resume_all_downloads` into ordered helpers and extracted
  `set_seeding_prompt`. Extracted `app_downloads.rs` helpers for resolved title source,
  cancelled entry discard, and export dialog close. Extracted `set_remove_confirm_error` and
  reused shared helpers in `actions.rs`, `seeding.rs`, and `share.rs`. Extracted
  `peer_count_label` in `pages/downloads/formatting.rs`.
- No function exceeds the 100 line or 5 argument budgets; `size-budget.toml` is unchanged.
- Verification (all PASS): fmt; clippy default and `vistora-tests`; default lib tests (1630
  passed, 1 ignored); `vistora-tests` lib tests (1851 passed, 1 ignored); rustdoc `-D
  warnings`; architecture guard (737 files, 0 violations); guard self-tests (40); size-budget
  (0/3 baseline, 837 files/5994 functions); size-budget self-tests (27); `git diff --check`.
- H5, H6, M1-M4, and all other Stage 0 findings remain unfixed per `temp/START.md`. Controller
  follow-up verified UI integration suites (`vistora_ui` 1 passed 117.82 s,
  `vistora_redesign_ui` 1 passed 441.29 s) and captured the real-window Downloads page in
  `docs/maintainability/evidence/stage3b-1/downloads.png` with isolated HOME/XDG. Not run:
  `vistora_player_fallback`/`vistora_embedded_open` (untouched paths), macOS/Windows runners,
  GitHub Actions. Next per plan: **Stage 3b-2** (remaining `VistoraView` complexity).

## Stage 3b-2: Remaining VistoraView complexity (DONE 2026-12-28)

Scope `crates/vistora` remux (`app_remux.rs`, `app_remux/stream.rs`,
`app_remux/progressive_control.rs`) and storage action (`app_profiles/storage.rs`) slices plus
maintainability records. No UI, behavior, timing, message, dependency, vendor, or unsafe/FFI
changes. Evidence: `docs/maintainability/evidence/stage3b-2/verification.md`.

- `app_remux.rs`: extracted `begin_remux_session` for the shared local/remote remux prelude
  (same supersede, handle close, cleanup, pending-UI order), `close_served_player` for shared
  remux teardown, `install_remuxed_player_path` for complete-remux source setup,
  `apply_local_remux_chapters` for complete/progressive chapter updates,
  `take_current_prepared_remux` for the identical stale-generation cleanup guard, and pure
  `remux_subtitle_track` and `remux_failure_note` helpers. `start_local_remux`: 86 -> 72
  lines.
- `app_remux/stream.rs` and `app_remux/progressive_control.rs`: reused the shared helpers in
  start, finish, and failure paths. `start_stream_remux_job`: 84 -> 82 lines;
  `finish_stream_remux`: 64 -> 53 lines; `finish_progressive_stream`: 79 -> 77 lines. No task
  placement, detach, cancellation, timing, message, or sequencing changes.
- `app_profiles/storage.rs`: split the 91-line `handle_storage_action` (now 27 lines) into
  `storage_action_blocked_message`, pure `storage_confirm_action`/`storage_task` routing
  helpers, and `spawn_storage_operation` (54 lines). Guard order, messages, notify behavior,
  backup path resolution, and spawned work are unchanged.
- Added pure behavior-pinning tests: `remux_helper_tests` (2 tests) and
  `storage_action_routing_tests` (1 test). No function exceeds the 100 line or 5 argument
  budgets; `size-budget.toml` is unchanged.
- Verification (all PASS): fmt; clippy default and `vistora-tests`; default lib tests (1633
  passed, 1 ignored); `vistora-tests` lib tests (1854 passed, 1 ignored); rustdoc `-D
  warnings`; architecture guard (737 files, 0 violations); guard self-tests (40); size-budget
  (0/3 baseline, 837 files/6005 functions); size-budget self-tests (27); `git diff --check`.
- H5, H6, M1-M4 (including moving cleanup/subtitle/remux work off the UI thread and
  detach/cancel/error-propagation or handle/thread changes), all other Stage 0 findings, and
  Stage 2b findings (N1-N3) remained unfixed per `temp/START.md` at that time. No visible
  UI change; screenshots are not applicable and none were reused. Not run: VISTORA UI integration suites
  and real-window launch, macOS/Windows runners, GitHub Actions. Next per plan: **Stage 3c**
  (`.detach()` task lifecycle, cancellation, and error propagation).

## Stage 3c: `.detach()` task lifecycle, cancellation, and error propagation (DONE 2026-12-28; review + docs only)

Scope: read-only review of `crates/vistora/src` plus documentation updates only (this STATUS,
`docs/vistora-architecture.md` Async task lifetime policy, and
`docs/maintainability/evidence/stage3c/verification.md`). No Rust code, tests, Cargo files,
dependencies, `vendor/`, unsafe/FFI, or `temp/` changed in the 2026-12-28 review, and all
bug/cancellation fixes were unimplemented and approval-gated at that time. On 2026-12-29,
approved fixes landed for 3c-1 (`5c904e9`), 3c-2 (`85659d4`), and the 3c-3 pending-title
token cancellation part through H5/H6. The 3c-3 cleanup-failure part and 3c-4 remain open.

- `.detach()` inventory (Stage 3c evidence): 45 matches in 26 files under `crates/vistora/src`;
  44 production sites and 1 test-only feature seam (`app_remux/test_seam.rs:45`, compiled only
  with `vistora-tests`); 0 matches in `crates/vistora/tests` or `#[cfg(test)]` modules.
  Existing docs named 29 production sites; 15 production sites and the downloads `poll_task`
  lifecycle were missing or not explicit. The policy section now lists all groups.
- Verified M4 findings (exact lines in the evidence file):
  - Downloads: 7 detached sites (`app_downloads.rs:124,394,517`,
    `app_downloads/actions.rs:334,392,398`, `app_downloads/share.rs:118`). `load_downloads`
    checks `expected_ctx` before applying; `finish_submit_share` and `finish_cancel_download`
    have no stale profile/generation guard; `pending_titles` tokens are dropped without
    `cancel()` on view drop (no `Drop` for `DownloadsState`/`VistoraView` beyond
    `system_integration.shutdown`) and on remove keep/delete (`actions.rs:387,442`).
    `ensure_download_poll` stores `poll_task` (`poll.rs:52`) and never clears it after exit
    (L14). Background cancel/cleanup errors are debug-only and cancel still removes the entry
    (`actions.rs:325-332,338-344`); background stop tasks are detached unawaited (`392,398`).
    On closed view `submit_share` drops the returned `TorrentShareHandle` with the failed
    update closure; backend `Drop` joins its worker (`crates/playr/src/download/share/handle.rs:306-310`).
  - Feeds/trending/diagnostics/history: `load_trending` (`feeds.rs:13-58`), `load_diagnostics`
    (`161-212`), and `load_history` (`214-247`) have no profile/generation guard and silently
    discard closed-view updates (`let _ = this.update`); only `start_explore_fetch` has an
    explore-generation guard (`149-151`). An older in-flight load can overwrite a newer load.
  - Pickers: `pick_player_subtitle_file` (`app_player/commands.rs:489-517`) and
    `pick_player_audio_file` (`commands/audio_effects.rs:250-291`) detach
    `prompt_for_paths` awaits with no `embedded_session_generation`/serve generation check;
    late choices load into the current/new session, prompt errors are silently dropped
    (`Err(_) => return`), and closed views are silent. `capture.rs:146-155` does have
    `embedded_session_is_current`; `speed_hold.rs:46` has `SpeedHold` generation checks; both
    plus capture were missing from the policy doc.
  - Storage: `spawn_storage_op` (`app_profiles/storage.rs:309-374`) is detached and its
    completion (`356-371`) has no explicit captured profile/ctx/generation check; busy state
    (`profiles_state.rs:216-227`) blocks overlapping UI actions, but `on_app_quit`
    (`persistence/writer.rs:25-40`) awaits only persistence `flush_pending`, not detached
    storage import/export/clear work, so quit/restart can interrupt an in-flight import.
  - UI-thread remux/subtitle work: `take_current_prepared_remux` (`app_remux.rs:98-109`) and
    `PreparedRemuxGuard::drop` (`app_remux/stream.rs:43-49`) call `cleanup_prepared_remux`
    (`51-64`) synchronously in UI handlers; `cleanup_tracked_remux`
    (`player_shell/state.rs:128-138`) synchronously cleans remux output and joins progressive
    teardown; `load_subtitle_path` (`app_playback/embedded_html.rs:506-541`) materializes
    subtitles synchronously on UI (embedded HTML/subtitle cleanup tasks at `543-550` are now
    detached background work, so the previous L12 wording referenced cleanup that is already
    off-thread); `finish_player_subtitle_download` (`app_player/subtitle_search.rs:307-371`)
    cleans downloaded subtitle files synchronously at `320,327,357,366`; additionally
    `finish_stream_remux` copies subtitles synchronously (`app_remux/stream.rs:443`) and
    `local_playback_subtitles` (`app_remux.rs:159-214`, called from `embedded.rs:43` and
    `app_remux.rs:229,322`) prepares sidecars synchronously.
  - Closed-view error handling: most detached tasks silently discard completion errors via
    `let _ = this.update`/`.ok()`/`unwrap_or_default`; only `app_profiles.rs:27-29`,
    `storage.rs:369-371`, `pin_gate.rs:63-65`, profile-switch `app_persistence.rs:191-193`,
    remux/stream/embedded remote/open completions, and test seam log at debug. `app_persistence`
    worker ignores closed views per existing doc.
- New Stage 3c findings (3c-1 and 3c-2 fixed 2026-12-29; 3c-3 partly fixed; 3c-4 open;
  proposed details/tests in evidence):
  - **3c-1 (Medium, doc mismatch + UI-thread join) — FIXED (2026-12-29):**
    - Status: fixed by `5c904e9` (`fix(vistora): join progressive and proxy sessions off UI`).
      New `services/playback/worker_join.rs` `WorkerJoin` retires joins to a background reaper.
      `ProgressiveSession` and `RangeProxySession` Drop signal, cancel, wake, shut down, and
      clear, then retire the join off UI. If reaper spawn fails, the code logs and detaches
      with no UI fallback. `docs/vistora-architecture.md` was updated to match, and
      deterministic listener/session waits were added. Regression tests:
      `progressive_teardown_joins_worker_off_ui_thread` and
      `proxy_teardown_joins_accept_thread_off_ui_thread` failed before with
      `worker join ran on UI thread` and pass after. Full matrix evidence is under H5.
    - Original finding: `ProgressiveSession::drop`
      (`services/playback/remux_service/progressive.rs:205-231`) signals shutdown and joins the
      stream thread, contradicting the architecture doc's previous "drops the join handle
      without joining" claim; `cleanup_tracked_remux` (`player_shell/state.rs:131`) triggers
      this on the UI thread. `RangeProxySession::drop`
      (`services/playback/range_proxy.rs:146-155`) similarly joins its accept thread when
      `source_proxy` is cleared on the UI path. Proposed fix: perform shutdown/join off the UI
      thread or retain/detach join handles for background cleanup; test non-blocking teardown.
  - **3c-2 (Low/Medium, closed-view share cleanup) — FIXED (2026-12-29):**
    - Status: fixed by `85659d4` (`fix(vistora): stop closed-view shares off UI`). The
      `submit_share` background adopts the created share into `DownloadRuntime` and returns
      only a `StartedShare` DTO. Closed-view completion stops the share and removes the stored
      `.torrent` off UI. Open-view behavior is unchanged. Regression tests:
      `closed_view_share_start_cleans_up_off_ui` failed before with `Drop called on UI thread`
      and leaked torrent state. `closed_view_share_start_cleans_up_off_ui` and
      `closed_view_share_after_adoption_cleans_up_off_ui` pass after, along with
      `open_view_share_start_populates_row_and_stored_torrent`. Full matrix evidence is under
      H5.
    - Original finding: if `submit_share` completes after the
      view closes (`app_downloads/share.rs:114-116`), the `TorrentShareHandle` in `result` is
      dropped on the failed update path and backend `Drop` joins its worker
      (`crates/playr/src/download/share/handle.rs:306-310`), extending H6 to closed-view
      completion. Proposed fix: hand cleanup to background work or avoid joining in `Drop`;
      test closed-view share completion.
  - **3c-3 (Low/Medium, cancellation/error propagation) — PARTLY FIXED (2026-12-29):**
    - Status: pending-title token cancellation on remove keep/delete is fixed by the H6/H5
      runtime ownership (`2c58937`, `d9efa19`). The cleanup-failure part remains open:
      `cancel_download` still removes the entry when folder cleanup fails and only writes a
      debug log.
    - Original finding: remove keep/delete drops
      `pending_titles` tokens without calling `cancel()` (`actions.rs:387,442`), leaving
      background title resolution running; `cancel_download` removes the entry even when folder
      cleanup fails (`actions.rs:325-344`, debug log only). Proposed fix: cancel tokens on all
      removal/view-teardown paths and surface or retain state on cleanup failure; add tests.
  - **3c-4 (Low, additional sync subtitle work) — OPEN:** `finish_stream_remux` synchronous subtitle
    copy (`stream.rs:443`) and `local_playback_subtitles` synchronous sidecar
    materialization (`app_remux.rs:159-214,229,322`, `embedded.rs:43`) are additional
    UI-thread file I/O beyond the M4/L12 list. Proposed fix: move copy/materialization to the
    existing background prepare path; test via injected slow/blocking helper.
- Documentation updated: `docs/vistora-architecture.md` policy now names all detached groups
  (downloads, capture/pickers/speed-hold, feeds/details/episodes/search, embedded open/direct/
  remote prepare/cleanup/remux, test seam, progressive/range-proxy joins) and marks known
  gaps pointing to this STATUS; no behavior claims changed to fixed.
- Checks (docs-only): results recorded in
  `docs/maintainability/evidence/stage3c/verification.md`. No Rust test/clippy run because no
  Rust or Cargo file changed; screenshots not applicable. Next per plan: **Stage 3d**
  (rendering performance measurement before/after), after approval of this review and any
  proposed 3c fixes.

## Stage 3d: Rendering performance (DONE 2026-12-28)

Scope `crates/vistora` only (plus these records). No UI, behavior, message, dependency,
vendor, or unsafe/FFI changes. No bug or security fixes; H5, H6, M1-M4, all other Stage 0
findings, and Stage 2b N1-N3 remained unfixed per `temp/START.md` at that time. Evidence:
`docs/maintainability/evidence/stage3d/verification.md`.

- Shortcut hint cache (removed 2026-12-29): Stage 3d added `ShortcutHintsCache` in
  `state/player_shortcuts.rs` holding the last `ShortcutSettings` value plus
  `Rc<ShortcutHints>`, with `SettingsFormState::shortcut_hints()` serving player and
  mini-player renders. Removing player hover tooltips removed the only callers, so
  `ShortcutHints`, `ShortcutHintsCache`, `SettingsFormState::shortcut_hints`, their tests,
  and the two ignored hint benchmarks were deleted. No hint cache remains. The Stage 3d
  measurements below are historical evidence for the removed cache.
- WebView visibility sync: `WebViewBackend::presentation_visible` caches last synced
  visibility so repeated same-value `sync_presentation_visible` calls return before
  `webview.update`. `reset_synced_bridge_state` (called by `open_surface` and `detach_surface`)
  clears it for created/replaced/dropped surfaces. First-call behavior, the
  `view.visible() != visible` `set_visible` guard, and retry-on-error behavior are preserved.
  Pure `should_sync_presentation_visibility` helper and lifecycle/cache tests added.
- Measured release microbenchmark (100,000 calls on default settings, ignored tests, 5 runs
  each, workspace release `opt-level="z"` + LTO; shared Linux host load ~3.6-4.9 on 12
  threads): `ShortcutHints::from_settings` before median 48,113 ns/iter (range
  46,216-48,458); after raw control median 49,507 ns/iter (range 47,745-50,658, +2.9% drift);
  cached `ShortcutHintsCache::get` after median 938 ns/iter (range 667-1,072), 51.3x faster
  than before (52.8x vs after control), ~47.2 µs saved per lookup. Microbenchmark of hint
  derivation only, not end-to-end GPUI frame timing.
- Skipped candidates documented in the evidence file: `shortcut_overlay_groups` rebuild,
  per-call `ShortcutHints::tooltip` string formatting, `from_settings` Vec join on misses,
  and broader M6 hotspots (player poll notifications/allocations, downloads poll full-shell
  rerenders, per-render handlers, pointer moves, memo clones, render-time mutation).
- Verification (all PASS): fmt; clippy default and `vistora-tests`; default lib tests (1635
  passed, 3 ignored); `vistora-tests` lib tests (1857 passed, 3 ignored; first full run hit
  the pre-existing timing-sensitive `dropping_wrapped_proxy_closes_session_listener` flake,
  then 5 isolated reruns and a full rerun passed); rustdoc `-D warnings`; architecture guard
  (737 files, 0 violations); guard self-tests (40); size-budget (0/3 baseline, 837 files/6009
  functions; 4 new production functions, no budget changes); size-budget self-tests (27);
  `git diff --check`.
- No visible UI change; screenshots not applicable and none reused. Controller follow-up
  verified `vistora_ui` (1 passed, 177.06 s) and `vistora_player_fallback` (1 passed, 33.27 s)
  under Xvfb. Not run: `vistora_redesign_ui`/`vistora_embedded_open` (untouched paths),
  macOS/Windows runners, GitHub Actions. No new bug or security findings. Next per plan:
  **Stage 3e** (dead code, split oversized files, tighten module boundaries).

## Stage 3e: Dead code, file splits, module boundaries (DONE 2026-12-28)

Scope: `crates/vistora` plus maintainability records. No UI, behavior, message, dependency,
vendor, or unsafe/FFI changes. No bug or security fixes; H5, H6, M1-M4, all other Stage 0
findings, and Stage 2b N1-N3 remained unfixed and approval-gated per `temp/START.md` at
that time. `scripts/`, `crates/playr`, and `temp/` were not modified. Evidence:
`docs/maintainability/evidence/stage3e/verification.md`.

- Moved the inline `#[cfg(test)] mod tests` bodies from seven oversized files into sibling
  test-only files: `services/downloads_service.rs` -> `services/downloads_service/tests.rs`;
  `services/playback/player_preferences.rs` -> `player_preferences/tests.rs`;
  `services/playback/player_keymap.rs` -> `player_keymap/tests.rs`;
  `player_backend/native/observed.rs` -> `observed/tests.rs`;
  `services/playback/bookmarks.rs` -> `bookmarks/tests.rs`;
  `pages/downloads.rs` -> `pages/downloads/tests.rs`;
  `services/playback/capture.rs` -> `capture/tests.rs`. All declarations are
  `#[cfg(test)] mod tests;`; all seven inline modules were plain `#[cfg(test)]`.
  Module paths, test names, assertions, and fixtures are preserved: 97 moved tests
  (27/13/12/11/12/9/13), including 11 `observed` tests compiled under `native-player`.
- Raw line counts: total 10637 -> 6368 in the seven production files plus 4254 in the new
  test files, a net -15 lines. The size-budget measured count is 844 files and 6009
  production functions, +7 files for the test modules and no new production functions.
- `downloads_service.rs` declares `mod tests;` beside `mod paths;`/`mod storage;` near the
  top because the existing `scripts/size-budget.py` lexer stops tokenizing at the escaped
  char literal `'\\'` at line 1045; the declaration placement keeps the test-only
  exemption working without a script edit.
- Dead code: no items removed. The audited allowances in `player_backend.rs`,
  `state/player_ui_state/capture.rs`, and `services/playback/capture.rs` cover live
  native-player and feature-test interfaces; temporarily removing them and running clippy
  produced 0 dead-code warnings under `native-player` and `native-player,vistora-tests`,
  and only expected native-only warnings in default/`vistora-tests` builds.
  `components/sidebar.rs` `SelectHandler` is used at 30+ sites. All allowances and the
  alias are kept.
- Boundary tightening: all seven new test files are recognized test-only by both guard
  indexes; `check_architecture.py` checked 744 files with 0 violations,
  `size-budget.py` measured 844 files/6009 functions with unchanged `size-budget.toml`.
  No further safe crates/vistora-only tightening was found: M1 backend re-exports
  (`services/downloads_service.rs:14-22`, `state/downloads_state.rs:14-16`,
  `services/profile/settings_service/mod.rs:13-14`,
  `services/personalization/history_service.rs:12`), M2 `vistora-tests` hooks
  (`state/search_state.rs`, `app_playback.rs`, and their hook modules), and M3 UI path
  probe (`app_downloads.rs:78`) are deferred and approval-gated. Recorded script
  proposals: extend guard `PATH_PROBE_METHODS` for M3; fix the size-budget lexer's
  escaped char literal scan (also truncating architecture tokens after that line).
- Verification (all PASS): fmt; clippy default and `vistora-tests`; default lib tests
  (1635 passed, 3 ignored); `vistora-tests` lib tests (1857 passed, 3 ignored); filtered
  native-player `observed` tests (11 passed); rustdoc `-D warnings`; architecture guard
  (744 files, 0 violations); guard self-tests (40); size-budget (0/3 baseline, 844
  files/6009 functions); size-budget self-tests (27); `git diff --check`.
- No visible UI change; screenshots are not applicable and none were reused. Not run:
  VISTORA UI integration suites and real-window launch, macOS/Windows runners, GitHub
  Actions. No new bug or security findings. Next per plan: **Stage 3f** (PIN security
  audit and proposed fixes only).

## Stage 3f: PIN security audit and proposals (DONE 2026-12-28; audit + proposals only; H4 fixed separately)

Scope: read-only PIN/security audit of `crates/vistora/src/services/profile/profile_service/**`,
`state/profiles_state/**`, `app_profiles/**`, `persistence/payload.rs`,
`pages/settings/{pin,profiles}.rs`, `crates/playr/src/backup.rs` (context), relevant history
containment/quarantine helpers, and docs. No Rust code, tests, Cargo files, dependencies,
`vendor/`, `temp/`, or unsafe/FFI changed in the Stage 3f audit; no commits or pushes.
Update 2026-12-28: the approved H4 fix is implemented separately (`store/metadata.rs` and
tests; evidence in `docs/maintainability/evidence/h4/verification.md`), and the approved H4
lockout follow-up is implemented separately (corrupt boot-gate profile switching and
confirmed corrupt PIN reset; evidence in `docs/maintainability/evidence/h4-lockout/verification.md`).
All other fixes below remain unimplemented and approval-gated per `temp/START.md`. Stage 3f
audit evidence: `docs/maintainability/evidence/stage3f/verification.md`.

### Verified/adjusted Stage 0 findings

**H4 — FIXED (approved, 2026-12-28): PIN gate fails open on corrupt/unreadable profile metadata.**
- **Status: FIXED.** Implemented in
  `crates/vistora/src/services/profile/profile_service/store/metadata.rs`: only `NotFound`
  maps to `PinCredential::None`; malformed/non-object/invalid-UTF-8 metadata quarantines with
  an owner-only `profile.json.corrupt` marker and returns `PinStatus::Corrupt`; permission and
  other read errors return `Corrupt` without moving the file; `write_metadata` clears the
  marker after a successful rewrite so explicit `set_pin_in` reset recovers while
  rename/avatar preserve corrupt state; boot gates on corrupt metadata across restart. New
  tests cover malformed JSON, wrong top-level JSON types, unreadable metadata (Unix), missing
  metadata still unprotected, quarantine persistence, and locked boot. H4 only; 3f-1..3f-4
  remain unfixed. Evidence: `docs/maintainability/evidence/h4/verification.md`.
- **Status: H4 lockout follow-up FIXED (approved, 2026-12-28).** The corrupt boot gate now
  offers switches for every other listed profile (default labeled clearly; element ids
  `pin-gate-switch-default` / `pin-gate-switch-<slug>`), uses
  `switch_profile_flushing_pending` (set-default + restart), hides switches on protected
  gates, shows switch errors in the gate message, and never writes the corrupt profile's
  metadata. Settings → Profiles PIN reset for `PinStatus::Corrupt` now arms an explicit
  confirmation step after matching/validating the new PIN (`profile-pin-reset-confirm`,
  `profile-pin-reset-cancel`); only confirm re-validates current inputs and calls
  `profile_service::set_pin`, cancel leaves metadata untouched, and armed state clears on
  cancel, success, target switch, profile-list refresh, profile switch, and fresh boot.
  `docs/REFERENCE.md` and the Profiles UI help now state PINs are a UI lock only, profile
  files are unencrypted, filesystem access can bypass/remove/change a PIN or corrupt
  metadata, and damaged PIN metadata fails closed and can be reset via the confirmed action
  or manual fix. Regression tests cover corrupt gate switch success/failure, protected gate
  no switches, reset validation/confirmation/cancel/mismatch/confirm reset, and state
  clearing. Evidence: `docs/maintainability/evidence/h4-lockout/verification.md`.
- `services/profile/profile_service/store/metadata.rs:154-169`: `read_metadata` maps malformed
  JSON or non-object JSON (`158-161`), invalid UTF-8/`InvalidData` (`163-166`), and every other
  read error including permission denied (`167`) to `Metadata::default()`. There is no
  `NotFound` branch. `Metadata::default()` has `PinCredential::None` (`model.rs:189-197`,
  `pin.rs:138-141`), which `status()` maps to `PinStatus::Unprotected` (`pin.rs:160-167`).
- `state/profiles_state/boot.rs:69-83`: `pin_gate` is created only when
  `boot_profile.pin_status.requires_unlock()`. `requires_unlock` is false for `Unprotected`
  (`pin.rs:45-51`; `PinStatus` at `37-42` promises fail-closed). Corrupt/unreadable metadata
  therefore boots with no gate and loads state (`boot.rs:93-102`).
- `store/pin_store.rs:31-54`: `verify_pin_in` reuses `read_metadata` and returns
  `PinVerify::Unprotected` for corrupt/unreadable metadata (`41-53`), and
  `app_profiles/pin_gate.rs:76-78` accepts `Correct | Unprotected` as unlock success (3f-1).
- Quarantine does not preserve the lock: `read_metadata` calls `history::quarantine_corrupt`
  (`metadata.rs:159,164`), which renames the file aside and removes the original path
  (`crates/playr/src/history/persistence.rs:16-61,45-54`), so the next boot sees `NotFound` and
  still maps to `Unprotected`. `rename_in`/`set_avatar_in` (`metadata.rs:286-288,310-312`)
  would rewrite a default metadata block with no `pin_phc`.
- Existing tests cover only valid JSON objects with wrong-type/absurd `pin_phc`
  (`pin.rs:335-382,385-413`; boot status fixture `state/profiles_state/tests/boot.rs:95-111`).
  `corrupt_profile_json_is_quarantined_not_overwritten` (`store/tests.rs:184-201`) asserts
  defaults after garbage bytes but not `PinStatus::Corrupt` or a locked boot.
- Impact: truncating, malformed, unreadable, or permission-blocked `profile.json` bypasses the
  PIN gate at boot; metadata rewrites lose the damaged credential. `docs/REFERENCE.md:335` and
  `pages/settings/profiles.rs:17` state filesystem access can bypass the lock, so local file
  tampering is outside the threat model, but the in-app fail-closed contract is still broken.
- Proposed fix: model metadata reads as Missing / Valid / Corrupt. Only
  `ErrorKind::NotFound` maps to `None`; malformed/non-object/UTF-8 JSON, symlink/non-regular
  files, permission and other I/O errors map to `PinStatus::Corrupt`. Quarantine must retain
  the lock across restarts (retain a corrupt marker or leave the original in place until an
  explicit reset); `rename_in`/`set_avatar_in` must refuse or preserve corrupt metadata;
  explicit `set_pin_in` reset of Corrupt remains allowed. Boot stays gated, blanks state, and
  shows the damaged message; also handle profile-load errors (3f-3).
- Proposed tests: malformed JSON, non-object JSON (`[]`/string/number), truncated JSON, invalid
  UTF-8, a directory at `profile.json` (I/O error), unreadable/permission case on Unix, missing
  file (`NotFound` -> Unprotected), and symlinked `profile.json` (3f-2). Assert
  `PinStatus::Corrupt`, `requires_unlock`, `verify_pin_in -> Corrupt`, boot gate locked with no
  state loads, quarantine/restart stays locked, rename/avatar preserve corrupt state, explicit
  reset recovers, and legacy unprotected/valid-PIN tests still pass.

**M5 — VERIFIED with adjustments, Medium (overall): PIN strength/throttling/recovery gaps.**
- Argon2id + fresh salt (verified positive): `pin.rs:195-210,241-255` use
  `argon2::Argon2::default()` with PHC output and fresh random salt per hash;
  `crates/vistora/Cargo.toml:62` pins `argon2 = "=0.6.0"` (dependency defaults verified:
  m=19456 KiB, t=2, p=1; `getrandom` salt; verification uses parameters encoded in the PHC).
  `pin.rs:275-308` tests `$argon2id$` storage, no plaintext PIN, distinct salts, and roundtrip;
  `pin.rs:385-413` rejects absurd `m=999999999` as corrupt.
- Minimum length 4 (confirmed, Medium for weak-PIN offline resistance): `PIN_MIN_CHARS = 4`,
  `PIN_MAX_CHARS = 64`, control characters rejected (`pin.rs:7-10,170-193`); UI says "At least
  4 characters" (`pages/settings/pin.rs:39-40`). No strength/class requirement; a 4-digit PIN
  has 10^4 candidates against a stolen 0600 `profile.json` despite 19 MiB Argon2id. Proposed
  fix: raise the minimum (for example 6-8) and/or reject numeric-only weak PINs with a clear
  message, or document the threat model if unchanged; behavior/message change needs approval.
  Tests: length boundaries and numeric-only case.
- PHC parameter ceilings too high (confirmed, Medium resource exhaustion):
  `MAX_PIN_M_COST = 262_144` KiB (256 MiB), `MAX_PIN_T_COST = 20`, `MAX_PIN_P_COST = 16`
  (`pin.rs:17-24`), validated at `229-238`; `verify_pin_phc` (`244-255`) passes parsed PHC
  parameters to Argon2. A hand-edited/absurd hash at the ceilings can consume huge CPU/memory
  per attempt, even off the UI thread (`pin_gate.rs:54-59`; `app_profiles.rs:16-31`). Proposed
  fix: tighten accepted bounds to a small audited range/multiple of defaults (for example
  m 8-64 MiB, t 1-4, p 1-4), and reject unsupported versions/params consistently; tests for
  boundary max+1/min-1 and that corrupt blocks never reach the KDF.
- Throttle in memory only (confirmed, Medium online): `PinThrottle` holds `failures` and
  `blocked_until: Instant` (`pin.rs:87-132`); each boot creates a fresh throttle
  (`state/profiles_state/boot.rs:76`). Docs explicitly say restart resets it
  (`docs/REFERENCE.md:335`, `pages/settings/profiles.rs:17`). Backoff is 1..60 s capped
  (`pin.rs:75-85`) and only applied in the gate state (`state/profiles_state/pin.rs:4-50`).
  Proposed fix: persist per-profile throttle state in an owner-only file or enforce an
  external/tunable limit; tests simulate restart and time advancement.
- PIN panel change/remove/set not throttled (confirmed, Medium online bypass):
  `app_profiles/pin_panel.rs:99-152` guards with `pin_panel_busy` only; no `PinThrottle` or
  delay. Repeated wrong current PINs from Settings (including against another profile while an
  unlocked profile is active) run the KDF every time; `pin_store.rs:84-141` has no throttle.
  Proposed fix: apply the same per-profile backoff to change/remove (and gate unlock) at the
  service/UI boundary; tests for repeated wrong current PIN with an injected clock and
  cross-profile reset rate limiting.
- Backup stripping/preservation (verified safe): export removes `pin_phc` from settings
  (`crates/playr/src/backup.rs:80,113-120`) and allowlists only `display_name`, `avatar`,
  `created_at` for profile (`backup.rs:81,123-133,345-353`); tests
  `storage_service/tests.rs:364-400,439-523` and `app_profiles/storage/tests.rs:898-996` cover
  stripped secrets and rejected smuggled `pin_phc`. Overwrite import preserves an existing
  target's `pin_phc` verbatim (including corrupt values) and refuses malformed/non-object
  existing profile before writes (`backup.rs:449-512`; tests
  `app_profiles/storage/tests.rs:923-996` and `playr` backup tests including
  `profile_import_preserves_existing_pin_verbatim_while_updating_metadata` and
  `malformed_existing_profile_refuses_import_before_any_write`). A missing target gets no PIN
  (`docs/vistora-architecture.md:319-341`). No change proposed.
- Redacted Debug / no secret exposure (verified): `PinCredential` has a custom redacted Debug
  (`pin.rs:148-158`); `Profile` carries only `PinStatus` (`model.rs:121-123`); `Metadata` Debug
  uses the redacted field; `persistence/payload.rs:45-54` and settings JSON
  (`settings_service/store.rs:142-179`) carry no PIN hash. No test currently asserts Debug
  redaction; proposed test formats `Metadata`/`PinCredential` and asserts no `$argon2`/salt/hash.
- Masked inputs / raw PIN handling (verified): gate and panel inputs are `.masked(true)`
  (`app_boot/inputs.rs:292-306,472-489`); values are read untrimmed via `raw_input_value`
  (`app_profiles.rs:34-36`; `pin_gate.rs:50`; `pin_panel.rs:106-107,119,143`). Inputs clear on
  gate submit/throttle (`pin_gate.rs:43,51`) and on panel success/cancel (`pin_panel.rs:52-56`;
  `actions.rs:56-60`), but not on panel failure (retained for retry, still masked). No change
  required; add a UI assertion.
- No PIN in logs/messages (verified): no logging calls in `profile_service` or
  `profiles_state`; only fixed `PIN gate completion ignored: view closed`
  (`pin_gate.rs:64`) and unrelated storage logs (`app_profiles/storage.rs:340,370`). Error
  strings are fixed and never echo the PIN (`pin.rs:12-15,170-193,200-209`; tests
  `pin.rs:295-300,416-439`). Verification uses password-hash's constant-time comparison
  (`pin.rs:241-255`). Doc mismatch: `pin.rs:60-62` says Corrupt collapses to the generic
  message, but the gate sets a distinct damaged message (`state/profiles_state/pin.rs:39-44`,
  `pin_gate.rs:80-84`, `pages/settings/pin.rs:119-125`), and `accessors.rs:62-63` repeats the
  generic claim; align comments/docs or decide the message contract.
- Corrupt recovery / no gate switch (adjusted, Low/Medium; **FIXED 2026-12-28 as H4
  lockout**): `set_pin_in` allows resetting a `PinCredential::Corrupt` profile without the
  current PIN (`pin_store.rs:56-78`), and the Settings panel offers "Reset PIN"
  (`pages/settings/pin.rs:41,50-54`; `pin_panel.rs:116-133`). Stage 0 said recovery was
  manual-edit only: the reset API/panel now exists, but when the corrupt profile is the boot
  profile the gate shows only a message with no input or profile switch
  (`pages/settings/pin.rs:89-135`; `app_render/overlays.rs:240-282` hides the shell). The
  gate text "unlock another profile and reset..." (`pages/settings/pin.rs:124`) is
  unreachable without editing canonical settings/`PLAYR_PROFILE` or `profile.json`. Proposed
  fix: add explicit recovery actions on the gate (switch to another profile, start default) and
  keep corrupt reset deliberate; tests for gate recovery and cross-profile corrupt reset.
  Implemented 2026-12-28: the corrupt gate lists switches for other profiles through the
  existing switch/restart path with gate-visible errors, and corrupt reset requires an
  explicit confirmation step before `profile_service::set_pin`; protected/unprotected PIN
  flows are unchanged. Evidence: `docs/maintainability/evidence/h4-lockout/verification.md`.
- No zeroization (confirmed, Low/Medium): no `zeroize` dependency/feature in the workspace or
  Vistora (`crates/vistora/Cargo.toml`; no project matches), and Argon2 0.6.0 default features
  do not enable its optional `zeroize` feature. PIN strings are cloned through
  `raw_input_value`, background closures, and `InputState` buffers and dropped without wiping
  (`pin_panel.rs:106-150`; `pin_gate.rs:50-57`; `app_profiles.rs:34-50`). Proposed fix: use
  zeroizing secret buffers and clear on drop/error/cancel; enabling the Argon2 feature or adding
  a dependency needs approval. Test the wrapper/feature and document best-effort limits.
- Timing/message behavior (verified mostly): wrong current PIN, unprotected/corrupt change or
  remove, and wrong gate PIN collapse to `IncorrectPin("Incorrect PIN")` where applicable
  (`pin_store.rs:80-141`; tests `store/tests.rs:313-349`); new-PIN policy errors are fixed text
  and are reached only after current-PIN verification for change (`pin_store.rs:103-109`).
  Gate errors/incorrect use the generic message except explicit Corrupt damaged message;
  throttle counts only `Ok(Incorrect)` (`state/profiles_state/pin.rs:32-50`), not I/O `Err` or
  Corrupt. See 3f-4 for an unlock reload mismatch.

### New Stage 3f findings (all unfixed and approval-gated)

- **3f-1 (Medium): an active PIN gate unlocks on `PinVerify::Unprotected`.**
  `app_profiles/pin_gate.rs:70-87` (`76-78`) treats `Correct | Unprotected` as success;
  `store/pin_store.rs:41-53` returns `Unprotected` when metadata is missing/corrupt/unreadable;
  `state/profiles_state/pin.rs:32-50` does not count `Unprotected` as failure. If `profile.json`
  is deleted, becomes malformed, or becomes unreadable after the boot gate is shown, any
  submission (including empty input + Enter) clears the gate and `finish_pin_unlock` loads
  state (`pin_gate.rs:89-107,143-179`). Impact: fail-open on post-boot metadata loss/change.
  Proposed fix: only `PinVerify::Correct` unlocks an existing gate; treat `Unprotected` as
  fail-closed (not success), and keep `Corrupt`/errors locked. Proposed tests: boot a protected
  profile, then delete/corrupt/chmod `profile.json`, submit empty/wrong PIN -> still gated and
  no state loads; restoring a valid file still unlocks with the correct PIN.
- **3f-2 (Low/Medium): metadata reads follow symlinks and do not require a regular file.**
  `store/metadata.rs:155` uses `fs::read_to_string(path)`; `check_profile_dir`
  (`crates/playr/src/history/containment.rs:29-67`) checks `profiles_root`/profile directories
  only, not `profile.json`, and default-profile metadata has no directory containment check
  (`metadata.rs:50-60,138-150`). Backup/history reads use `O_NOFOLLOW`
  (`crates/playr/src/backup.rs:151-172`; `crates/playr/src/history/persistence.rs:71-80`). A
  symlinked `profile.json` can redirect metadata/PIN reads to another JSON file (for example
  `{}` -> Unprotected, another hash, or unreadable path). Proposed fix: open with `O_NOFOLLOW`
  on Unix, verify a regular file before reading, and treat symlinks/non-regular files as
  Corrupt; tests for named and default `profile.json` symlinks to local/outside JSON refused.
- **3f-3 (Low/Medium): boot maps profile metadata load errors to an unprotected default
  profile.** `state/profiles_state/boot.rs:23-24` does
  `profile_service::load(...).unwrap_or_else(|_| Profile::new(&slug))`; `Profile::new` defaults
  to `PinStatus::Unprotected` (`model.rs:127-137`, `pin.rs:32-43`). `boot_plan_with` then sees
  `requires_unlock() == false` (`boot.rs:69-83`), sets no boot error, and keeps `profile_ctx`
  when settings loaded (`boot.rs:93-102`). `load` errors can come from `load_in` slug/containment
  validation or I/O (`metadata.rs:138-150`, `containment.rs:29-67`). Normal boot already checks
  the profile dir in `load_for_boot` (`settings_service/store.rs:64-90`), so this needs a
  race/I/O failure on the second check, but it is fail-open. Proposed fix: propagate the
  `Result` into boot planning and return a boot error (blocked, no ctx/state) or Corrupt gate;
  test an injected load error remains gated.
- **3f-4 (Low/Medium): PIN unlock reload re-resolves the boot profile without matching the
  gated slug.** `app_profiles/pin_gate.rs:18-32` calls `settings_service::load_for_boot` again
  after verification; `apply_pin_unlock` (`pin_gate.rs:109-141`) checks only the current gate
  slug against `expected_slug` (`116-123`), not the loaded `settings.profile` or
  `profile_ctx.slug()`. If canonical settings' `profile` changes while the gate is up (external
  edit; `load_for_boot` prefers `PLAYR_PROFILE` env or canonical profile,
  `settings_service/store.rs:27-37,64-90`), entering the gated profile's correct PIN applies
  the other profile's state without its PIN. Proposed fix: pass the expected slug into the
  loader and load that profile explicitly, or verify the returned slug matches and fail boot on
  mismatch; test changing canonical profile while the gate is open.
- Verification paths/auth summary: set PIN only on unprotected/corrupt profiles and hashes
  before write (`pin_store.rs:56-78`); change/remove require current PIN and verify before write
  (`pin_store.rs:80-141`); set/change/remove and profile mutations serialize via
  `pin_panel_busy` (`state/profiles_state.rs:208-239`; `pin_panel.rs:103-151`). Profile switch
  and actions are blocked while the gate is locked (`app_profiles/actions.rs:15-24`,
  `state/profiles_state.rs:156-158`, `app_persistence.rs:206,250,430`), and the shell/navigation
  is hidden (`app_render/overlays.rs:240-282`; UI test `tests/vistora_e2e/settings/pin.rs:30-38,103-133`).
  `PLAYR_PROFILE` still resolves through the boot gate (`settings_service/store.rs:64-90`),
  and state-lock acquisition precedes boot reads and is held for the view lifetime
  (`state/profiles_state/boot.rs:8-37`; tests `state/profiles_state/tests/boot.rs:192-362`;
  docs `docs/vistora-architecture.md:302-318`). No new PIN env or state-lock bypass found;
  Stage 2b M14 (state-lock reentrancy) remains a separate unfixed general finding.

## Stage 3.5: Rename to Visto (PLAN WRITTEN 2026-12-28; NOT CARRIED OUT, keeping `playr`)

Scope: documentation/evidence only (`docs/maintainability/rename-plan.md`,
`docs/maintainability/evidence/stage3.5/{availability.txt,inventory.txt}`, this STATUS). No Rust
code, tests, Cargo files, `temp/`, dependencies, `vendor/`, or `scripts/` changed; no commits or
pushes. Per `temp/START.md`, the rename is carried out only if `visto` is confirmed free
everywhere the project publishes and the alias and data migration tests pass.

- Availability re-check (2026-12-28, unauthenticated `curl` with 5 s connect / 10 s max;
  WHOIS 8 s; exact commands/outputs in `evidence/stage3.5/availability.txt`):
  - crates.io: `visto` 404, `vistora` 404 (not found); `playr` 200 (existing crate, 27 versions).
  - GitHub API: `repos/SupremeGard/visto` 404, `repos/SupremeGard/vistora` 404, and
    `repos/SupremeGard/playr` also 404 unauthenticated (local remote is
    `https://github.com/SupremeGard/playr.git`), so repo 404s cannot distinguish absent from
    private; `users/visto` 200 (taken, id 7001228), `users/vistora` 200 (taken, login
    `Vistora`), `orgs/visto`/`orgs/vistora` 404.
  - npm: `visto` 200 (taken, 0.0.0 WIP), `vistora` 200 (taken, 1.0.9).
  - PyPI: `visto` 404, `vistora` 404 (not found).
  - Domains: `visto.io` registered 2022, expiry 2028, HTTP/HTTPS 200 parked lander;
    `visto.app` DNS resolves, HTTP 301 -> HTTPS 200 parking page, WHOIS unavailable from this
    host; `visto.com` registered 1997, Markmonitor, HTTP 301 to domain inquiry, HTTPS timed out
    (curl exit 28); `visto.dev` DNS resolves but HTTP/HTTPS timed out (exit 28), WHOIS
    unavailable. None shown available.
  - Trademark clearance is the owner's job and was not checked.
- Existing alias/migration status: no `playr` binary alias/shim, no env alias layer, no state
  migration, and no alias/migration tests exist. Both carry-out gates fail, so the safe choice
  is to keep `playr`.
- Plan (`docs/maintainability/rename-plan.md`) records availability table/decision, target
  names/frozen VISTORA identities (`vistora` binary, `com.playr.vistora`, AppStream id, icon),
  scope for crate/binary/API/CLI/docs/env/state/data/cache/downloads/VLC/packaging/CI/tests,
  exhaustive grep inventory (285 tracked files matched by `playr|PLAYR_`, 2199 lines; 439
  `playr::` occurrences in 107 files; 56 raw `PLAYR_*` tokens, 54 actual identifiers; 1 false
  positive in vendored `hls.min.js`), compatibility design (extra `playr` bin alias, env
  alias precedence, byte-preserving copy/no-clobber state migration with locks/rollback,
  tools/cache fallbacks, backup app-tag dual acceptance, VLC/installer aliases, legacy temp
  cleanup), required pre-carry-out tests, sequencing (5-6 estimated commits, each verified),
  and acceptance/rollback criteria.
- Checks (docs-only): `git diff --check` PASS (no whitespace errors); no Cargo/test/build run
  because no code or manifests changed. Inventory evidence was generated with `git grep`.
- Not done / waiting on owner: no rename execution; availability/trademark/repo-publish
  confirmation and full compatibility test implementation remain prerequisites. Next per
  plan: **Stage 4** (prove it works: cross-platform verification checklist and benchmark
  scripts).

## Stage 4: Prove it works (DONE 2026-12-28; Linux evidence recorded with corrected scope, macOS/Windows UNTESTED)

Scope: new documentation, scripts and evidence only. No production source, tests, Cargo
files, dependencies, `vendor/`, `unsafe`/`FFI`, or bug/security fixes were changed; no commits
or pushes. Deliverables:

- `docs/maintainability/verification-checklist.md`: reproducible feature matrix
  (Playback, 4K playback, Subtitles, Seeking, Sleep/resume, Torrents, Downloads, Profiles,
  Fullscreen) with prerequisites, exact steps/commands or UI actions, pass criteria, expected
  evidence and Linux/macOS/Windows status rows; CLI/library, packaging/install and benchmark
  method sections. Linux statuses reflect only this session's runs; macOS/Windows remain
  UNTESTED with steps.
- `scripts/verify_runtime.py`: safe CLI probe runner using temporary HOME/XDG, generated
  ffmpeg fixtures and a loopback-only HTTP download server; `--help`/`--self-test`; 16 probes
  (fixture generation, help/version/doctor/history, error/exit-code paths, VPN gate refusal,
  local print-url/serve/dry-run/playback handoff/real mpv, profile scoping, backup roundtrip,
  loopback download SHA-256).
- `scripts/runtime_benchmark.py`: cross-platform benchmark harness (Linux `/proc`, macOS `ps`,
  Windows PowerShell/CIM with `tasklist` fallback; bounded timeouts; JSON/markdown; explicit
  BLOCKED when tools/window query/metrics are missing). Scenarios: CLI startup, VISTORA
  startup/idle (window-ready detection via hyprctl/xdotool/wmctrl, osascript, Win32), mpv/VLC/
  playr-mpv/playr-vlc decode comparison on one generated fixture with null/dummy outputs and
  forced software decode, throttled loopback CLI download resource/SHA-256 check, and manual
  `--attach-pid` sampling. `--help`/`--self-test`.
- `scripts/test_runtime_scripts.py`: 15 unit tests for parsers/metrics/summary/isolated env.
- Minimal pointers added to `docs/REFERENCE.md` and `docs/VALIDATION.md`.
- Linux evidence in `docs/maintainability/evidence/stage4/`: `environment.txt`,
  `benchmarks.md` + `benchmark-results.json` + attach reports, `features.md`, `matrix.md`,
  `matrix-correction.md`, `verify-runtime.{json,md}`, screenshots (`playback-subtitles.png`,
  `seeking.png`, `fullscreen.png`, `4k.png`), logs, static checks and packaging/install outputs.

Linux results (actual runs, 2026-12-28, Hyprland/Wayland, native libmpv + VAAPI, release
binaries rebuilt from the working tree; see environment/evidence):

- Matrix correction (2026-12-28, per user instruction): anything not actually exercised is
  UNTESTED or BLOCKED, not PASS. The first matrix labeled every row with a passing subcheck
  PASS. Corrected Linux statuses: Playback PASS for native libmpv video playback only, with
  WebView live playback and audible audio UNTESTED; 4K playback PASS for native 3840x2160
  decode and scale on the 1920x1080 display only, with native 4K display and WebView 4K
  UNTESTED; Subtitles PASS for sidecar SRT rendering only, with subtitle menu toggle and
  file-picker UNTESTED; Seeking PASS for keyboard Left/Right 10 s seek only, with
  pointer/drag seek UNTESTED; Sleep/resume BLOCKED because OS suspend/resume was not
  attempted, with display-sleep inhibit, sleep timer tests, and resume-position subchecks
  PASS; Torrents BLOCKED because the host has no VPN interface and live VISTORA torrent
  UI/public DHT/tracker and real VPN-gated playback were not exercised, with loopback engine
  and CLI VPN refusal tests PASS; Downloads UNTESTED for live VISTORA GUI and embedded
  torrent downloads, with CLI loopback link download SHA-256 PASS; Profiles UNTESTED for
  live VISTORA profile picker/PIN, with CLI scoping/backup probes and tests PASS; Fullscreen
  PASS for live `f`/Escape toggle and Hyprland window state. macOS/Windows UNTESTED. Raw
  logs/results are unchanged; rationale and evidence list are in
  `docs/maintainability/evidence/stage4/matrix-correction.md`.
- Real-window: `Probe Film (2026).mp4` (1280x720/30 s) played via native libmpv with
  `wayland-gpu`, `hardware decode: vaapi`, subtitle cue visible (`playback-subtitles.png`);
  `Left`/`Right` seek measured via MPRIS 25.200 -> 15.200 -> 25.633 s (`seeking.png`), history
  saved `position_secs: 10` and a relaunch resumed at 10.6 s; `f`/Escape fullscreen toggled
  Hyprland fullscreen=2 -> 0 and restored geometry (`fullscreen.png`); 4K fixture played with
  VAAPI/Wayland GPU (`4k.png`); display-sleep inhibit/release cookies logged; close left 0
  processes. Audio output stream appeared on PipeWire sink input, but host sink volume 0.00
  meant audible output was not verified.
- Automated/verification: `verify_runtime.py` 16/16 PASS; `cargo test -p playr --locked --lib`
  663 passed; `cargo test -p vistora --features native-player,vistora-tests --locked --lib`
  1987 passed/3 ignored; `xvfb-run -a cargo test -p vistora --features vistora-tests --test
  vistora_ui --locked --quiet` 1 passed (187.05 s); `test_runtime_scripts.py` 15 passed;
  `test_packaging.py` 56, `test_installers.py` 19, notices check, architecture guard (744
  files/0 violations), size budget (844 files/6009 functions; self-tests 40/27), `fmt` and
  `git diff --check` PASS; py_compile PASS.
- Benchmarks (5 runs unless noted; shared host load ~3.2-4.4 on 12 CPUs): CLI startup median
  4.22 ms; VISTORA window startup median 1.603 s (1.564-1.655), idle CPU rounded 0.000 cores
  (below 0.001 resolution), idle peak RSS 200.4 MiB; playback decode comparison (5 s synthetic
  1280x720 fixture, null/dummy software decode): mpv 0.138 cores/122.5 MiB, VLC 0.091/101.4,
  playr+mpv 0.137/130.4, playr+VLC 0.097/109.0 (interleaved; no winner claimed); loopback CLI
  download 16 MiB at 8 MiB/s: wall 8.208 s, 0.745 cores, RSS 82.8 MiB, SHA-256 match 5/5;
  real-window attach steady state 1080p 0.066 cores/299.4 MiB, 4K 0.037 cores/328.5 MiB
  (startup transient 3.646 cores/724.6 MiB).
- Packaging/install: Linux native archive `vistora-native-1.9.0-linux-x86_64.tar.gz` built,
  archive verifier PASS, `.sha256` verified OK, `ldd` has 0 `libmpv` lines; `cargo install
  --path crates/playr --locked --root <tmp>` installed and ran `playr 1.9.0`. WebView archive
  build and macOS/Windows archives not run.
- Not done / waiting on user: macOS and Windows checklist runs; audible audio on an unmuted
  device; WebView real-window playback; OS suspend/resume; live VISTORA GUI
  torrent/download/profile/PIN click-through with safe local fixtures; Linux `lua5.4` extension
  tests remain BLOCKED. All earlier security/bug findings remain unimplemented and
  approval-gated.

## Stage 5: Make it easy to try (DONE 2026-12-28; Linux docs/install/launch smoke verified, macOS/Windows UNTESTED; first-run fixes approval-gated)

Scope: `README.md`, new `docs/screenshots/` image copies, Stage 5 evidence docs, and this
STATUS record. No production source, tests, Cargo files, dependencies, `vendor/`, `unsafe`/FFI,
`temp/`, or `docs/REFERENCE.md`/`docs/PACKAGING.md` changes were needed (installation commands
checked and consistent); no commits or pushes.

- **README** (`README.md`) rewritten: overview of `playr` CLI/core (`crates/playr`) and VISTORA
  desktop (`crates/vistora`, binary `vistora`), real screenshots, features, requirements, quick
  start, first-run notes, supported-platform matrix (Linux CLI tested; VISTORA partially
  tested with untested and blocked components named; macOS/Windows UNTESTED),
  per-OS installation (Linux verified commands; macOS/Windows exact candidate commands marked
  UNTESTED), CLI examples, VISTORA desktop instructions, architecture/workspace layout,
  development/check commands, packaging limits, and documentation links. All local
  links/images checked to exist.
- **Screenshots**: copied five genuine clean captures byte-for-byte into `docs/screenshots/`:
  `vistora-downloads.png` (Stage 3b-1 evidence), `vistora-playback-subtitles.png`,
  `vistora-seeking.png`, `vistora-4k.png`, `vistora-fullscreen.png` (Stage 4 evidence).
  Privacy review: synthetic test-pattern media, default `D` profile avatar, no file paths,
  account details, PINs, notifications, or private titles; PNG chunks have no text/EXIF metadata
  other than timestamps in the Downloads capture; sha256 matches originals. No screenshot was
  edited, faked, or reused as evidence for a new test. `docs/maintainability/evidence/stage4/`
  and `stage3b-1/` originals are untouched.
- **Installation**: Linux verified by real commands: `cargo install --path crates/playr --locked
  --root /tmp/opencode/stage5/install-root` -> `playr 1.9.0`; `cargo build --release -p vistora
  --features native-player --locked` (binary sha256 matches Stage 4
  `51b5e4874fa6b3d1effcf6d8518b2356948c5d1cca69468fbcfc4746ab324452`); debug
  `cargo build -p vistora --bin vistora --locked`; release and debug binaries launched under
  Xvfb with isolated HOME/XDG for 5 s (release logged `native libmpv player selected`, 0
  leftover processes); Linux per-user desktop install copy steps exercised into
  `/tmp/opencode/stage5/desktop-home`; `cargo install --path crates/vistora --locked --root
  /tmp/opencode/stage5/vistora-install-root` was started to check the REFERENCE command and
  cancelled after ~7 min in release LTO compile, so it is not claimed as verified
  (`docs/maintainability/evidence/stage5/verification.md`). macOS/Windows installation steps
  are documented only as UNTESTED candidates;
  live GitHub release installer downloads were not tested. Release archive notes match
  `docs/PACKAGING.md`; Stage 4 Linux native archive remains the only archive verified here.
  `docs/REFERENCE.md` and `docs/PACKAGING.md` did not need edits.
- **First-run review**: `docs/maintainability/evidence/stage5/first-run-review.md` and live probe
  transcript `docs/maintainability/evidence/stage5/cli-first-run-probes.txt` (20 isolated
  HOME/XDG probes: help/version, `doctor` text+JSON with tools present/empty PATH, `setup`
  present/missing tools with loopback provisioning URLs, missing yt-dlp/player, moderation
  blocks and `--allow-adult` gate, VPN refusal, ffmpeg version flags). No source or message
  changes made. Findings, all **unimplemented and approval-gated**:
  - **FR-1 (Medium):** `probe_version` always runs `--version`
    (`crates/playr/src/tools/paths.rs:86-104`); ffmpeg 9.1 exits 8 for `--version` and 0 for
    `-version`, so `playr doctor`/`playr setup` omit the ffmpeg version, `doctor --json` has
    `ffmpeg.version:null` (`crates/playr/src/run/doctor.rs:89-103,160-172`,
    `crates/playr/src/run/setup.rs:27-46`), and VISTORA Settings Diagnostics shows ffmpeg
    `Not detected` when installed (`crates/vistora/src/services/system/diagnostics_service.rs:206`,
    `crates/vistora/src/pages/settings/general.rs:74-78`). Proposed: tool-specific version
    flag/fallback + tests.
  - **FR-2 (Medium):** `playr setup` prints `ffmpeg: MISSING (...)` but exits 0 when ffmpeg
    provisioning fails (`crates/playr/src/run/setup.rs:5-43`, `run.rs:43`). Proposed:
    non-zero exit + test.
  - **FR-3 (Medium):** VISTORA boot/state-lock errors are shown only as a 3 s auto-dismissing
    status toast (`crates/vistora/src/app_boot.rs:166`, `app.rs:205-230`,
    `app_helpers.rs:38`, `state/profiles_state/boot.rs:122-134`) while the shell opens
    boot-blocked and empty (`app_boot.rs:95-105`, `app_render/overlays.rs:266-282`). Proposed:
    persistent boot-error panel/overlay with recovery actions + UI test. H4 is fixed
    separately (2026-12-28); 3f-3 remains a separate unfixed security item.
  - **FR-4 (Medium):** Home/Explore/TV-shows/Local Library empty-state copy says add folders
    under/in Local Library (`pages/home_sections.rs:231-241`, `pages/explore/local.rs:102-113`,
    `pages/tv_shows/local.rs:257-264`, `pages/library.rs:84-95`), but folder editing is only in
    Settings -> Library folders (`pages/settings/general.rs:95-120`,
    `pages/settings/section.rs:342-353`); `MANAGE SOURCES` opens Settings without scrolling to
    the folder row (`pages/library/highlights.rs:153-160`). Proposed: copy update + deep
    link/scroll + tests.
  - **FR-5 (Low):** `playr doctor` human output drops the VPN failure detail (`not present` even
    when JSON has a route failure) and omits version/embedded feature; JSON omits
    `interface_up` (`run/doctor.rs:53,140-242`, `:224-232`), hardcodes `player.version:null`
    (`:210`), and neither doctor nor VISTORA diagnostics checks `ffprobe`/libmpv. Proposed:
    output/schema updates + tests.
  - **FR-6 (Low):** `list_interfaces` includes loopback `lo`
    (`crates/playr/src/embedded/vpn.rs:187-201`; probe JSON `"interfaces":["lo","wlp59s0"]`),
    so VISTORA diagnostics would list `lo` as an Up adapter (`pages/settings/general.rs:44-52`).
    Proposed: filter loopback + test.
  - **FR-7 (Low):** CLI hints leak into VISTORA errors: `PlayerMissing` `(try --player mpv)` and
    `YtDlpMissing` `(try --no-ytdlp for direct URLs)` (`crates/playr/src/error.rs:135-143`) via
    link-download failure (`services/downloads_service.rs:552-568`,
    `app_downloads.rs:196-198`, `pages/downloads/formatting.rs:180`) and external playback
    (`app_playback/external.rs:121-131` concatenates `... (try --player mpv) Install VLC or
    choose mpv in Settings.`). Proposed: VISTORA-facing mapping/formatting + tests.
  - **FR-8 (Low):** Storage cache rows show `Not created yet` for refused/unreadable roots
    (`services/profile/storage_service.rs:51-74`, `pages/settings/storage.rs:41-55`). Proposed:
    distinct missing/refused state + test.
  - **FR-9 (Low):** Share dialog copy says `Playr hashes...`
    (`crates/vistora/src/pages/downloads.rs:294`). Proposed: consistent naming + test.
  - **FR-10 (Low):** Settings shows `Settings saved` before the queued write completes
    (`crates/vistora/src/app_persistence.rs:474-487`); write failures surface later as a 3 s
    toast (`app_persistence.rs:124-145`, `app.rs:212-229`, `app_helpers.rs:38`). Proposed:
    confirm write result before success status or show persistent error; add failure test.
  - **FR-11 (Low):** CLI silently ignores an invalid `PLAYR_PROFILE` (debug log only,
    `crates/playr/src/history/paths.rs:8-18`; probe `PLAYR_PROFILE='../bad slug' playr history
    --json` exited 0 using default state) while VISTORA rejects it
    (`services/profile/settings_service/store.rs:70-75`). Proposed: stderr warning or usage
    error in CLI + tests.
  - Reviewed-clear items and existing first-run impacts (H5 UI-thread provisioning/blocking,
    L14 corrupt downloads load, H4/M5/3f-1..3f-4 PIN items) are recorded in the review doc.
- **Checks** (details in `docs/maintainability/evidence/stage5/verification.md`): `git diff
  --check` PASS; README/stage5 local link and image check PASS; `cargo fmt --all -- --check`
  PASS; `python3 scripts/test_installers.py` 19 PASS; `python3 scripts/test_packaging.py` 56
  PASS; `python3 scripts/generate_third_party_notices.py --check` PASS; architecture guard (744
  files, 0 violations) + 40 self-tests; size-budget (844 files/6009 functions) + 27 self-tests;
  runtime script tests 15; playback tools 16; `sh -n` installers; screenshot sha256/privacy
  checks; isolated CLI probes (20 cases); install/build/launch smokes.
- **Not done / waiting on user**: macOS and Windows builds/runs and checklist results; live
  GitHub release installer download test; WebView-channel archive build; live VISTORA clicking
  of Settings diagnostics, boot-error state and permission-denied cases (code-inspected with
  proposed tests above); no FR-1..FR-11 behavior/message fixes implemented. All prior
  security/bug findings remain unfixed and approval-gated.

## Stage 0: Executive summary

The repository is already in good shape: the root `playr` crate has no GUI dependencies,
`crates/playr-vistora` is a separate workspace member using `playr::backend` as its only core
facade, CI is broad (Linux/macOS/Windows, MSRV, clippy feature matrix, headless UI suites,
packaging verifiers, architecture guard, size budgets, deny policy), and all checks run
locally passed except the Lua tests (blocked: `lua5.4` not installed). Security engineering is
generally careful (loopback capability tokens, fail-closed VPN route checks, deletion plans,
checksum-pinned tools, backup secret stripping).

The architecture target is **not yet complete**: the root manifest is still both a package
and workspace, `src/` and `tests/` are not under `crates/playr/`, and the desktop crate/folder
is still `crates/playr-vistora` (`playr_vistora`) instead of `crates/vistora` (`vistora`).
Stage 1 must fix that without changing the installed app binary name `vistora`, app identity,
or state paths.

Audit found **no Critical issue**. Notable High risks: VPN gate never rechecked during CLI
magnet playback and seeding; moderation probe failures fail open; VISTORA PIN gate bypassed
by corrupt profile metadata; filesystem/engine blocking work and handle joins on the GPUI
main thread; plus Stage 1 breakage risks in workspace-root commands, architecture guard,
size-budget paths, and package metadata.

## Architecture overview (Stage 0 audit snapshot; Stage 1 layout above is current)

- Root `Cargo.toml` mixes `[package] playr` and `[workspace]` (`members = ["crates/playr-vistora"]`).
- Core/CLI sources live in root `src/` (116 files) and `tests/`; `playr` exposes `cli`, `error`,
  `media`, `player`, `util`, `backend`, `run`; engine modules are `pub(crate)`.
- `playr::backend` (`src/backend.rs`) is the curated facade, gated by `frontend-api` for VISTORA.
- VISTORA sources live in `crates/playr-vistora/src/` (620 files), binary `vistora`, package
  `playr-vistora`, lib `playr_vistora`, `vistora-tests` feature for UI tests. All core access
  uses `playr::backend`; non-service UI uses only `playr::backend::normalize` (18 sites in 6
  production files) and tests use a few read-only backend helpers.
- Dependency direction is one-way: `playr-vistora` -> `playr`. Root package graph is GUI-free
  (verified by `cargo tree`).
- Build scripts/scripts/tests/CI/packaging are extensive and currently pass; they hardcode
  old root/crate paths in many places (inventory in Stage 1 notes below).

### What is already done

- Workspace root with shared `[workspace.package]`, `[workspace.dependencies]`,
  `[workspace.lints]`, `[patch.crates-io]`.
- VISTORA separate member, `publish = false`, binary name `vistora`, tests feature.
- One-way dependency and `playr::backend` usage (362 backend references in 96 files; 0
  non-backend `playr::` paths in VISTORA).
- Architecture guard (`scripts/check_architecture.py`), size-budget ratchet, packaging
  verifiers, installers, deny policy, docs, CI workflows.

## Findings by severity (Stage 0 audit)

Every finding below is **unfixed** and awaits approval unless a later stage explicitly permits
behavior-preserving cleanup. Proposed fixes are recorded, not implemented.

### Critical

None found.

### High

**H1. VPN gate is never rechecked during CLI magnet playback. — FIXED (2026-12-28)**
- Status: approved fix implemented in `crates/playr/src/embedded/session.rs` and
  `crates/playr/src/player.rs`. `play_magnet` now runs the player through an internal
  `#[cfg(feature = "embedded-torrent")] pub(crate)` guarded playback path that polls
  `try_wait` every 50 ms and rechecks `started.recheck_vpn()` on
  `SERVED_VPN_RECHECK_INTERVAL`. On VPN loss the player process is killed and reaped, the
  returned `TorrentVpnDown`/`TorrentVpnNotRouted` error propagates with the existing
  documented usage exit code, and `started.close()` stops the range server, torrent session,
  runtime and session directory (unless kept). The initial `ensure_vpn` preflight,
  `VpnPolicy::AllowAbsent` bypass without repeated warnings, public API and public
  `Player::play_from` behavior are unchanged; no unsafe/FFI changes. Added `Required` VPN-loss
  and `AllowAbsent` playback regression tests in
  `crates/playr/src/embedded/session/start/loopback_tests.rs`. N1-N3 and all other findings
  remained unfixed at that time. Evidence: `docs/maintainability/evidence/h1/verification.md`.
- File: `src/embedded/session.rs:109-132` (`play_magnet`), `src/embedded/session/start/setup.rs:140`,
  `src/embedded/session.rs:236,299` (`recheck_vpn`/`VpnWatch`).
- Problem: `ensure_preflight` calls `ensure_vpn` once before startup; `play_magnet` blocks in
  `player.play_from` with no watchdog, while serve/download paths recheck every 2 s.
- Impact: VPN drop during playback leaves torrent traffic on clearnet for the rest of the session.
- Recommendation: spawn a VPN recheck watchdog for the session lifetime that stops the session
  and fails closed (matching `src/download/torrent.rs:472-529`); preserve `AllowAbsent` and
  add VPN-loss tests.

**H2. VPN gate is never rechecked while seeding; VPN params are dead after startup. — FIXED (2026-12-28)**
- Status: approved fix implemented in `crates/playr/src/download/share/{handle.rs,worker.rs}`
  with a test-only VPN gate override in `crates/playr/src/embedded/vpn.rs`.
  `ShareWorkerParams` carries `vpn_iface`/`vpn_policy` again, populated from
  `ShareStartOptions`; the initial synchronous `ensure_vpn` check, error text and public APIs
  are unchanged. The worker wraps `VpnWatch` and rechecks on `SERVED_VPN_RECHECK_INTERVAL`
  (2 s) in both verification and seeding loops; on loss it reports
  `VPN gate failed: {error}` and runs existing `fail_and_cleanup` to stop the torrent session,
  shut down the runtime, remove the session directory and set `ShareState::Failed`.
  `VpnPolicy::AllowAbsent` still bypasses without repeated warnings (existing startup warning
  unchanged). Added `VpnPolicy::Required` mid-seeding regression and `AllowAbsent` tests in
  `crates/playr/src/download/tests.rs`. N1-N3 and all other findings remained unchanged at
  that time (H1 was fixed separately later). Evidence:
  `docs/maintainability/evidence/h2/verification.md`.
- File: `src/download/share/handle.rs:320-321`, `src/download/share/worker.rs:21-22,320-402`.
- Problem: `start_share_worker` checks VPN once; `run_seeding_loop` never calls `ensure_vpn`;
  `ShareWorkerParams.vpn_iface`/`vpn_policy` are unread.
- Impact: VPN drop while sharing seeds over clearnet indefinitely.
- Recommendation: recheck on the download/serve interval, stop session and set
  `ShareState::Failed` on loss; add `VpnPolicy::Required` test.

**H3. Moderation fails open when yt-dlp probing fails or is skipped. — FIXED (2026-12-28)**
- Status: approved fix implemented in `crates/playr/src/run/moderation.rs`,
  `crates/playr/src/run/playback.rs`, `crates/playr/src/run/pipe.rs`, and
  `crates/playr/src/ytdlp/commands.rs`. Probe failures now fail closed with the underlying
  probe error (or `ModerationBlocked`) in `--download`, `--pipe`, normal play/serve merge
  decisions, `fetch_merged`, and heal/retry rechecks; successful probes still moderate
  resolved URLs as before. Dry-run paths that intentionally skip external probes
  remain dry-run. N1-N3 and all other findings remained unfixed at that time (H1 was fixed
  separately later). Evidence: `docs/maintainability/evidence/h3/verification.md`.
- Follow-up approved and implemented 2026-12-28: `--list-formats` now reuses the
  skip-ytdlp predicate/moderation helper from `decide`. Probed remote URLs run the same
  probe and moderation gate as play before listing (probe failure or adult resolved URL
  blocks with existing error/exit-code semantics; outdated yt-dlp heal/re-probe is
  preserved). Local files, non-URLs, direct media URLs, local-host URLs, and `--no-ytdlp`
  targets skip probing, keep current listing behavior, and are checked by name and URL
  only. `docs/REFERENCE.md` and `README.md` document that limitation for `--list-formats`
  and for the same targets on other commands. Evidence:
  `docs/maintainability/evidence/h3-list-formats/verification.md`.
- File: `src/run/moderation.rs:265-267`, `src/run/playback.rs:67-74,86-89,167-172,188-201,211-216`.
- Problem: `gate_best_effort_probe` maps any probe error to `Ok(())`; `decide` maps non-
  `Unsupported` probe error to `Merge`; `--download` and `--pipe` rely on the same best-effort
  probe; merged media path is played without a check.
- Impact: a benign-looking URL whose `-g` probe fails but whose merge succeeds bypasses the
  strict adult filter.
- Recommendation: moderate resolved metadata/output before playback or fail closed on probe
  failure; add test for probe failure followed by successful fetch.

**H4. VISTORA PIN gate fails open on corrupt/unreadable profile metadata. — FIXED (2026-12-28)**
- Status: fixed in `crates/vistora/src/services/profile/profile_service/store/metadata.rs`
  (approved H4 fix); see Stage 3f H4 and `docs/maintainability/evidence/h4/verification.md`.
  H4 lockout recovery (corrupt boot-gate profile switching and confirmed corrupt PIN reset)
  also fixed 2026-12-28; see Stage 3f H4 lockout and
  `docs/maintainability/evidence/h4-lockout/verification.md`.
- File: `crates/playr-vistora/src/services/profile/profile_service/store/metadata.rs:154-168`,
  `services/profile/profile_service/model.rs:190-199`, `services/profile/profile_service/pin.rs:138-146`,
  `state/profiles_state/boot.rs:69-83`, `store/pin_store.rs:43-52`, `app_profiles/pin_gate.rs:76-78`.
- Problem: `read_metadata` returns `Metadata::default()` (`PinCredential::None`) for malformed
  JSON or any read error; boot only gates when `requires_unlock()`; `Unprotected` succeeds.
- Impact: truncating/corrupting/unreadable `profile.json` bypasses PIN protection, contrary
  to the documented fail-closed rule.
- Recommendation: only `NotFound` maps to `None`; parse/shape/I/O errors map to `Corrupt` and
  fail closed (quarantine preserving lock); add malformed/wrong-type/permission/missing tests.

**H5. VISTORA downloads execute blocking engine/filesystem work on the GPUI main thread. — FIXED (2026-12-29)**
- Status: fixed by `d9efa19` (`fix(vistora): move blocking download work off UI`). Folder
  creation, engine and seed starts, seed inspection, deletion planning and execution,
  torrent-state cleanup, export and default-path I/O, metadata verification, and JSON
  persistence (new `PersistPayload::Downloads` coalesced through `PersistQueue`) now run off
  the UI thread. Background jobs are tracked by the runtime with cancellation and removal
  guards. Render-time `media_can_download` is syntactic only and does not probe
  `is_existing_path`. Regression tests: 11 H5 probes failed before with `blocking work on the
  UI thread` (including the amended
  `details_render_does_not_probe_existing_path_for_download_action`). 13 focused H5 tests pass
  after, and existing relative-file classification is preserved.
- Matrix evidence (code HEAD `5c904e9`, rustc 1.101.0): `cargo fmt --all -- --check` PASS; all
  8 clippy variants (`playr` all/no-default/frontend-api/no-default+frontend-api; `vistora`
  default/vistora-tests/native-player/native-player+vistora-tests) pass with `-D warnings`;
  Playr tests 671 lib + 117 CLI/integration + 7 doc PASS, lib variants 625/671/625 PASS;
  VISTORA libs default 1642 passed (1 ignored), `vistora-tests` 1897 (1 ignored),
  `native-player` 1772 (1 ignored), `native-player,vistora-tests` 2028 (1 ignored); UI
  suites `vistora_e2e` 97 passed in 472.16s, `vistora_player_fallback` 1,
  `vistora_embedded_open` 1 default and 1 `native-player`; `cargo deny check` PASS
  (advisories ok, bans ok, licenses ok, sources ok) with the existing non-failing unused
  `RUSTSEC-2026-0724` exception warning; GPUI dependency isolation found no leaked crates;
  architecture guard 755 files/0 violations and 40 self-tests PASS; size-budget 860
  files/6203 functions with the 0 file/3 function baseline unchanged and 27 self-tests
  PASS; `git diff --check` PASS. Working tree clean except untracked `temp/`.
- File: `app_downloads/actions.rs:136-157,181-197`, `app_downloads.rs:95-115,311,489,509`,
  `app_downloads/seeding.rs:23,63,69,83,317`, `app_downloads/actions.rs:366-371,441,463,503`,
  `app_downloads/share.rs:48,182,230,246`, `app_downloads/poll.rs:276`.
- Problem: `start_torrent`/`start_link` (`ensure_vpn` incl. bounded PowerShell on Windows,
  `ensure_ytdlp` which may provision tools), seeding inspection/start, folder create/remove,
  recursive walk/delete plans, `.torrent` reads/writes, JSON `save`, and metadata probes run
  on the UI thread.
- Impact: UI freezes during add/resume/seed/cancel/delete/export/unlock/boot auto-resume.
- Recommendation: downloads controller/service owns engine handles and performs all blocking
  work on background workers; UI dispatches commands and receives immutable DTO snapshots;
  persist through off-thread queue.

**H6. VISTORA drops/stops download and seed handles by joining workers on the UI thread. — FIXED (2026-12-29)**
- Status: fixed by `2c58937` (`fix(vistora): run download worker joins off UI`). Active
  torrent/link handles, stored-seed and explicit-share handles, and pending-title tokens moved
  into GPUI-free `DownloadRuntime` (`services/downloads_service/runtime.rs`). Stop, cancel,
  drop, and join run on a tracked background worker. Shutdown is idempotent and awaited by
  quit and profile switch. Drop never joins on UI, and pending tokens are cancelled.
  Regression tests: 9 `app_downloads::tests` failed before (`handle work ran on the UI
  thread...` and quit/profile-switch assertions) and passed after. Runtime tests cover all
  handles, idempotent shutdown, and off-thread drop/release.
- Matrix evidence: full matrix on code HEAD `5c904e9` with rustc 1.101.0 is recorded under H5.
  Comment-sicko review of the four fix commits (`2c58937`, `d9efa19`, `85659d4`, `5c904e9`)
  found no actionable comments and made no edits.
- File: `app_downloads/actions.rs:456-463`, `app_downloads/share.rs:42-62`,
  `app_downloads/seeding.rs:348-352`, `state/downloads_state.rs:136-157`; backend joins at
  `src/download/torrent.rs:101-135`, `src/download/share/handle.rs:290-312`,
  `src/download/link.rs:45-76`.
- Problem: `stop_preserving_files`/`stop`/`cancel`/`Drop` join worker threads synchronously;
  `pending_titles` tokens dropped without cancel; `DownloadsState` has no shutdown.
- Impact: cancel/delete/remove/profile switch/app teardown can hang UI for engine grace period.
- Recommendation: move handle ownership into service controller; all stop/cancel/join on
  background worker; app-quit/profile-switch shutdown awaited; UI drop never joins.

**H7. Stage 1 breakage risk: virtual workspace breaks root-command assumptions.**
- File: `.github/workflows/ci.yml` root commands lines 48,51,54,57,60,63,66,118,124,129,134,
  156,180,183,202,205; `.github/workflows/release.yml:136,138`; `README.md:30`
  (`cargo install --path .`); `scripts/install.sh:13,51`.
- Problem: after moving `playr` to `crates/playr` and making root workspace-only, commands
  without `-p playr` build default/all members (or fail in musl release), and `--path .` breaks.
- Impact: CI/release/install break in Stage 1.
- Recommendation: add `-p playr` explicitly, set `default-members`, update install docs/hints
  to `crates/playr` or `--package playr`, verify `cargo install --git` from URL.

**H8. Stage 1 breakage risk: architecture guard hardcodes old layout.**
- File: `scripts/check_architecture.py:28,55,523-524,741-750,770,774,785`;
  `scripts/test_check_architecture.py:14,40,115,120,129-131,137,150-153,1122,1495,1640-1663`.
- Problem: root `src` requirement, `is_core_source`, `GUARDED_MEMBER_DIRS`, `playr_vistora`
  token; fails/misguards after move.
- Impact: CI architecture job fails or stop enforcing boundaries.
- Recommendation: update guard prefix/member handling and self-tests in the same Stage 1 unit.

**H9. Stage 1 breakage risk: size-budget entries use old crate path.**
- File: `size-budget.toml:8,14,20`.
- Problem: post-rename entries no longer match `crates/vistora/...` and become unallowlisted
  over-budget functions.
- Impact: CI size-budget regression failure.
- Recommendation: rename paths preserving budgets; also update hardcoded fixture paths in
  `scripts/test_size_budget.py:137-154`.

**H10. Stage 1 breakage risk: package metadata/packaging assumes files at crate root.**
- File: root `Cargo.toml:1-20`, `src/lib.rs:1` (`include_str!("../README.md")`),
  `scripts/test_packaging.py:1935-2008`, `scripts/package-vistora.py:38`,
  `scripts/test_packaging.py:79-86,881,1049-1052,1170,1903`.
- Problem: moving `src/` to `crates/playr/` puts README/LICENSE/notices/licenses outside the
  package directory; `include_str!` breaks and `cargo package` content assumptions break.
- Impact: docs build/publish/package tests fail.
- Recommendation: decide crate packaging layout (copy/link required files or update
  readme/include paths), verify `cargo package --list -p playr`, update packaging test paths.

### Medium

**M1. VISTORA backend types and engine handles leak across service boundary.**
- File: `services/downloads_service.rs:14-22`, `state/downloads_state.rs:8-21,96-157`,
  `services/profile/settings_service/mod.rs:13-14`, `settings_service/model.rs:15,54-55`,
  `services/personalization/history_service.rs:12`, `persistence/payload.rs:3,52`,
  `app_downloads/actions.rs`, `seeding.rs`, `poll.rs`, `share.rs`, `pages/settings.rs:11`.
- Problem: backend handles/options/progress and `HistoryEntry`/`SubtitlePref`/policy enums
  cross into state/UI; guard does not check re-exports.
- Impact: breaks architecture "backend types never leak into render code", complicates 3e.
- Recommendation: VISTORA-owned DTOs/enums, handles private to service controller; add guard
  for service backend re-exports; translation at service boundary.

**M2. VISTORA test hooks compile into non-test feature builds and are guard-exempt.**
- File: `state/search_state.rs:2`, `state/search_state/enrichment_test_hook.rs:4`,
  `app_playback.rs:4,10-12`, `app_playback/embedded_html_test_hook.rs:39-59`.
- Problem: `vistora-tests` feature modules are treated as test-only by guard and read env /
  expose test seams in non-`cfg(test)` builds.
- Impact: env-controlled behavior in feature builds; guard blind spot.
- Recommendation: gate with `#[cfg(all(test, feature = "vistora-tests"))]` or move to test
  support module; if kept, explicit rationale + guard exception.

**M3. VISTORA UI path probe bypasses guard; guard path-probe list incomplete.**
- File: `app_downloads.rs:76` (`entry.folder.is_dir()` inside detached load update),
  `scripts/check_architecture.py:53`.
- Problem: production non-service UI probes filesystem and does it on UI thread; guard only
  bans `exists`/`is_file`/`metadata`.
- Impact: UI-thread I/O and future bypasses pass CI.
- Recommendation: move folder-ready decision to service/background result; add
  `is_dir`, `is_symlink`, `canonicalize`, `try_exists`, `read_dir`, `symlink_metadata` to guard
  with tests.

**M4. VISTORA detached task lifecycle/stale-state/error propagation gaps.**
- File: inventory in Stage 0 audit; key sites `app_downloads.rs:122,415,524`,
  `app_downloads/actions.rs:341,399,405`, `app_downloads/share.rs:125,128-163`,
  `app_loading/feeds.rs:13-58,161-212,214-247`, `app_player/commands.rs:493-517`,
  `app_player/commands/audio_effects.rs:252-291`, `app_profiles/storage.rs:275-315`,
  `app_remux.rs:263-266`, `app_remux/stream.rs:50-59`, `player_shell/state.rs:128-137`,
  `app_downloads/poll.rs:22-46`.
- Problem: missing profile/generation guards, silent closed-view errors, no cancel on view
  drop for downloads/`pending_titles`, late pickers affect new session, storage import not
  awaited on quit, cleanup on UI thread, poll handle not cleared; doc missing many detaches.
- Impact: stale UI overwrites, leaked tasks, UI stalls, incomplete import on quit.
- Recommendation: unified tracked-task/controller pattern with cancel token + stale guard;
  shutdown contract; log closed-view failures; update architecture doc.

**M5. VISTORA PIN strength/throttling/recovery weaknesses.**
- File: `services/profile/profile_service/pin.rs:7-10,22-24,79-124,105-131,175-193,203-210,229-239`,
  `app_profiles/pin_panel.rs:99-152`, `state/profiles_state/pin.rs:39-48`,
  `app_render/overlays.rs:266-282`, `pages/settings/pin.rs:119-125`.
- Problem: minimum 4 chars; Argon2id default 19 MiB/t=2/p=1 allows offline brute force for
  4-digit PIN against stolen `profile.json`; PHC accepts m up to 262144 KiB, t=20, p=16
  (resource exhaustion); throttle in-memory only and resets on restart; pin panel changes not
  throttled; corrupt `pin_phc` recovery only manual file edit and no profile switch on gate;
  no zeroization.
- Impact: stolen hash brute force or KDF DoS; restart resets throttle; locked-out users.
- Recommendation (Stage 3f proposals): raise min length/parameters or document threat model,
  tighten accepted PHC bounds, persist/tunable throttle, zeroize buffers, explicit recovery
  path; preserve existing positive Argon2id/salt/owner-only/redaction properties.

**M6. VISTORA rendering performance hot spots.**
- File: `app.rs:313-402`, `app_handlers.rs:11-135`, `app_player/polling.rs:18-20,72-84,98,125,159,277`,
  `player_backend.rs:762-777`, `player_backend/webview.rs:378-410`,
  `app_render/page_shell.rs:155,188`, `app_events/player.rs:233-247`,
  `app_downloads.rs:20`, `app_downloads/poll.rs:34-45,86-92,189-194,267-269`,
  `pages/downloads/cards.rs:52,443-460`, `state/home_state.rs:58-76`,
  `state/collections_state.rs:130-150`, `app_render/page_views.rs:376-398`,
  `pages/player.rs:97-99,142-159,281-317,417-438`, `state/player_ui_state/menu.rs:655-676`,
  `app.rs:115-144`.
- Problem: single root rerender rebuilds all handlers; player poll notifies unconditionally
  (100/200/700 ms, 2-3 `update`s/tick) and allocates channel/script/menu JSON per poll;
  downloads poll triggers 5 Hz full-shell rerender even on other pages; per-render clones of
  memoized derivations/members/summaries; `ShortcutHints` rebuilt per render; pointer move
  notifies each move; render-time state mutation/fullscreen sync.
- Impact: unnecessary CPU/allocations/full rerenders during playback, downloads, hover.
- Recommendation: measure baseline first (Stage 3d), then notify only on actual change, cache
  handlers/hints/menu derivations, isolate download progress, borrow memo values, throttle
  pointer updates, move render-time mutation out of `Render`.

**M7. VISTORA oversized files and inline test monoliths.**
- File: `pages/player.rs:1-5173` (production 1-481; tests 482-5173, 56 tests, 91% tests);
  `services/downloads_service.rs` 2334 (prod 1154), `services/playback/player_preferences.rs`
  1718 (prod 1062), `player_keymap.rs` 1506 (prod 1049), `native/observed.rs` 1254 (prod 658),
  `services/playback/bookmarks.rs` 1233 (prod 673), `pages/downloads.rs` 1211 (prod 931),
  `services/playback/capture.rs` 1209 (prod 786), `native/ffi.rs` 1085 production.
- Problem: oversized files reduce maintainability; size-budget passes only because it strips
  test code.
- Recommendation: Stage 3a move player tests; 3e split inline tests and split downloads service
  by model/paths/storage/input/backend adapters; consider splitting preferences/keymap.

**M8. VISTORA GPUI entity ownership / state management.**
- File: `app.rs:63-102` (38-field `VistoraView`), `player_shell/mod.rs:64-146`,
  `state/profiles_state.rs:112-127`, `state/downloads_state.rs:4-6,156`,
  `state/settings_form_state.rs`, `state/player_shortcuts.rs:11`, `app.rs:78-80,306-310`,
  `pages/player.rs:320-331`, `app_render/page_shell.rs`.
- Problem: state modules import GPUI types; task handles split between stored and detached;
  `Drop` only shuts down system integration; input entities in both controllers and
  `_subscriptions`; shared `Rc<Cell>` mutated in layout/render.
- Impact: stale handles/subscriptions risk, unclear cancellation ownership, complex teardown.
- Recommendation: extract GPUI-free domain state/controllers, keep GPUI handles in view/child
  entities, explicit shutdown, consider child page entities; separate crate only with
  demonstrated benefit/approval.

**M9. Temporary torrent/remux directories created non-exclusively under shared `/tmp`.**
- File: `src/embedded/session/dir.rs:12-19`, `src/embedded/session/start/setup.rs:158-163`,
  `src/run/temp.rs:23-33`.
- Problem: `create_dir_all` accepts pre-existing parent/leaf, parent `/tmp/playr-torrent` shared,
  `set_permissions(0o700)` failure ignored; compare exclusive hardening in
  `src/player/capture/path.rs` and `src/tools/tempfiles.rs`.
- Impact: multi-user temp exposure/tampering/planted symlink.
- Recommendation: validate/create parent with exclusive ownership/mode, create leaf with
  `DirBuilder::create`, verify owner/mode, fail closed if cannot enforce.

**M10. `EmbeddedSession::drop` removes dir before stopping torrent/runtime.**
- File: `src/embedded/session.rs:309-318,322-331`.
- Problem: `finish_cleanup` cancels token, immediately `remove_dir_all`, then shuts down
  runtime without waiting `stop_torrent_session`; `close()` waits.
- Impact: cleanup race/residual files when dropped without `close()`.
- Recommendation: use same stop -> delete -> shutdown order in drop path.

**M11. Cancellation/timeout kills direct child only, not grandchildren.**
- File: `src/subprocess.rs:297-302`, `src/download/link.rs:281-285,311-315`,
  `src/ytdlp/output.rs:79-103`.
- Problem: `Child::kill()` targets yt-dlp only; child ffmpeg merge can survive and hold pipes;
  detached reader threads and unbounded joins on failure.
- Impact: orphan processes/open temp files, stalled joins after cancel/timeout.
- Recommendation: process-group spawn + group kill on Unix, capped reader-join time.

**M12. yt-dlp reported output path not constrained to destination.**
- File: `src/download/link.rs:419-451`, `src/ytdlp/commands.rs:230-241`.
- Problem: accepts any existing reported path (absolute/relative-joined), no containment or
  symlink check.
- Impact: compromised/misbehaving yt-dlp or stray stdout can record/hand off arbitrary file.
- Recommendation: canonicalize parent/file, require regular file inside canonical output dir,
  reject symlinks and unexpected extension.

**M13. Public discovery accepts loopback/private tracker URLs from untrusted magnets.**
- File: `src/torrent/trackers.rs:31-69,284-300`, `src/torrent.rs:31-41`,
  `src/run/moderation.rs` magnet parsing.
- Problem: `normalize_tracker_url` syntax-only; public mode feeds magnet/knaben trackers into
  session; `magnet_from_hash` inserts unvalidated hash strings.
- Impact: local network/SSRF probing via malicious magnet/catalog entry.
- Recommendation: reject loopback/private/link-local tracker hosts in Public mode (allow only
  Local mode), validate infohash characters in `magnet_from_hash`.

**M14. State lock reentrancy count-based, not thread-owned.**
- File: `src/state_lock.rs:99-104`.
- Problem: any second thread in same process receives guard while first holds OS lock.
- Impact: concurrent writes from multiple frontend threads despite exclusive intent.
- Recommendation: track owner thread ID, allow recursion only on owning thread; add two-thread
  exclusion test.

### Low

**L1. Range capability token appears in player argv/process table.**
- File: `src/embedded/range/auth.rs:35-43`, `src/embedded/session/start/setup.rs:344-354`,
  `src/embedded/session.rs:117-127`.
- Impact: another local user can read token from `/proc/<pid>/cmdline` and fetch stream.
- Recommendation: pass URL by protected file/stdin where possible or document same-host trust.

**L2. Watch history written world-readable by default.**
- File: `src/history/persistence.rs:168-191`.
- Problem: `FileMode::User`/`create_dir_all` leaves `history.json` umask permissions (typically
  0644) and dirs 0755; backup uses `OwnerOnly`.
- Impact: local users may read watch history on permissive home layouts.
- Recommendation: `OwnerOnly` file + 0700 state/profile dirs.

**L3. Protected-path canonicalization falls back to raw path.**
- File: `src/download/delete.rs:179-191`.
- Problem: `canonicalize(path).unwrap_or_else(|_| path.clone())` may fail to match protected
  path and allow deletion.
- Recommendation: canonicalize strictly or fail closed on resolution error.

**L4. SSRF verdict URL guard is lexical only.**
- File: `src/moderation_provider/ssrf.rs:27-160`, `src/moderation_provider.rs:120-155`.
- Problem: hostnames not resolved; `http://attacker.example` resolving private passes.
- Recommendation: resolve/pin public IPs or require/documented backend egress filtering.

**L5. Relative `XDG_DATA_HOME` accepted for provisioned tools.**
- File: `src/tools/paths.rs:11-34` (contrast `src/history/paths.rs:73-86`).
- Impact: relative XDG can resolve `./playr/tools/...` under untrusted cwd and execute planted
  binary.
- Recommendation: ignore relative XDG paths / fall back to home.

**L6. Share API accepts unvalidated tracker strings.**
- File: `src/download/share/plan.rs:437-449`.
- Problem: `normalize_trackers` only trims/dedupes; arbitrary schemes/userinfo bencoded.
- Recommendation: reuse `normalize_tracker_url` and reject invalid entries.

**L7. Share worker spawn error reports wrong variant/path.**
- File: `src/download/share/handle.rs:341-347`.
- Problem: spawn failure returns `ShareError::Inspect { path: output_folder }`.
- Recommendation: use `Engine`/dedicated spawn variant.

**L8. Backup import reads source without size cap and loose array shape validation.**
- File: `src/backup.rs:449-450,584-643`.
- Impact: oversized/malformed backup large allocation + loose structure import.
- Recommendation: cap source size, validate versioned entry shapes strictly.

**L9. `--allow-adult` help text vs enforced two-key gate mismatch (Stage 2a target).**
- File: `src/cli.rs:120-126`, `src/moderation.rs:233-241`, `src/embedded/pick.rs:31-45`.
- Problem: help says flag disables filter; `effective_allow_adult` also requires
  `PLAYR_MODERATION_ADMIN=1`; torrent file selection uses only `admin_override()` and ignores
  `--allow-adult`.
- Recommendation: Stage 2a correct help text to describe actual enforced rule (no behavior
  change); record `pick.rs` inconsistency separately for approval.

**L10. `is_local_host` recognizes only subset of loopback forms.**
- File: `src/media.rs:185-230`.
- Impact: addresses like `127.0.0.2` or IPv4-mapped IPv6 sent through yt-dlp instead of direct.
- Recommendation: cover 127.0.0.0/8 + mapped loopback or reuse SSRF helpers.

**L11. Duplicate bencode keys silently accepted.**
- File: `src/download/share/validation.rs:62-138,445-499`.
- Impact: playr validator and librqbit may pick different first/last duplicate values
  (`length`, `files.path`), weakening validation.
- Recommendation: reject duplicate dictionary keys during validation.

**L12. VISTORA additional synchronous cleanup on UI thread.**
- File: `app_playback/embedded_html.rs:506-520`, `app_player/subtitle_search.rs:320-366`,
  `player_shell/state.rs:128-137`, `app_remux/stream.rs:50-59`.
- Recommendation: move subtitle materialization/cleanup and remux cleanup to background.

**L13. VISTORA per-render WebView update call.**
- File: `app.rs:140-142`, `player_backend/webview.rs:401-410`.
- Recommendation: cache visibility or call only on lifecycle transitions.

**L14. VISTORA downloads load swallows corrupt JSON as empty list; poll task not cleared.**
- File: `services/downloads_service/storage.rs:294-302`, `app_downloads/poll.rs:22-46`.
- Recommendation: surface load failure status; clear poll handle on loop exit.

### Dead code / unused dependencies / size

- `Engine::X1337` and `Error::NoMagnetOnPage` only test-constructed
  (`src/error.rs:18-40,185-195`) — public API (`pub mod error`, `non_exhaustive`); **kept** in
  Stage 2a for public API compatibility.
- `ShareWorkerParams.vpn_iface`/`vpn_policy` unread (`src/download/share/worker.rs:21-22`) tied to H2 —
  **removed** in Stage 2a (startup-only copy; initial `ensure_vpn` check preserved).
- `src/moderation_provider/frames.rs` only `#[cfg(test)]` (`src/moderation_provider.rs:249-251`) —
  **kept** in Stage 2a (used by tests).
- `src/download.rs:4-9` `#[expect(dead_code, unused_imports)]` can mask dead code — inspected in
  Stage 2a; removing it exposed only frontend-API `playr::backend::download` surface warnings in
  non-frontend test builds; **kept**.
- `cargo machete`: no unused dependencies (confirmed Stage 2a: `cargo machete crates/playr`).
  `cargo deny`: advisories/bans/licenses/sources OK (one documented dated advisory ignore,
  `RUSTSEC-2026-0293` for ringbuf; `fb68491` removed the `RUSTSEC-2026-0724` zbus
  exception).
- No direct unused dependency found; `sha1_smol` used via frontend-api/tests.
- Oversized core files: `src/download/torrent.rs` 729, `src/download/share/validation.rs` 701,
  `src/backup.rs` 647, `src/download/share/handle.rs` 609, `src/torrent/trackers.rs` 591,
  `src/media_limit.rs` 573, `src/download/share/plan.rs` 544, `src/error.rs` 527,
  `src/download/delete.rs` 521. Long functions noted: `run/playback.rs::play_inner` (~110),
  `run.rs::run` (~85), `download/link.rs::run_attempt` (~90),
  `subprocess/runner.rs::collect_output` (~100), `download/torrent.rs::run_torrent_monitor` (~75).
- Duplication candidates: `delta_bps`, `RateTracker`/`ShareRateTracker`, `VerdictCache`,
  size parsers, temp naming schemes, share stub/real blocks, archive fallback loops,
  `continue_next`/`continue_latest`.
- No binary-size budget exists; `size-budget.toml` is production source-size ratchet only.

## Stage 0 CI results (Linux host, 2026-12-28)

Environment: Linux, rustc/cargo 1.100.1, Python 3.14.10, ffmpeg/ffprobe n9.1, VLC 3.0.24,
mpv 0.42.0, xvfb present, `DISPLAY=:0`, `WAYLAND_DISPLAY=wayland-1`, cargo-deny 0.22.3,
cargo-machete 0.10.1. **`lua5.4` missing**.

| Command | Result |
| --- | --- |
| `git status` / branch | **PASS**: branch `chore/maintainability-pass` exists, tracks origin; start clean except untracked `temp/` and user-requested `AGENTS.md` edit |
| `cargo fmt --all -- --check` | **PASS** |
| `cargo clippy --all-targets --locked -- -D warnings` | **PASS** |
| `cargo clippy --no-default-features --lib --locked -- -D warnings` | **PASS** |
| `cargo clippy --all-targets --locked --features frontend-api -- -D warnings` | **PASS** |
| `cargo clippy --no-default-features --features frontend-api --all-targets --locked -- -D warnings` | **PASS** |
| `cargo tree --locked --workspace --exclude playr-vistora --edges all` leak grep | **PASS**: no GUI crates |
| `cargo test --no-default-features --locked --lib` | **PASS**: 620 passed |
| `cargo test --locked --features frontend-api --lib` | **PASS**: 661 passed |
| `cargo test --no-default-features --features frontend-api --locked --lib` | **PASS**: 620 passed |
| `INSTA_UPDATE=no cargo test --locked` | **PASS**: 661 lib + 0 bin + 110 CLI + 7 doc tests |
| `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked` | **PASS** |
| `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked --features frontend-api` | **PASS** |
| `cargo build --release --locked` | **PASS** |
| `python3 scripts/check_architecture.py` | **PASS**: 736 files, 0 violations |
| `python3 scripts/test_check_architecture.py` | **PASS**: 40 tests |
| `python3 scripts/size-budget.py` | **PASS**: 0 file, 3 function entries; 836 files, 5974 functions |
| `python3 scripts/test_size_budget.py` | **PASS**: 27 tests |
| `python3 scripts/test_packaging.py` | **PASS**: 56 tests |
| `python3 scripts/generate_third_party_notices.py --check` | **PASS** |
| `python3 scripts/test_playback_tools.py` | **PASS**: 16 tests |
| `python3 scripts/test_installers.py` | **PASS**: 19 tests |
| `sh -n scripts/install.sh` / `sh -n packaging/vlc/install.sh` | **PASS** |
| `cargo deny check` | **PASS** (advisories/bans/licenses/sources ok; warning: ignored RUSTSEC-2026-0724 not encountered) |
| `cargo machete` | **PASS**: no unused dependencies |
| VISTORA clippy default / `vistora-tests` / `native-player` / `native-player,vistora-tests` | **PASS** (all 4) |
| VISTORA docs default / `native-player` | **PASS** |
| VISTORA lib tests default / `vistora-tests` / `native-player` / `native-player,vistora-tests` under `xvfb-run -a` | **PASS**: 1627 / 1848 / 1756 / 1978 passed, 1 ignored each |
| `xvfb-run -a ... --test vistora_ui` | **PASS**: 1 passed (136.62 s) |
| `xvfb-run -a ... --test vistora_redesign_ui` | **PASS**: 1 passed (471.81 s) |
| `xvfb-run -a ... --test vistora_player_fallback` | **PASS**: 1 passed (24.78 s) |
| `xvfb-run -a ... --test vistora_embedded_open` | **PASS**: 1 passed (19.66 s) |
| `xvfb-run -a ... --features native-player,vistora-tests --test vistora_embedded_open` | **PASS**: 1 passed (18.45 s) |
| `lua5.4 packaging/vlc/test_json.lua` / `test_extension.lua` | **BLOCKED**: `lua5.4` not installed |

Skipped/untested: macOS and Windows CI jobs (platform limit; left UNTESTED); live GUI
screenshots not yet taken (will capture in later visible stages); network-dependent tests not
run separately beyond normal suite.

## VISTORA e2e suite merge (2026-12-29)

Approved test-only follow-up: merged `vistora_ui` and `vistora_redesign_ui` into one
feature-organized `vistora_e2e` target with 97 isolated flows. Each flow holds a serialized
fixture mutex, uses fresh temp state/library/download/TVMaze roots and environment snapshots,
restores env on normal return and panic, and resets TMDB caches/counters. Production behavior,
dependencies, and `vendor/` were unchanged. Evidence:
`docs/maintainability/evidence/vistora-e2e/verification.md`.

Commits (no push): `3840174` consolidated the suites by feature; `1d69f0e` split flows into
isolated tests with fresh fixtures; final integration commit updates CI/docs/evidence and keeps
size-budget checks green (split `player/player_fullscreen/chrome.rs`, reduced fixture helper
arguments). Baseline three-run results on old suites: `vistora_ui` 126.07 / 130.23 / 128.20 s;
`vistora_redesign_ui` 467.69 / 475.55 / 481.13 s, all pass with no flakes.

## Implementation plan and expected commits

Substages follow the plan's fixed order; each is a separate verified commit:

- **Stage 1** (`refactor: split workspace into crates/playr and crates/vistora` plus script/doc
  updates in same logical commits): move core to `crates/playr/`, rename desktop crate/folder to
  `crates/vistora` (`vistora` lib), make root workspace-only, update paths in CI/release/scripts/
  packaging/docs/guard/size-budget/tests, preserve binary `vistora`, app identity, `PLAYR_*`
  env vars and state paths. Minimal `playr::backend` re-exports only if required, no logic.
  Verify workspace build, `cargo build -p playr`, `cargo tree` GUI isolation, `cargo install`
  from path/Git if documented, CI checks, release/packaging scripts. Expected evidence dir
  `docs/maintainability/evidence/stage1/`.
- **Stage 2a**: fix `--allow-adult` help text only; remove dead code/unused deps found (each
  explained); commit per logical unit. Evidence `evidence/stage2a/`.
- **Stage 2b**: reviewed split into `2b-1` (path/temp/deletion/backup/loopback/network
  boundaries) and `2b-2` (downloads/torrent/VPN/error cleanup) to keep behavior-preserving
  units verifiable; no message/exit-code changes; security fixes require approval and stay
  recorded unless already safe behavior-preserving cleanup. Evidence `evidence/stage2b/`.
- **Stage 2c**: reduce duplication, module structure, test gaps, docs; CLI evidence
  `evidence/stage2c/`.
- **Stage 3a**: move `pages/player.rs` inline tests (56 tests, lines 482-5173) into
  feature-gated test module tree unchanged. CLI/headless test evidence + screenshots where
  visible.
- **Stage 3b** (split `3b-1` downloads extraction, `3b-2` remaining `VistoraView` complexity):
  controller/service split, DTO boundary, background work; no UI redesign. Measure/capture
  visible downloads page before/after.
- **Stage 3c**: `.detach()` task lifecycle/cancellation/error propagation/shutdown; update
  architecture doc detached-task inventory.
- **Stage 3d**: rendering performance measurement before/after (baseline script/counters,
  evidence numbers), then fixes.
- **Stage 3e**: dead code, oversized file/test splits, guard tightening/module boundaries.
- **Stage 3f**: PIN security audit proposals only (no behavior changes without approval).
- **Stage 3.5**: plan first, check `visto` availability across published channels; only rename
  if free and alias/data migration tests pass; otherwise keep `playr` and record.
- **Stage 4**: verification checklist + benchmark scripts for Linux/macOS/Windows; run Linux
  feasible checks and record runtime environment; mark others UNTESTED/BLOCKED honestly.
- **Stage 5**: README/installation/first-run review with verified methods only; propose
  behavior/error changes for approval rather than implementing.

Platform matrix for Stage 4 starts all UNTESTED; Linux results recorded from real runs only.

## Optional torrent use without a VPN (approved 2026-12-30; implemented)

Approved optional no-VPN torrent feature implemented on 2026-12-30 on branch
`chore/maintainability-pass` (not pushed). Torrents require a VPN detected by the active-route
gate by default. Direct manual torrent starts without a VPN require CLI `--allow-no-vpn` or
the per-profile VISTORA setting **Allow torrents without VPN**. Automatic starts always
require a VPN even when the opt-in is on. No new dependencies or `vendor/` edits.

### Behavior

- Core resolution: `VpnPolicy::AllowAbsent` was renamed to `AllowNoVpn`.
  `VpnProtection::{Protected { interface }, Unprotected}` and `resolve_vpn_protection`
  provide one resolver. `VpnWatch` and handles expose `vpn_protection()`. The default stays
  blocked. A VPN detected at start yields `Protected` and rechecks every 2 seconds; loss
  stops the session. A missing VPN with `AllowNoVpn` resolves `Unprotected` for a manual
  start, including when the route probe fails. `Required` fails closed. A session that
  starts `Unprotected` stays unprotected and does not recheck or upgrade.
- CLI: `--allow-no-vpn` allows direct manual starts without a VPN and prints
  `playr: warning: --allow-no-vpn allows torrent traffic without a VPN detected. Other people in the torrent can see your IP address.`
  to stderr. Help text is updated. `--next` and `--continue` force `Required` and ignore
  the flag with a warning. Doctor and error copy say `VPN detected` or `VPN not detected`,
  never `protected`. The help snapshot is updated.
- VISTORA policy: `UserSettings.allow_torrents_without_vpn` defaults to false and persists
  per profile. `settings_service::torrent_vpn_policy(allow, TorrentStartIntent::{Manual,Automatic})`
  always returns `Required` for `Automatic` and returns `AllowNoVpn` for `Manual` only when
  the setting is on. The test-only `share_vpn_policy` bypass is removed. Playback, download,
  share, and seed paths use this helper. Next episode, up-next, and autoplay require a VPN,
  and so do auto-resume on load, auto-seeding on load, policy change, completion,
  seed-after-complete, and seeding from an `Unprotected` download. Manual retry, resume,
  submit, share, and prompt actions accept no-VPN starts only with opt-in. Turning the
  setting off with `set_allow_torrents_without_vpn(false)` immediately stops unprotected
  downloads, seeds, shares, and served playback, keeps downloaded files, and leaves
  `Protected` sessions running. Pending starts and outcomes are rechecked.
- VISTORA UI: Settings → Network row **Allow torrents without VPN** shows Off or On. An Off
  click opens a real `AlertDialog` titled `Allow torrents without VPN?` with the
  IP-exposure body recorded in `docs/REFERENCE.md`, `Cancel` and `Allow without VPN`
  actions, Escape close, and focus restore. An On click toggles the setting off immediately
  without confirmation and persists it. The header shows the `header-no-vpn` badge when the
  setting is on and diagnostics report no VPN or active no-VPN work runs. Download and share
  cards and player and mini-player chrome show `No VPN` badges. All VPN UI copy says
  `VPN detected` or `VPN not detected`, with no protected wording. Help docs state the
  split-tunnel fixed-probe and DNS leak limits.
- Header layout: the top bar accounts for the `No VPN` badge width and gap, compacts the
  search and navigation gap when squeezed, and aligns overlay metrics. A 1280 wide
  regression test checks that all five navigation links are clickable and the search overlay
  is aligned. The e2e suite runs at 1280.
- E2E: fixtures and assertions prove manual share opt-in works, and auto-seeding and
  persisted auto-seeding do not auto-start without a VPN even when the profile opt-in is
  true.

### Commits (local branch, not pushed)

- `c0aba8b` `feat(playr): resolve per-session VPN protection`
- `5bfd9e4` `feat(playr): warn on unprotected CLI torrents`
- `d254656` `feat(vistora): enforce per-profile no-VPN torrent policy`
- `e41793f` `feat(vistora): add no-VPN setting dialog and indicator`
- `7c176eb` `docs: add no-VPN setting dialog and indicator screenshots`
- `9b6f9f2` `test(vistora): require VPN for automatic restore seeding in e2e`
- `149652e` `fix(vistora): keep header navigation usable with No VPN badge`
- `ee54d5f` `docs: document optional no-VPN torrents and gate limits`

### Files and areas

- Playr core: `crates/playr/src/embedded/vpn.rs`, `embedded/session/*`, `download/torrent.rs`,
  `download/share/*`, `run/serve/magnet.rs`, `backend.rs`, `error.rs`, `cli.rs`, `run.rs`,
  and `run/doctor.rs`.
- VISTORA: `services/profile/settings_service/*`, `services/downloads_service/*`,
  `services/playback/*`, `app_downloads/*`, `app_playback/*`, `app_events/no_vpn.rs`,
  `app_player/episodes.rs`, `components/no_vpn.rs`, `components/topbar.rs`,
  `pages/settings*`, `pages/downloads*`, `pages/player*`, and `tests/vistora_e2e/*`.
- Docs and screenshots: `README.md`, `docs/REFERENCE.md`, `docs/vistora-architecture.md`,
  `CHANGELOG.md`, and `docs/screenshots/vistora-no-vpn-{setting,dialog,indicator}.png`.

### Tests and evidence

- Playr tests cover playback, download, seed, and share paths; default blocked; manual
  opt-in; probe failure; VPN loss; and unprotected sessions staying unprotected.
- VISTORA tests cover default, opt-in, opt-out, VPN loss, profile isolation, and manual
  versus automatic starts; UI dialog copy, accessibility, indicators, and opt-out; e2e
  manual share opt-in and VPN-gated automatic restore seeding; and header layout at 1280.
- Full matrix, commit evidence, screenshot hashes, and the feasibility note are under
  Verification and open failures.

### Limitations and feasibility

- Turning the setting off stops new and active unprotected work, but VISTORA cannot cancel
  an already-running external player process. Later manual and automatic starts require a
  VPN.
- The active-route gate uses fixed probes in the main route table. A split-tunnel VPN with
  a physical default route fails detection. The probes do not verify every destination or
  policy-routing rule. DNS lookup and resolver traffic is not checked and can leak to a
  physical DNS or ISP resolver.
- Read-only socket and DNS binding assessment, not implemented: locked `librqbit` 9.0.1
  exposes `SessionOptions::bind_device_name` with no new dependency or `vendor/` edit to
  bind torrent sockets. It covers TCP and uTP listen and outbound sockets, HTTP and HTTPS
  trackers, UDP trackers, DHT, LSD, and UPnP discovery. Linux uses `SO_BINDTODEVICE`.
  hyper-util documents root or `CAP_NET_RAW` as the requirement, although an unprivileged
  run worked on the tested host. Windows is unsupported. The UPnP SOAP HTTP client remains
  unbound. DNS cannot be bound in-process with the current `librqbit` API and direct
  dependencies because tracker and DHT hostnames use system `getaddrinfo` or
  `tokio::net::lookup_host`. Only OS-level namespaces, firewall rules, or a system resolver
  can constrain DNS, or patching `librqbit` and adding and implementing a DNS client.
  `crates/playr/src/lib.rs` denies `unsafe` except narrow expects. No implementation,
  dependency, or `vendor/` change was made.

## Verification and open failures (code HEAD `aec86d8`)

### Dependency advisory update (fixed by `fb68491`)

Commit `fb68491` (`fix(deps): update zbus and zvariant for advisories`) changed the direct
Linux pin at `crates/vistora/Cargo.toml:73` from `zbus = "=5.19.1"` to `zbus = "=5.19.2"`.
Targeted `Cargo.lock` updates moved `zbus` 5.19.1 to 5.19.2 and 6.9.0 to 6.10.0,
`zbus_macros` 5.19.1 to 5.19.2 and 6.9.0 to 6.10.0, `zvariant` 5.15.1 to 5.15.2,
`zvariant_utils` 4.2.0 to 4.2.1, `zbus_utils` 6.2.0 to 6.2.1, and `zruntime` 0.2.5 to
0.3.0. `zvariant_derive` stays at 5.15.1 because 5.15.2 is not published; the advisory
applies to `zvariant`. The commit removes the `RUSTSEC-2026-0724` ignore from `deny.toml`
because no affected `zbus` remains, and it retains the `RUSTSEC-2026-0293` ringbuf
exception. `docs/dependencies.md`, `CHANGELOG.md`, and `THIRD_PARTY_NOTICES.md` are
updated; `vendor/` is untouched. `cargo deny check` passes advisories, bans, licenses, and
sources with no warning.

### Lifecycle persistence fix (fixed by `9d69f14`)

Commit `f604344` (`test(vistora): cover quit and profile switch during downloads`) added
four lifecycle tests and test-only reopen harness support. Commit `9d69f14`
(`fix(vistora): persist downloads after shutdown updates`) fixed the stale-snapshot
overwrite. All four tests now pass unchanged, and the test files are byte-identical to
`f604344`:

- `quit_during_completion_persists_completed_download_across_reload`
- `profile_switch_during_completion_persists_completed_download_for_old_profile_across_reload`
- `quit_during_cancellation_persists_no_entry_across_reload`
- `profile_switch_during_cancellation_persists_no_entry_for_old_profile_across_reload`

Quit and profile switch now await runtime shutdown off the UI thread. The foreground path
captures the live download entries and profile context only after shutdown, completion, and
cancellation updates apply. The snapshot then flushes off the UI thread under the correct
profile. Profile switch keeps its flush timeout and its abort-on-flush-failure messages.
`on_app_quit` no longer schedules a pre-shutdown snapshot. It awaits shutdown and flushes
pending queue writes in the background. No work blocks the UI thread, and quit does not
hang.

This stale-snapshot overwrite did not exist before the H5/H6 commits. Before H6
(`2c58937`), quit did not flush a captured download snapshot. H6 and H5 introduced
shutdown-time snapshot flushing that captured entries before shutdown.

### N1 setup VPN recheck fix (fixed by `1f31d78`)

Commit `1f31d78` (`fix(playr): recheck VPN during torrent download setup`) closes the
setup window before the post-setup VPN monitor starts. `download/torrent.rs` passes
`&params.vpn` into `DownloadSetupOptions`. `embedded/session/start/download.rs` checks
`VpnWatch::recheck()` at setup start, after the metadata probe, before and after torrent
add, immediately after the existing `cfg(test)` download test hook, and before returning.
Rate-limited `VpnWatch::recheck_due` ticks run during probe, add, and
`wait_until_initialized` metadata awaits. `embedded/session/start/helpers.rs` tick
callbacks return `Result<()>` and propagate errors. `embedded/session/start/probe.rs`
adds `probe_torrent_with_cancel_and_tick`, and playback probe behavior is unchanged.

On VPN loss, setup returns the VPN error. The existing `run_worker` setup failure path
stops the session and runtime, removes the session directory, and marks the download
`Failed` with the VPN error. The monitor never starts. Existing partial-output preservation
on setup failure remains, and the regression test asserts no completed output exists. The
post-setup monitor keeps its 2 s recheck cadence. Manual no-VPN `Unprotected` sessions keep
the no-probe behavior: `recheck()` returns `Ok` and `recheck_due` returns `None`.

Regression test:
`download::tests::torrent_tests::vpn_loss_during_download_setup_fails_before_monitor` in
`crates/playr/src/download/tests.rs`. The test covers `VpnPolicy::Required` and
`VpnPolicy::AllowNoVpn`; both start `Protected` with a connected `TestVpnGate`. It uses
the existing `download_test_hook` after torrent add and a slow loopback download. It
disconnects the gate, releases the hook, and asserts the final state is `Failed` with
`VPN not detected`. Snapshots never include `Downloading`, `Seeding`, or `Completed`, no
session directories remain, and no completed output file exists.

Before the fix the test failed with
`panicked at crates/playr/src/download/tests.rs:1745:13: VPN loss during setup must fail before monitor states: [Resolving, Downloading, ... Failed ...]`
and `0 passed; 1 failed` after 3.11 s. After the fix it passed (`1 passed; 0 failed`) in
about 3.16 s. Existing
`stop_and_cancel_during_initialize_have_distinct_partial_cleanup` and allow-no-VPN tests
pass, including `allow_no_vpn_without_vpn_download_starts_unprotected_and_completes`.

### VISTORA UI fixes and verification (code HEAD `aec86d8`, 2026-12-31)

Commit `aec86d8` (`fix(vistora): repair header warnings and player overlays`) is on
`chore/maintainability-pass`. The branch is 12 commits ahead of origin and not pushed. The
working tree is clean except untracked `temp/`.

- Header: the wordmark had a fixed 5.9rem width while the Fraunces content rendered wider,
  so the orange accent bar and the right edge of the final A were clipped. The wordmark now
  auto-sizes. The header layout measures real glyph and link widths through the window text
  system, gives the nav a flexible slot with progressive compaction, and uses the explicit
  viewport width. Tests cover 1280, 1440, and 1904 px widths, with and without the No VPN
  badge, at 130% and 150% text scale, and link clickability. Pre-fix failures measured logo
  width 94.5px against a 91px row, nav overflow of 102.5px at 1280px with 150% text scale
  and the badge, and worse overflow at 820px.
- Warning and status: the temporary error panel was an unbounded full-width empty state.
  The status toast was an unconstrained nowrap pill that measured 2478px against a 390px
  viewport. The warning is now a contained card of at most 34rem with wrapped copy, Try
  Again, and a PLAY WITHOUT VPN action only for typed
  `PlayerErrorAction::PlayWithoutVpn`. The typed action also removes copy-prefix coupling.
  The toast is limited to 44rem and wraps up to 3 lines at narrow widths. The no-VPN action
  opens an AlertDialog that explains IP exposure and policy. Cancel leaves the per-profile
  `allow_torrents_without_vpn` setting off. Confirm enables the existing per-profile path,
  shows the No VPN indicator, and retries manually. Automatic starts still require a VPN,
  and VPN-loss stop behavior is unchanged.
- Player overlays: GPUI Fast paints native video surfaces over the base GPUI tree. The
  profile menu, GPUI player menus and backdrop, goto dialog, feedback banner, seek preview,
  and error, buffering, and not-embeddable panels were plain base children and could render
  under video. They now use deferred overlay layers with priorities. The profile avatar
  tooltip is suppressed on the Player page and while the menu is open. The menu max-height
  clamp no longer forces 120px when less space is available. Compact and desktop tests
  cover video clip and control bounds. Pre-fix base-layer probes returned `Some(true)` where
  a deferred layer requires `Some(false)`. The profile menu was invisible on the Player page
  in a real Xvfb window before the fix and visible after.
- Size-budget cleanup in `aec86d8` grouped parameters. `HeaderChromeInputs` carries the
  window, `AllowNoVpnDialogCopy` carries dialog copy, `AvatarMenuState` carries menu state,
  and the nav uses a derived id.
- Real-window evidence is not committed: `/tmp/opencode/header-real/header-final.png`,
  `/tmp/opencode/repro/header-1440.png` before the fix,
  `/tmp/opencode/repro/96-player-profile.png`,
  `/tmp/opencode/repro/96-opt.png`, and
  `/tmp/opencode/repro/97-player-subtitle5.png`. Logs are
  `/tmp/opencode/header-evidence.txt`, `/tmp/opencode/warning-evidence.txt`,
  `/tmp/opencode/player-overlay-evidence.txt`,
  `/tmp/opencode/ui-fixes-matrix/summary.md`, and
  `/tmp/opencode/ui-fixes-final-matrix/summary.md`.
- Verification: the full matrix first run on the pre-cleanup working tree passed 33 of 34
  gates. The `size-budget.py` gate failed with 4 argument-count violations, fixed in the
  cleanup inside `aec86d8`. The final VISTORA pass on the committed tree passed all 16
  commands. Full matrix results: fmt clean; all 8 clippy variants pass with `-D warnings`
  for `playr` all, no-default, frontend-api, and no-default+frontend-api, and for `vistora`
  default, `vistora-tests`, `native-player`, and `native-player+vistora-tests`; `playr`
  tests 708 lib, 117 CLI, and 7 doc; `playr` lib variants 650, 708, and 650; `vistora` docs
  pass with `RUSTDOCFLAGS=-D warnings` in default and `native-player`; `cargo deny check`
  passes advisories, bans, licenses, and sources; notices check passes; dependency
  isolation leaks 0 crates across 2245 tree lines; architecture guard 761 files and 0
  violations plus 40 self-tests; size budget 866 files and 6278 functions with 0 violations,
  baseline 0 files and 3 functions, plus 27 self-tests; `git diff --check` clean; and
  `cargo build -p vistora --locked` passes. Final VISTORA pass on `aec86d8`: fmt; size
  budget 866 files and 6278 functions; 4 clippy variants; lib tests default 1650 passed and
  1 ignored, `vistora-tests` 1950 passed and 1 ignored, `native-player` 1780 passed and 1
  ignored, and `native-player+vistora-tests` 2081 passed and 1 ignored; `vistora_e2e` 97
  passed in 382.72 seconds; `vistora_player_fallback` 1 passed; `vistora_embedded_open` 1
  passed in default and 1 passed in `native-player`; build; `git diff --check`. Total 7561
  tests passed, 0 failed, and 4 ignored.
- Observed flake: the first `native-player,vistora-tests` lib run before cleanup aborted
  with `SIGABRT` in the `gpui-fast` scheduler on the untouched
  `app_downloads::tests::profile_switch_stops_unprotected_handles_and_isolates_opt_in`.
  An isolated rerun passed 2081 tests with 0 failed and 1 ignored, and the final pass on
  `aec86d8` passed clean. This is recorded alongside the existing observed flakes. No code
  change addresses it.

### Matrix results

Full matrix on code HEAD `1f31d78` with rustc 1.101.0. All items below PASS:

- `cargo fmt --all -- --check`.
- All 8 Clippy variants pass with `-D warnings`: `playr` all, no-default, frontend-api, and
  no-default+frontend-api; `vistora` default, vistora-tests, native-player, and
  native-player+vistora-tests.
- Playr tests: 708 lib, 117 CLI, and 7 doc. Playr lib variants: 650, 708, and 650.
- VISTORA libs: default 1650 passed and 1 ignored; `vistora-tests` 1940 passed and 1
  ignored; `native-player` 1780 passed and 1 ignored; `native-player,vistora-tests` 2071
  passed and 1 ignored.
- UI suites: `vistora_e2e` 97 passed in 401.07 s; `vistora_player_fallback` 1 test;
  `vistora_embedded_open` 1 test in the default build and 1 test in `native-player`.
- `cargo deny check` passes advisories, bans, licenses, and sources with no warning.
- `generate_third_party_notices.py --check` passes.
- GPUI dependency isolation finds no leaked crates.
- Architecture guard: 761 files, 0 violations, and 40 self-tests.
- Size budget: 866 files and 6268 functions, up from 6266; baseline unchanged at 0 files
  and 3 functions, and 27 self-tests.
- `git diff --check` passes. The working tree is clean except untracked `temp/`. No push.
  The branch is ahead of origin.

An earlier matrix attempt used stale `playr` test snapshot binaries that pointed at a
deleted temporary worktree. `cargo clean -p playr` rebuilt the tree, and the full matrix
passed after the rebuild. This was not a code issue.

Observed flake: one earlier full `vistora_e2e` run failed at
`library::home::search::home_search_local_flow` on the Harbor poster label assertion
(line 66). An isolated rerun passed, a full `vistora_e2e` rerun passed 97 of 97 tests in
435.09 s, and the full matrix runs at `149652e` and `1f31d78` passed 97 of 97 tests in
404.57 s and 401.07 s. Keep this recorded as an observed one-off flake; no code change
addresses it.

Observed one-off flake: the first full matrix attempt on `1f31d78` failed
`app_downloads::tests::quit_awaits_download_shutdown_and_saves_entries` at
`crates/vistora/src/app_downloads/tests.rs:634`. The assertion expected a quit request
count of 1. The failure was in the `vistora-tests` lib variant. An isolated rerun passed,
and the second full matrix passed `vistora-tests` with 1940 passed and 1 ignored plus all
other suites. The test uses fake handles and is unrelated to the N1 fix. Keep this
recorded as an observed one-off flake alongside the `home_search_local_flow` flake; no
code change addresses it.

### Optional no-VPN verification (code HEAD `1f31d78`)

- Commits on `chore/maintainability-pass` (not pushed): `c0aba8b`
  `feat(playr): resolve per-session VPN protection`; `5bfd9e4`
  `feat(playr): warn on unprotected CLI torrents`; `d254656`
  `feat(vistora): enforce per-profile no-VPN torrent policy`; `e41793f`
  `feat(vistora): add no-VPN setting dialog and indicator`; `7c176eb`
  `docs: add no-VPN setting dialog and indicator screenshots`; `9b6f9f2`
  `test(vistora): require VPN for automatic restore seeding in e2e`; `149652e`
  `fix(vistora): keep header navigation usable with No VPN badge`; `ee54d5f`
  `docs: document optional no-VPN torrents and gate limits`.
- Test evidence: the full matrix above passes at code HEAD `1f31d78`, including the N1
  setup recheck fix. Playr covers playback, download, seed, and share paths, default
  blocked, manual opt-in, probe failure, VPN loss during setup and session lifetime, and
  unprotected sessions staying unprotected. VISTORA covers default, opt-in,
  opt-out, VPN loss, profile isolation, and manual versus automatic starts; UI dialog copy,
  accessibility, indicators, and opt-out; e2e manual share opt-in and VPN-gated automatic
  restore seeding; and header layout at 1280.
- Screenshots: `docs/screenshots/vistora-no-vpn-setting.png` (Settings Network row turned On
  with IP-exposure detail and No VPN badge; 1400x900, 156163 bytes, sha256
  `7c5c5479a2b4a6708d27744402b00e6b72f1f7996f847a044334e06c3b5ce05f`);
  `docs/screenshots/vistora-no-vpn-dialog.png` (confirmation dialog; 1400x900, 163379 bytes,
  sha256 `df09865e6543e1805104143aa432ad7ac9785474171e844b315ac89e92d745ee`);
  `docs/screenshots/vistora-no-vpn-indicator.png` (Downloads page with a header No VPN badge
  while the setting is On and no VPN is detected; 1400x900, 64615 bytes, sha256
  `718ca94c2f97e1911a4d18d38a0e498bdab919de2ade43512e579b2e7f1b2aa9`). Real-window Xvfb
  captures from isolated temporary HOME and XDG roots. PNG chunks contain only IHDR, cHRM,
  bKGD, IDAT, and IEND; no text, time, EXIF, or paths.
- Feasibility note: the socket and DNS binding assessment is read-only and not
  implemented. Locked `librqbit` 9.0.1 exposes `SessionOptions::bind_device_name` for
  torrent sockets without a new dependency or `vendor/` edit. Linux uses `SO_BINDTODEVICE`
  (hyper-util documents root or `CAP_NET_RAW`, although an unprivileged run worked on the
  tested host), Windows is unsupported, and the UPnP SOAP HTTP client remains unbound. DNS
  cannot be bound in-process with the current `librqbit` API and direct dependencies because
  tracker and DHT hostnames use system `getaddrinfo` or `tokio::net::lookup_host`. Only
  OS-level namespaces, firewall rules, a system resolver, or patching `librqbit` and adding
  and implementing a DNS client can constrain DNS. Root `crates/playr/src/lib.rs` denies
  `unsafe` except narrow expects. No dependencies or `vendor/` changed.

### Linux D-Bus verification notes

Live checks on the updated dependencies at `fb68491`:

- MPRIS live smoke: PASS. Under an isolated `dbus-run-session` with Xvfb, the built
  `target/debug/vistora` owned `org.mpris.MediaPlayer2.vistora`. Identity was `Vistora`,
  `PlaybackStatus` was `Stopped`, `CanControl` was true, `CanPlay` was false, and Metadata
  was empty.
- Tray: UNTESTED. No tray implementation exists in VISTORA source.
- Display sleep inhibition through `org.freedesktop.ScreenSaver` and
  `org.gnome.SessionManager`: live playback path UNTESTED. Mock-backend unit tests pass,
  and the updated zbus builds.
- Desktop notifications, file chooser, URI, color scheme, and power profile D-Bus portal
  paths through GPUI `ashpd` and `notify-rust`: UNTESTED. Portal activation was observed
  during isolated launch, but the feature behavior was not exercised.

## Open questions / waiting for user decision

- Approve or reject each remaining High/Medium/Low finding fix above (Stage 0.5 / security
  fixes), including the verified M5 findings and new Stage 3f findings 3f-1 to 3f-4 (and any
  zeroization feature/dependency change).
- Approve any proposed new dependency, extra crate, or GPUI-free service crate extraction.
- Stage 3.5 rename `visto`: availability confirmation and alias/data migration approval.
- Stage 5 first-run proposals FR-1 to FR-11 (approval-gated): ffmpeg `--version` probe,
  `playr setup` ffmpeg failure exit code, persistent VISTORA boot-error UI, library-folder
  empty-state copy/deep link, doctor text/JSON gaps, loopback `lo` in VPN interface list,
  VISTORA CLI-flag error hints/punctuation, storage refused-vs-missing text, "Playr" share copy,
  optimistic "Settings saved" before write confirmation, CLI silent fallback for invalid
  `PLAYR_PROFILE`.
- Optional no-VPN torrent feature: implemented and confirmed manual-only on 2026-12-30 (see
  `## Optional torrent use without a VPN` and Verification above). It is not open. Residual
  limitations remain recorded: VISTORA cannot cancel an already-running external player
  process when the setting is turned off; split-tunnel VPNs with a physical default route
  fail detection; fixed probes do not verify every destination or policy-routing rule; and
  DNS lookup and resolver traffic is not checked and can leak. Socket and DNS binding
  remains unimplemented feasibility work.
- Stage 2b review, Stage 2c cleanup, Stage 3a player-test extraction, Stage 3b-1 downloads
  extraction, Stage 3b-2 remux/storage complexity extraction, Stage 3c `.detach()` task
  lifecycle/cancellation/error review (docs-only, no fixes), Stage 3d rendering
  performance caching/measurement, Stage 3e dead-code review, test-module splits, and
  boundary notes, Stage 3f PIN security audit (proposals only, no source changes), Stage 4
  verification checklist/benchmark scripts/Linux evidence, and Stage 5 README/screenshots/
  verified Linux install instructions/first-run review are complete (macOS/Windows checks
  wait on the user; WebView live/audio/suspend/GUI torrent, download and profile click-through
  remain manual; Linux D-Bus tray, display sleep inhibition during live playback, and
  portal-backed notifications, file chooser, URI, color scheme, and power profile behavior
  remain UNTESTED). Stage 2b findings N1 (`1f31d78`), N2 (`7016563`), and N3 (`e1f74e9`)
  are fixed; no Stage 2b findings remain open. Stage 3c findings 3c-3 (cleanup-failure
  part) and 3c-4, Stage 3f findings 3f-1 to 3f-4, Stage 5 FR-1 to FR-11, and remaining
  Stage 0 findings (M1-M14 and L1-L14; L9 help-text portion fixed) remain unfixed per
  START.md and await approval. H1, H2, H3, and H4 were fixed separately on 2026-12-28. H5
  (`d9efa19`), H6 (`2c58937`), N2 (`7016563`), and Stage 3c findings 3c-1 (`5c904e9`) and
  3c-2 (`85659d4`) were fixed on 2026-12-29. The lifecycle persistence fix (`9d69f14`,
  2026-12-30) makes the four tests from `f604344` pass unchanged. N3 (`e1f74e9`) and N1
  (`1f31d78`) were fixed on 2026-12-30; the N1 fix closes the last open Stage 2b finding.
  Full matrix and review evidence are recorded under H5 and H6 in the Stage 0 findings and
  under Verification and open failures above. The one-off
  `quit_awaits_download_shutdown_and_saves_entries` test flake observed during the
  `1f31d78` matrix is recorded under Verification alongside the
  `home_search_local_flow` flake. VISTORA UI fixes are committed as `aec86d8` on
  `chore/maintainability-pass`, 12 commits ahead of origin, not pushed, with a clean
  working tree except untracked `temp/`. The header, warning and status, and player overlay
  fixes, safety semantics, verification counts, observed `gpui-fast` scheduler flake, and
  uncommitted real-window evidence paths are recorded under Verification above. The
  dependency advisory update is fixed by `fb68491`
  (`zbus` 5.19.2 and 6.10.0, `zvariant` 5.15.2); `cargo deny check` passes advisories,
  bans, licenses, and sources with no warning, and `RUSTSEC-2026-0293` is the remaining
  dated advisory exception. The stage plan ends after Stage 5; remaining work is the open
  approvals, the macOS/Windows manual runs, and the untested Linux D-Bus items above.
