# Task: Fix searched TV show details quality (clean titles + real metadata + no raw release-name page)

Status: done

## User report
Searching a TV show such as `the o.c` returns a torrent/catalog result whose title is
the raw release filename:
`The O.C. Season 01 S01 (1080p WEB-DL x265 HEVC EAC3 Dolby Digital Plus) NoGroup`.
Opening its page shows that raw string as the huge page title, no useful
details (no overview/poster/cast/genres), no episode metadata/rows ("No
episode metadata found for this series on TVMaze"), and a toast
`Starting "The O.C. Season 01 ..." over the torrent engine...` appears.

## Goals
- Clean/search-hit display titles from torrent/catalog release names (e.g.
  `The O.C.`) for cards/search results/detail title while preserving the raw
  release target for playback/serving and keeping season/episode/quality/seeds
  facts available as compact metadata.
- Details lookups (TMDB/TVMaze) and series episode lists use the clean show
  title so real metadata and episodes load when available; when metadata is
  unavailable, show clean compact layout + honest empty state (not a giant raw
  release name).
- Clicking a search result to open Details must not auto-start torrent/playback
  or emit a "Starting ... over the torrent engine..." toast; Play stays an
  explicit action. If explicit Play is started, keep clear progress copy.
- Modernize the TV/show Details presentation needed for this case per
  `DESIGN.md`/existing theme: readable title wrapping/scale, metadata pills,
  actions/Back control, sections without raw clutter or overflow at
  desktop/tablet/phone.
- Preserve moderation fail-closed, VPN gate, TLS/SSRF, profile/PIN/data safety,
  existing routes/search/playback behavior; no fake data, no new deps, no budget
  increases; add tests and native screenshot verification; all gates pass.

## Implementation notes
- Root causes: catalog `to_media_ref` copied the raw torrent `hit.title` into
  display `MediaRef.title`; poster/details/episode/local-copy lookups either
  used that raw title or only enriched when a `tmdb-*` id existed; the search
  result activation path shared one boolean-gated open/play helper and explicit
  Play copy interpolated the raw title; Details used fixed wide padding, an
  unmeasured title without display font/wrap budget, an unwrapping action row,
  a clipped watermark glyph, and raw-looking empty-state text.
- `services/catalog/display_title.rs` adds a pure total `clean_display_title`
  (preserves punctuation/initialisms like `The O.C.`, handles leading-number
  titles and weird fallbacks). `search_service::to_media_ref` stores the clean
  display title while keeping the raw release `play_target` and parsed
  kind/episode/year/quality/seeds; poster enrichment also uses the clean query.
- `app_events` splits `open_search_result` (never calls play or emits a status)
  from explicit `play_search_result`; `on_search_enter`, row clicks and "Play
  this link" route accordingly. Explicit Play progress copy now uses the clean
  display title.
- Details metadata/episodes/local-copy lookups use the clean title:
  `metadata_service::details_for_title` reuses the exact normalized
  title/kind/year match (`title_matches`, poster-preferred pick) then fetches
  full TMDB details by id; `enrich_from_tmdb` maps series/season/episode kinds
  to `tv`; TVMaze episodes and local-copy search receive the clean query.
- Details presentation: `pages/details_layout.rs` (responsive padding, scalable
  Fraunces title size, compact phone layout) and `pages/details_episodes.rs`
  (panelized episode list with compact phone tiles and honest notices) keep
  `details.rs` within budget; hero uses shared `components/controls` buttons,
  wrapping action rows, warm no-art fallback with a fully contained serif
  watermark, clean metadata pills, compact Collections panel and honest
  `No additional details available.` / `No additional episode metadata
  available.` states. Back/return-to-origin, watchlist, rating, report,
  collections, episodes/next-up and Play handlers/IDs are preserved.
- Tests: `release_hit_cleans_display_title_and_keeps_target_and_facts`/
  page+archive/movie cases in `search_service`; `clean_display_title` unit
  suite; TMDB `exact_title`/`title_matches` and `details_tmdb_media_type`
  tests; `DetailsLayout` breakpoint/long-title tests; `tests/vistora_redesign_ui/
  tv_details.rs` drives an isolated loopback TVMaze mock and proves clean row/
  Details title, no toast/player on open, kept pills, episode rows from clean
  lookup, watchlist/Back preservation, honest no-metadata + phone long-title
  bounds, and clean-only metadata queries.
- Native verification (isolated temp state/cache/library, loopback Knaben +
  TVMaze fixtures, no real network): captured
  `reference/shots/app-tv-details-desktop-1440.png`,
  `reference/shots/app-tv-details-tablet-820.png`,
  `reference/shots/app-tv-details-phone-390.png`; reviewed/polished clean
  title, no raw release string, no auto-play toast, readable facts/episodes/
  empty states, Back pill, wrapping phone actions, and warm no-art hero.
- Verification: cargo fmt --check, clippy (default + vistora-tests), full cargo
  test, vistora lib tests, vistora_ui + vistora_redesign_ui tests, docs (both
  feature sets), size budgets and git diff --check all pass.
