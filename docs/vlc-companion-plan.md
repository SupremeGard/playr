# VLC companion GUI plan (Shape B locked)

Idea (user, post-1.6.0): search from a graphical window instead of
the terminal; the `vlc` binary keeps doing playback. playr's Rust
core (search engines, embedded torrent engine + VPN gate, history,
position capture) is the backend; the GUI is a search bar + results
list + play controls on top of it.

Decision (user, superseding the Phase-0 embedding PoC): **Shape B —
GUI searches, `vlc` binary plays.** No libvlc embedding, no Wayland
surface risk, no `serve` backend mode. The GUI shells out to the
`playr` binary: `find --list --json` for search, `find --pick N`
for playback (existing paths launch/control VLC incl. RC position
capture). A VLC Lua extension remains the recorded lightweight
alternative (docs/handoff.md) but is not being built.

Machine facts: Wayland/Hyprland dev box, VLC 3.0.24, Qt 6.12 +
CMake present (unused under Shape B), Rust stable + 1.85 toolchains.

## Phase 1 — parallel subagents (disjoint scopes)

### Task A — `find --json` backend (src/cli.rs, src/run.rs, tests/cli.rs)

1. Add `json: bool` to `FindArgs` (`--json`, help: "With --list:
   print matches as JSON (implies --list)"). `--json` implies list
   behaviour (no new error variant): `args.list || args.json`
   enters the listing branch.
2. In the listing branch, when `args.json`, print ONE compact JSON
   object (serde_json, no new deps) + newline, nothing else on
   stdout:
   `{"query":<joined query>,"season":<u32|null>,"episode":<u32|null>,"matches":[...]}`
   (`season`/`episode` are the *effective* values after SxxExx
   parsing, as computed in `find()`.)
   Each match, in ranked `--pick` order:
   `{"index":<1-based>,"title":<hit.title>,"describe":<hit.describe()>,"episode_title":<TVMaze title|null>,"year":<i64|null>,"season":<u32|null>,"episode":<u32|null>,"episode_end":<u32|null>,"is_pack":<bool>,"quality":<u32|null>,"seeds":<i64>,"downloads":<i64>,"source":"magnet"|"page"|"archive","engine":"Knaben"|"YTS"|"1337x"|"Archive","magnet":<string|null>,"page_url":<string|null>,"identifier":<string|null>}`
   Source mapping: `HitSource::Magnet` → source `magnet`, engine =
   that engine's Display, magnet = it; `Page` → source `page`,
   page_url = it; `Archive` → source `archive`, engine `Archive`,
   identifier = it. Unused fields null. Episode-title enrichment
   reuses the existing `episode_title_for_hit` cache exactly as the
   text listing does.
3. Factor a testable builder (e.g.
   `fn hits_json(query: &str, season: Option<u32>, episode: Option<u32>, hits: &[(Hit, Option<String>)]) -> String`)
   with unit tests covering: magnet/page/archive field mapping,
   nulls, effective season/episode pass-through.
4. E2E: `find_json_emits_structured_matches` using the existing
   archive fixture pattern (`TWO_MATCHES`): assert stdout contains
   `"source":"archive"`, the identifier, `"index":1`, and does NOT
   contain the text-list format (`(library)`/describe line shape).
   `--json` without `--list` behaves as list (assert it emits JSON
   and exits 0 without playing).
5. Help snapshot: update only if the new flag changes help output
   (review diff explicitly, as before).

### Task B — GUI skeleton (Cargo.toml, Cargo.lock, src/bin/playr-gui.rs)

Goal: smallest useful window proving the loop search → pick → play,
feature-gated so the core binary/MSRV are untouched.

1. Cargo: optional deps `eframe` (pick the newest version that
   builds on Rust 1.85 — verify with `cargo +1.85 check --features gui`;
   if newest fails MSRV, walk back versions) behind a new
   non-default feature `gui`; `[[bin]] name = "playr-gui",
   path = "src/bin/playr-gui.rs", required-features = ["gui"]`.
   serde derive is already available (check existing deps; otherwise
   parse with serde_json::Value — no new derive dep preferred).
2. App (egui): window titled "playr"; single-line search field
   (Enter or button = search); results list rendering each match's
   `describe` (+ `— "<episode_title>"` when present) with
   engine/quality/seeds as secondary text; clicking a row (or
   Enter on the selected row) spawns playback; a status line shows
   running/error state. Keyboard: `/` focuses search (when not
   already focused), Up/Down move selection, Enter plays.
3. Backend calls (pure helper fns, unit-tested):
   - playr binary resolution: sibling of `current_exe` named
     `playr` if it exists, else `playr` from PATH.
   - search: `<playr> find <query-as-single-arg> --list --json`
     (season/episode args added later phase; MVP passes through
     whatever the user typed, incl. SxxExx tokens — playr parses).
   - play: `<playr> find <query-as-single-arg> --pick <index>`
     spawned detached (do NOT wait; report spawn failure in status).
   - search output parsing into typed structs per Task A schema;
     parse failure → status error, empty list.
   - Unit tests: JSON parsing (sample payload per schema, missing
     optional fields), playr-binary resolution order (with injectable
     dir), command construction for search/play.
4. Gates for this task: `cargo test --features gui --locked`,
   `cargo clippy --all-targets --features gui -- -D warnings`,
   `cargo +1.85 check --features gui --locked` (report result;
   if a chosen eframe version fails 1.85, the task is to find one
   that passes or STOP and report), plus default-feature gates
   unaffected (`cargo test --locked`).

## Phase 2 — sequential subagent (after Phase 1 merges)

GUI polish + control loop, defined once Phase 1 proves the shape:
quality/season/episode controls, `--next`/`--continue`/history
buttons, always-on-top/search-window behaviour, and verifying
playback control (pause/stop via playr's existing RC channel is a
backend addition if needed — scope decided from Phase 1 findings).
Also: real-window smoke test on this Wayland box (launch, search
"sintel", play, screenshot/verify VLC window opened).

## Phase 3 — main agent

Integration gates (incl. `--features gui` clippy/test; default
gates unchanged), README (GUI section: build with `--features gui`,
usage), CHANGELOG, handoff, minor bump + tag, watch CI/release.
Release workflow gains the gui binary only if the user wants it
shipped prebuilt (decision at Phase 3; default: source-build only,
documented).

## Out of scope

- libvlc embedding (Shape A) and VLC Lua extension. Revisit only if
  the user asks.
- GUI playback of magnets by URL (GUI always delegates plays to
  `playr find --pick`, so VPN gate/embedded engine semantics are
  inherited unchanged).
- Replacing the terminal CLI.
