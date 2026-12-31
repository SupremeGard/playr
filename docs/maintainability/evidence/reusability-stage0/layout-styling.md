# VISTORA layout, styling value, responsive geometry, and formatting repetition audit

Snapshot: committed HEAD `7dbfbb1` at `/tmp/opencode/vistora-audit-head/crates/vistora`.
All paths below are relative to the repository (`crates/vistora/...`); line numbers are from the HEAD snapshot.
Read-only audit: no project files were changed.

## Existing helpers checked at HEAD

| Area | Existing helper / token | Location |
| --- | --- | --- |
| Responsive padding | `page_padding_rems`, `PAGE_PADDING_*_REMS`, `is_narrow`, breakpoints | `theme.rs:88-94, 206-228` |
| Rows/max heights | `layout_row_panel_max_height_rems`, `LAYOUT_ROW_PANEL_MAX_HEIGHT_FRACTION` | `theme.rs:230-237` |
| Radii | `RADIUS_CARD_REMS`, `RADIUS_PANEL_REMS`, `RADIUS_PILL_REMS` | `theme.rs:78-85` |
| Header/search geometry | `HEADER_HEIGHT_REMS`, `SEARCH_*_REMS`, `HEADER_PANEL_MAX_WIDTH_REMS`, `PROFILE_MENU_WIDTH_REMS`, `NOTIFICATIONS_PANEL_WIDTH_REMS`, `BOTTOM_NAV_HEIGHT_REMS` | `theme.rs:251-284` |
| Shared controls | `primary_button`, `secondary_button`, `chip`, `neutral_chip`, `pill`, `panel`, `popover_panel`, `skeleton`, `status_toast` | `components/controls.rs:15-199` |
| Page chrome | `heading_block`, `heading_with_optional_subtitle`, `stat_panel`, `stat_card`, `media_cover_layer`, `portrait_artwork` | `components/page_chrome.rs:10-151` |
| States / skeleton | `loading_state`, `skeleton_row`, `empty_state`, `empty_state_with_icon`, `error_state`, skeleton/card dims | `components/states.rs:10-158` |
| Rails | `rail_heading`, `rail_track`, `rail`, `RAIL_SECTION_GAP_REMS` | `components/poster_row.rs:18-220` |
| Poster/episode cards | `POSTER_WIDTH_REMS`, `POSTER_WIDTH_COMPACT_REMS`, `POSTER_HEIGHT_FACTOR`; episode width/aspect | `components/poster_card/card.rs:25-29`, `components/episode_card.rs:22-23` |
| Grid columns | `GRID_CARD_PITCH_PX`, `grid_columns` | `app_helpers.rs:30`, `app_helpers/player_wiring.rs:11-22` |
| Settings rows | `section_header`, `row`, `edit_row`, `cycle_row`, `retained_panel`, `frame_panel`, `frame_pill` | `pages/settings/section.rs:27-221` |
| Explore keyed state | private `keyed_state` | `pages/explore/header.rs:120-135` |

Useful existing facts:

- `page_padding_rems` is used by home (`pages/home/render.rs:175`), explore (`pages/explore/render.rs:15`), TV shows (`pages/tv_shows/render.rs:58`), details (`pages/details_layout.rs:15`), hero (`components/hero/layout.rs:34`), player episodes (`pages/player_episodes.rs:704`), topbar (`components/topbar.rs:217`), and grid math (`app_helpers/player_wiring.rs:13`, `pages/explore.rs:31,45`, `pages/explore_filters.rs:30`).
- The theme has three radius vocabularies: rem tokens (`RADIUS_CARD_REMS = 0.75` = 12px, `RADIUS_PANEL_REMS = 1.125` = 18px), fixed theme radii (`theme.radius = px(12.)`, `theme.radius_lg = px(18.)` at `theme.rs:378-379`), and GPUI Tailwind helpers (`rounded_lg()` = `rems(0.5)` = 8px, `rounded_xl()` = 12px, `rounded_md()` = 6px; verified from locked `gpui-macros 0.2.2`). These are not interchangeable.

---

# Findings, ranked by value vs risk

## 1. Outlined secondary panel/card surface chain repeated 31 times (plus 4 near-matches)

**Value:** high (largest exact repetition in the UI). **Risk:** low for chain extraction; separate visual decision for radius.

### Exact repeated evidence

The contiguous chain

```rust
.rounded_lg()
.bg(cx.theme().secondary)
.border_1()
.border_color(cx.theme().border)
```

occurs at 31 sites (`tests` excluded):

- `components/page_chrome.rs:52-59` (`stat_panel`, with `.p_4()`)
- `pages/search.rs:31-39`, `136-144`, `187-193`
- `pages/watchlist.rs:122-132`
- `pages/statistics.rs:157-167`, `169-192`, `328-359`
- `pages/history.rs:246-278`
- `pages/history/featured.rs:177-186`
- `pages/library/highlights.rs:85-119`, `122-162`
- `pages/library/duplicates.rs:66-109`
- `pages/library/series.rs:53-115`
- `pages/downloads.rs:275-364` (`share_dialog`), `529-603` (`export_dialog`), `605-654` (`remove_confirm`), `768-864` (`share_row`)
- `pages/settings/section.rs:45-71`, `83-108`, `109-139`, `140-159`, `160-170`
- `pages/settings/general.rs:176-236`, `307-364`
- `pages/settings/accessibility.rs:44-78`
- `pages/settings/playback.rs:62-107`
- `pages/settings/pin.rs:160-176`
- `pages/settings/profiles.rs:158-210`
- `pages/settings/confirmations.rs:40-51`
- `pages/settings/shortcuts.rs:246-301` (`preset_row`)

Near-matches that should be handled deliberately, not blindly merged:

- `pages/settings/shortcuts.rs:174-189` and `303-342` add a conditional/primary border color (`border_color(if capturing { primary } else { border })`, `border_color(primary)`).
- `components/page_chrome.rs:138-150` (`portrait_artwork`) adds `overflow_hidden()` and reorders before border.
- `components/controls.rs:132-139` (`panel`) and `pages/player_panels.rs:107-124` use `rounded(rems(RADIUS_PANEL_REMS))`, not `rounded_lg()`.
- `pages/tv_shows/local.rs:180-190` uses `rounded(rems(RADIUS_PANEL_REMS))` with the same secondary/border chain.

### Existing helper and radius mismatch

- `components/controls.rs:132-139` `panel(cx)` already exists, but bundles `p(rems(PANEL_PADDING_REMS))` and 18px (`RADIUS_PANEL_REMS`) radius; only 4 call sites use it (`components/states.rs:94,134`, `pages/details/collections.rs:108`, `pages/details_episodes.rs:353`).
- `components/page_chrome.rs:52-59` `stat_panel(cx)` is the p_4 variant but still duplicates the chain.
- `rounded_lg()` is GPUI's Tailwind helper = `0.5rem` = **8px**, not `theme.radius_lg` (18px) and not `RADIUS_CARD_REMS` (12px). The 31 sites therefore use an 8px radius that matches neither card nor panel token. `panel()`/`popover_panel()` use 18px; poster cards use 12px.

### Proposed shared piece

In `components/controls.rs` alongside `panel`/`popover_panel`:

