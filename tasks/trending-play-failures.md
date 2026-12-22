# Task: Fix Trending/Popular card click -> serve failures / "no match" / VPN errors

Status: fixed

## User report
When clicking trending TV shows or movies, the app fails with messages like
"no match" / "not matched", or VPN gate failures. Logs from
`cargo run --features vistora --bin vistora`:

```
WARN serve failed for “Eshref Tek”: no match for "Eshref Tek"
ERROR embedded WebView ready
WARN serve failed for “Watch What Happens Live with Andy Cohen”: no match for "Watch What Happens Live with Andy Cohen"
WARN serve failed for “NCIS”: VPN is not connected: no tun/wg/tailscale/desktop-VPN interface found
```

## Investigation targets
- Trace card click / quick-play / Details Play paths for TMDB trending and
  popular movie/TV refs (`MediaRef::from_tmdb` sets `play_target: Some(title)`)
  in Home, Movies, TV shows and Details.
- Confirm whether clicking a card is erroneously triggering playback instead
  of opening Details, or whether metadata-only refs are presented as playable
  and auto-attempt `serve_title` title search.
- Ensure card/title click opens Details and never starts playback/serve errors;
  explicit Play should remain explicit, with honest resolution states and
  distinct actionable error messages (no source found vs VPN not connected).
- Preserve fail-closed VPN gate, moderation, TLS/SSRF, profile/PIN/data safety;
  do not bypass or fake sources. Keep existing real playback paths working.
- Fix misleading log levels (`ERROR embedded WebView ready`) if confirmed.
- Add regression tests (click opens details without play; metadata-only
  quick-play behavior; explicit play failure messaging; VPN gate preserved)
  and run full gates + size budget.

## Root cause
- `MediaRef::from_tmdb` set `play_target: Some(title)` for metadata-only
  TMDB rows. That marked trending/popular refs as playable: Explore's
  remote grid offered a quick-play button, Details enabled Play (and
  episode buttons for series), and explicit Play routed through
  `play_media` → `start_serve_title_play` → `serve_title`, producing
  `no match` or fail-closed VPN errors for metadata titles that had no
  confirmed source.
- A confirmed local copy was only displayed as text, never promoted to a
  play target, and raw backend failure text (including CLI VPN bypass
  flags) was surfaced directly in the status toast.
- The normal WebView-build success path was logged at `tracing::error`.

## Fix
- `services/dto.rs`: `MediaRef::from_tmdb` now emits `play_target: None`
  (metadata-only); docs updated.
- `state/details_state.rs`: `apply_local_copy` promotes a confirmed local
  copy to `play_target` for metadata-only movie refs (never overwrites an
  existing target; series stay unconfirmed).
- `components/poster_card.rs` / `episode_card.rs`: quick-play renders only
  when `play_target.is_some()`; watchlist page also guards its card
  quick-play. Card/episode-label clicks still open Details; nested control
  propagation unchanged.
- `app_playback.rs`: explicit title-serve progress is honest, serve
  failures map to distinct actionable no-source vs VPN messages (no CLI
  bypass flags), and `embedded WebView ready` logs at info.
- `pages/watchlist.rs` + `docs/vistora-architecture.md`: metadata-only
  cards are view-only until a source is confirmed.

## Tests
- `dto`: TMDB metadata hits carry no `play_target`.
- `details_state`: local copy confirms metadata movie play target, leaves
  series unconfirmed, and never overwrites an existing target.
- `pages/home` UI: metadata-only poster/episode cards (including episode
  label) hide quick-play and open Details without play.
- `app_playback`: failure-message mapping for no-match, VPN gate (without
  CLI flags), and generic backend errors.
- `tests/vistora_redesign_ui`: Home metadata trending card opens Details
  with disabled Play and no serve/status error; Movies remote card omits
  quick-play.

## Verification
All required gates pass:
- `cargo fmt --check`
- `cargo clippy --all-targets --locked -- -D warnings`
- `cargo clippy --features vistora-tests --all-targets --locked -- -D warnings`
- `cargo test --locked` (464 lib + CLI/doctests)
- `cargo test --features vistora --lib --locked` (1383 passed, 1 ignored)
- `cargo test --features vistora-tests --test vistora_ui --locked`
- `cargo test --features vistora-tests --tests --locked` (1437 lib +
  vistora_ui + vistora_redesign_ui)
- `cargo doc --locked --no-deps`
- `cargo doc --locked --no-deps --features vistora`
- `python3 scripts/size-budget.py` (OK, baseline unchanged)
- `python3 scripts/test_size_budget.py` (4 tests OK)
- `git diff --check`
Preserved fail-closed VPN/moderation/TLS/SSRF/profile/PIN behavior and
all existing uncommitted redesign work.

## Follow-up: explicit Details Play for metadata-only movies/series

Metadata-only refs stay `play_target: None` and quick play remains hidden on
cards/remote grids. Explicit Details Play now resolves targetless
Movie/Series/Season/Episode refs on demand through `serve_title`:
`services/playback/metadata_resolution.rs` derives a plain-title target from
the raw display title (preserving numeric qualifiers), attaches explicit
`episode_label` coordinates (Series default episode prefers selection-matched
`next_unwatched`, else lowest regular listed episode, else `S01E01`), and
`app_playback.rs` routes the clone through the existing moderation, loading,
failure/Retry/Back, VPN, `serve_title`, and MKV/remux pipeline without
mutating the targetless Details selection. Details shows honest on-demand
resolution copy and enables episode rows/Next-up for resolvable metadata
series. Localized/foreign title alias mismatches and no-match sources remain
honest failures; metadata series defaulting may choose no source when only a
different season exists rather than playing the wrong episode.
