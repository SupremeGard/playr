# VISTORA — architecture & Phase 1 inspection

VISTORA is the GPUI desktop front-end for `playr` ("Your movies. Your streams.
One player."). This document is the Phase 1 deliverable: what exists, what is
reused unchanged, how the GPUI app is layered on top, and what to watch.

## Current architecture (playr backend, unchanged)

Flat capability modules in `src/` behind a thin `lib.rs` seam. Only
`cli`, `error`, `media`, `player`, `util` and `run::run` are `pub`; every
engine module is `pub(crate)`. The library never calls `process::exit` and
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
| `history.rs` | JSON dedup history, `latest()`, `next_episode()`, resume positions, subtitle prefs | filesystem (tiny) |
| `tvmaze.rs` | show/episode metadata, season rollover for `--next`, 7-day disk cache | network (cached) |
| `embedded.rs` | librqbit magnet playback over a localhost range server; **VPN fail-closed gate `ensure_vpn`** | network+process, owns a tokio runtime |
| `player.rs` | `Player::parse/build*/play*` (VLC/mpv), mpv-IPC position capture | process (blocks until exit) |
| `ytdlp.rs` / `tools.rs` | yt-dlp probe/fetch/download; managed checksum-verified tool copies | process+network |
| `run.rs` | CLI orchestration (`run(cli)`), the only sanctioned playback path today | everything |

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
├── app.rs            VistoraView (shell state only: page, sidebar, search)
├── components/       sidebar.rs topbar.rs poster_card.rs poster_row.rs states.rs
├── pages/            home.rs explore.rs search.rs details.rs
│                     watchlist.rs history.rs library.rs settings.rs
└── services/         mod.rs (AppServices global)
    ├── history_service.rs   load/sort/next-episode over history.rs
    ├── library_service.rs   directories() + list()/search() over library.rs
    ├── search_service.rs    engine::search_* over search/torrent/knaben
    ├── playback_service.rs  typed PlaybackEvent/PlayRequest; play via run()
    └── watchlist_service.rs persistent JSON watchlist (new, VISTORA-only)
```

Rules enforced by construction:

- UI components receive DTOs (`HistoryItem`, `LibraryItem`, `SearchHitView`,
  `WatchlistItem`); backend types (`Hit`, `HistoryEntry`) never leak into
  render code.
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
  Embedded magnet plays record history on close
  (`history_service::record_play`, movie kind — `MediaRef` carries no
  numeric season/episode, so serve file-picking uses engine defaults).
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
