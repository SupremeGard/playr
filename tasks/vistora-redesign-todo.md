# Vistora UI redesign — task list

Plan: `tasks/vistora-redesign-plan.md`; spec: `DESIGN.md`.

- [x] Task 1: Theme module tokens + bundled Fraunces/Manrope fonts
  - Acceptance: design tokens in `theme.rs`, semantic gpui-kit mapping, fonts
    registered with fallback, no raw colors in redesigned views.
  - Verify: fmt/clippy/tests/size-budget.
- [x] Task 2: Shared redesign components (header/nav/search dropdown/avatar
  menu, hero, rail, poster/episode cards, buttons, skeleton/empty/error)
  - Acceptance: reusable stateless/controlled components, keyboard focus,
    honest states, no sample data.
  - Verify: fmt/clippy/tests; component construction tests.
- [x] Task 3: Home screen redesign
  - Acceptance: full-height rotating hero from real history with Resume/Play,
    More info, progress, dots; rails for Continue watching, Recently added
    movies, Trending now ranked, Popular TV shows, Recently added episodes,
    Recommended; loading/empty/error states; responsive; screenshot compared
    to prototype; existing routes keep working.
  - Verify: fmt/clippy/tests/size-budget, run app + capture screenshot.
- [x] Subagent 1: theme/fonts + shared shell + controls
- [x] Subagent 2: Home + Hero/Rail/PosterCard/EpisodeCard components
- [x] Subagent 3: expanded UI integration tests (`tests/vistora_redesign_ui/`)
- [x] Subagent 4: native app screenshots + visual polish
  (`reference/shots/app-home-{desktop-1440,tablet-820,phone-390}.png`)
- [x] Subagent 5: docs update + accessibility/responsive/quality review +
  final gates
- [x] Checkpoint: Home + shared components complete; remaining screens are
  tracked in `tasks/vistora-redesign-plan.md` Phase 3.

Remaining (not yet ported; legacy pages stay reachable):

- [x] Movies (redesigned `Explore`: heading/subtitle, source/genre/sort
  toolbar, compact anchored Filters popover with compact chip groups/presets,
  Escape/outside-click/close dismissal and trigger focus restore, responsive
  grid + New badges; `reference/shots/app-movies-*.png` and open-panel
  `reference/shots/app-movies-filters-*.png`)
- [x] TV shows (redesigned `TvShows` page)
- [ ] Movie details and Show details
- [ ] My list
- [ ] Activity (continue, history, stats merged)
- [ ] My settings
- [ ] Profile picker / 404 / Login (only backend-backed)
- [ ] Player chrome restyle (keep existing playback engine)
- [ ] Admin pages only where backend provides data
