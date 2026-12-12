# GPUI GUI plan (user decision 2026-12-12: "use like Zed")

Playr is CLI-only for most users. The frozen egui GUI
(`src/bin/playr-gui.rs`, not shipped in releases) proved the
frontend-delegation pattern: search via `find --list --json`,
play via `find --pick`, history via `history --json`.
Direction (user): a Zed-style GUI — **GPUI** (Zed's own GPU UI
framework, now standalone: crates.io `gpui` 0.3.0, 2026-12-09,
Apache-2.0, edition 2024) — keyboard-first, command-palette-led,
fast.

This plan is spike-gated: Phase 0 proves GPUI builds/runs on
our platforms before any product commitment. The TUI
(`docs/tui-plan.md`) is independent and proceeds in parallel;
GPUI is the Phase-2 GUI surface, superseding "unfreeze egui".

## Architecture decision (spike to confirm)

**Separate frontend crate, subprocess delegation, own toolchain.**

- New standalone crate (e.g. `gui-gpui/`, its own
  `[workspace]`, *not* part of the playr package): depends on
  the GPUI widget kit, **not** on the playr library. Correction
  from research (2026-12-12): latest `gpui-component` (0.13.0)
  does **not** depend on crates.io `gpui` 0.3.0 — it targets
  `gpui-pre =0.3.16`; the supported pairing is the umbrella
  crate **`gpui-kit` 0.13.0** (re-exports gpui+base+component+
  assets, needs `gpui_kit::init(cx)` + `gpui_kit::open_window`
  for its `Root`). Fallback pairing: `gpui-component 0.5.1` +
  official `gpui ^0.2.2`. The spike resolves Track A vs B and
  pins exact versions; GPUI itself ships almost no widgets, so
  Input/List/Button/Command come from the kit. It finds `playr` on PATH (or a configured path) and
  drives the same contracts the egui GUI used:
  `find --list --json`, `find --pick N <query>` (with
  `--season/--episode/--quality/--sub-lang/--sub-pick` global
  flags), `history --json`, `--next`.
- Why separate: GPUI makes **no MSRV guarantee and tracks latest
  stable rustc** (docs.rs). As a detached crate built in its own
  release job with `dtolnay/rust-toolchain@stable`, playr's
  1.85 MSRV core, musl-static releases, and
  `--no-default-features` cleanliness are untouched. Linking
  GPUI into the playr package was considered and rejected
  (would force MSRV/toolchain policy fights like eframe 0.38).
- Playback stays external (VLC/mpv subprocess via playr);
  position capture, subtitle-pref memory (1.8.0), VPN gate all
  inherited from the CLI — the GUI owns no playback state.
- License hygiene: GPUI is Apache-2.0; `gpui-component` terms
  to verify at spike (pin version in lockfile).

## UX spec (Zed-like, phase 1)

One window, keyboard-first (Zed patterns):

- **Command palette** (`Ctrl/Cmd-Shift-P` and `Ctrl-K`):
  fuzzy-filtered actions — *Search titles…, Continue watching,
  Next episode, History, Doctor status, Quit* — arrows+Enter,
  Esc closes. Zed's signature interaction, and the fastest path
  to every feature for non-CLI users.
