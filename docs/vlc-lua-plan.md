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

## Out of scope

- Native VLC C++/Qt plugin (version-coupled build; rejected).
- Removing the egui binary in this round (freeze, decide later).
- VLC 4 API differences (target 3.0.x; note breakage risk if VLC 4
  changes the Lua API — oldrc already went away there).
