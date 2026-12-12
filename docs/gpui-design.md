# GPUI front-end design spec (synthesized 2026-12-12, pending user approval)

Sources: VLC design agent (upstream videolan/vlc@3.0.x
`qt.cpp:applyDarkPalette`, `components/playlist/views.cpp`,
`components/controller.cpp`), GPUI theming diagnosis agent
(gpui-component 0.13.0 source/docs), media-UX agent (Zed One
Dark tokens, Stremio/Jellyfin/Plex patterns). Implementation is
NOT started until the user approves this spec.

## Root cause being fixed (black text in dark mode)

`gpui_kit::init(cx)` (main.rs:941) hard-forces gpui-component's
global theme to **Light**. The skeleton then hand-paints a dark
root (`rgb(0x1e1e2e)`/`0xcdd6f4`, main.rs:730-731) — but
components (`Input`, `List`, `StatusBar`, `Command`) ignore root
colors and read the global Light theme (`input_background()` →
near-white bg, near-black foreground). Buttons in the skeleton
are hand-rolled divs outside the theme system entirely.

Fix (verified against 0.13.0 API, in this order):
1. After `gpui_kit::init(cx)`: `Theme::change(ThemeMode::Dark, None, cx)`
   (there is no `Theme::dark()`; `ThemeColor::dark()` installs nothing).
2. Palette overrides in a **second** closure via `Theme::update`
   (never `global_mut` — it desyncs `tokens`/scrollbar projection;
   never same-closure as the mode switch — the load clobbers edits).
3. Root div reads `cx.theme().background/foreground`; all
   `rgb(0x888888)`-style literals replaced by theme fields.
   Never call `sync_system_appearance` (would undo always-dark).

## Palette — VLC 3.0.x dark, verbatim tokens

| Token | Hex | ThemeColor fields |
|---|---|---|
| window bg | `#212121` | `background`, `title_bar`, `status_bar`, `button`, `list` |
| panel/base (inputs, lists) | `#121212` | `input` (border; fill derives in dark), list bg via `list` |
| primary text | `#ffffff` | `foreground`, `button_foreground`, `list_highlight_foreground` |
| secondary text | `#8a8a8a` | `muted_foreground` (also placeholders/disabled — check contrast) |
| disabled text | `#4b4b4b` | (derived) |
| border | `#3d3d3d` | `border`, `input`, `status_bar_border` |
| selection | `#2a82da` | `list_active`, `accent` (+ `#ffffff` foregrounds) |
| hover wash | `#2a82da` @50% | `list_hover` |
| brand (identity only) | `#ff7900` | primary button bg, focus ring, now-playing marker; pressed `#d96600` |
| link/warm | `#ffa851` | focus ring alternative |
| error (keep Zed budget rule) | `#d07277` on 10% alpha | status/errors only |

Note honestly: `#ff7900` is cone artwork, not VLC Qt's UI colour
(its Highlight is Windows-accent blue, fallback `#2a82da`).
Orange spends only on identity (Play button, focus, marker);
selection stays VLC blue. Deviation available on request:
all-orange selection.

## Layout (1100×750 default, min ~900px wide)

Full-bleed bars, 1px `#3d3d3d` separators, zero window padding
(VLC/Zed chrome model — kills the floating-cards dead space):

```
┌──────────────────────────────────────────────────────────────┐ 32 title bar
│ ◉ playr                                    [ ⌘K Commands ]   │
├──────────────────────────────────────────────────────────────┤ 48 search row
│ [🔍 Search titles… S01E02 ok________] [ Search ]             │
├──────────────────────────────────────────────────────────────┤ 40 filters row
│ Quality Auto|720p|1080p|4K  Season[ ] Episode[ ] Subs[en][ ] │
├──────────┬───────────────────────────────────────────────────┤
│ HISTORY  │ Results — "query" · N matches       288/260 side  │
│ [↻]      │  1  Title (year)          12px muted meta [1080p] │
│ ┌──────┐ │  2  Title — S02E05        Knaben · 52 seeds [PACK]│
│ │ row  │ │  ... rows 40px, index spine, zebra #121212/#212121│
│ └──────┘ │                                                   │
├──────────┴───────────────────────────────────────────────────┤ 28 status bar
│ Ready · N matches          ↑↓ select · ⏎ play · ⌘K commands │
└──────────────────────────────────────────────────────────────┘
```

