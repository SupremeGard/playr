# Vistora 2.0 — Audit, Capability Map & Implementation Plan (2026-12-13)

Source: MASTER DEVELOPMENT PROMPT (groups A–J). Skills: using-agent-skills,
spec-driven-development, planning-and-task-breakdown, incremental-implementation,
test-driven-development, security-and-hardening. Tracker: GitHub Issues
(linked to roadmap #1); this file is the ordered index (external-tracker mode).

Prior plan `tasks/plan.md`+`tasks/todo.md` is fully checked complete (GAP 2
moderation round) — not overwritten; this initiative lives here.

## Architecture assessment (verified)
Single crate, Rust 2021, MSRV 1.100. Default = CLI + `embedded-torrent`.
Opt-in: `gui` (egui, FROZEN), `vistora` (GPUI via gpui-kit 0.13, opt-in).
Vistora: `src/vistora/{mod,navigation,app(~5.8k lines w/ 43 tests),theme}.rs`
(2026-12-13 snapshot; @c0fe946 app.rs is 7,838 lines with tests relocated to
`*_state.rs` modules),
`pages/` (10: home/explore/search/details/watchlist/history/library/player/
settings + continue), `services/` (17: catalog, metadata, settings, library,
episode, stream_format, artwork, playback_decision, recommender, search_recents,
subtitle, history, remux, playback, search, diagnostics, watchlist, report),
`components/` (sidebar/topbar/poster_card/poster_row/filter_bar/...).
Core services: moderation (fail-closed, canonical-global denylist/reports),
history (v1 envelope, atomic+quarantine, per-profile paths, slug-validated),
backup (CLI v1, secret-stripped), library walk, release parser (strong,
proptested), engine/torrent/search ranking, embedded librqbit + VPN gate,
tvmaze, tools provisioning. Tests: 318 lib + 91 e2e + 6 doctests + 1 vistora_ui
integration (2026-12-13 snapshot, superseded; current counts in README);
extensive embedded unit tests per service.

## Inventory (condensed; full evidence in audit reports 2026-12-13)
- ALREADY: hero basic, trending/popular (TMDB-gated), 3 rec rows, recently-added,
  profile storage/boot-selection/per-profile state paths, canonical-global
  moderation, container/codec assess (Unchecked honesty), ffprobe local,
  typed error classes, explicit external fallback, next/prev verified-only (GUI),
  speed/autoplay/sub-lang/mode persisted per-profile, multi-dir scan + overlap
  dedup, release parsing, movie NFO, local poster precedence, search recents
  (bounded), recommender pure+deterministic, doctor tools/player/VPN.
- PARTIAL: hero (monogram only — HistoryItem has no artwork/duration),
  Continue-Watching row (unfiltered, no progress/quick-play), Ctrl+K (=
  FocusSearch, NOT palette), mini-player parity (no seek/volume/subs/speed),
  audio cycle (engine-gated, session-only), subtitle size/delay (session-only),
  scan (no progress counts/cancel/index/error surfacing; load race),
  local recognition (episode numbers/quality/clean title dropped; no series
  grouping), remote poster fallback (any-match = wrong-poster risk),
  filters (no genre/rating/watched/missing criteria; not persisted),
  universal search (no cross-source dedup/grouping/ranking; 1 local hit only;
  no actor/director/genre/NL; GUI episode IDs unhandled; recents polluted by
  debounce fragments), recommender (reasons generated then DISCARDED by Home;
  watchlist signals passed as `&[]`; rewatches erased by history dedup;
  moderation = caller-contract only), diagnostics (no WebView/live-torrent/
  cache-size rows; no manual clear; no crash-orphan sweep), backup (CLI-only,
  active-profile-only, non-transactional).
- MISSING: profiles UI/avatar/PIN/rate-limit/manager; statistics page+service;
  command palette; chapters; A-B loop; autoplay countdown; collections
  (manual/franchise/ordering); incremental index; availability recheck;
  content-duplicate detection; like/dislike signals; sync (entirely).
- UNSAFE/DEVIATIONS: (1) invalid profile slug silently → default profile
  (history written to wrong profile); `profiles/<slug>` never symlink-checked;
  predictable sibling temp names for state files. (2) CLI `--next` invents
  `episode+1` on any TVMaze failure (GUI verified-only; CLI deviates).
  (3) `load_library` no generation guard → overlapping loads race.
  (4) Remote poster fallback accepts any poster-bearing result.
  (5) Unbounded history/watchlist/TVMaze/verdict caches; temp orphans.

## Capability map (build order; filed 2026-12-13 as #49–#69, labels P0–P4 + bug/enhancement/security/documentation)
| id | capability | depends on |
|---|---|---|
| cmd-palette | #54 (P0) | Ctrl+K overlay (P0) | — |
| scan-integrity | #49 (P0, bugs) + #50 (poster) | load race + scan errors + poster fallback (P0, bugs) | — |
| profile-hardening | #51 (P0) | slug fail-closed + symlink/temp hardening (P0) | — |
| cli-next-verified | #52 (P0) | verified-only CLI --next (P0) | — |
| playback-facts | #53 (P0) | additive history facts: duration/completed/watch_secs/play_count (P0 foundation) | — |
| player-prefs | #55 (P0) | persist audio/sub size/delay + autoplay Settings toggle (P0) | — |
| home-hero | #56 (P0) | hero artwork + CW filter/progress/quick-play (P0) | playback-facts (progress %) |
| profile-ui | #57 (P1) | manager UI + metadata store, restart-switch (P1) | profile-hardening |
| profile-pin | #58 (P1) | PIN KDF + rate limit (P1) | profile-ui |
| collections | #59 (P1) | manual collections svc+persist+UI (P1) | — |
| library-2 | #60 (P1) | incremental index, progress/cancel, availability (P1) | scan-integrity |
| smart-filters | #61 (P1) | genre/rating/watched/missing + persistence (P1) | playback-facts |
| dup-detect | #62 (P1) | title/year/size groups, opt-in hash (P1) | library-2 |
| local-series | #63 (P1) | episode numbers/quality/clean-title threading, series grouping, NFO actor/director (P1) | — |
| search-2 | #64 (P2) | structured+NL query, dedup/group/rank, GUI SxxExx, recents fix, suggestions (P2) | smart-filters |
| reco-2 | #65 (P2) | watchlist/like/dislike/rewatch signals, reason rendering, new rows (P2) | playback-facts |
| stats | #66 (P2) | Statistics page (P2) | playback-facts |
| player-2 | #67 (P3) | countdown, chapters, A-B, mini seek, picker UIs (P3) | player-prefs |
| diag-storage | #68 (P3) | WebView/torrent/cache rows, clear w/ confirm, orphan sweep, GUI backup (P3) | — |
| sync-design | #69 (P4, docs only) | ADR: opt-in versioned protocol — `docs/sync-design.md` (P4, docs only) | — |

## Security implications (non-negotiable, restated)
Moderation stays canonical-global & fail-closed; new surfaces pass through
existing gates (recommender must gain own pre-filter guard, not caller trust);
VPN gate untouched; backup secret-stripping untouched; no silent external
fallback; profile isolation hardened (fail-closed slug, symlink checks);
PINs only via established KDF (argon2/bcrypt — new dep needs explicit review);
destructive actions (clear cache/profile delete) require confirmation;
sync is design-only this round, explicit opt-in, no history leaves device.

## Test plan (per issue, TDD RED→GREEN)
Unit (pure fns: query translation, ranking, stats aggregation, slug/path,
collection ordering, filter predicates) · migration (additive JSON fields,
legacy files readable, profile data untouched) · corrupt-state (quarantine
paths) · security (moderation regression, profile isolation/traversal/symlink,
SSRF unchanged) · playback-decision & recommender/search ranking determinism ·
UI state (embedded app tests + vistora_ui where mountable) · loopback/fake
tools only, no real network in CI. Gates per slice: `cargo fmt --check`,
`cargo clippy --all-targets -- -D warnings`, default `cargo test`,
`cargo test --features vistora-tests` when Vistora touched.

## First milestone
P0 in order: scan-integrity + profile-hardening + cli-next (bugs/security,
small diffs) → playback-facts (foundation) → cmd-palette → player-prefs →
home-hero. Implementation loop: one GitHub issue at a time via subagent,
verified by orchestrator (fmt/clippy/tests + diff review) before next.

## Implementation log (working tree, uncommitted)
| Issue | Status | Notes |
|---|---|---|
| #49 | done, verified | library generation guard + `ScanReport` → Library page line |
| #50 | done, verified | `exact_tmdb_poster` (normalized title+kind+year-when-known); any-match fallback removed |
| #51 | done, verified | fail-closed profile boot (Vistora), `profiles/<slug>` symlink containment, `util::atomic_write_unique` O_EXCL temps; CLI untouched by design |
| #52 | done, verified | CLI `--next` verified-only (`Error::NoVerifiedNextEpisode`, exit 3); dead `History::next_episode` removed |
| #53 | done, verified | additive history facts `duration_secs`/`completed`/`watched_secs`/`play_count`; recorded at close; legacy byte-identical |
| #54 | done, verified | command palette as layout row (never over WebView bounds); Ctrl+K in Vistora/VistoraPlayer/Palette contexts; recents per-profile |
| #55 | done, verified | audio-track/sub-size/sub-delay persisted per-profile; autoplay toggle in Settings |
| #56 | implemented | hero exact-match enrichment + artwork; CW filtered (completed excluded) with progress + quick-play; skeleton rows; `MediaRef.progress` additive |

Orchestrator ran the gates for #56 directly (subagent quota hit);
all other slices: subagent reports + independent spot-runs.

| #70 | done, verified | settings cache-size walk moved to background diagnostics snapshot; page renders pure label |
| #71 | done, verified | tvmaze/backup temp writes via `atomic_write_unique`; symlink regression tests |
| #72 | done, verified | tracing subscriber in `vistora::run()` (PLAYR_LOG); all vistora eprintln! -> tracing levels; `latch_embed_failure` dedup |
| #73 | done, verified | `record_facts_inner` shared by close + all supersede points (embedded tail, remux head, begin_serve, play_external), gated by started-at stamp |
| #74 | done, verified | core `history::save` + backup import enforce profile containment (CLI writes); tests |
| #75 | done, verified | dead `AppServices` global removed |
| #76 | done, verified | prod panic surface now 0: ytdlp expect -> typed io error; app unreachable -> exhaustive helper |
| #77 | done, verified |
| #59 | done, verified | manual collections service+Page::Collection+Home/Library UI, member snapshots, visible-only resolution |
| #63 | done, verified | release facts threaded (clean title/quality/SxxExx), Library series grouping, NFO actor/director/episode, index v2 quarantine-rebuild |
| #62 | done, verified | duplicate grouping (title/year/size) + opt-in background SHA-256; grouping-only UI |
| #61 | done, verified | smart filters: genre/rating/watched/missing/local criteria + persisted presets |
| #60 | done, verified | incremental index (mtime/size stamp), progress+cancel scan, play-time availability recheck; CLI untouched |
| #58 | done, verified | argon2 =0.6.0 vistora-only (MSRV 1.100 verified); boot PIN gate with throttle; backup strips pin_phc. Follow-up by orchestrator: verify moved off UI thread (background_spawn + update_in), UI test unchanged | CHANGELOG Unreleased entries for #49-#57 |
| #64 | implemented | universal search 2.0: pure NL->structured translation (kind/year/genre/person/SxxExx grammar), all-local structured matches, catalog episode tiers = CLI, TMDB year+person search, cross-source dedup (local card survives) + Local/Stream/Catalog grouping, recents explicit-only + clear; suggestions dropdown skipped (recents list already serves idle state) |

Note: review subagents (#70-77 authoring) all died on the free-tier
quota before filing; the orchestrator performed the review sweep
itself (panic surface 628->3->0 sites, dead global, temp names,
render-path fs walk, eprintln logging, CHANGELOG gap) and filed the
8 issues above, then implemented them in severity order.

## Final state (2026-12-14)
All issues #49-#69, review fixes #70-#77, and follow-up #78 are
implemented in the working tree (uncommitted, awaiting the
maintainer's commit decision). Verified on the final tree:
- cargo fmt --check: clean
- cargo clippy --all-targets -D warnings (default + vistora-tests): clean
- cargo test (default): 411 lib + 94 CLI + 6 doc, all pass
- cargo test --features vistora-tests: 1069 lib (1 ignored) + 94 + 1 UI + 6 doc, all pass
- cargo +1.100 check --features vistora: clean; cargo check --features gui: clean
- cargo check --release: clean
- RUSTDOCFLAGS=-D warnings cargo doc --no-deps (default AND vistora-tests): clean
  (42 private-link doc errors fixed in the final pass)
Not run here (CI covers): full release link, MSRV test suite,
graphical runtime smoke tests, windows/macos jobs.
Environment note: several subagents died mid-slice on free-tier
quota/provider errors (#56, #57, #66); partial work was verified/
completed by the orchestrator. One timing-sensitive loopback
torrent test flaked once under parallel load during #62 (passed
isolated and in all subsequent full runs) — worth watching in CI.
