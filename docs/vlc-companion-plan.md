# VLC companion GUI plan

Idea (user, post-1.6.0): search from inside a graphical window
instead of the terminal, with VLC doing playback. playr's Rust core
(search engines, embedded torrent engine + VPN gate, history,
position capture) is the backend; the GUI is a search bar + results
list + play controls on top of it. The user chose the companion-GUI
shape over a VLC Lua extension (that would be the lightweight
alternative; recorded in docs/handoff.md candidates).

Machine facts verified 2026-12-12 on the dev box: Wayland session
(Hyprland), libvlc 3.0.24 runtime + headers (`/usr/include/vlc`,
pkg-config `libvlc` = 3.0.24), Qt 6.12 + CMake present, VLC 3.0.24
binary. MSRV/pins of the Rust core are unaffected unless noted.

## The embedding decision (Phase 0 decides, with evidence)

Shape A — embedded video (libvlc in the GUI window):
True "VLC with a search bar". Blocker risk: Wayland. libvlc 3.x has
no public API to render into a foreign native Wayland surface; the
standard pattern is an XWayland child window (Qt
`QWindow::fromWinId` / X11 window id) with scaling/decoration/
fullscreen quirks. Also needs new backend modes in playr:
torrents (embedded librqbit engine) and merged yt-dlp streams
cannot be resolved to a plain URL (`--print-url` exits 2 for
merge-needed), so playr would need a `serve` mode that starts
playback machinery, prints a localhost URL, and stays alive until
killed. Toolkit realistically Qt Widgets/C++ (standard libvlc
embedding examples; Rust GUI toolkits cannot host a native video
surface on Wayland).

Shape B — GUI searches, `vlc` binary plays (lean):
No embedding. The GUI window sits beside VLC; picking a result
runs the existing playr play path (launches/controls the vlc
binary; oldrc RC socket already captures position — pause/stop/
seek commands go over the same socket). Needs only structured
search output from the backend (`find --json`, Phase 1). Works
identically on Wayland/X11/Windows/macOS; matches "use the vlc
binary"; keeps the repo single-stack if the GUI is Rust
(egui/iced), since the GUI can shell out to the playr binary for
search JSON and playback exactly like a user would.

Phase 0 (spike, one subagent, verdict doc like the v2 spike):
minimal Qt + libvlc embedding PoC on this Wayland box — play a
local file embedded in a QWindow (xcb/XWayland route), check
resize, HiDPI/fractional scaling, fullscreen toggle, and behaviour
under Hyprland tiling. Verdict: EMBED-OK (Shape A viable) or
EMBED-PAINFUL (go Shape B). No product code merges from the spike.

## Phases after the decision

Phase 1 — backend contracts (Rust, subagent tasks, disjoint):
- `playr find <TITLE> --json`: machine-readable match list
  (title, year, season/episode, quality height, engine, seeds,
  and the identifiers `--pick` needs). Text output unchanged.
- Shape A only: `playr serve <TARGET>` mode: resolves/starts the
  target like a normal play (incl. magnets behind the VPN gate and
  merged downloads), prints the localhost/temp URL on stdout,
  serves until killed, never launches a player. Dry-run/error
  behaviour mirrors `magnet()`.

Phase 2 — GUI MVP (toolkit per Shape decision):
- Search field (keyboard-first: `/` focuses, arrows + Enter pick),
  results list from `find --json` (reusing playr's ranking,
  `--season/--episode` and title-token parsing via CLI args the
  GUI constructs), quality cap control.
- Play: Shape B → invoke playr play path (vlc binary);
  Shape A → invoke `serve` mode, hand URL to embedded libvlc.
- Now-playing basics: title, position (existing capture channels),
  pause/stop (Shape B: RC commands; Shape A: libvlc calls).

Phase 3 — integration (main agent):
- `--next` / `--continue` / history list buttons; subtitle
  `--sub-lang/--sub-pick` controls (torrent path).
- Packaging: `.desktop` entry, icon; `playr doctor` reports GUI/
  libvlc capability; `playr setup` unchanged for the core.
  (Omarchy packaging via omarchy-pkgs only if the user wants it in
  the app launcher — separate decision, omarchy-make-app skill.)

## Out of scope

- VLC Lua extension (alternative recorded in handoff; revisit only
  if both shapes fail).
- Forking or patching VLC/libvlc.
- Replacing the terminal CLI (it stays the primary interface; the
  GUI is additive).
- Native VLC plugin (C++ interface module) — disproportionate.
