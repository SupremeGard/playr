# Minimal VLC fork plan (long-term track)

User direction (post-1.6.0): instead of bolting search onto stock
VLC (Lua extension, in flight as the fast MVP), build **our own
minimal VLC** — a forked, pruned VLC whose GUI is the playr
experience: search bar, results, history, next-episode, everything
playr can do, in the player itself. Upstream:
https://github.com/videolan/vlc

This is a long-term track, not a replacement for the Lua extension
(Phase B in docs/vlc-lua-plan.md), which delivers most of the UX
immediately at single-file cost. The fork decision is gated on the
Phase 0 build-feasibility spike below; nothing merges to main from
the spike.

## Base choice (to confirm in spike)

- Fork from upstream `3.0.x` branch: the Qt Widgets interface line
  matching the installed VLC 3.0.24 UX this project already targets
  (oldrc capture exists precisely because of 3.0.x). Build system
  there is autotools (`configure` + make), not meson.
- `master` (VLC 4, QtQuick rewrite) is explicitly NOT the base:
  its UI is being rebuilt upstream, so Qt-widget work invested
  there would be thrown away; revisit only when 4.0 ships.
- Maintenance reality (accepted by choosing this track): rebase
  onto 3.0.x security fixes indefinitely; GPLv2+ terms apply to
  the distributed fork binary (playr MIT code stays MIT upstream,
  the combined binary distributes under GPL — flag for the user
  before any redistribution).

## Minimal profile concept (spike validates)

Keep: libvlc core, Qt interface, file/http(s) access, avcodec/
avformat decode+demux (system ffmpeg libs on Arch), essential
video/audio outputs for Wayland/X11, subtitles.
Disable everything else reachable via configure flags
(`--disable-*` for the long tail: screensaver, notifications,
various codecs/demuxers/services-discovery/plugins we never use).
Success metric for "minimal": configure+build completes, stripped
binary launches and plays a local mkv + an http stream, and the
module count/size is reported vs stock.

## UI integration concept (spike identifies hook points)

Add a playr search panel to the Qt interface
(`modules/gui/qt/`: main interface, dialogs, playlist widgets —
exact files cited by the spike). Backend coupling v1 is the SAME
subprocess contract as the Lua extension — `playr find --list
--json`, `history --json`, `--serve`/`--print-url` transports —
so no Rust FFI/staticlib work is needed to prototype; the panel
is Qt widgets calling the playr binary and feeding chosen items
to the playlist model. A Rust FFI (`libplayr` staticlib) is a
later decision only if subprocess overhead/latency hurts.

**Phase 1 outcome (done, fork commit `3756a70` on
`playr/search-panel` in ~/Projects/playr-vlc):** `PlayrSearchDialog`
(Tools → playr Search…, Ctrl+K) click-verified on Wayland —
search "sintel" → 4 results, history loaded, magnet result played
in-VLC via `playr --serve` (serve process confirmed dead on dialog
close). Archive `--print-url` / `--serve-find` paths mirror the
verified magnet path + Lua helpers but were not click-exercised.
Known issue: forked build segfaults on exit (upstream XCB teardown
frames, no playr frames) — pre-existing in copied tree, not from
the panel. Phase 2 next: minimal-profile pruning (module audit
vs stock; first-pass profile was NOT smaller than stock).

**Phase 2 outcome (done, fork `25fcb1f`):** −36% stripped plugins
vs stock (262 vs 331, 9.2M vs 14.4M), panel+playback verified.
**Exit-segfault root-caused & fixed (fork `744ba15`, merged
`27b61c5`):** double delete — the panel was the only
DialogsProvider-killed singleton parented to MainInterface, which
`ThreadPlatform` deletes before `DialogsProvider::killInstance()`;
fix is `NULL` parent in the ctor. Post-fix matrix (no panel /
panel / searched / magnet-played, clean Ctrl+Q): all exit 0, no
new coredumps (independently re-verified).

