# VLC-native search plan (direction change, supersedes egui-first)

User correction (post-1.6.0, after the egui companion shipped):
the original ask was search **inside VLC, in VLC's own style/code**,
using the vlc binary — not a separate companion window. The egui
`playr-gui` (1.7.0-track, merged) is therefore frozen: it stays
buildable/tested but gets no further features; removal is a separate
later decision. The backend contracts built for it are reused as-is:
`playr find --list --json`, `playr history --json`, `playr --next`,
`playr --continue`, `playr find --pick N`.

New primary: a **VLC Lua extension** (`playr.lua`, single file)
installed into VLC's extensions directory
(`~/.local/share/vlc/lua/extensions/` Linux,
`%APPDATA%/vlc/lua/extensions/` Windows). It appears in VLC's own
View menu and uses VLC's native dialog widgets (per
`/usr/share/doc/vlc/lua/README.txt` on VLC 3.0.24):
`vlc.dialog`, `add_text_input` (search box), `add_list` (results),
`add_label`, `add_button` (Play / Next episode / Continue /
Refresh), `set_text` (status). Results play in the same VLC via
`playlist.add` + play. Styling is VLC's own — no custom toolkit.

## Open question the spike must answer (transport)

How does the sandboxed extension Lua talk to playr?

- Path 1 (preferred, simplest): subprocess — `io.popen`/`os.execute`
  to run `playr find "<q>" --list --json` and parse stdout.
  VLC's Lua `io` namespace is replaced by a restricted set
  (open/read/write/mkdir/readdir/unlink documented; popen NOT
  documented) — empirical test required.
- Path 2 (fallback): localhost HTTP — extension fetches via
  `vlc.stream("http://127.0.0.1:<port>/...")` (the VLSub pattern)
  from a new tiny playr HTTP mode serving the same JSON builders
  (`/search`, `/history`) and a play endpoint. More backend work;
  only built if Path 1 is blocked.

Either way the extension needs JSON parsing in pure Lua (embed a
small decoder in the single file — spike evaluates vendoring a
minimal dkjson-style parser vs parsing our compact JSON by hand).

Playback transport per result kind (implementation phase, after
spike): direct/archive URLs can be resolve via `playr --print-url`
and `playlist.add`ed in-VLC; magnets/merged streams need playr's
embedded engine/merge serving a localhost URL (a future
`playr serve`-style mode) OR delegation back to spawning
`playr find --pick` (separate VLC instance — ugly, last resort).
The spike only proves dialog + transport + playing one direct URL;
the magnet flow is designed from its verdict.

## Phase A — spike (one subagent, own worktree, findings doc)

PoC on this machine's VLC 3.0.24 under Wayland:
1. Minimal extension: activates from VLC's menu, opens dialog with
   text_input + list + buttons; writes a capability report to a
   temp file (io.popen exists? os.execute? vlc.stream fetch from a
   local python HTTP server returning sample match JSON).
2. If subprocess works: PoC searches a real query via
   `playr find --list --json`, lists results, one click/button
   plays the top result (direct URL via `--print-url` on a known
   direct-media URL is acceptable for the PoC).
3. If subprocess blocked: PoC repeats over `vlc.stream` +
   localhost python fixture mimicking the future playr HTTP mode;
   report exactly what playr-side server surface Path 2 needs.
4. Note dialog/list behaviour limits observed (selection callback,
   keyboard usability, window lifetime while video plays).
Deliverable: `docs/vlc-lua-spike-findings.md` (GO/NO-GO per path,
verbatim evidence) + PoC `playr.lua` on the spike branch only.
Timeboxed like the v2 spike: inconclusive-benign beats rabbit-holing.

## Phase B — implementation (planned from spike verdict)

Extension (packaging/vlc/playr.lua in-repo source of truth):
search (quality/season/episode fields parity with the GUI),
results list, play, Next/Continue, history panel — all over the
winning transport; install helper (`playr setup` gains installing
the extension into the VLC extensions dir, or documented manual
copy in packaging/vlc/README.md — decided in Phase B plan).
Backend additions only if Path 2 (HTTP mode) or magnet serving
requires them — each as its own disjoint subagent task.

## Phase B — implementation (spike verdict: GO Path 1 `io.popen`)

Spike findings: `docs/vlc-lua-spike-findings.md` (on spike branch;
carried to main docs-only at integration). Key facts: `io.popen`
works in the sandbox; dialog/list/`playlist.add`+play work;
`descriptor()` is required or the script is skipped;
`meta_changed()` stub avoids warning spam; the list widget has no
selection callback — Play must poll `get_selection()`; searches
block the UI thread while `io.popen` reads (accepted v1).

