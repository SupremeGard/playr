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

## Phase 2 — Embedded torrent playback ✅ done

- Embedded `librqbit` backend (`src/embedded.rs`, default-on
  `embedded-torrent` feature, librqbit pinned 8.1.1 for MSRV 1.85):
  add magnet, 120s metadata timeout, episode-aware/largest-video file
  choice, stream over a localhost HTTP range server (FileStream seeks,
  verified end-to-end against a local seeder), session dir under
  `$TMPDIR/playr-torrent/` purged on exit unless `--keep`.
- VPN fail-closed gate: `--vpn-iface`/`PLAYR_VPN_IFACE` or any of
  `tun0`/`tun1`/`wg0`/`wg1`/`tailscale0` in `/sys/class/net`, bypassed
  only by `--allow-no-vpn`; dry-run needs neither VPN nor network.
- Historical note: this replaced the external bitplay subprocess, whose
  flags (`--bitplay-bin`/`PLAYR_BITPLAY`) and `BitPlay*` errors are gone,
  and the FlareSolverr 1337x clearance path (`--flaresolverr-url`/`PLAYR_FLARESOLVERR`)
  was removed in the same phase: 1337x is direct-fetch only now.
- Subtitle plumbing added later: stem-matched subtitle files from the
  torrent are downloaded (30s bound, 16 MiB cap, failures non-fatal)
  and passed to the player as `--sub-file`.
- **Deferred:** v2-only magnets. `PlayerBackend` trait still deferred
  (single backend).

## Phase 3 — Self-provisioning tools + ureq ◐ partial

- Done: managed-tools module (`src/tools.rs`) — pinned yt-dlp 2026.12.06
  with upstream SHA-256 verification (`sha2`), cache dir under
  `$XDG_DATA_HOME/playr/tools`, and resolution wiring (a provisioned
  yt-dlp is used automatically when no `yt-dlp` is on PATH). ffmpeg
  spec/resolution recorded; extraction deferred (no clean pinned
  cross-platform archive source yet).
- Done: `curl` subprocess replaced by in-process `ureq` for all
  built-in engine HTTP and tool downloads; engine endpoints are
  env-overridable (`PLAYR_KNABEN_URL`, `PLAYR_YTS_URL`,
  `PLAYR_ARCHIVE_API`, `PLAYR_ARCHIVE_METADATA`, `PLAYR_X1337_BASE`),
  which the loopback fixture-server tests use.
- Done: `playr setup` provisions/verifies yt-dlp, `playr doctor`
  reports capabilities, and web plays auto-provision a missing default
  yt-dlp (opt out: `PLAYR_NO_AUTO_DOWNLOAD=1`) and retry once on
  outdated-extractor failures in the merged-download path.

## Phase 4 — History, `--next`, `--continue` ◐ mostly done

- Done: persistent watch history (`src/history.rs`, JSON under
  `$XDG_STATE_HOME/playr/history.json`) with resume positions, catalog
  plays recorded automatically (dry-runs excluded), `--next` with
  TVMaze season rollover (`src/tvmaze.rs`, heuristic fallback), and
  `--continue` resuming at the saved position (mpv IPC capture on
  Unix; VLC/mpv resume args; VLC position capture via RC deferred).

## Phase 5 — Release matrix packaging ◐ workflow done, first tagged release pending

- Prebuilt binaries for common targets in CI, packaged installs, and
  the self-provisioning bootstrap from Phase 3 wired into releases.

## Invariants held so far

- Runtime deps: Phase 2 added feature-gated `librqbit` 8.1.1 + `tokio`
  (newest 1.85-compatible pins); MSRV stays 1.85 (proptest at 1.6).
- Phase 2 changed messages only where the removed external tools
  forced it; CLI surface: `--season`/`--episode` (Phase 1), then
  `--vpn-iface`/`--allow-no-vpn` replacing the removed tool flags.
- Tests never touch the network (fake `yt-dlp`/player scripts plus a
  loopback fixture HTTP server for the search engines).