- **Search pane**: input (gpui-component `Input`), results list
  (`List`): title, year, quality badge, SxxExx, pack flag,
  engine tag. Enter plays via `find --pick`; quality and
  season/episode controls as small selectors beside the input
  (parity with the frozen GUI's controls).
- **Sidebar**: Continue Watching (latest per series from
  `history --json`, with resume position), Next-episode action,
  History list (click-to-play same episode).
- **Status bar** (Zed-style bottom bar): player binary, VPN
  interface state, yt-dlp version — sourced from `playr
  doctor` output (text now; a `--json` doctor is a Phase-2
  candidate if parsing text proves brittle — decide in spike).
- **Shortcuts/help**: `?` overlay listing bindings; all actions
  reachable by keyboard, mouse is enhancement only.
- Notifications for play failures (status-bar message in
  phase 1; toast later if trivial).

Non-goals phase 1: embedded video (libmpv-in-GPUI is a separate
later spike), posters (needs engine metadata audit), settings
persistence beyond window state, mobile/web.

## Phases

### Phase 0 — build spike (DONE 2026-12-12: GO on Track A)

Outcome: `gpui-kit =0.13.0` (gpui-pre 0.3.16, all Apache-2.0)
builds a real Input/List/command-palette (Ctrl-K *and*
Ctrl-Shift-P) skeleton on Windows MSVC: cold release build
6m37s, exe 25.83 MiB, no missing prerequisites, process stayed
responsive 6s. Official `gpui` 0.3.0 + gpui-component pairing
confirmed impossible (no component release targets it).
Phase 1 proceeds on Track A, detached crate, exact pin +
committed lockfile, own latest-stable release job.

### Phase 0 — build spike (subagent, disposable temp crate)
Outside the repo (temp dir): hello-window GPUI app + Input +
List from gpui-component; `cargo build --release` on this
Windows host (MSVC toolchain) and `cargo check` cross-targets
where feasible (linux-gnu via check-only is acceptable).
Measure: build time, binary size, API friction points, exact
gpui/gpui-component versions that resolve together, Windows
SDK/Vulkan/DirectX prerequisites. **Exit criteria:** builds
clean on Windows MSVC; versions pinned; go/no-go written up.
Any blocker (SDK, headless CI rendering, component-lib churn)
stops the plan here — report, don't work around silently.

### Phase 1 — vertical slice (in-repo crate `gui-gpui/`)
Palette + search + play-through-pick + history sidebar +
status bar, subprocess delegation with async process handling
(GPUI executor / background threads; UI must stay responsive
during searches — same worker-thread pattern as the TUI plan).
Basic tests: process-contract parsing unit tests (mock
`--json` payloads), palette filter unit tests. No live-network
tests.

### Phase 2 — release integration (main agent)
New `gui` job/matrix in `release.yml` (or sibling workflow):
latest-stable toolchain, windows/macos/ubuntu dynamic builds,
assets named `playr-gui-gpui-<version>-<target>` in the same
GitHub Release; `install.sh` gains a `--gui` option; packaging
(`gui-gpui.desktop`/icon) reuses `packaging/` assets. Core
playr artifacts/MSRV jobs unchanged. Versioning: gui crate
versions in lockstep with playr tags.

### Phase 3 — polish (only after real use)
Cover art where engines provide it, settings (player path,
quality defaults persisted), `doctor --json` contract,
embedded-player spike decision.

## Risks

- **GPUI pre-1.0 churn**: 0.3.0 today, breaking changes expected.
  Mitigation: detached crate + lockfile pin; upgrades are
  deliberate, isolated PRs. This is the accepted cost of the
  user's "like Zed" choice.
- **gpui-component bus factor**: community widget kit; if it
  stalls, fall back to raw GPUI elements (more code, still
  viable for our three widgets: input, list, button).
- **Platform variance**: GPUI renders via Blade (DirectX on
  Windows, Metal macOS, Vulkan Linux) — CI must build all
  three; headless Linux runners need software Vulkan (lavapipe)
  or check-only verification.
- **Subprocess UX ceiling**: palette search latency = process
  spawn + engine fetch; acceptable (egui GUI proved it), but
  no streaming partial results in phase 1.

## Relationship to other tracks

- TUI: built in a side branch 2026-12-12 and fully removed the
  same day per user direction ("only gpui") — GPUI is the sole
  frontend track. Do not resurrect without asking.
- Frozen egui GUI: superseded if GPUi ships; delete-or-keep
  decision at Phase 2 (keep until GPUI release proves out).
- VLC Lua extension / minimal-VLC fork: unchanged; in-player
  search remains the/watching-surface complement to this
  finding-surface GUI.