### Task E — extension UI (packaging/vlc/playr.lua + test)

Single-file extension, VLC-native widgets only:
dialog with search text_input, quality + season + episode text
fields, results `add_list`, status label, buttons: Search, Play,
Next episode, Continue, Refresh history; history list below.
Structure: pure helpers in a returned module table `M`
(loadable/testable without VLC; VLC registration guarded by
`if vlc ~= nil`), embedded copy of the `packaging/vlc/json.lua`
decoder between marker comments. Transport: `io.popen` to the
playr binary (sibling/PATH resolution in pure helper, injectable
for tests): search `find <q> --list --json` (+controls), history
`history --json`, next/continue spawned detached.
Play per result kind (contract with Task S):
- archive/direct: `playr find <q> --pick N --print-url` → URL →
  `playlist.add` + play in this VLC. Exit 2 (merge-needed) →
  fall back to detached spawn (below).
- magnet/page: spawn `playr --serve <target>` via io.popen, read
  line 1 (URL) + line 2 (`PID <n>`); `playlist.add(URL)` + play;
  remember pid — kill it (`os.execute("kill "..pid)`) on new play
  or dialog close. Page hits: serve must accept the find pick
  flow itself, so for page/magnet results the extension instead
  spawns `playr --serve-find <q> --pick N` reading the same two
  lines (Task S defines both entry points).
- fallback (any resolve failure): detached spawn
  `playr find <q> --pick N` (separate VLC instance; documented).
History row click: movie → detached `playr "<title>"`; episode →
detached `playr find "<title>" --season S --episode E` (as egui).
Tests: `packaging/vlc/test_extension.lua` under lua5.1 with the
module-table structure (command builders, response parsing to
rows, play-dispatch decisions per source kind, pid parsing);
`luac5.1 -p` syntax gate. Real VLC activation verified in plain
smoke by main (not the subagent — interactive triggering needs
Hyprland key automation documented in the spike findings).

### Task S — backend serve/resolve (src/cli.rs, src/run.rs, src/embedded.rs, tests/cli.rs)

1. `playr --serve <magnet>` (global flag, magnet targets):
   same VPN gate/session/choose-file/subtitle flow as `magnet()`
   but instead of launching the player: start the localhost range
   server, print URL line 1 and `PID <pid>` line 2 (flush), block
   until SIGTERM (add pinned `signal-hook` dep if needed for
   1.85; else STOP and report), then existing cleanup (session
   dir purge unless --keep). Subtitle download still best-effort
   but unused without a player — skip it in serve mode (note in
   code doc). Dry-run prints the would-be command form and exits.
2. `playr --serve-find <query> --pick N` (find subcommand flag
   `--serve`): resolve like the pick flow (incl. Page magnet
   fetch and dead-copy fall-through to next match/archive);
   direct/archive → print URL (line 1) + PID (line 2) and exit
   immediately (nothing to serve); merged-needed → download to
   temp via existing merged fetch, print file path + PID, block
   until SIGTERM, then temp cleanup; magnet → as (1).
   Dead-magnet fall-through must happen BEFORE printing any URL
   (extension must never receive a dead URL): if the first choice
   times out on metadata, the serve process tries the next match
   internally (mirroring find_with_episode) and only prints when a
   server is actually live.
3. Tests: e2e with fake player machinery following existing magnet
   loopback fixtures if available; at minimum: dry-run output,
   serve-find archive hit prints URL+PID-ish lines with a stubbed
   source (use existing find fixtures), usage errors (serve +
   conflicting flags like --download), signal-cleanup unit-level
   seam if fixtureable. No network in tests.
4. `playr --help` documents `--serve`; errors reuse existing
   variants (MagnetFlagsUnsupported where apt).

### Phase C — main integration

Carry spike findings doc to main (docs only), merge E+S, reconcile
extension play dispatch against real serve output, full gates
(fmt/clippy both modes/tests/doc/MSRV), real-use smoke in VLC
(search sintel incl. a magnet hit → plays in-VLC; history row;
next episode), README GUI section rewrite (Lua extension primary,
egui marked frozen/experimental), CHANGELOG, handoff, release
decision with user (include prebuilt extension asset? `playr.lua`
in release assets + install.sh support is a small follow-up task).

## Out of scope

- Native VLC C++/Qt plugin (version-coupled build; rejected).
- Removing the egui binary in this round (freeze, decide later).
- VLC 4 API differences (target 3.0.x; note breakage risk if VLC 4
  changes the Lua API — oldrc already went away there).
- HTTP transport (Path 2 GO as backup, not built).
