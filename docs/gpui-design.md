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

## Palette — Zed One Dark (user choice, 2026-12-12, over VLC)

The VLC-authentic palette was drafted first (upstream
`applyDarkPalette`: `#212121`/`#121212`/`#2a82da`); the user
chose Zed One Dark instead. Layout/states below are unchanged;
only hues swap. Tokens verbatim from Zed's `one.json`:

| Token | Hex | ThemeColor fields |
|---|---|---|
| window bg | `#3b414d` | `background`, `title_bar`, `status_bar` |
| panel/sidebar | `#2f343e` | `sidebar`, `sidebar_foreground=#dce0e5`, `sidebar_border=#363c46`, `popover` |
| toolbar | `#282c33` | (render divs: search/filters rows) |
| element/input bg | `#2e343e` | `button`, `muted`; input fill derives from `input` border in dark |
| hover | `#363c46` | `button_hover`, `list_hover` |
| selected | `#454a56` | `list_active`, `button_active`, `selection` |
| primary text | `#dce0e5` | `foreground`, `button_foreground`, `list_highlight_foreground`=accent |
| secondary text | `#a9afbc` | `muted_foreground` (placeholders/disabled ride on this) |
| placeholder | `#878a98` | (check contrast vs element bg when applying) |
| accent/primary | `#74ade8` | `primary`, `accent`, `caret`, `list_active_border`; `primary_foreground` dark `#14171c` on accent fills |
| border | `#464b57` | `border`, `input`, `ring` is focus: `#47679e` |
| variant border | `#363c46` | `status_bar_border`, separators |
| error | `#d07277` on `#d072771a` | status/errors only |
| overlay scrim | `#000000` @55% | `overlay` |

Accent budget: accent appears only on the Search button, the
selected-row left bar + index, focus rings, and Resume outline.
Selected rows use the lifted `#454a56` fill (not accent fill),
per Zed. (Hex values in the Layout section below predate this
palette swap — this table wins.)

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
