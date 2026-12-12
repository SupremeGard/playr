# Minimal VLC 3.0.x build feasibility — spike findings

Phase 0 spike for `docs/minimal-vlc-plan.md`. Build was done entirely in
`/tmp/opencode/vlc-spike-src` (not committed, not pushed); this doc is the
only artifact committed on branch `spike/minimal-vlc-build`.

## Verdict: BUILD-FEASIBLE

A clean, minimal-ish `./bootstrap && ./configure && make -j12` of upstream
`3.0.x` completed **with zero installs** on this machine, and the built
binary plays files. No dependency gap blocked the build. The one real
caveat is sizing (below): this first-pass profile is *not yet smaller*
than stock, because most optional modules auto-enable when their dev
libraries are present on a developer machine. Pruning to a genuinely
minimal profile is Phase 2 work, not a build blocker.

## Evidence

| Item | Value |
|---|---|
| Upstream clone | `git clone --depth 1 --branch 3.0.x https://github.com/videolan/vlc.git`, 163M, ~4s |
| Commit | `910154452127725ebf32ae10a428deadf20e93d2` (`macos: codesign: only enable the hardened runtime on executables`) |
| Version reported | VLC **3.0.25** Vetinari (`AC_INIT(vlc, 3.0.25)` in `configure.ac:8`; branch head is post-3.0.24, no tag fetched in shallow clone) |
| Machine | 12 cores, 62G RAM, ~30G free in /tmp, gcc 16.2.1, Qt 6.12.1, ffmpeg 9.1 libs (libavcodec 63.24.100) |
| Tools present | autoconf 2.73, automake 1.20, libtool 2.6.2, gettext 1.0 (autopoint), pkg-config 3.0.11, flex 2.7.9, bison 3.8.2, cmake/qmake6 — **meson/ninja absent and irrelevant** (autotools) |
| `./bootstrap` | **OK, 18s**, exit 0 ("Successfully bootstrapped"). flex/bison needed (webvttCSSLexer/Grammar.c are generated, not in git) and present |
| `./configure` | **OK, 19s**, exit 0, reaches summary (`version: 3.0.25 … vlc aliases: cvlc rvlc qvlc`) |
| `make -j12` | **OK, 3m55s** (04:25:18→04:29:13), exit 0, 4050 log lines, no compile errors (only upstream warnings) |
| Built `--version` | `VLC version 3.0.25 Vetinari (9101544)` |
| File playback | `timeout 30 ./vlc -I dummy --vout=dummy --aout=dummy --play-and-exit tiny.mp4` → exit 0, `main playlist: end of playlist, exiting` (tiny.mp4 = ffmpeg lavfi testsrc+sine, x264/aac, 30K). `-vv` log confirms `access=filesystem`, demux `mp4` |
| HTTP playback | same command against `python3 -m http.server` on 127.0.0.1 serving tiny.mp4 → exit 0, end of playlist |
| Qt UI launch (headless) | `QT_QPA_PLATFORM=offscreen timeout 20 ./vlc -I qt --play-and-exit tiny.mp4` → exit 0. Only warning: `qt interface error: Unable to load extensions module` (expected: lua disabled). Log also shows VDPAU hw-decoding via avcodec |
| Qt version used | **Qt6**, via the qmake path (see below), not Qt5 |

Blend-chroma warnings (`blending YUVA to VDV0 failed`) during dummy-vout
playback are expected dummy-output noise, not failures (exit 0 both runs).

## Exact recipe (reproduced end-to-end)

```sh
git clone --depth 1 --branch 3.0.x https://github.com/videolan/vlc.git /tmp/opencode/vlc-spike-src
cd /tmp/opencode/vlc-spike-src   # at 910154452127725ebf32ae10a428deadf20e93d2 — pin this
./bootstrap
./configure --disable-lua --disable-nls --disable-sout --disable-vlm \
  --disable-live555 --disable-dvdread --disable-dvdnav --disable-bluray \
  --disable-v4l2 --disable-screen --disable-vnc --disable-skins2 \
  --disable-ncurses --disable-upnp --disable-microdns --disable-smbclient \
  --disable-sftp --disable-nfs --disable-decklink \
  --enable-qt --enable-avcodec --enable-avformat --enable-swscale \
  --enable-gnutls --enable-xcb --enable-wayland --enable-pulse --enable-alsa \
  --prefix=/tmp/opencode/vlc-spike-install
make -j12
./vlc --version
```

Notes:

- `--enable-wayland` is accepted and builds (help text still says
  "Incomplete Wayland support (default disabled)").
- Keeping `--enable-gnutls` gives https access via the `gnutls` transport
  (visible in `./vlc --list`); http/file access are core modules.