## Phase 2 contract — pruning spike (fork branch playr/minimal-profile)

Baseline (spike): 324 vs 314 distinct modules, 329 vs 334 plugin
.so, 15M vs 15M stripped (stock system VLC). Goal: a reproducible
minimal configure that is materially smaller, with core playback
and the playr panel intact.

1. Inventory: `vlc --list` (built fork) vs system `vlc --list`;
   categorize every module keep/drop with rationale (must-keep:
   qt, libvlc core, avcodec/avformat/swscale, file/http(s) access,
   wayland/xcb outputs, pulse/alsa, subtitles, hotkeys;
   drop-candidates: screensaver, notifications, skins2, ncurses,
   smb/sftp/nfs/upnp/microdns, dvd/bd, capture (v4l2/screen/vnc),
   sout/vlm streaming, lua (native panel replaces it), and the
   long tail of codec/demux/visual extras).
2. Extend the configure flag set iteratively (each rebuild
   `make -j12`), recording failures verbatim; save the final exact
   recipe as `playr-configure.sh` in the fork root (committed).
3. Measure after each round: module count (`vlc --list | wc -l`
   style, stating method), plugin .so count, stripped size
   (`strip` copies to /tmp for measurement only — never strip the
   build tree in place), binary sizes. Compare vs spike baseline
   AND system stock, both stated.
4. Verify final build: dummy-vout/aout play local mp4 + http
   stream (ffmpeg-generated fixtures in /tmp), offscreen Qt launch,
   and panel still opens under Wayland (Ctrl+K screenshot, same
   Hollyland-focus method as Phase 1 — report precisely what's
   verified).
5. Commit on fork branch `playr/minimal-profile`:
   `playr-configure.sh` + `PLAYR-PRUNING.md` (audit table,
   per-round measurements, final numbers, regressions/known-losses
   list — e.g. no DVD menus, no screen capture — explicit).
   No source changes expected; if pruning forces any, minimal and
   called out. Findings doc carried to main docs-only afterwards
   by main agent.

## Phase 3 contract — packaging spike (fork branch playr/packaging)

Fork is now durable: `SupremeGard/vlc` on GitHub (fork of videolan),
`playr/minimal-profile` pushed (tip `27b61c5` incl. panel, pruning,
crash fix). Remote layout in the local clone: `origin` =
SupremeGard/vlc, `upstream` = videolan/vlc.

Deliverable: `playr-package.sh` in the fork root (committed) that
produces an installable bundle `playr-vlc-3.0.25-linux-<arch>.tar.gz`:
incremental `make`, `make install DESTDIR=<stage>`, layout
`bin/playr-vlc` (renamed installed binary), `lib/`, `share/`
(desktop entry Name=playr-vlc Exec=playr-vlc Icon=playr adapted
from playr's packaging/playr-gui.desktop, icon from playr's
packaging/playr.svg), bundle README (run instructions incl.
PLAYR_BIN/sibling playr requirement, known losses from pruning,
GPL + upstream commit provenance). Script idempotent (cleans its
own stage dir under /tmp/opencode). Tarball itself NOT committed:
path + sha256 + sizes reported.

**Phase 3 outcome (done, fork `1dec0ac` → merge `94517e6`, pushed
to SupremeGard/vlc):** relocatable bundle via `$ORIGIN` RUNPATH
rewrite (no reconfigure): 3.6M tarball / 12M expanded, 260 plugins,
extracted-bundle smoke pass (--version reports fork commit, panel
renders + history loads, clean quit no new coredump). Tarball
sha256 `17444be7…b365a0` (rebuild anytime via `./playr-package.sh`).
Smoke the EXTRACTED bundle:
--version, offscreen launch, Wayland panel open (Ctrl+K) +
screenshot, clean Ctrl+Q exit 0 with no new coredump.

## Phase 0 — build feasibility spike (one subagent, /tmp build)

