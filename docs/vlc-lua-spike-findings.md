# VLC Lua extension spike — findings

Research spike for `docs/vlc-lua-plan.md` (Phase A), branch `spike/vlc-lua`
at `7ca4547`. Nothing here merges as-is; the PoC lives at `spike/playr.lua`.

Machine: VLC 3.0.24 (Vetinari), Hyprland/Wayland session, Lua 5.1 inside VLC.
Backend built from this worktree: `cargo build --locked` →
`target/debug/playr` (v1.6.0). Two activated runs of the PoC were made;
run 1 (6 s clip) and run 2 (30 s clip, `+faststart`) produced identical
transport evidence. Verbatim report excerpts below are from run 2
(`vlc2.log`); run 1 differed only in the moov warning noted under Playback.

## Verdicts

| Question | Verdict |
|---|---|
| Path 1 — subprocess via `io.popen` | **GO** |
| Path 1b — subprocess via `os.execute` | **INCONCLUSIVE-but-promising** (type probe only; never needed, see below) |
| Path 2 — HTTP via `vlc.stream` | **GO** (validated as backup; not needed for Phase B transport) |
| Dialog (`text_input` + `list` + `label` + buttons) | **GO** (with layout/truncation caveats) |
| List selection | **GO as polling only** — there is no selection-change callback in the dialog API; a Play button must call `get_selection()` |
| Playback (`playlist.add` + `play`, direct URL) | **GO** |

**Recommended Phase B transport: Path 1 (`io.popen`)**, with `vlc.stream`
HTTP kept as a documented fallback only. Path 1 needs zero new backend
surface: the extension spawns the installed `playr` binary and consumes the
existing `--json` contracts. Path 2 would additionally require building and
operating a playr HTTP mode for no benefit discovered by this spike.

## Evidence

### Capability probe (report file `/tmp/opencode/vlc-lua-caps.txt`, verbatim)

```
== playr spike activate() ==
lua _VERSION=Lua 5.1
CAPS type(io.popen)=function
CAPS type(os.execute)=function
CAPS type(io.open)=function
CAPS type(vlc.stream)=function
CAPS type(vlc.dialog)=function
CAPS type(vlc.playlist.add)=function
DIALOG: create+show pcall ok=true err=nil
SELECTION-PROBE: get_selection() on empty list entries=0
SELECTION-PROBE: pcall ok=true err=nil
```

Note: despite the README documenting only a restricted `io`
(open/read/write/mkdir/readdir/unlink), **`io.popen` is a real function**
in the extension sandbox on this build. `os.execute` also type-probes as
`function`.

### Path 1 — `io.popen` running the real backend (verbatim)

Command run by the extension:
`/home/playground/Projects/playr-wt-luaspike/target/debug/playr find sintel --list --json`

```
PATH1 io.popen: attempting: /home/playground/Projects/playr-wt-luaspike/target/debug/playr find sintel --list --json
PATH1 io.popen: close ok=true close=nil bytes=4016
PATH1 io.popen: first 300 bytes: {"episode":null,"matches":[{"describe":"Sintel (2010) [720p · YTS · 34 seeds]","downloads":0,"engine":"YTS","episode":null,"episode_end":null,"episode_title":null,"identifier":null,"index":1,"is_pack":false,"magnet":"magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Sintel%20%282010%
PATH1: scraped describes=4 titles=4
PATH1: result[1] describe=Sintel (2010) [720p · YTS · 34 seeds]
PATH1: result[2] describe=Sintel [Knaben · 7 seeds]
PATH1: result[3] describe=Sintel.2010.1080p.WEB.H264-CLASSiCALHD [1080p · Knaben · 22 seeds]
PATH1: result[4] describe=Sintel (2010) 720p BRRip x264 -YTS [720p · Knaben · 31 seeds]
```

4016 bytes matches the CLI-side capture of the same command byte-for-byte
in length (`wc -c` on the shell-redirected file: 4016). The whole search
returned in ~2 s and did not visibly freeze the dialog (the PoC ran
synchronously inside `activate()`; a slow network search would block the
UI thread for its duration — Phase B should keep that in mind, e.g. status
label set before the call).