- **Title bar 32px**: small cone glyph + `playr` 14px semibold
  left; ghost `⌘K Commands` button right (kbd chip).
- **Search row 48px**: input flex-1, height 36, bg `#121212`,
  radius 4, focus ring brand/link; solid brand-orange **Search**
  button 88px (white label). Enter = search (existing semantics).
- **Filters row 40px** (replaces the cramped 5-box row): labeled
  controls — Quality segmented chips (Auto/720p/1080p/2160p),
  Season/Episode small inputs (72px) with `Any` placeholder,
  Subs lang/pick text inputs, ghost **Reset** visible only when
  non-default. Collapsible via palette action (phase 2 if cheap).
- **Sidebar left 260px** (VLC playlist-splitter position; flat
  `#212121`, list on `#121212`): `HISTORY` header 11px `#8a8a8a`
  + refresh icon button; Continue Watching hero at top (most
  recent episode: title 14 semibold, `S01E02 · resume 1:01:01`
  muted, full-width **▶ Resume** brand-outline button), then
  **Next episode** button, divider, history rows. Below ~900px
  window width sidebar collapses (palette toggle).
- **Results**: header 28px (`Results — "query"` 13px semibold,
  right: `N matches · M engines` 12px muted). Rows **40px**:
  index `#n` 11px mono muted (24px column, ties to `--pick n`),
  title 13px white (truncate, flex-1), meta 12px `#8a8a8a`
  (`Knaben · ▲52 seeds`, hidden when 0), badges right: quality,
  SxxExx, PACK, year — 11px, `#2b2b2b` bg, 1px `#3d3d3d` border,
  radius 4, height 20. Selected: `#2a82da` fill, white text,
  2px brand left bar. Hover: blue 50% wash. Zebra rows:
  `#121212`/`#212121`.
- **Control/status bar 28px**: left status 12px (error text in
  error red), right key hints with kbd chips, far-right
  last-played title truncated.
- **Play affordance**: double-click/Enter on a row plays (existing
  detached `find --pick`); playing row gets bold title + 3px
  brand left bar (VLC currently-playing treatment).

## Type & spacing scale

- Fonts: platform sans (GPUI default); sizes: title row 13,
  meta 12, badges 11, headers 11 uppercase muted, status 12,
  wordmark 14 semibold. Line-heights ~1.3×.
- Spacing: scale 4/8/12/16; intra-row 8, bar padding 8×12,
  section gaps 16, radius: inputs/buttons 4, badges 4, palette 6,
  sidebar 0 (flush). No shadows except palette overlay.
- Accent budget: orange ≤ identity elements only; blue only
  selection/hover/focus-progress analogues; red only errors.

## States (inside results pane, never blank screen)

- Not searched: centered magnifier icon muted + `Search titles
  to play` 16px + hint line. Sidebar carries the idle screen.
- Searching: rows dim to 60% (or keep), status spinner +
  `Searching for "q"…`, Search button disabled (existing
  generation guard unchanged).
- No results: icon + `No matches for "q"` + muted filter hint +
  ghost **Clear filters** when filters active.
- Error: 32px error banner at pane top (`#d07277` on 10% alpha,
  Retry ghost button) + status line; stale results stay visible.
- No history: one muted line `Nothing watched yet…`.
Use gpui-component `Empty`/`Spinner`/`Alert` where they fit.

## Implementation notes for the redesign agent

- Theme fix first (snippet shape in diagnosis report): init →
  `Theme::change(Dark)` → `Theme::update` palette → root reads
  theme; delete all `rgb()` literals in render/badge/buttons.
- Replace hand-rolled button divs with real `Button` (primary =
  Search/Resume, ghost/danger variants for icon buttons); real
  `Select`/chips for Quality, `Input` for season/episode/subs.
- Two-line meta is deferred: single-line 40px rows with truncated
  title + right-aligned meta/badges (VLC playlist model). If
  truncation hurts at 1100px, revisit 52px two-line rows.
- Palette (Ctrl-K): `Command` widget, width 560, radius 6,
  border `#3d3d3d`, scrim `theme.overlay` 55%, kbd hints right.
- No logic changes: contract.rs, async/generation plumbing,
  palette/search/history actions stay as Phase 1 built them.
  This is a `render()` + theme-init restyle only.
- Verify visually: build MSVC release, launch, screenshot via
  PrintWindow + synthetic search (as done for Phase 1) and
  attach before/after. No push without user approval.