1. Shallow-clone `3.0.x` to /tmp; obtain build tools without sudo
   if possible (pip --user meson/ninja are NOT the 3.0.x path —
   autotools: check autoconf/automake/libtool/gettext presence;
   report exactly what's missing).
2. Attempt a minimal `./configure` (record full flag set + every
   missing-dependency error verbatim); then a timeboxed `make -j`
   attempt. Report: configure verdict, build progress reached,
   wall time, binary size(s) produced if any, `vlc --version` from
   the built tree if it links.
3. Map the Qt hook points (files/functions) for: adding a dock/
   dialog/panel, a search text field + results list, feeding items
   to the playlist, and where engine search results would render.
   Cite paths.
4. Verdict doc: BUILD-FEASIBLE (with the exact recipe + time) /
   BUILD-PAINFUL (blockers listed) — committed as
   `docs/minimal-vlc-spike-findings.md` on the spike branch.

## Later phases (only if spike says feasible)

Phase 1: search panel prototype in the fork (subprocess backend),
screenshot-verified on Wayland. Phase 2: minimal-profile pruning +
module audit. Phase 3: packaging (AppImage/tarball; Arch PKGBUILD
only if user wants omarchy-pkgs), upstream-rebase runbook in docs.
Each phase gets its own plan + subagent distribution per standing
workflow; the fork lives in its own repo (videolan fork under the
user's GitHub), playr main repo only tracks the integration
contract + findings.

## Known bug: fork segfaults on clean GUI quit (fix spike launched)

Three coredumps (`vlc-static`, 04:43/04:44/05:04) in Qt plugin
teardown during `libvlc_release` → `vlc_module_unload` (main thread)
plus a null-call on a Qt XCB thread. Diagnosis: fork-only, clean-quit
path after panel use; exact function unsymbolized (no debug info in
current build). Fix spike: rebuild qt plugin with `-g`, reproduce via
Ctrl+Q after panel use, gdb the core, patch the teardown lifetime
(likely panel singleton/QProcess vs module unload order), verify
clean exit. Branch `playr/crash-fix` in the fork.

## Phase 1 contract (local fork prototype, user-approved)

Fork home: `~/Projects/playr-vlc` (copy of the spike's built tree,
base commit `9101544` on upstream `3.0.x`, branch
`playr/search-panel`). No GitHub remote yet; commits stay local
until the prototype works. Hook map: `docs/minimal-vlc-spike-findings.md`
(DialogsProvider slot + menus.cpp entry, mirror NetOpenPanel,
play via `Open::openMRLwithOptions`, Makefile.am/moc wiring).

Deliverable: `dialogs/playrsearch.{hpp,cpp}` panel —
query line edit, quality combo (Auto + presets), season/episode
fields, Search button running `playr find --list --json` (+controls)
via QProcess (binary: $PLAYR_BIN > sibling of vlc binary > PATH),
results QListWidget (describe text; secondary engine/quality/seeds
in status on selection), Play on double-click/Enter/button:
archive/direct → `playr find --pick N --print-url` → 
`openMRLwithOptions(b_start=true)`; magnet/page →
`playr find --serve-find --pick N` QProcess kept alive, read
URL+PID lines, play URL, kill pid on next play/close; fallback →
detached `playr find --pick N`. Next episode / Continue buttons
(detached spawn). History list (`playr history --json` on open +
Refresh; row play: movie by title, episode via find
--season/--episode, detached). Build: incremental `make -j12` in
the already-configured tree; run built `./vlc` under Wayland,
screenshot the open dialog (grim), report honestly what was click-
verified vs only launch-verified. GPL file headers matching
neighbouring dialog files; follow VLC Qt style (signals/slots,
_tr(), settings via QVLCDialog where apt).

## Out of scope

- VLC 4/master rebasing work.
- Rewriting VLC UI in QtQuick/Rust.
- Shipping the fork before the Lua MVP has users (sequencing
  decided with the user after the spike).
