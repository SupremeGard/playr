> **Dated snapshot — do not treat line counts or line references below as
> current.** The line counts and line references in this file are a
> 2026-12-13 snapshot and are intentionally not updated. For current
> metrics, see tracking issue #109.

# Phase 0 Audit — playr + Vistora vs Master Development Prompt (2026-12-13)

Method: 5 parallel read-only subagent slices (A core arch §4, B UI §5/7/14, C playback/subtitles/series §6–9,
D discovery/cache/CLI/perf §10–13/16–18, E security §15) + prior verified audits. Tree audited as-is
incl. uncommitted fixes (moderation resolved-gating, handoff, remux cleanup, CI gui/vistora jobs).
Skills: planning-and-task-breakdown, api-and-interface-design, frontend-ui-engineering,
performance-optimization, security-and-hardening, doubt-driven-development.

## Post-#90 annotations (2026-12-15)

Dated snapshot below is unchanged; the claims it makes about `kind` are
superseded as follows (line refs are to the original snapshot numbering):

- §3 "kind is free String with 4 value-sets" (was :43) → structured
  `MediaKind`-primary: `MediaRef`, `WatchlistItem`, `HistoryItem`,
  `RatingItem`, `CollectionMember`, and `WatchedSignal` carry structured
  `kind` (`RatingSignal` remains label-only); sibling persisted/display
  `kind_label` strings remain via `kind_label_for`/`from_legacy_label`.
