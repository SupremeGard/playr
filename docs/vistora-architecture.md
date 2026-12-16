# VISTORA — architecture & Phase 1 inspection

VISTORA is the GPUI desktop front-end for `playr` ("Your movies. Your streams.
One player."). This document is the Phase 1 deliverable: what exists, what is
reused unchanged, how the GPUI app is layered on top, and what to watch.

## Current architecture (playr backend, unchanged)

Flat capability modules in `src/` behind a thin `lib.rs` seam. Only
`cli`, `error`, `media`, `player`, `util`, the `run`/`Error`/`Result`
re-exports and — with `--features vistora` — `vistora::run` are `pub`;
every engine module (including `backup` and `embedded`) is `pub(crate)`,
and the whole VISTORA tree beneath `vistora::run` is private (the
`#[doc(hidden)]` `vistora::test_api` module, only under the
`vistora-tests` feature, is the only other reachable surface). The
library never calls `process::exit` and
never installs a `tracing` subscriber (`main.rs` owns that). Errors are one
`thiserror` enum with documented exit codes. Everything is synchronous and
blocking — there is not one `async fn` in the crate; network (ureq), process
spawning (yt-dlp/player/ffmpeg) and filesystem walks all block the caller.

| Module | Reused for | Blocking? |
| --- | --- | --- |
| `media.rs` | target classification (`is_url`, `is_magnet`, `is_direct_media`, `is_existing_path`), `Height` caps | pure (path probe excepted) |
| `engine.rs` | ordered search registry: Knaben → torrent group (YTS/1337x) → archive fallback, ranking/caps re-applied | network |
| `search.rs` / `torrent.rs` / `knaben.rs` | `Hit`/`HitSource`/`Source`, `best_source` resolution | network |
| `library.rs` | `directories()` (`--library`/`PLAYR_LIBRARY`/`~/Videos|Movies|Downloads`), filename scoring walk | filesystem |
| `history.rs` | JSON dedup history, `latest()`, resume positions, subtitle prefs | filesystem (tiny) |
| `tvmaze.rs` | show/episode metadata, season rollover for `--next`, 7-day disk cache | network (cached) |
| `embedded.rs` + `embedded/` submodules | librqbit magnet playback over a localhost range server; **VPN fail-closed gate `ensure_vpn`** (split into magnet/VPN/pick/range/session/subtitle/subtitle-pick modules) | network+process, owns a tokio runtime |
| `player.rs` | `Player::parse/build*/play*` (VLC/mpv), mpv-IPC position capture | process (blocks until exit) |
| `ytdlp.rs` / `tools.rs` | yt-dlp probe/fetch/download; managed checksum-verified tool copies | process+network |
| `run.rs` + `run/` submodules | CLI orchestration (`run(cli)` dispatch in `run.rs`; setup/doctor/history/find/serve/record/moderation/playback/pipe/temp in `run/` submodules), the only sanctioned playback path today | everything |

The VPN gate lives in `embedded::ensure_vpn` and is enforced by `run::magnet`
and `run::serve_magnet_run` *before* any torrent traffic. `play_magnet` /
`serve_magnet` themselves do **not** check it — a caller that skips
`ensure_vpn` bypasses fail-closed entirely.

## Decision: in-process service layer (not Shape-B subprocess)

The former frozen `playr-gui` shelled out to the `playr` binary
(`find --list --json`, `history --json`, …) until it was removed (see
the 2026-12-16 decision below). VISTORA instead links the
library and calls the backend through services, because the brief requires
reusing `search/engine/library/history/tvmaze/embedded/player/ytdlp/tools/run`
directly, and the CLI contract cannot list the local library or return
structured history beyond `--json`. Trade-offs accepted and tracked below
(tokio-in-process, dual GUI/backend builds). If linking proves untenable on
a platform, the service layer is the seam to swap for the subprocess
contract — UI code must never bypass it.

## Decision (2026-12-16, issue #88): remove the frozen egui front-end

**Status:** Accepted (user decision, 2026-12-16). Removal over keeping
or deprecating.

**Context.** Two GUI front-ends were built and CI'd in parallel: the
frozen egui `playr-gui` (`src/bin/playr-gui.rs`, feature `gui`, pinned
`eframe =0.32.0`, shelling out to the `playr` CLI) and VISTORA
(`src/vistora/**`, feature `vistora`, GPUI via gpui-kit), the active
front-end. Keeping both split dependency, CI, packaging, and
documentation cost across two user interfaces doing the same job, and
the egui binary was explicitly frozen — no owner, no new features —
while still pulling the whole eframe/egui/glutin/winit subtree into
`Cargo.lock` and the supply-chain graph.

**Decision.** Remove the egui front-end entirely: delete
`src/bin/playr-gui.rs`, the `gui` cargo feature, the `eframe`
dependency, `packaging/playr-gui.desktop`, and the CI `gui` job.
VISTORA (GPUI) is the sole GUI. The CLI, the library, VISTORA, and the
in-VLC Lua extension are unchanged.

**Alternatives considered.**

- *Keep `playr-gui` as a supported feature* — rejected: it would need
  an owner and full maintenance (pins, CI, docs) for a frozen duplicate
  of VISTORA.
- *Advisory deprecation* — rejected: a deprecated-but-built binary
  keeps the dependency/CI/docs cost indefinitely (zombie code) with no
  migration benefit, since no code depends on it and VISTORA already
  covers the GUI role. The former implementation remains available in
  git history if ever needed.

**Consequences.**

- Breaking for anyone building `--features gui` / the `playr-gui`
  binary: both no longer exist (recorded under `Removed` in
  `CHANGELOG.md` `[Unreleased]`; the crate follows 0.x semantics per
  the changelog head, so a minor bump may break).
- The eframe/egui/glutin/winit subtree leaves `Cargo.lock`; the
  `librqbit` and gpui pins are untouched.
- CI loses the `gui` job; packaging and docs no longer reference the
  egui binary. No persisted state was produced exclusively by
  `playr-gui` (it shelled out to the CLI and shared its state files),
  so no data migration is needed.

## Proposed GPUI architecture (as implemented)

One capability folder, `src/vistora/`, gated by the non-default `vistora`
feature; the binary is a three-line shim (`src/bin/vistora.rs` →
`playr::vistora::run()`). No global `models/`/`views/` tree: each capability
owns its model, view and service slice.

```
src/vistora/
├── mod.rs            bootstrap: application(), init, theme, keybindings, window
├── theme.rs          VISTORA palette -> Theme::update (the only rgb() site)
├── navigation.rs     Page enum, actions!, key contexts
├── app.rs            VistoraView (shell fields + extracted `*_ctl` cluster states), PageHandlers and root Render
├── app_boot.rs       input/form constructors, controller-state construction and boot sequence (issue #126)
├── app_events.rs     shell events, keyboard/pointer routing, fullscreen sync, navigation and palette (issue #126)
├── app_handlers.rs   page/shell handler builders (issue #126)
├── app_helpers.rs    pure shell helpers (issue #126)
├── app_loading.rs    search, catalog/library loads, details hydration and collection actions (issue #126)
├── app_persistence.rs off-thread user-action persistence helpers (issue #112)
├── app_playback.rs   playback routing, serve/remux/embedded-session lifecycle and external handoff (issue #126)
├── app_player.rs     player commands, IPC/polling, snapshots, Up-Next and episode navigation (issue #126)
├── app_profiles.rs   profiles, PIN gate/panel, settings seeding and storage actions (issue #126)
├── app_render.rs     page-render shell methods (issue #126)
├── accessors.rs      test-accessor getters (issue #104)
├── persistence.rs    coalescing off-thread persistence queue (issue #112)
├── player_snapshot.rs  bridge player snapshot parse/reconcile + gesture dedup
├── player_shell/     player shell state slices: autoplay, chrome, fallback, fullscreen, prefs, snapshot (issue #99)
├── state/            13 extracted cluster-state modules (`*_state.rs`, issue #127):
│                     collections_state.rs details_state.rs explore_state.rs
│                     history_state.rs home_state.rs library_state.rs
│                     palette_state.rs player_ui_state.rs profiles_state.rs
│                     search_state.rs settings_form_state.rs trending_state.rs
│                     watchlist_state.rs
├── components/       collections.rs command_palette.rs filter_bar.rs page_chrome.rs
│                     poster_card.rs poster_row.rs sidebar.rs states.rs topbar.rs
├── pages/            home.rs explore.rs search.rs details.rs collection.rs
│                     watchlist.rs history.rs library.rs statistics.rs
│                     settings.rs + settings/, player.rs + player_*.rs
└── services/         mod.rs (domain groups + compatibility aliases, issue #105)
    ├── dto.rs             MediaRef/MediaKind/ExternalIds/kind_label_for,
    │                      ProfileContext, profile_scoped_path
    ├── store.rs           save_json_to (atomic JSON writes + containment)
    ├── test_support.rs    #[cfg(test)] StateHomeGuard, corrupt_backups, env lock
    ├── catalog/           mod.rs + catalog_service/ (folder module: filters,
    │                      genres, presets, source, watched), query_translation.rs,
    │                      search_recents.rs, search_service.rs
    ├── library/           mod.rs + episode_service.rs, library_service/ (folder
    │                      module: directories, duplicates, duplicate_types,
    │                      hashing, index, media_ref, nfo, recently_added, scan,
    │                      search, series; its index.rs is re-exported as
    │                      services::library_index)
    ├── metadata/          mod.rs + artwork_service.rs, metadata_service/
    │                      (folder module: cache, details, model, poster, search)
    ├── personalization/   mod.rs + collections_service.rs, history_service.rs,
    │                      recommender/ (folder module: ids, rank, signals),
    │                      stats_service.rs, watchlist_service.rs
    ├── playback/          mod.rs + playback_decision.rs, playback_service.rs,
    │                      ratings_service.rs, remux_service.rs,
    │                      stream_format_service.rs, subtitle_service.rs
    ├── profile/           mod.rs + profile_service/ (folder module: model, pin,
    │                      store), settings_service/ (folder module: model, paths,
    │                      sanitize, store), storage_service.rs
    └── system/            mod.rs + command_palette.rs, diagnostics_service.rs,
                           error.rs (error::ServiceError / error::Result),
                           report_service.rs, visibility_service.rs
```

Rules enforced by construction:

- UI components receive DTOs (`HistoryItem`, `LibraryItem`, `SearchHitView`,
  `WatchlistItem`); backend types (`Hit`, `HistoryEntry`) never leak into
  render code. The shared primary DTO is `MediaRef` in `services/dto.rs`,
  with structured `MediaKind` + `ExternalIds` as its kind/identity signal;
  sibling persisted DTOs keep a derived `kind_label` string via
  `kind_label_for`. There is no global service instance: callers invoke
  service modules directly, and per-profile store services take an explicit
  `ProfileContext` (the boot-validated profile slug; `None` = default).
- Persistent per-profile JSON stores (watchlist, collections, ratings,
  search recents, command-palette recents, settings) resolve their files with
  `ProfileContext::path` / `profile_scoped_path` — beside the canonical
  history path for the default profile, under `profiles/<slug>/` for a
  named one — and write through `save_json_to`, which checks profile
  containment, creates the parent directory, and atomically renames a
  unique temp file over the target (`owner_only` gives settings its
  `0600` file). History resolves its file via `ProfileContext::history_path`.
  Fallible service operations return
  `error::Result<T>` (`error::ServiceError`: `Io`, `Json`, `Containment`,
  `InvalidProfile`, `IncorrectPin`, `NotFound`, `Message`); the pure
  decision/filter services (catalog, playback decision, query
  translation, recommender, statistics) do no I/O and return plain values.
- Blocking work (network, walks, subprocesses) runs via
  `cx.background_spawn` or a dedicated `std::thread` (playback), never on
  the GPUI main thread; results return as one coherent state update with a
  revision counter so stale searches are dropped.
- Playback goes through `crate::run` with a constructed `Cli` on a thread,
  so the embedded engine, its VPN gate, yt-dlp resolution and history
  recording behave exactly as from the terminal. Metadata hits are never
  labelled playable until playback confirms.
- Theme literals (`rgb(0x…)`) exist only in `theme.rs`; components read
  `cx.theme()` semantic tokens and rem-based helpers.
- No fake data: Home rows come from real history/library/search; empty
  sources render honest empty states. TMDB trending (Phase 3+) needs an API
  key + attribution and is deliberately not stubbed with invented titles.

### Redesign implementation (issue #79, T9)

The approved Figma redesign (T8 gate) is implemented in the shell and
pages as follows. Element ids and handler paths are unchanged throughout;
this was a presentation pass over the existing state machines.

- **Split shell (T9a).** Root render is TitleBar full-width on top, then
  a row: sidebar beside a right column holding the topbar, the command
  palette panel (a layout row, never an overlay over a WebView rect),
  the status strip, and the scrolling page. In OS fullscreen the
  sidebar/topbar are omitted and the column spans the full width, so the
  palette still mounts as a row. Status messages carry a kind
  (`Info` = primary text, `Error` = danger text) set at the error sites;
  info call sites keep the default. `grid_columns` budgets the content
  width (viewport − sidebar lane − page padding) at a 204px pitch, so
  1280px expanded yields 4 columns and the collapsed rail 5.
- **Home & browse states (T9b/T9c).** `empty_state` gained the approved
  panel chrome (secondary/border/radius-lg) via `empty_state_with_icon`
  at the drawn icon sites; the Home hero shows a progress bar under the
  resume chip, poster cards reserve an empty progress slot so spines
  never move, and Continue items are enriched from the hero pool. Card
  bookmark toggles are icon-only with the watch label as tooltip and
  accessibility name; search recents are a wrapped chip row; preset
  delete is named for its preset (`Delete preset {name}`).
- **Danger & details (T9d).** `theme.rs` pins the danger tokens
  (text family at the crate Dark defaults; solid button family red-400
  with background-colour text, AA in every state). Only irreversible
  commit buttons are `.danger()`: collection delete confirm and profile
  delete permanently (via the settings `ActionButtonKind` enum).
- **Player (T9e/T9f).** The transport button row wraps (`flex_wrap`)
  instead of overflowing; `CONTROL_BAR_HEIGHT` (110px, measured from
  the design frame) is only the mid-fade reference — at full chrome the
  bar renders at its natural wrapped height. The seek track's unfilled
  remainder uses the border token (muted equalled the bar background,
  so it was invisible); fill and chapter ticks are unchanged. The
  floating Back button sits on a translucent background scrim so it
  stays legible over bright video.
- **Accepted deltas (no code change).** NavItem rows keep the crate
  28px menu-item geometry (no size variant exists in gpui-component
  0.13.0; the design drew 32px); the topbar keeps its `py_3` paddings
  (≈68px vs the drawn 64px); sidebar section headings keep the crate's
  0.7-opacity label treatment; the TitleBar is the crate component
  as-is, gradient included (the solid fill in the drawings was an
  approximation). Below-fold content (Search Catalog row, Statistics
  activity, Settings tail) remains scrollable in `page-scroll` rather
  than squeezed into the 900px design frame.

### Bold redesign implementation (issue #80, B7)

The nine `figma/bold/` frames (B1–B6, owner-verdicted) replaced the
T9 split shell. `app.rs` restacks the root: the crate `TitleBar`
itself is the 70px global header (`window_controls(false)`, app-drawn
caption buttons), the flat 148px all-caps sidebar sits below it with
a designed 48px collapsed rail, and palette/status are full-width
layout rows. Visible labels are caps at construction (`label()` in
`navigation.rs` is caps/short; `canonical_label()` keeps sentence
case for tooltips, accessible names, and the palette) — buttons
only; headings, tabs, placeholders, tooltips and label fns keep
their case. `format_position` zero-pads minutes (`09:06`).

- **Home/browse (B7c/B7d).** Flush hero (cream PLAY scoped to
  hero/featured actions via `poster_card::cream_button`, scrims from
  `theme.rs` tokens), 246px landscape cards with on-artwork
  progress/badge overlays, typographic no-artwork tile fallback,
  session metrics strip bound to `stats_service`, SEE ALL → Continue
  Watching, duplicate-`InputState` search fields, watchlist tabs
  over persisted `added_at`, history grouped by day with resume
  enrichment, Statistics frame layout over the same counts.
- **Details/Collection (B7e).** Flush hero, cream Play/Play-next,
  80×45 episode tiles (initial fallback), collection header stack.
  Both heroes use `min_h` (not fixed `h`): a flex-column container
  with `justify_end` grows past the design height when the info
  stack needs it; absolute layers fill the grown box.
- **Player (B7f).** Layout transport bar (never an overlay — the
  native WebView occludes GPUI) restyled to the solid
  `PLAYER_BAR_SCRIM` band; CC shows an amber on-state
  (`.selected()` + `.toggled()` + primary instance text) with a
  dynamic "Subtitles on/off" accessible name.
- **Settings (B7f).** Frame heading + PLAYBACK/LIBRARY summary
  panels lead; Profiles, then every retained code section in
  panels, Save after Network. Frame pills map onto code: quality
  = the existing cycle row (`AUTO` iff best-available), Subtitles
  = derived from the subtitle-language field (`OFF` when blank),
  MANAGE/CONFIGURE scroll-and-focus the retained edit rows
  (`ScrollHandle` + `ScrollAnchor`), REVIEW navigates to History.
  Omitted with rationale: Resume (unconditional — no persisted
  toggle), Theme/Accent (no such settings exist).
- **Accepted deltas.** Crate 28px menu rows and topbar-in-header
  geometry stand as drawn-off; window controls are app-drawn
  caption buttons (A′); wide transport bars clip only during the
  mid-fade collapse at narrow widths; hero scrims are two-stop
  (the frames' mid-stops have no GPUI equivalent).

## Required dependencies

- `gpui-kit = "=0.13.0"` (optional, feature `vistora`) — the single GUI
  dependency (`use gpui_kit::*;`, `gpui_kit::component`, `::assets`).
- Nothing else. Existing deps are reused as-is; no new backend crates.

## Compatibility issues (load-bearing)

1. **MSRV is now 1.100** (raised from 1.85 solely for gpui-kit 0.13,
   which needs Rust 1.100+: `gpui-pre-macros` uses post-1.85 std APIs and
   crates.io declares no `rust_version`). `vistora` stays opt-in and
   **never** part of default/release builds — the GUI stack is large and
   platform-specific — but `cargo check/test --locked` at the 1.100 MSRV
   must stay green without the feature. Dependency pins originally chosen
   for 1.85 (`librqbit`, `proptest`) are unchanged and build on
   1.100; relaxing them is optional future cleanup.
2. **In-process tokio.** `embedded` builds its own multi-thread tokio
   runtime and `block_on`s inside it. Playback must run on a dedicated OS
   thread (it does), never on GPUI's executor; expect to keep magnet
   playback behind `run()` rather than calling `serve_magnet` from the UI
   thread.
3. **Non-Linux VPN enumeration.** Linux reads `/sys/class/net`; Windows
   now enumerates adapter names via PowerShell `Get-NetAdapter`
   (fail-closed empty on any failure — note Windows adapter names often
   don't match the `tun*`/`wg*` patterns unless the tunnel is named so).
   macOS still returns an empty list, so the gate fails there unless
   `--allow-no-vpn`.
4. **Windows paths.** `history::resolve_state_home` and
   `library::directories` key off `$HOME`/`$XDG_STATE_HOME`; on Windows
   with no `HOME` they degrade to relative/empty results. Services reuse
   them verbatim for CLI consistency (Phase 8: settings-owned paths).
5. **Release profile.** `opt-level="z"`, LTO, `panic="abort"` apply to the
   GUI binary too — slow builds, and GPUI test-support dislikes abort.
   Consider per-package overrides if build times hurt.
6. **Crypto/link.** playr deliberately runs one rustls `ring` backend.
   Re-audit `cargo tree -d` for the `vistora` build; musl release targets
   must never gain the GUI (glibc/X11/Wayland/fontconfig assumptions).

## Embedded playback (Phase 9, in progress)

Goal: Play inside VISTORA instead of always launching VLC/mpv. No new
decoder is written; the routes were evaluated as follows:

- **WebView first (this phase):** gpui-kit's WebView component hosts an
  HTML5 `<video>` surface. The embedded torrent engine already serves
  streams over a localhost range HTTP server, and direct/local
  MP4/WebM/MOV URLs and local files are browser-playable, so those play
  in-app immediately with custom controls (play/pause, seek, volume,
  fullscreen, keyboard shortcuts) driven through evaluated JS.
  Containers browsers cannot decode (most `.mkv`/`.avi`/`.ts` torrent
  files) and web-page targets (yt-dlp resolution) keep the existing
  external-player path via `run()` — the UI labels this honestly
  (“Open in external player”) instead of pretending to embed.
- **Magnets and titles serve first:** a magnet target is `Unknown` to
  the lexical classifier, and so is a bare title (Home hero, Continue
  Watching, History rows carry title targets). When the embedded-player
  setting is on, `play_media` therefore resolves before playing:
  magnets go through `playback_service::serve_magnet` (parse →
  fail-closed VPN gate → `embedded::serve_magnet`, no player, no
  subtitles); bare titles (incl. `Title s01e02` tokens) go through
  `playback_service::serve_title`, which mirrors `run::find`'s
  resolution (episode token parse → torrent-group search → archive
  fallback → `best_source`, dead copies falling through to the next
  hit, season/episode threaded into the serve) and then serves the
  winner the same way. The served/direct URL is then re-classified: `Embeddable`
  (e.g. `…/Sintel.mp4`) plays in-app with the session held by a
  `ServeCloseHandle` (closing it — Back, navigation, “Open in external
  player”, quit — stops the session; the session itself never leaves
  its serve thread), `ExternalOnly`/`Unknown` closes the session and
  falls back to the normal external path, and a serve failure (VPN
  gate, engine disabled) is surfaced without retrying externally.
  Embedded plays record history on close via
  `record_play_with_facts`, deriving Movie/Episode from
  `episode_label`; MediaRef carries structured `MediaKind` +
  `episode_label` string but no numeric season/episode fields
  and no `kind_label` field (shim removed, #90 final `1172a3f`;
  sibling DTOs keep persisted `kind_label` via `kind_label_for`),
  so direct `serve_magnet` file-picking still uses engine defaults.
- **Native decode (later, if needed):** libmpv render-to-texture or
  ffmpeg-frame piping, per the feasibility comparison in the Phase 9
  research notes. Both are substantially larger; neither is required
  for the WebView surface to be useful.

Stream classification and the embed HTML/JS bridge live in
`stream_format_service`; the player page shell is `pages/player.rs`;
the WebView entity is owned by the app shell state.

### Player page invariants (`pages/player.rs`)

- Seek is a custom drag track, not gpui-kit 0.13.0 `Slider`:
  `Slider::new(&Entity<SliderState>)` has no range/value/on_change
  builder, and the retained entity's mutators (`&mut Window` + owner
  `Context`) and change events (`subscribe_in`) cannot be driven from
  `render`, which gets only `&mut App`. The one active drag is the
  shell-owned `PlayerUiState::seek_drag` slot (#87), forwarded as
  `PlayerCommand::SeekDrag`. A hit-area div captures bounds at
  prepaint; press seeks (`SeekTo`), dragging with the left button
  held previews fill + time label only, release commits one `SeekTo`,
  leave/release-outside cancels; pure `reduce_seek_drag` decides and
  the shell clears the slot on release/cancel. A future shell-owned
  `SliderState` could replace the track without changing
  `PlayerCommand`.
- Precise/volume controls are keyboard-focusable −10s/+10s `Button`s
  (`SeekTo`) and volume buttons only (mute, −/+) (`SetVolume`).
- The video area uses the theme `background` token (there is no black
  token, so the Back overlay and buffering label keep contrast in
  both themes); the control bar sits on solid `PLAYER_BAR_SCRIM`
  with `border_t`.
- Shortcuts (#67): ↑/↓ volume, `</>` speed, `n`/`p` episodes, digits
  1–9 seek — wired in shell GPUI actions/digit keydown and the bridge
  JS keydown (host-owned gestures deduped; see below). There is no
  `?` overlay: the native surface would occlude it, so keys are named
  in tooltips.
- Keyboard layering: the root context is palette-while-open, else
  `PLAYER_CONTEXT` on this page. Esc (`PlayerCommand::Escape` via
  `PlayerBack`) dismisses Up-Next, else exits fullscreen only, never
  leaves the player (leaving is Back's job); a notifications-popover
  Esc must not steal it here.

### Embedded HTML/JS bridge contract (`stream_format_service`)

`build_embed_html` emits a standalone page with one full-viewport
`<video id="v" playsinline preload="metadata">` (deliberately no
native `controls` — the host UI owns transport) plus a
`window.__vistora` bridge driven by the host via JS evaluation:

- Members: `play()` (promise rejection swallowed, so autoplay
  `NotAllowedError` never surfaces as an unhandled rejection),
  `pause()`, `seek(t)` (clamped to `[0, duration]` when known;
  non-finite ignored), `setVolume(v)` (`[0, 1]`), `toggleMute()`,
  `setSpeed(r)` (`0.25..=4.0`, non-finite ignored), `setLoop(a, b)` /
  `clearLoop()` (A–B loop #67; `timeupdate` seeks back at B for a
  valid `a < b`, invalid B clears bridge-side mirroring host marker
  validation), `selectAudioTrack(i)` (engine `audioTracks` when
  exposed, safe no-op otherwise), `setSubtitles` / `setSubOffset`
  (clamped ±10s) / `setSubSize` (clamped 50..=300%), `ready()`
  (`readyState >= 1`), and `state()` — `{t, d, paused, buffered,
  error, errorMessage}` (`d` 0 while unknown/NaN, error fields let
  the host tell genuinely unplayable media from a loading failure)
  plus `vol`, `muted`, `ended`, `rate`, `ac`/`aa` (audio tracks,
  `-1` when unsupported), `vw`, `vt` (`-1` unsupported; `vt == 0`
  with advancing playback means audio-only decode), `loopA`/`loopB`
  (`null` unset), and command counters `esc`/`fs`/`spd`/`nxt`/`prv`
  and `lastKey` (below).
- The page owns mouse/keyboard handling because the native WebView
  surface owns focus and events over the video during playback —
  GPUI keybindings/clicks never reach the host then. Single click
  toggles play/pause page-locally after a 260 ms `pendingClick`
  debounce (host learns via its ~700 ms state poll); a second click
  in the window cancels the timer and posts `IPC_FULLSCREEN` exactly
  once (the `dblclick` listener is a fallback for environments that
  don't deliver the second `click`). The capture-phase `keydown`
  listener ignores form-field/`contentEditable` targets and maps:
  Esc → `IPC_BACK` (host exits fullscreen, then leaves), `f`/`F`
  (no ctrl/meta/alt) → `IPC_FULLSCREEN`, Space → local toggle,
  ←/→ → local seek ∓/+10s, `m` → local mute, ↑/↓ → local volume
  ±0.1, digits 1–9 → local seek to that tenth, `</>`/`,`/`.` →
  `IPC_SPEED_CYCLE`, `n`/`p` → `IPC_NEXT_EPISODE`/`IPC_PREV_EPISODE`
  (host gates episodes on verified-neighbour flags and persists speed).
- IPC posts go through guarded `postToHost` (`window.ipc` when wry's
  `with_ipc_handler` provided it, silent no-op otherwise — e.g. the
  page opened in a plain browser). Bodies are exactly the IPC
  constants with no payload; routing is the host's job. Local actions
  never post; the host observes them by polling.
- Command counters are the polling fallback: IPC delivery is
  best-effort (WebKitGTK keydown delivery is unreliable and
  `postMessage` can silently no-op), while the `state()` poll is
  known to reach the host. `esc`/`fs` (and `spd`/`nxt`/`prv` for the
  host-owned keys) increment per gesture alongside the IPC post; the
  host dedups against the IPC fast path so a gesture delivered both
  ways fires once. Counters start at 0 on (re)load, so the host
  re-baselines on reload — a backwards value means reload, not
  un-fired commands. `lastKey` is the last received `event.key`
  (`''` initially) for diagnostics.
- Progress is mirrored to `data-wx-*` dataset attributes (ready,
  time, duration, paused, buffered, error, error-message), refreshed
  on `loadedmetadata`/`timeupdate`/`play`/`pause`/`seeked`/`error`;
  the error listener is capture-phase because `<source>` errors
  don't bubble everywhere.
- `title` and `source_url` are escaped for their contexts (title as
  HTML text; URL as an attribute and, for HLS, as a JS string literal
  that cannot break out of its `<script>` block), so hostile
  titles/URLs cannot inject markup. For `.m3u8` (by extension or HLS
  `mime`) the hls.js CDN bootstrap owns the element (native HLS as
  fallback) and no `<source>` element is emitted.

## Implementation plan (phases)

1. ✅ Inspect + this document.
2. ✅ Shell: theme, sidebar (standard component, collapsible), topbar
   search, navigation actions/shortcuts, page routing, honest placeholders;
   real History + Library pages; Home from real history/latest item.
3. ✅ Home rows (history hero, continue watching, recently added) +
   TMDB trending rows when `TMDB_API_KEY` is set (no key ⇒ rows omitted,
   hint shown); artwork disk cache (`artwork_service`), cached posters
   render in cards.
4. ✅ Explore filters (kind/quality/sort over the local library via
   `catalog_service`) + universal Search with TMDB hits appended when
   configured; classification, source labels, loading/empty/error states.
5. ✅ Details: backdrop/overview/rating/genres from TMDB when available,
   local copies, TVMaze season/episode lists with watched flags and
   next-up episode (`episode_service`).
6. ✅ Watchlist persistence; editable library directories in Settings
   (`settings_service`, applied to library/search/details resolution).
7. ◐ Play via `run()` with typed status events; player/quality/subtitle/
   yt-dlp settings threaded into every play. Next-episode playback from
   Details (SxxExx token target). In-player transport (pause/seek/volume/
   fullscreen) stays with VLC/mpv by design.
8. ✅ Settings: editable preferences (persisted JSON) + live diagnostics
   (`diagnostics_service`). UI integration test (`tests/vistora_ui.rs`,
   feature `vistora-tests`). Screenshots/driver: gpui-kit 0.13.0 has no
   `driver` feature and its headless renderer is macOS/Linux-only, so
   Windows verification is the interaction suite + manual capture.
   TMDB details enrichment (cast/overview/backdrop) on opening a
   TMDB-sourced title; Popular rows on Home when a key is configured.