```rust
pub(crate) fn panel_surface(cx: &App) -> Div {
    v_flex()
        .rounded_lg() // step 1 only: preserves current 8px appearance exactly
        .bg(cx.theme().secondary)
        .border_1()
        .border_color(cx.theme().border)
}
```

Then:
- `stat_panel(cx)` becomes `panel_surface(cx).p_4()`.
- 31 sites become `panel_surface(cx)` plus their existing padding/direction/extra modifiers.
- For sites that are `h_flex`/plain `div`, use `panel_surface(cx).flex_row()` / keep `.flex()` as needed (as `popover_panel` already does at `app_render/overlays.rs:122`).
- Leave `panel(cx)` untouched in step 1, or make the radius decision separately: changing `panel_surface` to `rounded(rems(RADIUS_PANEL_REMS))` is a visible 8px -> 18px change on 31 surfaces and must be reviewed against DESIGN.md “panels 18px / cards 12px”. If 18px is chosen, update `panel()` and `stat_panel()` together and test at 390/820/1440 and 150% text scale.

### What stays different

Keep explicit at each call site: padding (`p_2`/`p_3`/`p_4`/`p_5`/`p_6`), flex direction/alignment, `.relative()`, `.overflow_hidden()`, `.cursor_pointer()`, hover behavior, conditional/primary border color in shortcut capture rows, surface role (`secondary` vs `popover` vs `background`), and shadow (`popover_panel` keeps `shadow_md`; no shadow here).

### Conservative net lines saved

31 exact sites × 3 lines removed (4-line chain -> 1 call) = ~93 lines gross, minus helper (~7 lines) and a few orientation adjustments: **~70–85 net lines**. A first batch covering `stat_panel` + 5 settings files + 4 page panes gives ~40–50 net lines with low risk.

### Risk and reason

Low at 100% text scale if `panel_surface` uses `rounded_lg()` (pixel-identical). Medium if radius is unified in the same step because 31 surfaces change visually and at non-100% text scale the Tailwind/rem/fixed-px radii diverge. Do not include the conditional-border shortcut rows until a variant slipstream is decided; do not use `panel(cx)` directly because its padding/radius differ.

### Small no-visible-change step + tests/geometry

1. Add `panel_surface(cx)` with `.rounded_lg()`; make `stat_panel(cx)` delegate to it.
2. Migrate the 31 exact sites in small batches (settings rows/dialogs first, then pages), keeping padding chains unchanged.
3. Extend `components/controls.rs:209-226` construction test to call `panel_surface` and `stat_panel`; add a render geometry test that sibling panel rects share identical left/right/top/bottom insets and that two `panel_surface().p_3()` surfaces have equal bounds at 1440/820/390.
4. If radius is later unified, add explicit assertions for resolved corner radius (or compare rendered bounds/screenshots at 100% and 150% text scale).

---

## 2. Card width/aspect constants are duplicated; episode skeleton shape is geometrically wrong

**Value:** high correctness (loading placeholder does not match loaded card). **Risk:** low for constant extraction; medium visual change for the skeleton fix.

### Repeated evidence

- `components/poster_card/card.rs:25-27`:
  - `POSTER_WIDTH_REMS = 11.875`
  - `POSTER_WIDTH_COMPACT_REMS = 8.75` (private)
  - `POSTER_HEIGHT_FACTOR = 1.5`
- `components/episode_card.rs:22-23`:
  - `EPISODE_WIDTH_REMS = 16.875` (private)
  - `EPISODE_HEIGHT_FACTOR = 9.0 / 16.0` (private)
- `components/states.rs:30-33` duplicates all four sizes:
  - `EPISODE_CARD_WIDE_REMS = 16.875`
  - `EPISODE_CARD_NARROW_REMS = 13.5`
  - `SKELETON_POSTER_WIDE_REMS = 11.875`
  - `SKELETON_POSTER_NARROW_REMS = 8.75`
- `components/states.rs:55-85` `skeleton_row` computes height as `card_width_rems * 1.5` (literal `1.5`, poster ratio only).
- `pages/tv_shows/rails.rs:57-63` repeats the same `skeleton` row shape with literal `width_rems * 1.5`.
- `pages/details_episodes.rs:72-73` hard-codes `(4.0, 2.25)` / `(5.0, 2.8125)` (16:9 aspect) instead of reusing `EPISODE_HEIGHT_FACTOR`.
- `pages/tv_shows/rails.rs:165-180`: “Recently added episodes” loading branch calls `skeleton_dims(narrow)` (poster width/count) and `skeleton_row(...)` (poster 1.5 ratio), while the loaded rail at `pages/tv_shows/rails.rs:185-201` uses `episode_card_width_rems(narrow)` and landscape `EpisodeCard` (9:16).
- `pages/home_sections.rs:69-78` + `288-299`: the home “Recently added episodes” loading branch uses `poster_skeleton_row` (poster width and portrait ratio), while loaded cards at `pages/home_sections.rs:307-333` use `episode_card_width_rems` and landscape `EpisodeCard`.

Consequence: both “Recently added episodes” loading states render tall poster-shaped placeholders (11.875×17.8rem or 8.75×13.1rem) where the loaded card is a 16:9 landscape episode card (16.875×9.49rem wide / 13.5 rem narrow), causing a visible layout jump and misleading skeleton.

### Existing helper / proposed shared piece

- Existing `skeleton_dims`, `episode_card_width_rems`, `skeleton_row` are in `components/states.rs`; `poster_card` and `episode_card` own card geometry but keep key pieces private.
- Expose geometry from card owners:
  - `pub(crate) fn poster_width_rems(narrow: bool) -> f32` (or make compact width `pub(crate)` and use constants) in `components/poster_card/card.rs`.
  - `pub(crate) const EPISODE_HEIGHT_FACTOR: f32 = 9.0 / 16.0;` and `pub(crate) fn episode_width_rems(narrow: bool) -> f32` in `components/episode_card.rs` (or a small `components/card_geometry.rs` if both card modules should not depend on each other).
- Change `skeleton_row` to take explicit `height_rems` or a `SkeletonShape` enum (`Poster` / `Episode`), and derive:
  - poster: width `poster_width_rems(narrow)`, height `width * POSTER_HEIGHT_FACTOR`
  - episode: width `episode_width_rems(narrow)`, height `width * EPISODE_HEIGHT_FACTOR` (+ any agreed caption reserve).
- Replace literal `1.5` in `states.rs:80` and `tv_shows/rails.rs:60` with `POSTER_HEIGHT_FACTOR`; replace episode tile dims in `details_episodes.rs:72-73` with width pairs derived from `EPISODE_HEIGHT_FACTOR`.
- Leave skeleton counts (`SKELETON_WIDE_COUNT = 4`, `SKELETON_NARROW_COUNT = 2`) and poster-only rail skeleton behavior unchanged; episode skeleton count may need a product decision.

### What stays different

Poster skeleton remains portrait 2:3; episode skeleton is landscape 16:9; skeleton counts and narrow widths; details episode rows use compact 4rem/5rem thumbnails (two sizes) and 16:9 ratio; player episode thumbnails use their own responsive widths (`pages/player_episodes.rs:90-100`). Do not collapse those responsive width policies into one constant.

### Conservative net lines saved