- The build tree is ~581M (unstripped objects); a stripped plugin set is
  ~15M (see Sizes). `make install` into the scratch `--prefix` was not run
  (binaries run fine from the build tree via libtool wrapper `vlc` →
  `bin/vlc-static`).

## Qt 6 on 3.0.x — the key finding

At this commit, `configure.ac:3967-4113` supports **both** Qt5 (via
pkg-config `Qt5Core/Qt5Widgets/Qt5Gui/Qt5Svg`, line 3976) and Qt6 (via
`qmake6` + `modules/gui/qt/qt6.pro`, lines 3990-4092: it generates
`qmake-qt`/`qmake-common.mk`, extracts `QT_LIBS`/`QT_CFLAGS`, sets
`qt6_configured=yes` when `QT_VERSION` major is 6). Gtk/Qt5 is *not*
required. Configure log highlights (verbatim):

```
checking for Qt5Core >= 5.5.0 Qt5Widgets Qt5Gui Qt5Svg... no
checking for qmake6... /../bin/qmake6
configure: using /../bin/qmake6
checking for Qt libraries... yes
checking for moc... /usr/lib/qt6/moc
checking for rcc... /usr/lib/qt6/rcc
checking for uic... /usr/lib/qt6/uic
checking for Qt GUI private... yes
```

Two quirks worth knowing (both harmless here):

1. `moc`/`uic`/`rcc` are **not on PATH** (no `qt6-tools` package;
   `/usr/lib/qt6/bin/` has qmake6 etc. but no moc/uic/rcc). They live at
   `/usr/lib/qt6/moc|uic|rcc` (from `qt6-base`) and configure finds them
   via the Qt host dirs from the qmake query. Building worked, but if
   configure is ever run with a different Qt layout, `qt6-tools` (Arch)
   is the package that provides moc/uic/rcc/linguist on PATH.
2. `qmake6` detection reports `/../bin/qmake6`: the `AC_PATH_PROGS`
   fallback is `["${CONTRIB_DIR}/../bin:$PATH"]` with default value
   literally `qmake6`, and with an empty contrib dir the reported path is
   the root symlink `/bin/qmake6 → ../lib/qt6/bin/qmake` (i.e.
   `/usr/lib/qt6/bin/qmake`). Works on Arch's layout; on a fork
   maintenance basis, ensure `qmake6` is on PATH (it is: `/usr/bin/qmake6`)
   and sanity-check the "using …" line.

If the fork instead pins the exact `3.0.24` tag, Qt6 support must be
re-verified at that tag — this spike validated branch head
`9101544` (reports 3.0.25). Pinning that commit is the recommendation.

## Dependency gaps

**Blocking gaps: none.** Nothing was installed (`sudo`/`pacman` untouched).
Everything needed for bootstrap/configure/build was already present.

Configure warnings (all optional modules gracefully disabled, verbatim
categories): `libopencv`, `libcddb`, `freerdp`, `libsidplay2`, `shine`,
`libpostproc`, `spatialaudio`, `fluidlite` (libfluidlite), `aribb24/25`,
`kate`, `SDL_image`, `libgoom2`, `libprojectM`, `libvsxu`,
`libplacebo >= 0.2.1 < 6 … no`, and `./configure: line 69089: kde4-config:
command not found` (kde solid detection only). If Phase 2 wants any of
those modules manually, Arch names are the obvious ones (`opencv`,
`libcdio`/`libcddb`, `freerdp2`, `libsidplay2`/`sidplayfp`, `libshine`,
`libpostproc` (ffmpeg), `libplacebo`, …) — none are wanted for the
minimal profile.

Packages that *were* load-bearing and are already installed: `autoconf`,
`automake`, `libtool`, `gettext`, `flex`, `bison`, `pkgconf`,
`qt6-base` (+`qt6-svg`), `ffmpeg` (libavcodec/libavformat/libavutil/
libswscale/libswresample all found), `gnutls`, `libpulse`, `alsa-lib`,
`libxcb`/`libx11`, `wayland`, plus the long auto-detected tail (taglib,
libsecret, libnotify, chromaprint, protobuf, srt, rist, …).

## Sizes and module counts vs system VLC 3.0.24

Built tree (`make -j12`, unstripped, `-g` debug_info present):

| Artifact | Built | System |
|---|---|---|
| `bin/vlc` (libtool wrapper) + `bin/vlc-static` | 6.2K + 46K | `/usr/bin/vlc` 15K |
| `lib/.libs/libvlc.so.5.6.1` | 662K (152K stripped) | 163K |
| `src/.libs/libvlccore.so.9.0.1` | 4.4M (1.1M stripped) | 1.1M |
| `modules/.libs/libqt_plugin.so` | 75M (3.8M stripped) | 3.7M |
| Plugin `.so` files | 329 files, 154M unstripped / **15M stripped** | 334 files, **15M** |
| Distinct module names (`vlc --list`) | **324** | 314 |

