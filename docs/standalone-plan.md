# Standalone-app plan

Roadmap for turning `playr` from a wrapper around external tools
(`yt-dlp`, `curl`, `bitplay`) into a standalone app. Status is as of the
Phase 0/1 commits on `main` (post-0.6.0, unreleased).

## Phase 0 — Engine trait seams ✅ done

- Crate-private `SearchEngine` trait + `SearchContext` in `src/engine.rs`;
  torrent group and archive implemented as wrappers over the existing
  code, registry in `run::find` preserves ordering, per-engine
  debug-skip, ranking, quality cap and the dead-torrent-copy
  fall-through byte-for-byte.
- `PlayerBackend` trait **deferred**: `player.rs` has a single concrete
  backend; extracting a trait before a second implementation exists
  would be speculative. Revisit when Phase 2/4 add another backend.

## Phase 1 — Series domain + Knaben engine ✅ done

- `src/release.rs`: release-name parser (clean title, year, season,
  episode/range, season-pack flag, quality height) covering `S01E02`,
  `S01E02-E03`, `1x02`, `Season 2 Episode 5`, packs, `DVDRip`→480.
  `torrent::release_quality`/`release_year` were folded into it.
- `Hit` carries `season`/`episode`/`episode_end`/`is_pack`; populated
  for 1337x and Knaben, `None` for YTS/Archive. `Hit::describe` shows
  `SxxExx` unless the title already spells it.
- `src/knaben.rs`: Knaben v2 meta-search (`api.knaben.org/v2/search`),
  registered first in the torrent registry; `magnetUrl` used when
  present, otherwise a magnet is built from the infohash. Any failure
  is debug-logged and skipped like the other torrent engines.
- Global `--season <1..=99>` / `--episode <1..=999>` flags (episode
  requires season). A season/episode requested by flag — or parsed from
  an `S01E02`-style token in the query, which is then stripped before
  engines run — stable-partitions matching hits first. Movie behaviour
  without them is unchanged.
- **Deferred:** TVMaze enrichment (episode titles/airdates). Skipped to
  keep this phase small; revisit if series UX needs canonical titles.

## Phase 2 — Embedded torrent playback ☐ not started

- Replace the `bitplay` subprocess with an embedded `librqbit` backend:
  add magnet, stream files over a local range-request HTTP server, hand
  URLs to the player. VPN fail-closed: refuse to start (or pause)
  unless the VPN gate passes. This is where a real `PlayerBackend`
  split may finally pay off.

## Phase 3 — Self-provisioning tools + ureq ☐ not started

- Download/verify `yt-dlp` (and `ffmpeg` where needed) instead of
  assuming installs; replace `curl` subprocesses with an in-process
  HTTP client (`ureq`) behind the same engine seams from Phase 0.

## Phase 4 — History, `--next`, `--continue` ☐ not started

- Persistent watch history, resume positions via mpv IPC, `--next` /
  `--continue` for series episodes (the Phase 1 season/episode fields
  are the data this builds on).

## Phase 5 — Release matrix packaging ☐ not started

- Prebuilt binaries for common targets in CI, packaged installs, and
  the self-provisioning bootstrap from Phase 3 wired into releases.

## Invariants held so far

- No new runtime dependencies; MSRV 1.85 (proptest stays pinned at 1.6).
- No exit-code or error-message changes; CLI surface grew only by
  `--season`/`--episode`.
- Tests never touch the network (fake `curl`/`yt-dlp`/player scripts).