Removing duplicated constants (`states.rs:30-33` partly) and literals saves ~5–10 net lines; the real value is geometric correctness.

### Risk and reason

Low for exposing/reusing constants and poster skeleton (identical output at 100%). The episode skeleton fix changes loading appearance (desired, but visible) and needs explicit review; no backend/behavior change.

### Small no-visible-change step + tests/geometry

1. Expose card width/aspect helpers and derive `states.rs` constants from them; replace literal `1.5` with `POSTER_HEIGHT_FACTOR` everywhere that is poster-only (no visual change).
2. Add pure tests:
   - `skeleton_dims(false).1 == poster_card::poster_width_rems(false)`, narrow matches compact width; `episode_card_width_rems(false) == episode_card::episode_width_rems(false)`.
   - assert poster skeleton aspect `height/width == 1.5`; episode skeleton aspect `height/width == 9/16` after the shape change.
3. Add a geometry test rendering a skeleton row and loaded card row at 390/1440 and asserting skeleton artwork bounds equal card artwork bounds (width and height tolerance ≤ 0.5px); decide/record whether caption reserve is included.
4. Fix `pages/home_sections.rs` and `pages/tv_shows/rails.rs` loading branches to pass episode shape in a separate commit after the test fails first.

---

## 3. Grid column math and chunked grid-row construction duplicated; `GRID_CARD_PITCH_PX` is stale

**Value:** high responsive-geometry value. **Risk:** medium if pitch is corrected, because column counts/visible layout change. **Line savings:** low–medium (~10–18).

### Repeated evidence

- `app_helpers.rs:30`: `GRID_CARD_PITCH_PX = 258.`
- `app_helpers/player_wiring.rs:11-22`: `grid_columns` computes content width with `page_padding_rems(viewport_px) * 2.0 * REM_BASE_PX`, then loops using `GRID_CARD_PITCH_PX`, clamp 2..8.
- Actual poster card pitch is `POSTER_WIDTH_REMS` (11.875rem = 190px) + grid gap `gap_3()` (0.75rem = 12px) = **202px**, or with the rail/explore gap `0.875rem` (14px) = **204px**. 258px equals the unrelated collection card width `15.375rem` (246px) + 12px (`components/collections.rs:106,170`), strongly suggesting a copied/stale constant.
- `grid_columns` feeds columns for TV shows (`app_render/page_shell.rs:325`), watchlist (`346`), search (`341`), library (`353`), downloads (`351`). At 1440px, content = `1440 - 2*3.5*16 = 1328px`; current returns 5 (5*258=1290) while six 190px cards + five 12px gaps = 1200px fit, leaving ~128px unused; at 1280px content=1168, current returns 4 while five cards need 998px.
- Explore defines its own independent formula:
  - `pages/explore.rs:15-19`: `MOVIES_MIN_CARD_WIDTH_PX = 170.`, `MOVIES_GRID_GAP_REMS = 0.875`, max 10.
  - `pages/explore.rs:30-41` `movies_grid_columns`: subtracts `page_padding_rems * 2 * REM_BASE_PX`, loops 170px + 14px gap; test asserts 390→2, 820→4, 1440→7 (`pages/explore/tests.rs:23-35`).
  - `pages/explore.rs:44-52` `movies_card_width_rems`: repeats the same content-width subtraction, gap conversion, then derives card width in rems.
- Duplicate content-width subtraction also occurs in `pages/explore_filters.rs:28-36` (in rems form: `viewport_width / REM_BASE_PX - 2.0 * page_padding_rems(viewport_width)`).
- Chunked grid-row chain `h_flex().items_start().gap_3()` repeated in:
  - `pages/library/series.rs:18-43` (`single_rows`) and `100-112` (season rows)
  - `pages/tv_shows/local.rs:95-121` (`poster_grid`) and `135-159` (`season_section`)
  - `pages/watchlist.rs:172-190`
  - `pages/search/ready.rs:124-136`
  - `pages/downloads.rs:103-133` (same plus `flex_wrap`, `w_full`, `min_w_0`)
  - `pages/explore/local.rs:50-77` (same idea with `MOVIES_GRID_GAP_REMS`, explicit `with_width_rems`).
- Existing tests lock current column counts: `app/tests/shell.rs:56-62` (1280→4, 600→2, 200→2, 2400→8) and `pages/explore/tests.rs:23-35`.

### Existing helper / proposed shared piece

1. `theme.rs` (or `app_helpers.rs`):
   ```rust
   pub fn page_content_width_px(viewport_width_px: f32) -> f32 {
       (viewport_width_px - page_padding_rems(viewport_width_px) * 2.0 * REM_BASE_PX).max(0.0)
   }
   pub fn page_content_width_rems(viewport_width_px: f32) -> f32 {
       page_content_width_px(viewport_width_px) / REM_BASE_PX
   }
   ```
   Use it in `grid_columns`, `movies_grid_columns`, `movies_card_width_rems`, `filters_panel_width_rems` (preserving each function’s existing `.max(...)` floor). Note explore clamps content to `MOVIES_MIN_CARD_WIDTH_PX` before calculations; preserve that call-site floor.
2. Single source for card pitch:
   - Add `POSTER_GRID_GAP_REMS` and derive pitch in one place (e.g. `app_helpers` or `components/poster_card`):
     `POSTER_WIDTH_REMS * REM_BASE_PX + gap_rems * REM_BASE_PX`.
   - Decide whether the grid gap is `gap_3` (0.75rem) used by library/tv/search/watchlist or `0.875rem` used by rails/explore; expose it as a token instead of repeating `gap_3` in 5 files.
3. Optional tiny grid-row helper in `components/poster_card` or `components/controls`:
   ```rust
   pub(crate) fn grid_row(children: impl IntoIterator<Item = AnyElement>) -> Div
   // h_flex().w_full().min_w_0().items_start().gap_3().children(children)
   ```
   Only migrate rows using exact `gap_3`; leave explore (0.875rem gap + explicit widths) and downloads (`flex_wrap`) separate or give helper a `gap_rems` parameter.

### What stays different

Explore’s fluid card width with 170px minimum and max 10 columns is a deliberate different grid policy; keep it. Rails use horizontal scroll and their own 0.875rem gap; collection cards use 15.375rem width; downloads use wrap and card content; search results with multiple groups use `poster_row_with_play`. Do not merge those card contents.

### Conservative net lines saved

~8–12 from content-width helper, ~5–8 from grid-row helper; pitch derivation removes 2 constants and guards drift: **~12–18 net lines**. Main payoff is one geometry owner rather than raw LOC.

### Risk and reason

Content-width extraction is behavior-preserving (same arithmetic). Correcting `GRID_CARD_PITCH_PX` from 258 to ~202 is a real visible layout change (more columns, fills right edge) and would invalidate the locked tests; it must be a separate, user-reviewed geometry change, not hidden under refactoring. Do not change it in the same commit as helper extraction.

### Small no-visible-change step + tests/geometry