Honest read: **the first-pass minimal profile is not smaller than stock.**
Disabling lua/sout/vlm/skins2/ncurses/upnp/etc. removed the system-only
names (lua, the sout/rtsp chain, …) but this dev machine auto-enables
many extras Arch's package disables (aom, gstdecode, jack, fluidsynth,
freetype/svg decoders, caca, mtp, zvbi, …) — hence 324 vs 314.
Getting a real size win needs the deliberate Phase 2 pass: explicit
`--disable-*` for every auto-detected extra, then a module audit
(`vlc --list` diff). Expect the win from dropping decode/demux/vout
long-tail, not from the core.

## Qt hook map (for the Phase 1 search panel)

All paths under `modules/gui/qt/` in the clone at `9101544`. Line numbers
are at that commit.

### Main interface construction

- `qt.cpp:451` `Open()` / `:606` `DialogsProvider::getInstance(p_intf)` /
  `:627-636` `new MainInterface(p_intf)` stored as `p_sys->p_mi`.
- `main_interface.cpp:97` `MainInterface::MainInterface(intf_thread_t*)`:
  menu bar via `VLCMenuBar::createMenuBar` (:163), central widget via
  `createMainWidget(settings)` (:167), then InputManager connects.
- `main_interface.cpp:462` `createMainWidget()`: builds a `QVBoxLayout`
  (`mainLayout`), central `QVLCStackedWidget` `stackCentralW` (bg cone +
  embedded `VideoWidget`, :473-498), `inputC` (:508), `controls` (:506-513).
  **A docked search panel most naturally goes either as another widget in
  this layout, as a new page in `stackCentralW` alongside
  bg/video/playlist, or as a QDockWidget sibling of the playlist.**
- `main_interface.cpp:1027` `createPlaylist()`, `:1040` `togglePlaylist()`,
  `:1083` `dockPlaylist(bool)`: the playlist dock/undock pattern to copy —
  `PlaylistDialog` is a singleton dialog whose inner widget is exported
  (`exportPlaylistWidget()`) into the central stack when docked and
  re-imported into the dialog when floating. A playr panel can mirror
  exactly this (see `dialogs/playlist.{hpp,cpp}` `getInstance`).

### Dialogs — structure and patterns

- `dialogs/` holds one `QDialog`/`QVLCDialog` per feature
  (`open`, `openurl`, `playlist`, `bookmarks`, `preferences`, `epg`,
  `messages`, `errors`, `sout`, `convert`, `help`, `gototime`, `toolbar`,
  `mediainfo`, `plugins`, `vlm`, `firstrun`, `podcast_configuration`,
  `fingerprintdialog`, `external`, `extensions`, `extended` — each
  `.cpp/.hpp`, plus generated `.moc.cpp`).
- `dialogs_provider.{hpp,cpp}` is the singleton dispatcher
  (`DialogsProvider::getInstance` at `dialogs_provider.hpp:70-75`; the
  `DialogEvent` switch dispatching `INTF_DIALOG_*` ids at
  `dialogs_provider.cpp:153-231`, e.g. `INTF_DIALOG_NET → openNetDialog()`
  at :162-163; per-dialog slots like `openNetDialog()` at :457). New
  dialogs get a slot here + a menu action.
- `menus.cpp:369` example (`Open &Network Stream…`, `Ctrl+N` →
  `SLOT(openNetDialog())`): the pattern for adding a "playr Search" menu
  entry/shortcut via `addDPStaticEntry`.
- Base class: `QVLCDialog` (`util/qvlcframe.hpp:253`) handles
  settings persistence (`getSettings()->value("…")`).

### Closest analogue: "open network stream" → search→play

- `dialogs_provider.cpp:457-460` `openNetDialog()` →
  `OpenDialog::getInstance(p_mi, p_intf)->showTab(OPEN_NETWORK_TAB)`.
- `dialogs/open.{hpp:57,cpp:43,65}` `OpenDialog` (tabbed: file/disc/net/
  capture panels), `getMRL()` :231, `play()` :359, `enqueue(bool)` :365.
- `components/open_panels.{hpp:147,cpp:650}` `NetOpenPanel`: a
  `QComboBox` URL field (`ui/urlComboBox`, `ui/open_net.ui`) emitting
  `mrlUpdated(QStringList, QString)` on text change (:713-734) — the
  direct template for a search field emitting a chosen MRL.
- `dialogs/open.cpp:390`: items are played/queued via
  `Open::openMRLwithOptions(p_intf, mrl, &optionsList, b_start, b_pl)`.

### Feeding items to the playlist (the playr-relevant API)

