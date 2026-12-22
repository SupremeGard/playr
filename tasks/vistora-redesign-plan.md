# Vistora UI redesign plan

Spec: `DESIGN.md` (approved brief; not rewritten). Visual reference:
`reference/vistora-redesign.html` (sample data only). Reference shots:
`reference/shots/prototype-home-{desktop-1440,tablet-820,phone-390}.png`.

Existing-project report (pre-redesign):

- Framework: GPUI via `gpui-kit =0.13.0` (`src/vistora/`, feature `vistora`),
  with `gpui-kit::component` widgets and `gpui-kit::base` layout helpers.
- Views/pages: `Page` enum in `navigation.rs` (Home, Explore, Search, Watchlist,
  ContinueWatching, History, Statistics, Library, Settings, Details,
  Collection, Player), rendered by `app_render.rs`; shell state lives on
  `VistoraView` with `state/*_state.rs` controllers and `app_*.rs` clusters.
- Navigation: root `TitleBar` header with search/notifications/settings/profile,
  flat sidebar (`components/sidebar.rs`), command palette, and page scrolling
  through `page_scroll`.
- Data/services: Vistora services expose read-only DTOs (`MediaRef`, history,
  library, watchlist, collections, ratings, TMDB trending/popular when keyed);
  Home derivations are memoized in `state/home_state.rs`.
- Image loading: cache files resolved by artwork/library services into
  `MediaRef.poster_path`/`backdrop_path`, rendered with `gpui_kit::img` and a
  typographic fallback.
- Playback: `run()` on a dedicated thread for external/embedded playback;
  embedded WebView handled by `pages/player*.rs` and `player_shell/`.

Tasks (one screen per task; stop for review between screens):

## Phase 1: Theme and shared components

- [x] Task 1: Redesign theme tokens in `src/vistora/theme.rs` (background,
  surfaces, hairline, text, muted, amber accent, cream primary button, radii,
  Fraunces/Manrope bundled fonts with fallback, semantic gpui-kit mapping).
- [x] Task 2: Shared shell components: top header (logo, primary nav, lookup
  field + dropdown, avatar menu), mobile tab bar, primary/secondary buttons,
  hero, rail, 2:3 poster card with badge/progress/hover play overlay, episode
  card, skeleton/empty/error states, toast/status placement.
- [x] Verify: `cargo fmt --check`, clippy `-D warnings` (default +
  `vistora-tests`), tests, `size-budget.py`.
- [x] Review fixes: card keyboard access, active nav/tab accessibility
  state, Escape focus restoration, tablet window controls, search field
  accessible name.

## Phase 2: Home screen (first screen)

- [x] Task 3: Home: full-height hero (rotating real history entries, pause on
  hover, dots, Resume/Play + More info + progress), Continue watching,
  Recently added movies (New badges), Trending now (ranked numbers),
  Popular TV shows, Recently added episodes, Recommended for you; loading
  skeletons, honest empty states, error state, keyboard focus, responsive
  desktop/tablet/phone behavior; no sample data.
- [x] Verify: fmt, clippy, tests, `size-budget.py`, run app, capture native
  window screenshot and compare to prototype reference; report changes and
  stop for review before next screen.
- [x] Five-subagent workflow complete (theme/shell, Home/components, UI
  integration tests, native screenshots/polish, docs/review/final gates);
  remaining screens below await the next review cycle.

Docs: `docs/vistora-architecture.md` records the redesigned theme/fonts,
shell, shared components, Home sections/states/responsive behavior and
remaining screens; `DESIGN.md` and `reference/vistora-redesign.html` are
unchanged (prototype sample data is never shipped).

## Phase 3: Remaining screens (after review)

- [ ] Movies and TV shows
- [ ] Movie details and Show details
- [ ] My list
- [ ] Activity (continue + history + stats)
- [ ] My settings
- [ ] Profile picker / 404 / Login (only backend-backed)
- [ ] Player chrome restyle (keep existing playback engine)
- [ ] Admin pages only where backend provides data; omit unsupported
  CPU/RAM/streams/logs/users/network settings

## Risks

- No fake backend data: omit unimplemented prototype elements.
- Preserve all non-UI crates, data structures, auth, scanning, streaming and
  playback integration.
- Font fallback if bundled fonts fail to register.
