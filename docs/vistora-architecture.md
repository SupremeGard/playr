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

The frozen `playr-gui` shells out to the `playr` binary
(`find --list --json`, `history --json`, …). VISTORA instead links the
library and calls the backend through services, because the brief requires
reusing `search/engine/library/history/tvmaze/embedded/player/ytdlp/tools/run`
directly, and the CLI contract cannot list the local library or return
structured history beyond `--json`. Trade-offs accepted and tracked below
(tokio-in-process, dual GUI/backend builds). If linking proves untenable on
a platform, the service layer is the seam to swap for the subprocess
contract — UI code must never bypass it.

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
├── app.rs            VistoraView (22 top-level fields: page/tasks/status + extracted `*_ctl` cluster states; GPUI-spawning methods remain on the shell)
├── *_state.rs        12 extracted cluster-state modules + player_snapshot.rs
├── components/       sidebar.rs topbar.rs poster_card.rs poster_row.rs states.rs
├── pages/            home.rs explore.rs search.rs details.rs
│                     watchlist.rs history.rs library.rs settings.rs + settings/
└── services/         mod.rs (shared DTOs + profile context: MediaRef/MediaKind/
    │                   ExternalIds, ProfileContext, profile_scoped_path, save_json_to)
    ├── artwork_service.rs     artwork disk cache (poster/backdrop by URL hash)
    ├── catalog_service.rs     pure catalog filtering/sorting over MediaRef lists
    ├── collections_service.rs manual collections, per-profile JSON beside the watchlist
    ├── command_palette.rs     pure command-palette model + per-profile recent ids
    ├── diagnostics_service.rs environment diagnostics over the backend probes
    ├── episode_service.rs     TV episode lists for details, over tvmaze
    ├── error.rs               error::ServiceError / error::Result (typed service errors)
    ├── history_service.rs     history reads/writes + derivations over history.rs
    ├── library_service/       local-library reads over library.rs (folder module)
    │   ├── mod.rs             re-exports (directories, scan, search, series, ...)
    │   ├── index.rs           persistent incremental index; re-exported as
    │   │                      services::library_index
    │   └── directories.rs, duplicates.rs, duplicate_types.rs, hashing.rs,
    │       media_ref.rs, nfo.rs, recently_added.rs, scan.rs, search.rs, series.rs
    ├── metadata_service.rs    TMDB client; no fake data when no key is configured
    ├── playback_decision.rs   pure playback decisions (decide())
    ├── playback_service.rs    typed PlayRequest/PlaybackEvent; play via run()
    ├── profile_service.rs     profile metadata manager (slug-keyed, PIN handling)
    ├── query_translation.rs   pure natural-language -> structured query translation
    ├── ratings_service.rs     per-profile like/dislike ratings JSON
    ├── recommender.rs         pure, local explainable recommender
    ├── remux_service.rs       ffprobe + copy-remux of local media for the embedded player
    ├── report_service.rs      adult-content reports (append-only log for admin review)
    ├── search_recents.rs      bounded recent searches, per-profile JSON
    ├── search_service.rs      catalog search over engine (torrent group, then archive)
    ├── settings_service.rs    persistent VISTORA-only user settings JSON
    ├── stats_service.rs       pure statistics aggregation over history rows
    ├── storage_service.rs     cache clearing, expired-temp sweep, backup/restore wrappers
    ├── stream_format_service.rs stream classification + embedded-player HTML/JS bridge
    ├── subtitle_service.rs    subtitle conversion to WebVTT + preference derivation
    ├── visibility_service.rs  display-moderation visibility predicates, one per DTO
    └── watchlist_service.rs   persistent per-profile JSON watchlist (VISTORA-only)
```

Rules enforced by construction:

- UI components receive DTOs (`HistoryItem`, `LibraryItem`, `SearchHitView`,
  `WatchlistItem`); backend types (`Hit`, `HistoryEntry`) never leak into
  render code. The shared primary DTO is `MediaRef` in `services/mod.rs`,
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
   for 1.85 (`librqbit`, `eframe`, `proptest`) are unchanged and build on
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
