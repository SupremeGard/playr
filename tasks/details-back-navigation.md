# Task: Add Back navigation from Movie/TV Details to exact previous location

Status: done

## User report
Clicking any movie or TV show opens Details, but there is no Back button to
return to exactly where the user was (origin page, tab/rail, scroll position).

## Investigation targets
- Add a visible, modern, keyboard-focusable Back control on Details (and
  Collection detail if appropriate) using the redesigned Vistora theme and
  responsive layout.
- Track shell navigation origin/history when opening Details (from Home rails,
  Movies/Explore, TV shows, My list/Watchlist, Continue Watching/History,
  search results, etc.); Back returns to the exact previous page/filter/tab
  and restores scroll position where feasible (inspect GPUI `ScrollHandle`
  capabilities; avoid breaking player return-page behavior or mini-player).
- Support intuitive keyboard activation and accessible naming; include
  tests for back navigation from each main origin and scroll restoration.
- UI-only changes where possible; preserve all existing uncommitted redesign
  work, no backend/data/auth/scanning/streaming/playback changes, no new
  dependencies/raw colors, size budgets must pass.

## Implementation notes
- Details hero top-left now renders an on-scrim ghost `BACK` pill (left arrow
  + caps label, translucent theme background/border, self-start width,
  origin-aware accessible name/tooltip such as `Back to Home`,
  `Back to Movies`, `Back to TV shows`, `Back to My list`,
  `Back to Continue Watching`, `Back to History`, `Back to Search`,
  `Back to details for <title>`, `Back to Collection`). It receives focus
  when Details opens (Button Enter/Space activation); the empty-state branch
  also keeps the Back control.
- `state/navigation_state.rs` adds a bounded LIFO `NavigationHistory` of
  `NavEntry` origin snapshots (page, `ScrollHandle` offset, nested
  `DetailsSnapshot` / collection id). `open_details` and Collection open
  remember the current location, start the destination at scroll 0, and Back
  pops/restores the exact page, controller state, and scroll offset while
  focusing the shell root (`back_from_details` / `back_from_collection`).
  `DetailsState::snapshot/restore` preserves selection, resume positions,
  episode thumbnails/episode state, and local copy while keeping live
  diagnostics. Top-level navigation clears history and resets scroll; Player
  `player_return_page`, mini-player, and fullscreen behavior are untouched.
- Collection detail Back row is origin-aware (`BACK TO HOME` /
  `BACK TO LOCAL LIBRARY` with matching accessible labels) and returns to
  Home/Library; Collection cards are clickable as before.
- Tests: `tests/vistora_redesign_ui/back_navigation.rs` covers visibility,
  accessibility and keyboard focus/Enter activation at desktop/tablet/phone,
  scroll restoration from Home rails, Movies (genre filter), TV shows,
  Watchlist (`Recently added` tab), Continue Watching, History (inline search
  + scrolled list), legacy Search results, nested Details → Details, and
  Collection → Details → Collection plus Home/Library Collection Back.
- Native screenshots: `reference/shots/app-details-desktop-1440.png`,
  `reference/shots/app-details-tablet-820.png`,
  `reference/shots/app-details-phone-390.png`.
- Verification: fmt, clippy (default + vistora-tests), full cargo test suite,
  vistora lib tests, vistora_ui and vistora_redesign_ui tests, docs, size
  budgets, and git diff --check all pass.