Do **not** append to the Qt model directly. `PLModel`
(`components/playlist/playlist_model.{hpp,cpp}`) is a view over
`playlist_t`: its ctor (`playlist_model.cpp:51-71`) connects to
`MainInputManager::playlistItemAppended` → `processItemAppend` (:628) and
`playlistItemRemoved` → `processItemRemoval` (:622), and
`rebuild()` (:667) mirrors the core playlist tree (used for drag-drop via
`dropAppendCopy` :174). The model updates itself when the core playlist
changes.

So the panel should call the same helper the dialogs use:

- `recents.{hpp:46,cpp:183}` `Open::openMRL(p_intf, mrl, b_start, b_playlist)`
  and `:191` `Open::openMRLwithOptions(p_intf, mrl, options, b_start,
  b_playlist, title)`, which at `recents.cpp:215` calls
  `playlist_AddExt(THEPL, mrl, title, b_start, …, VLC_INPUT_OPTION_TRUSTED,
  b_playlist)` and records recents when played. `b_start=true` plays now,
  `false` enqueues. This is the one-call "search result → play" path
  (also used at `dialogs_provider.cpp:785` and `playlist_model.cpp:1037`).
- Access to the model when needed (filtering, selection):
  `PLModel::getPLModel(p_intf)` (`playlist_model.hpp:64` area; used in
  `menus.cpp:1127`, `components/playlist/playlist.cpp:95`); its
  `filter(const QString&…)` (:883) is even a precedent for in-Qt search text.

### Wiring a new panel (build-system checklist)

`modules/gui/qt/Makefile.am`: add the new `.cpp/.hpp` to
`libqt_plugin_la_SOURCES` (dialogs listed at :61-95 area, e.g.
`dialogs/open.cpp` :76, `components/open_panels.cpp` :95), add the
generated `*.moc.cpp` to `nodist_libqt_plugin_la_SOURCES` (:171-202 area,
comment at :1-7 explains the recipe), and add any `.ui` to the UI list
(`.ui`/uic handled by the suffix rules; `ui/open_net.ui` is the NetOpenPanel
precedent). Then `./bootstrap` is *not* needed for a normal rebuild if
`Makefile.am` changes are picked up by `automake` — in practice re-run
`./bootstrap` (18s) or `autoreconf` after editing `Makefile.am`.

## Phase 1 effort estimate (search panel prototype)

With the subprocess contract (`playr find --list --json` etc.):

- **Dialog/panel prototype (recommended shape):** new
  `dialogs/playrsearch.{hpp,cpp}` (or a `components/` panel mirroring
  `NetOpenPanel`), `QLineEdit` + `QListWidget`, `QProcess` running the
  playr binary, double-click/Enter → `Open::openMRLwithOptions(…,
  b_start=true)`, plus a `DialogsProvider` slot + menu entry. **~0.5–1 day**
  including Makefile.am/moc wiring and the first successful build
  (incremental rebuild of the qt plugin is minutes).
- **Docked panel in main window** mirroring `dockPlaylist`:
  **+0.5 day** over the dialog (stack widget page, settings persistence,
  Wayland reparent caveats noted at `main_interface.cpp:1096-1101`).
- **Screenshot verification on Wayland** (the plan's Phase 1 gate):
  budget a few build/launch iterations; offscreen Qt already proven to
  launch the built plugin, so this is a UX/debug loop, not a build risk.
- Phase 2 (real minimal pruning + module audit) is the unbounded-feeling
  part: enumerate `--disable-*` against `vlc --list` output iteratively.
  Estimate 1–2 days to beat stock size materially.

Total Phase 1: **~1–2 days** of focused work. Build risk is low; the
main unknowns are UX (dock layout on Wayland) not compilation.

## Caveats / follow-ups for the main session

1. Pin fork base to commit `910154452127725ebf32ae10a428deadf20e93d2`
   (branch `3.0.x` at spike time, reports 3.0.25). Re-verify Qt6 if
   pinning the `3.0.24` tag instead.
2. Qt6 configure depends on Arch's `/usr/lib/qt6/{moc,uic,rcc}` +
   `/usr/bin/qmake6` layout (see quirks above). On other distros,
   `qt6-tools` on PATH is the safe requirement.
3. "Minimal" is not achieved by this configure alone (324 vs 314 modules,
   equal stripped plugin size). Phase 2 pruning is required before
   claiming a size win; the `--disable-*` list above is a starting point.
4. GPLv2+ applies to the combined fork binary (per plan); unchanged.
5. Spike artifacts/logs live in `/tmp/opencode/vlc-spike-src` and
   `/tmp/opencode/vlc-spike-logs/` (configure1.log, build1.log,
   play-vv.log, play-http.log, play-qt-offscreen.log, modules-*.txt) —
   deliberately not committed.