1. Add `page_content_width_px`/`_rems` and replace the four duplicated expressions; add a test asserting exact equality with `viewport_width - 2 * page_padding_rems(width) * 16` at 390/820/1440 and that existing `grid_columns`/`movies_grid_columns` outputs are unchanged.
2. Extract the `gap_3` grid-row chain without changing call-site modifiers; assert generated rows have `items_start` and gap identical in a construction/geometry test.
3. Only then evaluate pitch fix separately: add a geometry test rendering a poster row at 1280/1440 and asserting rightmost card right ≤ content right and next card would exceed content right; update `shell.rs` / `explore/tests.rs` expectations with screenshots at 1440/820/390.

---

## 4. Page frame and responsive padding conventions diverge across pages

**Value:** medium-high consistency/responsive correctness. **Risk:** low for helper seams; medium for changing visible padding at narrow widths. **Line savings:** ~5–15.

### Repeated evidence

- Seven pages hard-code the same frame:
  ```rust
  let mut page = v_flex().gap_4().p_6();
  ```
  at:
  - `pages/collection.rs:344`
  - `pages/statistics.rs:389`
  - `pages/watchlist.rs:154`
  - `pages/history.rs:314`
  - `pages/search.rs:283`
  - `pages/settings.rs:90`
  - `pages/library.rs:155`
  `pages/downloads.rs:88` is the variation `v_flex().gap_3().p_6().pb(rems(4.0)).min_w_0()`.
- Responsive pages use `page_padding_rems(viewport_width)` and explicit bottom padding:
  - `pages/home/render.rs:175-195` (`px(rems(padding_rems))`, `.pb(rems(if narrow { 2.5 } else { 4.0 }))`, conditional top)
  - `pages/explore/render.rs:15,30-36` (same, plus responsive gap `if narrow {1.5} else {2.0}`)
  - `pages/tv_shows/render.rs:58,70-76` (same, gap 2.25)
  - `pages/details/body.rs:80-86` (`px(padding_rems)`, pt 1.5, pb 2.5)
- The same bottom-padding expression `rems(if narrow { 2.5 } else { 4.0 })` is repeated at `pages/home/render.rs:189`, `pages/explore/render.rs:36`, `pages/tv_shows/render.rs:76`; downloads uses fixed 4.0 at `pages/downloads.rs:88`.
- The seven fixed-`p_6` pages do not receive `viewport_width`, so at phone width they use 24px side padding while responsive pages use `PAGE_PADDING_NARROW_REMS = 1.0` (16px) and tablet 32px vs fixed 24px. This contradicts the responsive brief for phone/tablet padding and means bottom padding differs between pages.
- Page wrapper `v_flex()` lacks `w_full().min_w_0()` on fixed pages, while responsive frames include them; shell scroll owner at `app_render/page_shell.rs:359-383` already supplies `flex_1().w_full().min_w_0()...overflow_y_scroll()`.

### Existing helper / proposed shared piece

- Existing `theme::page_padding_rems` and `is_narrow` are already the intended responsive tokens.
- Add `pages/page_chrome.rs` / `theme.rs` helper:
  ```rust
  pub fn page_bottom_padding_rems(narrow: bool) -> f32 {
      if narrow { 2.5 } else { 4.0 }
  }
  ```
  and for the common fixed pages a seam:
  ```rust
  pub(crate) fn padded_page(gap_rems: f32) -> Div {
      v_flex().gap(rems(gap_rems)).p_6()
  }
  ```
  capturing the exact current chain (use `gap(rems(1.0))` for gap_4, `0.75` for downloads; verify gap_4 = 1rem = 16px; yes Tailwind spacing 4 = 1rem).
- Later, thread `viewport_width` into the fixed pages and use a responsive page frame:
  ```rust
  pub(crate) struct PageFrame { padding_rems: f32, bottom_padding_rems: f32, narrow: bool }
  pub(crate) fn page_frame(viewport_width: f32, gap_rems: f32, bottom_extra: bool) -> Div
  ```
  Keep home hero full-bleed exception (hero before padded body) and details/player exceptions explicit.

### What stays different

Home hero is full-bleed and body padding applies only after it (`pages/home/render.rs:180-195`); details has its own pt 1.5/pb 2.5 (`details/body.rs:84-86`); downloads uses gap_3 and explicit bottom 4rem; explore has responsive gap; settings/collection/watchlist/search/history/statistics/library share gap_4 but may later choose responsive densities; player page has no page padding. Do not fold player overlays into `padded_page`.

### Conservative net lines saved

Immediate `page_bottom_padding_rems` saves only ~3–5 lines; `padded_page` is a one-line-for-one-line seam (0 line savings but centralizes the transition). Full responsive frame deduplication saves ~10–15 lines but changes visible padding on 7 pages at narrow/tablet widths.

### Risk and reason

Low for helpers preserving current values; medium for switching fixed pages to `page_padding_rems` because <1100px/<760px layout changes and existing screenshots may encode old 24px padding. Some pages lack `viewport_width` in input structs, so threading it touches `app_render/page_views.rs`, `page_shell.rs`, and page inputs.

### Small no-visible-change step + tests/geometry

1. Add `page_bottom_padding_rems` and replace the 3 repeated ternary expressions; test `page_bottom_padding_rems(true)==2.5`, `false==4.0`.
2. Add `padded_page(gap_rems)` and migrate the 7 fixed pages + downloads (explicit gap); assert identical construction in a test or snapshot bounds.
3. Add a responsive geometry test/e2e check per page at 390/820/1440: content left/right inset equals expected page padding, bottom breathing room ≥ 2.5/4.0rem; existing e2e responsive files (`tests/vistora_e2e/shell/responsive.rs`, `library/movies/responsive.rs`, `tv_details/responsive.rs`) are the right place once padding is unified.

---

## 5. Heading/eyebrow/subtitle blocks are reimplemented instead of using `page_chrome`

**Value:** medium-high. **Risk:** low for eyebrow helper; medium for parameterizing heading blocks because ids, roles, sizes, and gaps differ. **Line savings:** ~35–45 net.

### Repeated evidence

`components/page_chrome.rs:10-50` already provides `heading_block` and `heading_with_optional_subtitle` (eyebrow `text_xs font_semibold primary`; title `rems(1.875) font_semibold foreground`; optional subtitle `text_sm muted_foreground`; `gap_2`). Used by:
- `pages/library.rs:156-161`
- `pages/search.rs:286-291`
- `pages/statistics.rs:390-395`
- `pages/history.rs:315-331`
- `pages/watchlist.rs:155-160`

Other pages hand-roll the same eyebrow/title/subtitle composition:

| Site | Structure and differences |
| --- | --- |
| `pages/collection.rs:285-318` (`header_block`) | eyebrow + title `rems(1.75)` semibold + optional subtitle; `gap_1` |
| `pages/settings/section.rs:239-262` (`frame_heading_block`) | eyebrow "PREFERENCES" + title `rems(1.875)` semibold + subtitle; `gap_1`; no id/role |
| `pages/downloads.rs:145-192` (`header`) | eyebrow "DOWNLOADS" + title `rems(1.875)` semibold with `id="downloads-title"`/`Role::Heading`/aria/test_support + subtitle; `gap_1`; extra folder row |
| `pages/tv_shows/render.rs:15-55` (`page_header`) | eyebrow "BROWSE" + title `rems(2.5)` bold with `id="tv-shows-heading"`/`Role::Heading`/aria/test_support + subtitle; `gap(rems(0.375))`; `line_height(1.05)` |
| `pages/explore/header.rs:83-118` (`page_header`) | responsive title `2.125/2.5625/3.5` bold with `id="movies-heading"`/aria/test_support + subtitle `0.9375` / line-height 1.5; no eyebrow; `gap(rems(0.5))` |

