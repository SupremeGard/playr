# Vistora UI redesign: agent brief

Reference prototype: `reference/vistora-redesign.html` (open it in a browser; it is the visual and behavioural spec).
Its data is sample data. Port the design into this project's existing frontend framework, which is **GPUI (Zed's Rust UI framework), not a web stack**. See "GPUI port notes" at the end. Do not copy the HTML wholesale and do not ship mock data.

## Hard rules
- Do not change the Rust backend, API endpoints, data structures, auth, scanning, streaming or transcoding.
- Inspect the project first: framework, routes, components, API calls. Report them, then plan, then implement.
- Every button must work against real data. If the backend does not provide a metric or feature the prototype shows (CPU, RAM, streams, logs, users, network settings), omit that element. Do not fake it.
- No new dependencies unless unavoidable. Keep existing routes working.
- Add empty, loading (skeleton) and error states for every page that fetches data.

## Design tokens
- Background `#080706`, surfaces `#13110f` / `#1d1a16`, hairline `rgba(255,255,255,.08)`
- Text `#f5efe6`, muted `#a0968a`, accent amber `#f2a93b` (user-selectable accent via one CSS variable)
- Fonts: Fraunces (headings, titles), Manrope (UI). Fallbacks: Georgia, system-ui
- Radii: cards 12px, panels 18px, buttons and chips fully round
- Primary button: cream fill, dark text. Secondary: translucent white with blur.
- Motion: card hover scale 1.06 with a centered play overlay; hero cross-fades every 8s (pause on hover); respect `prefers-reduced-motion`.

## Layout
- Header: full width, fixed, transparent over the hero, solid blurred bar after 40px scroll. Logo, links (Home, Movies, TV shows, My list), inline search, avatar menu. On phones: logo, inline search, avatar, and a bottom tab bar.
- Search: inline field with a stable width across rest and focus, results in a dropdown (poster thumb, title, type, year, genre). Empty field shows recent searches. Pasted URL or file path shows "Play this link". `/` focuses it, Enter on a title opens the Search page with all playable matches, Esc closes.
- Home: full-height rotating hero (Resume or Play, More info, progress), then rails: Continue watching, Recently added movies, Trending (large ranked numbers), Popular TV shows, Recently added episodes, Recommended.
- "New" is a badge on recently added cards and the default sort on Movies. There is no New page.
- Cards: 2:3 poster, rating or quality tag top-right, progress bar along the bottom edge, title and year or resume time below.

## Pages
User area: Home, Movies (genre chips and sort), TV shows, Movie details, Show details (season chips and episode list), My list, Activity (continue, history, stats merged), My settings (playback, accent colour), Login, Profile picker, 404.
Admin area (side nav): Dashboard, Libraries (add, scan, remove), Users (add, delete with confirm), Server settings (General, Playback, Network, Storage tabs), Logs and system (level filter and text filter).

## Player
Overlay with auto-hiding controls: play and pause, seek, volume, audio track, subtitles, quality, speed, fullscreen, previous and next episode.
Shortcuts: Space, Left and Right (10s), N next episode, F fullscreen, M mute, Esc close.
Keep the existing playback and transcoding integration. Only restyle the controls.

## Responsive
Desktop: header links, rails, 2 to 4 column panels. Tablet: same with tighter padding. Phone: bottom tab bar, stable inline search field, admin side nav becomes a horizontal scroller, episode thumbnails shrink.

## Delivery
When done, list: redesigned pages, modified files, new components, dependencies added, and remaining issues.

## GPUI port notes
The prototype is HTML only to show the intended look and behaviour. Rebuild it as native GPUI views in the existing app. Check every API against the GPUI version in `Cargo.lock`; do not assume web or CSS features exist.

Architecture
- One app-state entity holding a `Route` enum (Home, Movies, TvShows, MovieDetail(id), ShowDetail(id), MyList, Activity, Settings, Login, Profiles, Admin(page), NotFound) in place of the prototype's URL hashes.
- A theme module with the design tokens as constants (colors, radii, spacing, font names). No hard-coded colors in views.
- Reusable components (stateless where possible): Header, SearchBox with dropdown, Hero, Rail, PosterCard, EpisodeCard, EpisodeRow, Panel, Chip, Switch, Button (primary, secondary), StatTile, Sparkline, Donut, Skeleton, EmptyState, Toast.
- Use virtualized lists or grids for large libraries. Load and cache posters asynchronously, showing a skeleton until ready.

Where the prototype uses a web-only effect, use these fallbacks
- Backdrop blur: solid semi-transparent surface.
- Radial glow in the hero: linear gradient, or a pre-rendered backdrop image per title.
- Card scale on hover: border or ring in the accent color, brighter image, and the play overlay.
- Cross-fade between hero slides: animate opacity if supported, otherwise swap instantly.
- Charts and donut: custom painting or a component library. Show only metrics the backend supplies.
- Text inputs (search, login, admin forms): use a proven input component, such as the `gpui-component` crate if it matches the GPUI version, rather than writing one from scratch.
- Fonts: bundle Fraunces and Manrope with the app and register them at startup. Fall back to system fonts.

Player
- Do not replace the existing playback engine. If playback is handed to an external player (for example mpv), keep that, and only restyle the in-app controls and the resume, next-episode and track-selection flows around it.
- Keyboard shortcuts become GPUI actions with key bindings, scoped to the player view.

Work order for the agent
1. Report the existing views, state, navigation, image loading and playback approach.
2. Build the theme module and the shared components, and show a screenshot of a component gallery or one page.
3. Port one screen at a time (Home first), confirm with me, then continue.
4. Keep the app compiling after every step (`cargo check`), and do not change non-UI crates.

## GPUI skills and component library (if the project uses gpui-component)
- If `.claude/skills/gpui-style-guide` (and optionally the `gpui-component` skill) is installed, follow it for how code is written: component structure (`RenderOnce` structs with a `base: Div`, `StyleRefinement`, builder methods), stateful components backed by `Entity<State>`, `Sizable` and variant traits, field order, imports, doc comments.
- This brief decides what the UI looks like (tokens, layout, pages, behaviour). The skills decide how components are built. If they conflict on code structure, the skills win. If they conflict on visual design, this brief wins, except where a skill requires a specific component or theme API.
- If gpui-component is a dependency, map the design tokens onto its theme system instead of hard-coding colors, and prefer its existing components (Button, Input, Select, Switch, Table, Tabs) over writing new ones. Only build custom components for what it lacks (PosterCard, Rail, Hero).
- Read the guides themselves before changing UI. Do not rely on summaries.