Hand-parser used here: pattern-match `"describe":"([^"]*)"` /
`"title":"([^"]*)"` over the whole body. **Fragility:** breaks on escaped
quotes inside values, on `:` spacing changes, and cannot distinguish
nested same-named fields. Adequate for this spike's field-level proof;
Phase B needs a real pure-Lua JSON decoder (a tested one already exists
on main per the parent session's handoff note — re-verify at Phase B time).

`os.execute` (Path 1b) was **not exercised**: `io.popen` succeeded on the
first attempt in both runs, so the fallback never fired. Its existence is
only type-probed. Verdict INCONCLUSIVE-but-promising; Phase B does not
depend on it unless `io.popen` regresses.

### Path 2 — `vlc.stream` against a localhost fixture (verbatim)

Fixture: `python3 -m http.server 8799 --bind 127.0.0.1` serving a root
containing `search.json` (the exact CLI capture above) and `spike-test.mp4`.
URL fetched by the extension: `http://127.0.0.1:8799/search.json`.

```
PATH2 vlc.stream: fetching http://127.0.0.1:8799/search.json
PATH2 vlc.stream: bytes=4016
PATH2 vlc.stream: first 300 bytes: {"episode":null,"matches":[{"describe":"Sintel (2010) [720p · YTS · 34 seeds]","downloads":0,"engine":"YTS",...
PATH2: scraped describes=4 first=Sintel (2010) [720p · YTS · 34 seeds]
```

Read pattern that worked: loop `s:read(4096)` until nil/`""`/`0`,
`table.concat` the chunks. `vlc -vv` corroborates:
`main stream debug: creating access: http://127.0.0.1:8799/search.json`.

If Path 2 were ever needed, the playr-side server surface is small:
`GET /search?q=…` returning the existing `--list --json` body, plus a
play/serve endpoint for magnet/merged items. **Not recommended now.**

### Dialog, list, selection

- `vlc.dialog(title)` + `add_label` / `add_text_input` / `add_list` /
  `add_button` all created and shown without Lua errors
  (`DIALOG: create+show pcall ok=true err=nil`). Screenshot evidence
  (run 2, during playback): dialog window separate from the main window,
  text input pre-filled `sintel`, list populated with the 4 describe
  strings, three buttons rendered ("Search again (Path 1+2)",
  "Log selection", "Play test media").
- `list:get_selection()` is callable without error (`entries=0` on an
  empty list; the call itself never errored). There is **no
  selection-change callback** in the documented/observed API:
  `add_list` takes no callback argument. Phase B pattern: Play/Next
  buttons poll `get_selection()` on click. A human-click selection →
  button round-trip was **not** driven in this spike (no mouse automation
  available; buttons were exercised only programmatically), so that last
  inch is assumed from the API, not observed.
- Layout caveats observed: label text is truncated to widget width
  ("PATH1 first result: Sintel (2…"), list rows truncate long describes
  horizontally with a scrollbar. Phase B needs sized columns / wrapping
  via the col/row/span parameters, and should keep describe strings
  short or expect horizontal scrolling.
- The dialog is **non-modal and stays open during playback** (screenshot,
  run 2: video frame + 00:00/00:30 timeline + pause glyph in the main
  window while the dialog sits beside it). It does not block playback
  and playback does not dismiss it.

### Playback proof

Inside `activate()`: `vlc.playlist.add({{path=PLAY_URL, name=…}})` then
`vlc.playlist.play()`, where `PLAY_URL` is
`http://127.0.0.1:8799/spike-test.mp4` — a **direct-media URL** (ffmpeg
`testsrc` + sine tone, h264/aac; run 2 regenerated at 30 s with
`-movflags +faststart`). Not a resolved torrent/magnet URL — magnet flow
remains Phase B design work per the plan.

Report lines (verbatim; note the immediate `stopped` read — status was
sampled synchronously while playlist start is asynchronous):

```
PLAYBACK: playlist.add/play pcall ok=true err=nil
PLAYBACK: playlist.status()=stopped
PLAYBACK: input.is_playing()=false
```

But `vlc -vv` (run 2) shows the item actually played:

```
main playlist debug: resyncing on playr-spike-test.mp4
main stream debug: creating access: http://127.0.0.1:8799/spike-test.mp4
main input debug: `http://127.0.0.1:8799/spike-test.mp4' successfully opened
```

and run 1 (6 s clip) played to completion before the screenshot:
`main input debug: EOF reached`, decoders `killing decoder fourcc h264`
(avcodec) / `mp4a` (faad), `main playlist debug: nothing to play`.
Run 1 also logged `mp4 stream error: no moov before mdat and the stream
is not seekable`, recovered via the avformat demuxer; run 2's
`+faststart` clip produced no such error. Lesson for Phase B: sample
`playlist.status()`/`input.is_playing()` asynchronously (e.g. on a later
button poll or `meta_changed`), never immediately after `play()`.

### Extension loading requirements discovered

1. **`descriptor()` is required** despite the extensions README not
   saying so. Without it, `vlc -vv` logs
   `lua generic warning: Error while running script …/playr.lua, function descriptor() not found`
   and the script is skipped by the scanner (no menu entry). With it:
   `Script …/playr.lua has the following capability flags: 0x0`
   (the system VLSub shows `0x5`; `0x0` still produced a working View
   menu entry). The menu label VLC displays comes from the descriptor's
   `shortdesc` when no `menu()` override applies — in run screenshots the
   View-menu entry read
   `playr VLC Lua transport spike (PoC, not product code)`.
2. **`meta_changed()` stub recommended.** Run 1 (without it) filled the
   log with `lua generic warning: … function meta_changed() not found`
   during playback. Run 2 (with a no-op) had zero such warnings
   (`grep -c` = 0). Harmless noise, but Phase B should ship the stub.
3. Install path works as planned:
   `~/.local/share/vlc/lua/extensions/playr.lua` (user dir did not exist
   beforehand; created). **There is no CLI flag to activate an extension.**
   Activation is View-menu-only in the Qt UI (see Repro).

## How it was run (exact commands)

```bash
# in worktree /home/playground/Projects/playr-wt-luaspike
cargo build --locked
./target/debug/playr find sintel --list --json > /tmp/opencode/playr-sintel.json
mkdir -p /tmp/opencode/http-root ~/.local/share/vlc/lua/extensions
cp /tmp/opencode/playr-sintel.json /tmp/opencode/http-root/search.json
ffmpeg -y -f lavfi -i testsrc=duration=30:size=320x240:rate=15 \
  -f lavfi -i sine=frequency=440:duration=30 -shortest \
  -c:v libx264 -pix_fmt yuv420p -c:a aac -movflags +faststart \
  /tmp/opencode/http-root/spike-test.mp4
cp spike/playr.lua ~/.local/share/vlc/lua/extensions/playr.lua
python3 -m http.server 8799 --directory /tmp/opencode/http-root --bind 127.0.0.1 &
vlc -vv > /tmp/opencode/vlc.log 2>&1 &   # GUI on the Wayland session
```

Activation (no xdotool/ydotool on this machine; `wtype` virtual-keyboard
input did **not** reach Qt/Wayland VLC — Alt+V and `f` were no-ops).
What worked: Hyprland 0.57's Lua dispatcher API via `hyprctl eval` +
`hl.dsp.send_shortcut({mods="ALT", key="v", window=<vlc window>})`
(`mods=""` for plain keys like `right`/`down`/`return`). Sequence:
Alt+V (note: VLC's Video menu owns the `V` mnemonic — Alt+V opened
**Video**), Right×3 (Video→Subtitle→Tools→View), Down×8 to the extension
entry, Return. `activate()` then ran the whole probe automatically;
completion was detected by polling the report file for
`activate() done`. Kill handling: the extension never self-terminates;
each run's VLC was killed externally (`kill <pid>`, verified by `ps`)
— avoid `pkill -f "vlc -vv"`, it matches your own shell command line.
One run-1 VLC survived its first kill (pid capture raced a compound
command) and tiled alongside run 2; both were dead before finishing.

Cleanup done: installed copy removed
(`rm ~/.local/share/vlc/lua/extensions/playr.lua`; the extensions/lua
dirs created for the spike were also removed), fixture HTTP server
killed, both VLC processes killed. PoC source remains at `spike/playr.lua`.

## Unknowns remaining

- `os.execute` end-to-end (type-probed only; fallback never fired).
- Human selection → button `get_selection()` round-trip (API callable
  programmatically; no click automation was available).
- UI-thread blocking duration for a slow search/network timeout —
  `io.popen(...):read("*a")` is synchronous inside button callbacks;
  worst case (offline, long timeouts) was not measured. Phase B should
  set a status label before the call and consider a shell-level
  `timeout` wrapper if playr can hang.
- Magnet/merged-stream playback transport (plan already scopes this to
  Phase B design; this spike proves only direct-URL playback).
- VLC 4 API differences (out of scope per plan; target 3.0.x).

## Recommendation for Phase B transport

**Path 1 (`io.popen` → installed `playr` binary → `--json`), GO.**
Ship `descriptor()` + `meta_changed()` stub from day one, poll
`get_selection()` from Play/Next buttons, sample playback status
asynchronously, and embed a real pure-Lua JSON decoder instead of the
spike's pattern scraper. Keep Path 2 (`vlc.stream` + localhost HTTP) as
a proven fallback in case a future VLC build removes `io.popen`.