- §3 "as Movie kind" recording (was :51) and §3 Series "Movie-kind
  recording" (was :65) → episode-aware recording since P1-1;
  `HistoryItem.kind` structured (#90 slice 2).
- §5 "stringly kind" (was :88) → label-persisted sibling `kind_label`
  strings with structured `MediaKind` primary; `episode_label` still
  string-parsed.
- §8 "MediaKind/ExternalIds additive" roadmap line (was :127) → DONE,
  #90 complete 1172a3f; `MediaRef` structured-only, siblings keep
  `kind_label` JSON.
- §10 P1-7 "MediaKind enum + kind_label shim" (was :162) → DONE;
  `MediaRef` has no `kind_label` field; sibling DTOs keep
  persisted/display `kind_label` via `kind_label_for`/`from_legacy_label`
  (Generic `WatchedSignal` fallback + `RatingSignal` label-only remain).
- Phase 1 progress "Next: … P1-7 MediaKind" (was :178) → P1-7 done.

## 1. Existing architecture map
- CLI: `run.rs` orchestration (classify → local/magnet/direct/yt-dlp/search → play/download/serve/pipe);
  `media.rs` classification+selectors; `engine.rs` (Knaben→YTS/1337x torrent group, Archive fallback);
  `torrent/knaben/search.rs` clients+ranking; `release.rs` parser; `library.rs` filename matching;
  `embedded.rs` librqbit + VPN gate + localhost range server + file/subtitle picking (`embedded/subtitle.rs`);
  `ytdlp.rs`/`player.rs` subprocess wrappers; `history.rs` shared JSON v1; `tvmaze.rs` (7d disk cache);
  `tools.rs` checksum-verified yt-dlp/ffmpeg provisioning.
- Moderation: `content_filter.rs` (classifier) + `moderation.rs` (verdicts/cache/denylist/admin env) +
  `moderation_provider.rs` (optional NSFW image API, SSRF-guarded URL check, sha256 cache).
- Vistora: `app.rs` (3,614-line shell: navigation, playback manager, polling/IPC, search orchestration),
  `pages/` dumb renderers, `services/` (playback_service, pure playback_decision::decide,
  stream_format_service WebView bridge, remux_service ffprobe/copy-remux, catalog/library/metadata/
  artwork/episode/history/watchlist/settings/diagnostics/report). Frozen `playr-gui` (egui) shells to CLI.
  `packaging/vlc/playr.lua` complete 1095-line extension.

## 2. Complete (preserve, do not rewrite)
CLI classification/resolution incl. heal-once, merged fetch, pipe streaming; search engines + torrent
ranking (relevance→height→seeds) + quality cap; local-library-first CLI bare-title; embedded torrent
engine with fail-closed VPN gate call sites (CLI magnet/serve, GUI serve, GUI external via run());
episode-aware torrent file picking + preview demotion; localhost range server (GET/HEAD, 206/416);
history/resume CLI (+ `--next` TVMaze rollover, `--continue`); setup/doctor (byte-stable text+JSON);
integrated player core: pure total `decide()`, JS bridge, transport, click-seek, fullscreen chrome
auto-hide, Esc-never-closes, explicit-click fallback with position handoff + duplicate guard, local
H.264/AAC copy-remux, runtime error classification + audio-no-video latch + Retry (temporary only);
CLI moderation play-path defense-in-depth incl. resolved Single/every-Merge URL gating, pipe/download
best-effort merge-selector pre-probe, heal re-gates, empty-merge fail-closed; TMDB→TVMaze→Wikipedia
poster chain with sidecar precedence + TMDB adult=true rejection; TVMaze episode cache (7d, stale-on-error);
artwork cache atomic writes + sha256 filenames; Continue Watching; details basics (backdrop/cast/next-ep);
watchlist persist+dedup; navigation (all 7 destinations); dark token palette; honest empty/error states;
test hygiene (loopback/fake fixtures only, no real network).

## 3. Partial
- MediaItem: `MediaRef` + 7 sibling types (TmdbTitle, Hit, HistoryEntry/Item, WatchlistItem,
  EpisodeView/SeriesEpisodes, ShowRef/EpisodeInfo + factory hardcoding "movie"); 5 ID schemes;
  kind is free String with 4 value-sets; runtime/original-title missing; overview/genres/cast fetched
  then discarded for non-details paths; watch status not on item; episode coords numeric AND
  re-parsed display strings (lossy round-trip).
- MediaSource: no type; 7 fragments, 2 taxonomies; compat ≠ availability conflated (served .mp4
  accepted on extension, local .mp4 ffprobe-gated — unchecked compat claimed for remote).
- PlaybackSession: no type; state in 6 places (view fields, PlayerUiState bools "not a state
  machine", JS snapshot, <video> element, external subprocess, history). Bridge state() omits
  volume/muted/ended → UI desync, completion never learned, GUI close records only served plays
  as Movie kind.
- Background tasks: no manager/progress; 14 copy-pasted cx.spawn sites; discard-not-cancel;
  tasks Vec push-only never pruned; 3 detached thread::spawn; 5 error shapes.
- Pages: Home (no Featured/Recommended/Watchlist/NewEps rows; Recently Added is path-sorted),
  Explore (local-only, no genre/rating/year/seed UI, no search-within/pagination/loading state),
  Search (Enter-only, no debounce/suggestions/recents/people/year parsing), Details (no original
  title/runtime/directors/similar/sources/season-selector/episode art), Watchlist (no grouping/
  watched/search/sort/refresh, metadata-lossy save), History (dates unrendered, no clear-one/all),
  Library page (no progress/rescan/search, dir-overlap duplicates, NFO poster-only).
- Source selection: 3 disconnected orderings, never pooled; spec preference order only as CLI
  local-first; GUI ignores local_copy when playing torrent MediaRef; compat lexical-only;
  quality cap silently ignored when all exceed; no advanced selector UI.
- Subtitles: CLI torrent-complete; integrated/serve absent (no fields, .ssa missing, no sidecar
  discovery, no providers); auto-tier falls through to "largest overall" (§8 violated — see §6).
- Series: browsers/next-unwatched logic exist but GUI watched-state broken (Movie-kind recording);
  per-episode resume title mismatch; episode art/duration dropped at parse; no season progress;
  CLI --next unverified +1 fallback.
- Player: no drag-seek, k GPUI-only, no subtitle/audio/speed/next-prev/mini-player, volume resets
  every play, cursor never hidden, Retry replays same dead URL.
- Metadata cache: TMDB details/search/trending uncached (fresh Agent per request), TVMaze TTL
  hardcoded, no SWR, no bounds/eviction in either cache, artwork corrupt files served forever,
  no in-flight dedup (pid-only temp race); TMDB key re-read+parsed every call.
- CLI: no setup-JSON, library report, playback status, config validation surface.
- Settings: flat page, no §14 sections; General + Storage missing entirely.

## 4. Missing vs spec
Unified MediaItem/MediaSource/PlaybackSession types (§4); BackgroundTaskManager w/ progress (§4.4);
recommendation engine (§10, grep-proven absent — data model not ready: history lacks genres/rating/tmdb-id);
profiles (§12, grep-proven absent); backup/restore (§13, grep-proven absent; TMDB key plaintext = leak trap);
catalog Explore w/ pagination (§5.3); search suggestions/recents/people search (§5.4);
details similar+sources (§5.5); integrated subtitle/audio/speed controls + provider discovery (§7–8);
autoplay-next (§7/9 — `ended` never reaches Rust); episode artwork (§9); cache bounds/TTL config (§11);
history clear-one/all API (§5.7); library rescan/progress/dedup (§5.8); settings sections (§14).

## 5. Architectural risks / tech debt
app.rs god-view (3,614 lines) breaching services-only rule (direct content_filter/moderation/media
calls, sync ffprobe/history-read/HTML-write/watchlist-toggle on UI thread); CLI find/serve pipelines
duplicated and diverged; Explore/Search filter-bar duplication; stringly episode identity + stringly
kind + 5 error shapes + `"Finished"` string sentinel + substring sniffing; serial engine waterfall;
whole-file history/watchlist re-reads; per-render clone+sort in filters; O(files×dir) artwork probe;
tasks Vec unbounded; explicit non-goals: NO big-bang MediaItem/MediaSource rewrite, NO generic task
framework — strangler/additive per api-and-interface-design (Hyrum: history/watchlist spellings are contracts).

## 6. Security & moderation risks (severity-ranked, §15)
Non-negotiables VERIFIED intact: moderation non-disableable (admin env only, persisted safe_filter
has zero readers), VPN gate at all 4 torrent starters, no DRM code, TLS rustls no verify-off,
tools SHA-256-pinned, blocked magnets never exposed in listings.
- HIGH: VPN gate = interface-NAME presence only (no up-state check on Linux, no librqbit binding,
  no mid-stream re-check) — present-but-unrouted tun0 passes while traffic leaks via eth0.
- MED-HIGH: display-layer fail-open — GUI lists (search/trending/history/library) use title-only
  content_filter (blank titles pass, denylist ignored); watchlist/details/episodes/direct-target
  rows unfiltered; CLI `history` display unfiltered. Play remains gated; visibility is not.
- MED: chosen-file gate post-metadata-contact, filename+dn= only (clean-named file in adult torrent
  passes; no-dn magnet + `video.mkv` passes all gates).
- MED: artwork download has NO SSRF guard (only moderator-bound URL checked); poster fetched+cached
  BEFORE verdict; unconfigured = no verdict (by design).
- MED-LOW: pipe/download probe-Err fallthrough TOCTOU (documented); GUI magnet tracker hosts not
  extracted (custom denylist can't block GUI magnets).
- LOW-MED: wanted_matches spaceless either-direction containment (`--vpn-iface wg` matches wg0).
- LOW: embedded::* API doesn't self-call ensure_vpn; unauthenticated localhost range server;
  predictable temp dirs (playr-<pid>, infohash session dir); TMDB key plaintext at rest + in
  debug-logged URL; subtitle "largest overall" silent auto-pick (§8 violation, Slice C).
- INFO: frame NSFW dead code by design (Uncertain, never fake-pass); blocked-sources.txt location
  actually coincides by construction (cosmetic); YTS-genre/TMDB-adult filters stricter than admin override.

## 7. Performance bottlenecks (ranked; measure before/after per performance-optimization)
1. Serial engine waterfall: Knaben→YTS→1337x × 30s timeouts (~90s ceiling) + GUI serial TMDB/TVMaze/
   Wikipedia poster lookups (up to 24 × chained 30s). 2. TMDB key disk re-read per call.
3. No metadata/search caching + fresh ureq Agent per request. 4. Sync UI-thread work (ffprobe spawn,
   HTML write, resume/settings/watchlist reads). 5. Whole-file history/watchlist re-reads + O(n) norm.
6. Per-render clone/sort (CatalogFilters::apply, TitleAsc lowercase alloc). 7. Repeated library walks +
   O(files×dir) local_artwork_for. 8. Advisory-only cancellation (blocking calls run to timeout).

## 8. Recommended order
Phase 1 Core Reliability (§19): episode-aware GUI history (prereq for all series features) →
corrupt-file quarantine → display moderation helper → subtitle safety gate → assess() compat
contract → bridge state (volume/muted/ended) → MediaKind/ExternalIds additive → async ffprobe →
TMDB-key cache + artwork temp fix + shared Agent → bounded caches → parallel engines (measure).
Phase 2 Discovery: TMDB TTL cache, filter-bar dedup + year/seed/search-within controls, settings
sections (presentation-only), search debounce/suggestions/recents.
Phase 3 TV: season progress, episode artwork, Resume labels, autoplay-next (list-verified only).
Phase 4 Library: mtime Recently-Added fix, rescan+progress, dir dedup, NFO parse expansion.
Phase 5 Personalization: persist tmdb_id/genres on history → pure local recommender (explainable)
→ CLI backup/restore v1 (secrets stripped) → GUI backup → profiles LAST (needs backup first).
Phase 6 Polish: drag-seek, mini-player, subtitle/audio/speed integrated, catalog Explore+pagination.

## 9. Exact files/modules by Phase 1 slice
- Episode-aware history: vistora/services/history_service.rs, vistora/app.rs (close_player),
  vistora/pages/details.rs (episode_label), history.rs (core untouched shape)
- Corrupt quarantine: history.rs (load/save), vistora/services/settings_service.rs, watchlist_service.rs
- Display helper: moderation.rs (is_visible), vistora/app.rs (retains), run.rs (CLI history)
- Subtitle safety: embedded/subtitle.rs (ranked tiers)
- assess(): vistora/services/stream_format_service.rs + playback_decision.rs, call sites app.rs ×6, playback_service.rs
- Bridge state: stream_format_service.rs (state()), app.rs (PlayerSnapshot/apply)
- MediaKind: services/mod.rs + library/search/catalog services
- Async ffprobe: app.rs open_embedded_player (follow remux background pattern :1530)
- TMDB key cache: metadata_service.rs + settings_service.rs save invalidation
- Artwork temp/Agent: artwork_service.rs, search.rs, metadata_service.rs (shared Agent)
- Parallel engines: engine.rs, torrent.rs (measure first)

## 10. Prioritized Phase 1 task list (beginning now, small testable slices)
P1-1 Episode-aware GUI history recording — record_play gains (kind,season,episode); close_player
records all integrated kinds; details rows set episode_label. Tests: history_service unit style.
P1-2 Corrupt-file quarantine — exists-but-unparseable → rename `<name>.corrupt-<unix>.bak` once
(history/settings/watchlist). Tests: write garbage file, load, assert .bak exists + empty load.
P1-3 Subtitle safety gate — auto-selection stops at confirmed tiers; largest/any-tag = manual-only.
Tests: tier tables in subtitle.rs.
P1-4 Display moderation helper `is_visible` (blank→hidden, denylist consulted) + swap GUI retains,
watchlist load, CLI history display.
P1-5 assess() single compat contract; relabel unverified remote Direct; ffprobe served URLs in background.
P1-6 Bridge state volume/muted/ended/rate + snapshot reconciliation (page-mute test).
P1-7 MediaKind enum + ExternalIds additive on MediaRef; constructors populated; kind_label shim.
P1-8 Async local probe off UI thread (remux pattern).
P1-9 XS perf bundle (separate commits): TMDB key cache; artwork temp-name uniqueness; shared ureq Agent.
P1-10 Bounded artwork cache (hardcoded cap first, settings later).
Each: TDD RED→GREEN, fmt/clippy -D warnings, full tests, doubt review for security slices.

## Phase 1 progress (2026-12-13)
- P1-1 DONE: episode-aware GUI history (kind_season_episode derivation, clean-title episode
  refs, close_player records every integrated kind, external-only guard unit-tested).
- P1-2 DONE: corrupt-file quarantine .corrupt-<unix>.bak for history/settings/watchlist
  (exists-but-unparseable only; missing/permission/partially-valid untouched).
- P1-3 DONE: subtitle safety gate wired in production — auto selection = choose_subtitle
  confirmed tiers only (pick_from_ranked(None) → None), TTY picker default = gated winner
  (Enter=none when unconfirmed), manual --sub-pick/TTY listing unchanged.
- Verification: default 326 lib + 91 e2e + 6 doctests; vistora lib 506; gui bin 28;
  vistora_ui 1; clippy -D warnings (default/gui/vistora-tests); fmt; rustdoc — all clean.
- Next: P1-4 display moderation helper, P1-5 assess(), P1-6 bridge state, P1-7 MediaKind.
