# playr + Vistora — Complete Project Brief (for AI assistants)

## What this project is
playr is a Rust desktop media application: a CLI/library named `playr` (universal
media playback engine) plus a native GPUI front-end named `Vistora` (Netflix-style
media center), a frozen older egui front-end (`playr-gui`), and a VLC 3.0 Lua
extension (`packaging/vlc/playr.lua`) that adds search inside VLC.
Core promise: *find anything, play anything supported, resume anywhere* — one input
(a URL, local file, magnet link, or plain movie/TV title) routes to the right
player automatically, with strict always-on adult-content moderation and a
fail-closed VPN gate for torrent traffic.

## Tech stack
- Rust, MSRV 1.100, single crate (no workspace), edition 2024, version 1.9.0
- CLI: clap derive. Library never calls `process::exit` or installs tracing
  subscribers (binary's job); typed errors only; user output on stdout,
  diagnostics on stderr; exit codes 0 ok / 1 runtime / 2 usage / 3 unsupported,
  no-match, moderation-blocked.
- GUI: GPUI via gpui-kit 0.13 (opt-in `vistora` feature, non-default), embedded
  player via gpui-webview + wry (WebKitGTK on Linux — app auto-forces X11 when
  `DISPLAY` is set, `PLAYR_VISTORA_WAYLAND=1` opts out; WebView2 on Windows,
  `WEBKIT_DISABLE_DMABUF_RENDERER=1` default on Linux for the black-video bug).
  `gui` feature = frozen egui front-end (opt-in).
- Torrent engine: embedded librqbit 8.1.1 (in-process, rust-tls), tokio runtime.
- Web resolution: external yt-dlp; ffmpeg/ffprobe for merge/copy-remux/probing.
  Subprocess access is concentrated in `ytdlp.rs`/`player.rs` (plus `tools.rs`,
  util, and Vistora remux service).
- HTTP: in-process ureq (rustls, ring provider) everywhere; shared process-wide agent.
- State: JSON files under the XDG state dir (shared `history.json` v1,
  `vistora-settings.json`, `vistora-watchlist.json`, `vistora-search-recents.json`),
  atomic temp+rename saves, corrupt files quarantined to `.corrupt-<unix>.bak`.
- Metadata: TMDB (optional user key), TVMaze, Wikipedia; local sidecar posters/NFO win.

## CLI (`playr [OPTIONS] [URL|FILE|TITLE] [-- <player args>]`)
Classification: local existing file → plays directly; `magnet:` → embedded torrent
over localhost range server; direct media URL/localhost → straight to player;
web page → yt-dlp (best progressive, or separate A+V merged via ffmpeg to temp
file; `--pipe` streams to player stdin); bare title → local library first, then
search engines. Subcommands: `find` (--list/--json/--pick/--season/--episode),
`history [--json]`, `setup` (checksum-verified managed yt-dlp/ffmpeg downloads),
`doctor [--json]`, `backup export|import [--force]` (versioned envelope, secrets stripped).
Key flags: `-p/--player` (default vlc, may embed args), `-q` quality cap, `-a`
audio-only, `-d/--download --to`, `--print-url`, `-F` list formats, `--pipe`,
`--no-ytdlp`, `--cookies`, `--ytdlp-arg/--ytdlp-bin`, `--sub-lang/--sub-pick`,
`--torrent-file`, `--serve`, `--season/--episode`, `--next/--continue`,
`--vpn-iface/--allow-no-vpn`, `--no-search/--no-library/--no-torrent`, `--library`,
`--allow-adult` (only effective with machine-admin env, see Moderation).

## Search & discovery
Engines (torrent group fetched in parallel, concatenated in registry order,
then ranked): local library (~/Videos, ~/Movies, ~/Downloads or
--library/PLAYR_LIBRARY; filename+folder matching) → Knaben meta-search
(many trackers, series, tracker name captured) → YTS (movie torrents, magnet
built from infohash) + 1337x Movies (magnet fetched from detail page on pick)
→ Internet Archive curated collections ONLY (allowlist), searched only when
the torrent group is empty or all copies fail.
Ranking: torrent = title relevance (trailers/previews down) → height → seeds;
archive = relevance → downloads. Quality cap honoured (ignored if it would
empty the set). Episode tiering for SxxExx/packs. Dead torrent copies fall
through to the next hit, finally Archive. Series: `--next` (TVMaze rollover,
verified-list only — no episode+1 guessing), `--continue`.
GUI metadata enrichment: TMDB trending/popular/details (15-min list / 6-h details
in-memory TTL cache, stale-on-error, `include_adult=false` and `adult=true`
payloads rejected) → TVMaze posters/episode lists (7-day disk cache) →
Wikipedia lead images; Jellyfin/Kodi sidecar posters + .nfo (title/year/genres/
overview/rating parsed, precedence documented) always win. Artwork cache:
sha256 filenames, atomic writes, 512 MiB cap with 24h-age-floor eviction.
Local recommendations engine (pure, no network): Because You Watched /
Popular in Your Genres / Recommended for You rows on Home, explainable headings,
excludes history/watchlist, empty when no genre evidence.

## Vistora GUI
Pages: Home (Continue Watching hero + rows, TMDB Trending/Popular, Recently
Added sorted by file mtime, recommendations), Explore (Library/Trending/Popular
tabs, TMDB pagination with dedup accumulation, shared filter bar: kind, quality
floor/cap cycle, year presets, seed floor, sort, search-within over loaded
results, loading/error/end states), Search (debounced, recent searches,
local-first then engines, episode labels), Details (backdrop/poster/meta/cast,
Play/Resume-at labels, watchlist, report-adult button, season headers with
x/y watched progress, episode rows with thumbnails via moderated artwork cache,
watched markers, per-episode resume, Next-episode), Watchlist (persisted,
dedup, display-filtered), History (resume positions/dates, CLI-compatible),
Local Library (background scan, rescan button, overlapping-dir dedup),
Settings (sectioned: Playback/Subtitles/Library/Discovery/Network/Security/
Diagnostics/Storage-display; locked always-on adult-blocking status row;
diagnostics), Player (below). Everything display-filtered through central
moderation (blank titles hidden, denylist consulted; admin env only lift).

## Integrated player + VLC fallback (primary architecture)
Single entry point `play_media` in the GUI shell; pure decision core
`playback_decision::decide`. Three modes (default Integrated+VLC fallback;
legacy `embedded_player` bool migrates): Integrated only / Integrated+VLC
fallback / Always external. Integrated = WebView `<video>` + JS bridge
(`window.__vistora`: play/pause/seek/volume/mute/state incl. ended/rate/
audio-track/speed/subtitle state), custom GPUI transport (play/pause, ±10s,
**drag-to-seek** with preview-then-commit, click-to-seek, volume, times,
fullscreen, subtitle toggle/delay ±10s/size cycle, audio-track cycle when the
engine exposes tracks, speed cycle persisted, Next/Prev episode verified-list
only). Capability detection: container classification + `assess()` contract
(Unchecked when unprobed — never claimed Embeddable), ffprobe codec pre-flight
for local files, runtime MEDIA_ERR classification, audio-but-no-video
detection. Genuine unsupported media → offer page with exact reason, never a
silent VLC launch; temporary errors → Retry. Fallback launch is explicit-click
only, preserves position (`--start-time=` VLC / `--start=` mpv), duplicate-launch
guarded. Local, direct-URL, and torrent-served `.mkv`/`.ts` streams are
prepared in the background: H.264 MKV keeps the copy path (faststart MP4 for
local files, progressive H.264/AAC fragmented MP4 for remote/torrent), with
AAC/MP3 audio copied or AC3/EAC3/DTS downmixed to stereo AAC; AV1/VP9
(including 4K 10-bit HDR AV1) stream progressively as 1080p H.264/AAC
fragmented MP4 over an authenticated loopback-only chunked server using a
runtime-selected backend (dedicated NVIDIA NVENC GPU 0 when its probe
succeeds, else CPU `libx264 ultrafast`); HEVC/other video falls back to complete
1080p-capped H.264/AAC transcode under a 5-minute deadline. Duration-unknown
live streams show elapsed time only and disable seek. Prompt ffmpeg/stream
cancellation on close/supersede, tracked temp cleanup, and explicit fallback
when ffmpeg fails/times out or the container is external-only. Keyboard: space/K, arrows, F, M; page-side JS handling + IPC/
polling counters (600ms debounce) + GPUI focus reclaim. **Esc only exits
fullscreen, never closes the player**; Back returns to the origin page
(recorded at play start). Fullscreen hides all chrome; transport auto-hides
after 3s idle (220ms easeOutQuad). **Mini-player**: starting playback persists
across pages via a single mounted WebView (full ↔ 320×180 mini strip in the
root layout), expand/close semantics, sidebar navigation no longer kills a
live session. Autoplay-next-episode: default-off setting, list-verified only.

## Torrent streaming
Embedded librqbit; **fail-closed VPN gate**: magnet traffic refuses to start
unless a VPN interface is present *and up* (Linux sysfs operstate/flags,
Windows Up adapters; `--vpn-iface`/`PLAYR_VPN_IFACE` pin with tightened
matching; `--allow-no-vpn` CLI-only bypass). Gate enforced at engine entry
(`start_embedded`) and at production callers. Known upstream limit: librqbit
8.1.1 has no interface binding — gate is presence+up-state, no mid-stream
re-check. Episode-aware file picking (hint > episode/range > largest real
feature > preview), subtitle selection (language pref, TTY picker, `--sub-pick`,
remembered per title; safety-gated tiers — never silently attaches
wrong-language/largest-overall subs), chosen-file moderation gate (filename +
dn + torrent internal name + tracker hosts, post-metadata). `--serve` mode:
localhost HTTP range server (also used by GUI integrated playback).

## Subtitles
Torrent-bundled SRT/WebVTT/ASS/SSA/MicroDVD: CLI tiered ranking + TTY picker +
`--sub-pick`, remembered per title in history (explicit intent only). Integrated
player (torrent-serve): pure SRT/ASS/MicroDVD→WebVTT conversion service,
`<track>` element, toggle/delay (cue rewrite)/size (`::cue`), load failures
degrade to a note without failing playback. External players get `--sub-file`.
No subtitle provider discovery (would need consent/terms design).

## History, resume, profiles, backup
Shared JSON history (CLI+GUI): title, kind, S/E, resume position (embedded via
polling, mpv via IPC), subtitle pref, tmdb_id+genres (additive v1 fields,
dedup key unchanged). Resume everywhere (embedded seeks once duration known;
≤3s = start over; near-end dropped). Corrupt state files quarantined to
`.corrupt-*.bak` instead of overwritten. Profiles (core): default profile keeps
byte-identical legacy paths; named profiles (settings `profile` or
`PLAYR_PROFILE` env, traversal-proof slug) nest all state under
`profiles/<slug>/`; moderation/admin files stay canonical/global. No
switcher UI/avatar/PIN yet (follow-ups). Backup: CLI export/import of
history/watchlist/settings/search-recents (TMDB key stripped by construction,
validated before write, `--force` guard, atomic per-file restore).

## Moderation (strict, family-safe, non-disableable by normal users)
Fail-closed everywhere (Uncertain/missing = hidden/blocked):
classifier (whole-token + phrase, porn* stem, strong substring, leet-folding,
repeated-letter squeeze, spaced-out spellings; documented trade-offs e.g.
Hardcore Henry blocked, Sex and the City passes; no query exemption) →
central verdict service Allow/Block/Uncertain with per-process cache, applied
to every engine's hits before display and re-checked at every playback gate
(direct file/URL/magnet incl. dn=+tracker hosts, resolved merge/pipe/download
URLs, chosen torrent file incl. internal name/trackers, archive, GUI display
via `is_visible`, GUI play). Source denylist: built-ins +
`blocked-sources.txt` (canonical state dir, admin-edited) + `PLAYR_BLOCKED_SOURCES`.
Blocked direct targets hard-fail (exit 3); blocked search copies fall through;
blocked magnets never exposed. Optional NSFW image provider via env only
(`PLAYR_NSFW_ENDPOINT/_API_KEY/_THRESHOLD`, SSRF-guarded URLs, sha256 verdict
cache; frame-file judging returns Uncertain, not fake-pass). TMDB adult
payloads rejected. Settings shows locked always-on status; details pages have
Report-adult-content. ONLY override: machine-admin `PLAYR_MODERATION_ADMIN=1`.

## Configuration / environment
PLAYR_YTDLP, PLAYR_VPN_IFACE, PLAYR_LIBRARY (colon-separated), PLAYR_SUB_LANG,
PLAYR_SUB_PICK, PLAYR_LOG, PLAYR_BLOCKED_SOURCES, PLAYR_MODERATION_ADMIN,
PLAYR_NSFW_ENDPOINT/_API_KEY/_THRESHOLD, PLAYR_VISTORA_WAYLAND,
PLAYR_NO_AUTO_DOWNLOAD, PLAYR_PROFILE, TMDB_API_KEY/PLAYR_TMDB_API_KEY,
engine endpoint overrides (PLAYR_KNABEN_URL, PLAYR_YTS_URL, PLAYR_X1337_BASE,
PLAYR_ARCHIVE_API/_METADATA, PLAYR_TVMAZE_API/_CACHE_DIR, tool URL/SHA256 pins).
Vistora settings persist in vistora-settings.json (next to history; TMDB key
stored plaintext, 0600 on unix, never exported in backups).

## Architecture (module map)
- `run.rs` (+ `run/pipe.rs`) — orchestration: classify → resolve → play/download/serve; moderation gates
- `media.rs` — classification, format selectors, quality cap type
- `engine.rs` — parallel search registry (Knaben → torrent group → Archive fallback), moderation before truncate
- `torrent.rs`/`knaben.rs`/`search.rs` — YTS+1337x, Knaben, Archive clients + ranking
- `release.rs` — release-name parser (clean title, year, SxxExx, quality)
- `embedded.rs` (+ `embedded/subtitle.rs`) — librqbit session, VPN gate, localhost range server, file/subtitle picking
- `content_filter.rs` + `moderation.rs` + `moderation_provider.rs` — classifier, verdict service/denylist/cache, NSFW image provider
- `library.rs` — folder walk + filename matching (preview-aware, canonical dedup)
- `history.rs`/`tvmaze.rs`/`tools.rs`/`backup.rs` — history core, episode metadata, managed tools, backup/restore
- `ytdlp.rs`/`player.rs` — subprocess wrappers
- `vistora/` — GPUI shell (`app.rs` navigation/render + GPUI-spawning playback/profile methods; cluster state in `*_state.rs`/`player_snapshot.rs`), `pages/` dumb renderers, `components/` (poster card/row, shared filter bar, states), `services/` the only backend-calling layer: playback_service, playback_decision (pure), stream_format_service (container classification + WebView HTML/bridge), remux_service (ffprobe + copy-remux), subtitle_service (conversion), search/catalog/library/metadata/artwork/episode/history/watchlist/settings/diagnostics/report/recommender/search_recents services

## Development conventions & quality gates
Library never `process::exit`/tracing-subscriber installs; typed errors;
stdout=user output, stderr=diagnostics. Subprocess access confined to wrapper
modules. GUI features opt-in/non-default. Strict CI: `cargo fmt --check`,
`cargo clippy --all-targets -- -D warnings` (pedantic; default + gui + vistora
feature jobs), full test suite (unit + e2e with fake yt-dlp/player scripts and
loopback HTTP fixtures; **no real network in tests** — currently 414 lib +
94 e2e + 6 doctests default, 1,233 lib with vistora (1 ignored), 28 gui bin,
1 vistora_ui), rustdoc `-D warnings`, MSRV 1.100 check, release build
(default features).
Work style: small TDD slices (RED→GREEN), atomic commits, adversarial review
for security-sensitive changes, measure-before/after for perf work.

## Known limitations (honest)
- MKV/TS progressive playback avoids full-file buffering for AV1/VP9:
  `libdav1d` decode + 1080p H.264/AAC fragmented MP4 over an authenticated
  loopback server, encoded by dedicated NVIDIA NVENC GPU 0 when the bounded
  probe succeeds and otherwise CPU `libx264 ultrafast` (HDR10/HLG tone-mapped
  to SDR `yuv420p`; AC3/EAC3/DTS to stereo AAC). H.264 MKV local files still
  prepare a complete faststart MP4 copy before playback starts, and remote/
  torrent H.264 MKV uses progressive copy fMP4; HEVC/other video-to-H.264 is
  capped at 1080p, CPU-intensive and bounded by a 5-minute deadline before the
  external offer. Local copy prep reads the whole source and writes full-size
  temp output (disk-heavy; slow torrents take transfer time); cancellation
  kills ffmpeg/the stream server when Back/new play supersedes. Chunked
  progressive streams report unknown duration (elapsed-only UI, seek
  disabled), and WebKitGTK HEVC/hardware decode remains version/machine-
  dependent.
- Integrated HLS uses CDN hls.js on a file:// page;
  WebKitGTK MSE `sourceopen` does not fire for opaque file origins, so direct
  HLS may stall integrated on Linux — external VLC handles HLS fine.
- No bundled ML NSFW model (endpoint-gated only; frame judging returns Uncertain).
- Local library matching is filename-based (+ sidecar/NFO parsing); no hash/metadata reading.
- Web-page targets can't play integrated (yt-dlp path is external-only);
  cursor not hidden in fullscreen (WebView owns it).
- VPN gate is presence+up-state only (librqbit 8.1.1 has no interface binding);
  no mid-stream re-check. Pipe/download resolved-URL gating is best-effort
  (probe-vs-stream TOCTOU documented).
- Profiles have no switcher UI/avatar/PIN yet; backup is CLI-only;
  recommendations depend on recorded metadata (CLI plays may store none);
  mini-player has no seek bar/subtitle/speed controls yet.
- v2-only (BEP-52) magnets unsupported; no DRM bypass anywhere, by design.

## Current status
All 38 agenda issues from the Master Development Prompt roadmap are implemented,
verified, and closed on GitHub (epic #1 remains open as the roadmap reference).
Local `main` is ahead of origin and not yet pushed. The codebase has no
TODO/FIXME markers; deferred work is documented in code comments and issue
residuals rather than placeholders.