Individual eyebrow chain `.text_xs().font_semibold().text_color(cx.theme().primary)` appears in 7 real page-heading positions (above) plus 2 coincidental status labels that must **not** be merged: `pages/history.rs:30-49` (`play_pill` label) and `pages/details_episodes.rs:212-220` ("Watched" label).

`rail_heading` style (`font_family(FONT_DISPLAY).text_size(rems(1.375)).font_bold()...`) is also duplicated by:
- `pages/tv_shows/rails.rs:25-38` (`section_heading`)
- `pages/home_sections/remote.rs:32-62` (`empty_remote_section`, including hand-built heading id `rail-{slug}-heading` matching `rail_heading`'s id)
- `components/states.rs:64-69` (`skeleton_row` title; no line height)
- `components/collections.rs:153-164` (Collections heading)

### Existing helper / proposed shared piece

1. Immediate low-risk helper in `components/page_chrome.rs`:
   ```rust
   pub(crate) fn eyebrow(label: &str, cx: &App) -> Div {
       div()
           .text_xs()
           .font_semibold()
           .text_color(cx.theme().primary)
           .child(label.to_string())
   }
   ```
   Use in `heading_with_optional_subtitle` and the 6 structural page headers; leave play_pill/Watched status labels alone.
2. Typed heading spec (not a mega-builder; make differences explicit):
   ```rust
   pub(crate) struct HeadingSpec<'a> {
       pub eyebrow: Option<&'a str>,
       pub title: &'a str,
       pub subtitle: Option<&'a str>,
       pub title_size_rems: f32,          // 1.75 / 1.875 / 2.5, default 1.875
       pub title_bold: bool,              // semibold default; bold for tv shows
       pub gap_rems: f32,                 // 0.25 / 0.375 / 0.5, caller chooses
       pub heading_id: Option<&'a str>,   // enables Role::Heading + aria_label + test_support
   }
   ```
   Implement via one `heading(spec, cx)`; keep `heading_block`/`heading_with_optional_subtitle` wrappers for existing pages. Migrate collection, settings, downloads, tv_shows one at a time with explicit values. Keep `explore/header.rs` separate (responsive display title, no eyebrow) unless a `TitleScale` enum is introduced deliberately.
3. For rail headings: reuse `rail_heading(title, None, cx)` in `home_sections/remote.rs:32-62` (same id/label/style; exact visible match), and add a small `rail_heading_text(title, id, cx)` if tv_shows needs custom stable ids. `components/collections.rs` and `states.rs` can use the same text style helper or remain separate if line-height differences are intentional.

### What stays different

Keep: explore’s responsive title scale; tv_shows 2.5rem bold title; collection 1.75rem/small gap; settings 1.875rem/small gap; downloads id + extra folder row; heading ids/aria text used by e2e selectors; rail heading line-height vs skeleton title; no eyebrow on explore. A single generic “page header” that erases these differences would hide deliberate visual hierarchy—the typed spec keeps them visible at the call site.

### Conservative net lines saved

Eyebrow helper: 7 sites × ~3 lines -> ~18–21 lines net after helper. Parameterized heading for 4 manual blocks (downloads 47 lines, tv_shows 41, collection 34, settings 24 -> specs/calls) saves ~35–50 gross, conservative combined **~35–45 net lines** after wrappers/fields. Rail reuse saves ~8–10 additional lines.

### Risk and reason

Eyebrow extraction is low risk (identical style). Heading parameterization is medium because sizes/gaps vary and changing any default moves visible text; also must preserve `id("downloads-title")`, `id("tv-shows-heading")`, `aria_label`, `Role::Heading`, and `.test_support()` selectors used by tests. Do not change `heading_block` defaults for existing pages.

### Small no-visible-change step + tests/geometry

1. Add `eyebrow` and use it in `heading_with_optional_subtitle` + the 6 structural headers; assert rendered title/eyebrow bounds unchanged via construction tests and existing e2e selectors (`downloads-title`, `tv-shows-heading`, `movies-heading`).
2. Extend `components/page_chrome.rs:164-195` tests for eyebrow helper and heading-with-optional-subtitle with/without subtitle.
3. Migrate collection/settings/downloads/tv_shows to `HeadingSpec` with explicit values and run e2e screens with selectors; add a geometry test comparing title top/left offsets at 1440/820/390.

---

## 6. Raw px, duplicated rem->px conversions, and radius/vocabulary drift

**Value:** medium correctness at zoom/token level. **Risk:** low for the exact duplicate conversions; medium if all raw px are converted at once. **Line savings:** ~0–5 lines (this is primarily correctness).

### Repeated evidence

#### 6a. Same rem token converted to fixed px in some places, `rems()` elsewhere

- `.rounded(px(RADIUS_CARD_REMS * REM_BASE_PX))`:
  - `components/topbar.rs:526`
  - `pages/player_episodes.rs:647`
  - while `components/poster_card/card.rs:114,181`, `components/episode_card.rs:101,182`, `pages/player_controls.rs:100` use `.rounded(rems(RADIUS_CARD_REMS))`.
- `.rounded(px(style::MENU_ROW_RADIUS_REMS * crate::theme::REM_BASE_PX))` in `pages/player_menu_panel.rs:291,323,376`, while the same menu uses `.rounded(rems(style::MENU_ROW_RADIUS_REMS))` at `pages/player_menu_panel.rs:414`, `tracks_subtitles.rs:486,505`, `bookmarks.rs:171`, `options.rs:490,592,713`, `subtitle_search.rs:130`, `tracks_audio.rs:428`.
- These are pixel-identical at 100% text scale (16px base) but fixed at larger text scale, contradicting the rem tokens and the theme’s text-scale zoom (`theme.rs:199-204, 377`).

#### 6b. Theme radii are fixed px while font_size scales

- `theme.rs:377-379`: `theme.font_size = px(text_scale_font_px(text_scale_percent))`; `theme.radius = px(12.)`; `theme.radius_lg = px(18.)`.
- At 150% text scale, rem surfaces/radius tokens scale (e.g. `RADIUS_PANEL_REMS` 27px) while theme-radius controls (buttons/inputs/menu rows via `cx.theme().radius`, `theme.radius_lg`) remain 12/18px; `rounded_lg()` Tailwind helper stays 8px at 100% or scales if rem helper is used—three policies.

#### 6c. Raw px literals inside component chains

- `components/topbar.rs:410` `.h(px(2.5 * REM_BASE_PX))` (should use `SEARCH_HEIGHT_PX` or `rems(SEARCH_HEIGHT_REMS)`), `412` `px(0.0)`, `524-526` `gap(px(8.))`, `px(px(14.))`, `.rounded(px(RADIUS_CARD_REMS * REM_BASE_PX))`, `554-559` `.h(px(20.))`, `.min_w(px(20.))`, `.px(px(4.))`, `.rounded(px(6.))`. Nearby wordmark/nav use `rems()` (`419,424,435,475,487`).
- `pages/player_seek.rs:303-305` volume thumb `.top(px(-2.)).ml(px(-4.)).size(px(8.))`; `348` chapter tick `.w(px(2.))`; `360-362` loop marker `.top(px(-2.)).h(px(10.)).w(px(2.))`; `374` hover tick `.w(px(2.))`; `383-385` seek thumb `.top(px(-2.)).ml(px(-5.)).size(px(10.))`. Seek track heights use `h_1p5`/`h_1` rem helpers, so thumb/tick geometry does not scale with them.
- `pages/player_mini.rs:86-87` poster thumb `.w(px(28.)).h(px(42.))` (2:3 but fixed px; could be rems(1.75/2.625)); `pages/settings/profiles.rs:60` `size(px(28.))`; `pages/statistics.rs:341` `.w(px(3.))`; `pages/settings/pin.rs:167` `w(px(360.))`.
- `pages/player_menu_panel/style.rs:1-6` `MENU_WIDTH_PX = 300`, `MENU_MAX_HEIGHT_PX = 420`, margins 24/16/8 while rows/padding/text around it are rems; menu will not scale with text size.
- `pages/player.rs:412-413` `px(0.)` zero-size probe is harmless; `pages/player.rs:507-508` `MINI_VIDEO_WIDTH/HEIGHT` 320/180 likely video-surface physical dimensions; `theme.rs:100` `HIT_TARGET_MIN_PX = 44` is an explicitly tested fixed accessibility target (`theme.rs:595-600`).

#### 6d. Pill/radius vocabulary

- `.rounded_full()` (Tailwind 9999px) occurs 22 times, e.g. `pages/player_seek.rs:285,296,306,326,335,386`, `pages/history.rs:37`, `pages/statistics.rs:63,68,342`, `pages/details/hero.rs:75`, `pages/player_transport.rs:134`, `pages/player.rs:296,472`, `components/no_vpn.rs:29`.
- `.rounded_full_style(cx)` (theme-aware, squares when theme radius zero) occurs 23 times in controls/poster buttons/topbar, e.g. `components/controls.rs:18,39,81,111,175,185`, `components/topbar.rs:426,489,598,610`.
- `.rounded(rems(RADIUS_PILL_REMS))` occurs 14 times in poster badges/pills, e.g. `components/poster_card/artwork.rs:176,194,233`, `components/poster_card/buttons.rs:59,78`, `components/hero/content.rs:35,60,142,147`.
- All render as pills at default theme; they diverge if theme radius is zeroed or radii are tuned. Pick one canonical pill approach (`rounded_full_style(cx)` for theme-owned pills, `RADIUS_PILL_REMS` where rem token needed) and use one radius scale (Tailwind `rounded_md` 6px matches `.rounded(rems(0.375))` in key chips/shortcuts).

### Existing helper / proposed shared piece

- No new visual helper needed for 6a: replace the six fixed-px conversions with `.rounded(rems(RADIUS_CARD_REMS))` / `.rounded(rems(style::MENU_ROW_RADIUS_REMS))` (exact same at 100%, coherent at zoom).
- Add local named rem constants for seek geometry (`SEEK_THUMB_REMS`, `SEEK_TRACK_THICKNESS_REMS`, `SEEK_MARKER_HEIGHT_REMS`, etc.) and use `rems()`; or document fixed-px exceptions in one place if deliberately physical. Same for mini/profile avatar/tile sizes and player menu width/margins (likely rem tokens).
- Make theme radii scale with `text_scale_font_px(text_scale_percent)` or centralize radii in rem tokens and set `theme.radius`/`radius_lg` from them so controls and explicit rem surfaces agree at zoom.
- Pill: add a short rule/token; use `rounded_full_style(cx)` for theme-owned pills (already available) or `RADIUS_PILL_REMS` consistently; keep `rounded_full()` for intentional tiny circles if equivalent.

### What stays different

Keep fixed px for genuine physical/platform geometry: `HIT_TARGET_MIN_PX = 44` (tested invariant), native video dimensions, measured bounds sentinels (`px(0.)`), wheel line pixels (`WHEEL_LINE_PX`), and any canvas/raster geometry. Do not convert `WHEEL_LINE_PX` or hit targets without a design decision. Keep `MAX`/constraint values in their owning module; only consolidate duplicated token conversions.

### Conservative net lines saved

~0–5 lines; replacing six conversions is net-neutral. Named constants reduce churn slightly. Correctness at 150% text scale is the payoff.

### Risk and reason

Low for 6a (pixel-identical at 100%; changes only at non-100% text scale) and pill token normalization at default (identical pills). Medium for converting seek/topbar raw px literals to rems because it changes geometry at 125–150% zoom (desired per design guide, but visible and must be verified); topbar has mixed fixed-px layout math (`header_layout` computes px from `REM_BASE_PX`), so converting individual fields without converting header math can desynchronize search field height/right offset. Do theme radius scaling as a separate reviewed change.

### Small no-visible-change step + tests/geometry

1. Replace six `.rounded(px(... * REM_BASE_PX))` with `.rounded(rems(...))`; add unit tests asserting at rem base 16 they resolve to 12px card radius / 8px menu row radius and at rem 24 they scale with rem (not fixed).
2. Add named constants for repeated topbar raw literals and seek geometry without changing values yet; add construction tests for topbar/seek UI at 100% and 150% text scale.
3. Theme radius test (`theme.rs` accessibility test at `602-631`): assert radius, radius_lg, font_size, and rem token resolution stay coherent at 100/150; add screenshot/geometry check of header search field vs `header_layout` offsets at 100/125/150.
4. Pill normalization: compare rendered border-radius for one control per family at default theme; no visual diff expected.

---

## 7. Popup/menu/overlay surfaces and geometry constants split across several local conventions

**Value:** medium consistency (design guide: one popover surface). **Risk:** low for constants; medium if shadow/radius unified. **Line savings:** ~0–5.

### Repeated evidence

- `components/controls.rs:141-148` `popover_panel(cx)` = `rounded(rems(RADIUS_PANEL_REMS))` (18px), `bg(popover)`, `border_1`, `border_color(border)`, `shadow_md`. Used at:
  - `app_render/overlays.rs:118-128` (notifications)
  - `components/profile_menu.rs:32-38`
  - `components/search_panel.rs:51`
  - `pages/explore_filters/presets.rs:200-213`
- Same popup concept reimplemented with different radius/shadow:
  - `pages/player.rs:202-215` (`goto_time_panel`): `popover`, `border_1`, `border_color`, `rounded(rems(0.875))` (14px), `shadow_lg`, p_4.
  - `pages/player_menu_panel.rs:182-201`: `popover`, `border_1`, `border_color`, `rounded(rems(style::MENU_PANEL_RADIUS_REMS))` where `pages/player_menu_panel/style.rs:8` defines `MENU_PANEL_RADIUS_REMS = 0.875` (14px), `shadow_lg`, p_2.
  - `components/shortcuts_overlay.rs:86-103`: `popover`, `border_1`, `border_color`, `rounded(rems(RADIUS_CARD_REMS))` (12px), `shadow_lg`, p_4.
  - `components/controls.rs:162-181` `status_toast`: `popover` + border + `shadow_md` + pill radius (intentional toast shape).
  - `components/command_palette.rs:41-50`: inline secondary surface with bottom border, not a popup; keep separate.
- Duplicate player overlay geometry literals:
  - `.max_w(rems(60.0))` at `pages/player.rs:468` (`capture_note_banner`) and `pages/player_controls.rs:193` (`control_bar`).
  - `rounded(rems(0.875))` at `pages/player.rs:211` and `style::MENU_PANEL_RADIUS_REMS` at `pages/player_menu_panel.rs:194`.
  - `pages/player_menu_panel/style.rs:1-6` px constants (`MENU_WIDTH_PX=300`, `MENU_MAX_HEIGHT_PX=420`, margins 24/16/8) mixed with rem row/padding styles.
- Existing library helper: gpui-component `ThemeStyled::popover_style(cx)` exists in the locked dependency (`gpui-component 0.13.0`, `styled.rs:150-194`) and uses `theme.popover`, popover shadow ring, and `theme.radius`; VISTORA does not call it and instead hand-builds four variants. `components/search_panel.rs:292` and `components/profile_menu.rs:131` use `rounded(cx.theme().radius)` for rows, showing theme radius is in use nearby.

### Proposed shared piece

- Minimal tokens in `theme.rs` or `pages/player_menu_panel/style.rs` re-exported:
  ```rust
  pub const RADIUS_POPOVER_REMS: f32 = 0.875;
  pub const PLAYER_OVERLAY_MAX_WIDTH_REMS: f32 = 60.0;
  ```
  Replace `pages/player.rs:211` and `style.rs:8` with `RADIUS_POPOVER_REMS`; replace both `max_w(rems(60.0))` with `PLAYER_OVERLAY_MAX_WIDTH_REMS`.
- Add a typed popup surface seam only after a visual decision:
  ```rust
  pub(crate) fn popup_surface(cx: &App, elevation: PopupElevation) -> Div
  // bg(popover), border/border_color, radius from token, shadow_md for Anchored / shadow_lg for Modal
  ```
  Or adopt gpui-component’s `popover_style(cx)` for all popups if its 12px/theme radius + popover shadow is approved. Do not unify anchored vs modal shadow blindly: notifications/profile/search/filter panels currently use `shadow_md` and 18px radius; player goto/menu use `shadow_lg` 14px; shortcuts modal uses 12px.
- Move player menu width/max-height/margins to rem tokens if zoom behavior is desired (separate from constant naming).

### What stays different

Anchored popovers (`shadow_md`, 18px panel radius), modal/dialog surfaces (`shadow_lg`), pill toasts (`rounded_full_style`, `shadow_md`), inline command palette (bottom border, no shadow), player menu placement clamp (`MENU_WIDTH_PX` / `MENU_HORIZONTAL_MARGIN_PX` / `MENU_MAX_HEIGHT_PX`), shortcuts max height fraction `0.82` with 200px floor. Keep `max_w(rems(44.0))` in `app_render/overlays.rs:245` (status toast row) and `components/shortcuts_overlay.rs:94` (dialog max width) **separate**—same number, unrelated roles; likewise do not pair them with `HEADER_PANEL_MAX_WIDTH_REMS = 44.` (`theme.rs:266`).

### Conservative net lines saved

~0–3 lines; value is preventing drift between popup surfaces and making shadow/radius decisions explicit.

### Risk and reason

Low for tokenizing 0.875 / 60rem (no output change). Medium for unifying popup radius/shadow or adopting `popover_style(cx)`—visible on every popover/menu/dialog and could conflict with DESIGN.md’s rounded panels; needs screenshot review and geometry checks for clamp/offset behavior.

### Small no-visible-change step + tests/geometry

1. Add constants and replace the two duplicated 14px usages and two 60rem max widths; test constant values equal current at 16px base.
2. Add geometry tests asserting player menu max width/height bounds at 1440×900 and narrow 390×800 (`pages/player_menu_panel.rs` has placement helpers), goto dialog width, shortcuts overlay bounds at short viewport, and notification/profile/search popover bounds; keep existing profile_menu bounds tests (`components/profile_menu.rs:270-315`).
3. Only then decide popup radius/shadow unification with screenshots at 100% and 150%.

---

## 8. Lower-value repeated pieces (small, low risk)

### 8a. Keyboard key chip style duplicated

- Evidence: `components/shortcuts_overlay.rs:27-41` (`key_chip`) and `pages/settings/shortcuts.rs:97-111` both build:
  `.px(rems(0.5)).py(rems(0.125)).rounded(rems(0.375)).border_1().border_color(border).text_xs().font_semibold().text_color(foreground).whitespace_nowrap()`.
  Only `bg` differs: `shortcuts_overlay` uses `cx.theme().secondary`; settings uses `cx.theme().background`. `pages/player_menu_panel` also uses `rounded(rems(0.375))`/pills for other concepts; don’t merge those.
- Proposed: `components/controls.rs` `pub(crate) fn key_chip(label: impl Into<SharedString>, background: Hsla, cx: &App) -> impl IntoElement` (or enum `KeyChipSurface::{Secondary, Background}`) so the background difference is explicit; or have settings call a shared `key_chip_with_background`.
- What stays different: background surface; settings adds accessibility labels to its row, shortcuts overlay adds row aria label. Keep those.
- Savings: ~8–12 net lines. Risk low. Test: construction/render bounds equal width/height/padding for both; e2e shortcut tests keep labels.

### 8b. Settings row label chain repeated

- Evidence: `pages/settings/section.rs:54-62`, `99-106`, `125-132` and `pages/settings/general.rs:324-332` all repeat `.w_56().flex_shrink_0().text_sm().font_semibold().text_color(cx.theme().foreground)`.
- Proposed: `pages/settings/section.rs` `pub(super) fn row_label(label: &str, cx: &App) -> Div` used inside `row`, `edit_row_with_input_id`, `cycle_row`, and `general::limit_row`.
- What stays different: label values, right-side control layout, `limit_row` row body.
- Savings: ~5–8 net lines. Risk low. Test: construction/geometry asserts all four settings rows share identical label width (14rem = 224px) and left edge; existing e2e settings tests still find controls.

### 8c. State-region wrapper (`keyed_state`) is local to explore

- Evidence: `pages/explore/header.rs:120-135` defines `keyed_state(id, label, role, child)` wrapping `.id().role().aria_label().test_support().w_full().min_w_0()`. Equivalent wrappers are hand-built for empty/loading states at:
  - `pages/home_sections.rs:156-169`, `175-186`, `225-247`
  - `pages/tv_shows/local.rs:246-255`, `267-279`
  - `pages/downloads.rs:948-956` (simpler wrapper)
- Proposed: promote `keyed_state` to `components/states.rs` (name e.g. `state_region`) and use it for these page states; keep a simple `div` variant for wrappers needing different width/role.
- What stays different: ids, aria labels, roles (`Status`, `Note`), optional width/min_w_0 decisions; explore remote/local keeps its exact ids.
- Savings: ~10–15 net lines. Risk low; must preserve ids/aria/role used by tests/e2e. Test: construction test and e2e selectors for `explore-*-empty`, `home-empty-*`, `tv-shows-local-*`, `downloads-empty`; assert wrapper bounds are full width.

### 8d. Artwork overlay badge geometry duplicated

- Evidence: `components/poster_card/artwork.rs:143-202` (rating/quality pill and New badge) and `pages/downloads/cards.rs:57-104` (status badge / percent chip) repeat:
  `.absolute().top(rems(0.625)).right/left(rems(0.625)).rounded(rems(RADIUS_PILL_REMS)).bg(background alpha OVERLAY_BACKDROP_ALPHA).px(rems(0.5)).py(rems(0.125)).text_size(rems(0.75)).font_semibold()` (New badge uses primary fill/pill; downloads badges use `RADIUS_PILL_REMS`/backdrop alpha).
- Proposed (only if you want it): `components/poster_card/artwork.rs` export `pub(crate) fn artwork_badge_shell(cx: &App, corner: BadgeCorner, background: Hsla) -> Div` or keep values in a shared constants block (`BADGE_INSET_REMS = 0.625`, `BADGE_PADDING_X_REMS = 0.5`, `BADGE_PADDING_Y_REMS = 0.125`, `BADGE_TEXT_REMS = 0.75`). Avoid hiding content differences.
- What stays different: fill/color (New primary vs backdrop alpha), text weight (bold vs semibold), star/icon content vs text, id/role/test_support on status/new badges.
- Savings: ~8–12 net lines. Risk low for constants; medium for shell because of fill/alignment differences. Test: geometry assertion of badge inset/pill size on poster/download card at 1440 and 390; existing poster card tests.

### 8e. Stat card rows repeat `h_flex().items_stretch().gap_4()` + 3 `stat_card`s

- Evidence: `pages/history.rs:219-244`, `pages/statistics.rs:239-265`, `pages/library/highlights.rs:164-186`; also `pages/library/highlights.rs:195` panel rows.
- Proposed: `components/page_chrome.rs` `pub(crate) fn stat_row(cards: impl IntoIterator<Item = impl IntoElement>) -> impl IntoElement` returning `h_flex().items_stretch().gap_4().children(cards)`; or keep existing row in call site and pass a slice of `(label,value,sub)`.
- What stays different: number of cards (3 vs 4), values, sublabels.
- Savings: ~3–5 lines. Risk low. Test: children equal widths within row at 1440 and wrap/shrink behavior at 390 (currently h_flex without flex_wrap may overflow at narrow; verify existing responsive behavior before adding helper).

---

# Reviewed and deliberately not merged

- **Coincidental `rems(44.0)`**: `app_render/overlays.rs:245` status toast constraint, `components/shortcuts_overlay.rs:94` dialog max width, `theme.rs:266` header panel max width. Different roles; keep separate constants.
- **Coincidental `text_xs().font_semibold().text_color(primary)`**: `pages/history.rs:30-49` (`play_pill`) and `pages/details_episodes.rs:212-220` ("Watched") match the eyebrow chain visually but are status/emphasis labels, not page eyebrows; do not pass them to `eyebrow`.
- **Same numeric values, unrelated roles**: `rems(1.25)` (title sizes, paddings, control radius, icon sizes), `rems(0.625)` (padding vs hero top offsets vs badge insets), `rems(0.75)` (text sizes, gaps, padding), `px(2.)`/`px(8.)`/`px(10.)` in seek controls (tick vs thumb vs volume), `rems(1.75)` (stat value vs collection/featured titles vs download button size), `rems(2.75)` (button height vs player menu height vs badges). Keep separate unless a semantic token is chosen.
- **Different popup roles**: `max_w(rems(44.0))` toast vs dialog; `popover_panel` anchored shadow vs `shadow_lg` modal vs pill toast; command palette inline panel; do not collapse shadows/radii blindly.
- **Different scroll owners**: `app_render/page_shell.rs:359-383`, `components/command_palette.rs:61-68`, `components/shortcuts_overlay.rs:131-138`, `pages/explore_filters/presets.rs:200-213` each own distinct scroll handles/regions; do not factor into one scroll wrapper without a shared behavior contract.
- **Different row geometries**: profile menu rows (`components/profile_menu.rs:124-141`, 2.5rem height) vs search result rows (`components/search_panel.rs:271-310`, min 3.75rem with poster thumb) vs settings rows; different content density, keep separate.
- **Gradients/fallbacks**: artwork placeholder gradients differ by context/angle/alpha (`components/poster_card/artwork.rs:50-72` 160°, `pages/downloads/cards.rs:38-54` 160° with icon, `components/hero/background.rs:22-42` 135° with initial, `pages/details/hero.rs:240-261` 135°, `components/page_chrome.rs:102-124` 180° with title). Similar structure, different visual intent; only the duplicated small “first alphanumeric initial + • fallback” calculation appears in three places (`components/hero/background.rs:17-21`, `pages/details/hero.rs:233-239`, `pages/details_episodes.rs:86-92`) and could become a tiny utility later (low value).
- **Progress bars**: poster overlay (`components/poster_card/artwork.rs:205-218`, 0.1875rem), hero (`components/hero/content.rs:132-153`, 0.1875rem pill), featured history (`pages/history/featured.rs:63-103`, h_1 rounded), statistics (`pages/statistics.rs:47-80`, h_2), seek/volume tracks (`pages/player_seek.rs`). Different contexts/heights/colors; don’t merge.
- **Empty/loading/error states**: already centralized in `components/states.rs` and used consistently (40 call sites); no duplicate state component definitions found. Only wrapper ids/roles (8c) and loading_state surface/panel padding (`components/states.rs:10-28` uses `p(rems(PANEL_PADDING_REMS))` without `panel(cx)` surface) are separate concerns; the latter would be a visible design change, so leave for design review.

---

# Recommended execution order (smallest risk first)

1. **Zero-visible-change token/helper batch**:
   - `panel_surface(cx)` with exact current `rounded_lg()`; `stat_panel` delegates; migrate 31 exact sites in batches (start settings + pages).
   - Expose card geometry helpers; replace duplicate constants and literal `1.5` for poster skeletons; add content-width helper, `page_bottom_padding_rems`, `eyebrow`, `key_chip`, `row_label`, `state_region` promotion, `stat_row`.
   - Replace six fixed-px rem radius conversions; add popup/player overlay constants without changing values.
2. **Regression/geometry/codepath tests for step 1**:
   - pure constant/ratio tests; construction tests for new helpers; browser/e2e selector preservation; geometry bounds at 390/820/1440; text-scale 100/150 token tests.
3. **Explicit visible design decisions, one at a time with screenshots**:
   - Choose canonical panel/card radius token (8px Tailwind accidental vs 12px card/18px panel); migrate and compare.
   - Fix `GRID_CARD_PITCH_PX` and shared grid gap; update locked column tests with review.
   - Fix episode skeleton shape/aspect (loading layout change).
   - Unify responsive page frames/padding on the 7 fixed-`p_6` pages (thread viewport width).
   - Decide popup radius/shadow unification (or `popover_style(cx)` adoption) and theme-radius zoom scaling / raw-px seek-player geometry scaling.

**Summed conservative net line saving estimate:** ~140–185 lines, dominated by finding 1 (~70–85) and finding 5 (~35–45); findings 2, 3, 4, 8 add ~25–50 combined. Findings 6–7 are mostly consistency/correctness with small LOC effect.
