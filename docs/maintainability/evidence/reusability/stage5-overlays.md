# Stage 5 item #26: named shared overlay/menu geometry constants

## Goal and scope

- Goal: name duplicated overlay/menu geometry constants where the same value
  and role are repeated, preserving exact values and visible output.
- Base commit: `d806175` (`refactor(vistora): type watchlist and filter controls`).
- Date: 2026-12-31.
- Scope: `theme.rs`, `pages/player.rs`, `pages/player_controls.rs`,
  `pages/player_menu_panel.rs`, `pages/player_menu_panel/style.rs`, and related
  tests (`pages/player/tests.rs`, `pages/player_menu_panel.rs`,
  `tests/vistora_e2e/library/home/overlay.rs`,
  `tests/vistora_e2e/settings/shortcuts.rs`). No commit or push.
- `components/controls.rs`, `components/profile_menu.rs`,
  `components/shortcuts_overlay.rs`, and `components/search_panel.rs` were
  inspected and left unchanged. `components/page_chrome.rs`,
  `components/collections.rs`, and `pages/player_menu_panel/video.rs` were not
  edited (other Stage 5 work).
- Concurrent Stage 5 edits were present in the shared tree (`player.rs`,
  `player_controls.rs`, `player_menu_panel.rs`, `style.rs`, `theme.rs`, and
  other geometry/cover/video files). Shared-tree `theme.rs` also carries the
  geometry agent's content-width/bottom-padding helpers alongside these
  constants. Verification ran in an isolated detached worktree at
  `/tmp/opencode/stage5-overlays-worktree` (`d806175` plus only this task's 8
  files); the shared tree matches those 8 files byte-for-byte except the
  other agent's additions in `theme.rs`.

## Named constants and replacements

| Token | Value | Replaces |
| --- | --- | --- |
| `theme::RADIUS_POPOVER_REMS` | `0.875` rem (14px at 16px base) | `pages/player.rs` go-to-time dialog `rounded(rems(0.875))`; `pages/player_menu_panel/style.rs` `MENU_PANEL_RADIUS_REMS` (removed) and `panel_root` `rounded(rems(...))`. |
| `theme::PLAYER_OVERLAY_MAX_WIDTH_REMS` | `60.0` rem (960px at 16px base) | `pages/player.rs` capture-note banner `max_w(rems(60.0))`; `pages/player_controls.rs` control bar `max_w(rems(60.0))`. |
| `pages/player_menu_panel/style.rs::MENU_ROW_RADIUS_PX` | `MENU_ROW_RADIUS_REMS * theme::REM_BASE_PX` (`8.0` px) | Three repeated `px(style::MENU_ROW_RADIUS_REMS * crate::theme::REM_BASE_PX)` expressions on the close, icon, and action buttons. |

Existing named player-menu placement constants (`MENU_WIDTH_PX = 300`,
`MENU_MAX_HEIGHT_PX = 420`, `MENU_EDGE_PX = 16`, `MENU_TOP_PX = 8`,
`MENU_GAP_PX = 8`) were already in `pages/player_menu_panel/style.rs` and were
left in that scope. Their px values were not converted to rem (zoom behavior
change, Stage 8 #25).

## Changed files and net lines

| File | Production added | Production removed | Test added | Test removed | Net |
| --- | ---: | ---: | ---: | ---: | ---: |
| `crates/vistora/src/theme.rs` | 8 | 0 | 8 | 0 | +16 |
| `crates/vistora/src/pages/player.rs` | 3 | 2 | 0 | 0 | +1 |
| `crates/vistora/src/pages/player_controls.rs` | 4 | 2 | 0 | 0 | +2 |
| `crates/vistora/src/pages/player_menu_panel.rs` | 5 | 4 | 14 | 0 | +15 |
| `crates/vistora/src/pages/player_menu_panel/style.rs` | 1 | 1 | 0 | 0 | 0 |
| `crates/vistora/src/pages/player/tests.rs` | 0 | 0 | 44 | 0 | +44 |
| `crates/vistora/tests/vistora_e2e/library/home/overlay.rs` | 0 | 0 | 22 | 0 | +22 |
| `crates/vistora/tests/vistora_e2e/settings/shortcuts.rs` | 0 | 0 | 13 | 0 | +13 |
| **Total** | **21** | **9** | **101** | **0** | **+113** |

Production net: +12. Test net: +101. This untracked evidence file is not
counted.

## Tests added or extended

- `theme::tests::player_overlay_geometry_constants_match_16px_base` pins
  `RADIUS_POPOVER_REMS == 0.875`, `PLAYER_OVERLAY_MAX_WIDTH_REMS == 60.0`, and
  their 14px/960px values at the 16px base.
- `pages::player_menu_panel::tests::player_menu_placement_constants_stay_unchanged`
  pins width 300, max height 420, edge 16, top/gap 8, and
  `MENU_ROW_RADIUS_PX == 8` derived from `MENU_ROW_RADIUS_REMS`.
- `pages::player::tests::gpui_menu_panel_geometry_stays_bounded_at_desktop_and_narrow_sizes`
  renders the tracks menu at 1440x900 and 390x800 and asserts width <= 300px,
  height <= 420px, 16px viewport edges, and clearance above measured chrome.
- `gpui_goto_time_dialog_renders_input_error_and_emits_dialog_commands` now
  also asserts the narrow 390x844 dialog width stays <= 320px (20rem max).
- `settings::shortcuts::shortcuts_accessibility_flow` now asserts the overlay
  is inside the viewport and its width <= 704px (44rem).
- `library::home::overlay::home_overlay_and_scroll_flow` now asserts profile,
  notifications, and search panels stay inside the viewport.

## What stayed separate and why

- **Anchored popovers** (`components/controls.rs::popover_panel`) keep
  `RADIUS_PANEL_REMS` (18px), `shadow_md`, and border styling; no radius/shadow
  unification or visible popover change. `popover_panel` was already shared and
  uses a named radius, so `controls.rs` is unchanged.
- **Player go-to/menu surfaces** keep `shadow_lg`, 14px popover/menu radius,
  and their existing padding; only the duplicated radius/width numbers became
  shared named tokens.
- **Shortcuts overlay** keeps `RADIUS_CARD_REMS` (12px), `shadow_lg`,
  `max_w(rems(44.0))`, and its `0.82` height fraction with 200px floor. The
  44rem value is the same number as `app_render/overlays.rs` status row and
  `theme::HEADER_PANEL_MAX_WIDTH_REMS` but serves a different role (modal max
  width vs status row max width vs header panel max width), so it stays
  separate.
- **Player go-to dialog** keeps `max_w(rems(20.0))`; it is the same number as
  `theme::NOTIFICATIONS_PANEL_WIDTH_REMS` (`20.`) but has a different role
  (dialog max width vs notification panel fixed width), so it stays separate.
- **`components/controls.rs` chip padding** `rems(0.875)` in `chip` and
  `neutral_chip` shares the number with `RADIUS_POPOVER_REMS` but is spacing,
  not a corner radius; left separate.
- **`pages/player_menu_panel/style.rs` placement px constants** remain in that
  menu-local module; they were already named and single-role. Converting them
  to rem would change zoom behavior (Stage 8 #25), so values and units are
  unchanged.
- **Row radius variants** in `player_menu_panel.rs` still use
  `rounded(rems(style::MENU_ROW_RADIUS_REMS))` on non-Button rows; the new
  `MENU_ROW_RADIUS_PX` only names the existing fixed-px Button conversion, so
  zoom behavior is unchanged.
- **Profile/search menus** already consume `popover_panel`,
  `PROFILE_MENU_WIDTH_REMS`, `cx.theme().radius`, and
  `SEARCH_THUMB_WIDTH_REMS`/`SEARCH_THUMB_HEIGHT_REMS`; their row heights
  (`rems(2.5)`) and other spacing were left separate because they have
  different roles and no other overlay duplicates them.
- **Shortcut key chip** (`components/shortcuts_overlay.rs::key_chip` and
  `pages/settings/shortcuts.rs`) belongs to Stage 4 #27 and was not touched.
  `components/search_panel.rs::poster_thumb` uses the same `rems(0.375)` radius
  as the key chip for a differently scoped thumbnail; left separate.

## Commands and results

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; no output |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` (isolated worktree) | exit 0; no warnings |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked -- theme:: pages::player_menu_panel pages::player:: components::profile_menu components::controls pages::player_controls` (isolated worktree) | exit 0; 88 passed, 0 failed, 1921 filtered out; 10.87s |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- player:: settings::shortcuts settings::profiles search:: shell:: library::home::overlay` (shared tree, includes concurrent edits) | exit 0; 61 passed, 0 failed, 45 filtered out; 173.03s |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- settings::shortcuts::shortcuts_accessibility_flow library::home::overlay::home_overlay_and_scroll_flow` (isolated worktree) | exit 0; 2 passed, 0 failed, 104 filtered out; 24.83s |
| `python3 scripts/size-budget.py` (isolated worktree) | exit 0; `size-budget: OK`; baseline 0 file(s), 3 function(s); measured 874 file(s), 6358 function(s); budgets file <= 1000 production lines, function <= 100 lines, args <= 5 |
| `python3 scripts/check_architecture.py` (isolated worktree) | exit 0; `architecture: OK`; checked 768 file(s), 0 violation(s) |
| `git diff --check` (isolated worktree) | exit 0; no output |

The initial shared-tree clippy run failed on
`pages/player_menu_panel/video.rs:236` (`missing_const_for_fn`), which is the
concurrent video-rows agent's in-progress file (explicitly out of scope). The
isolated worktree clippy run above passed with only this task's files applied.

## Real-window screenshots

Harness: `/tmp/opencode/stage5-overlays-capture/capture.py` using the seeded
Xvfb harness (`/tmp/opencode/reusability-baseline/harness.py`,
`PLAYR_VISTORA_NATIVE_PLAYER=0`, VLC player, synthetic Probe Film fixture) on
isolated displays. Base binary built from
`/tmp/opencode/stage5-overlays-base` (`d806175`); after binary built from
`/tmp/opencode/stage5-overlays-worktree` (this task's 8 files). Binaries saved
under `/home/playground/Projects/playr/target/stage5-overlays/`:

- `vistora-before`: SHA-256 `9a3df8080bce5db9a39545a3d6d9782d5aa8c1cc9a93048e5aeec0b8d9462ecd`
- `vistora-after`: SHA-256 `b597af82985eecca49aca9d94d6347d505f48fc1eabc0413c55e5894ee16f746`

Captures live under `/tmp/opencode/stage5-overlays-capture/{before,after}/`; no
PNGs were added to the repository.

| Capture | Region compared | Diff pixels | Result |
| --- | --- | ---: | --- |
| `movies-1440.png` | full frame (1440x960) | 0 | SHA-256 identical (`37656c86…5f4cd`); static baseline |
| `profile-menu-1440.png` | full frame (1440x960) | 0 | SHA-256 identical (`b93f52f3…3831`) |
| `search-panel-1440.png` | full frame (1440x960) | 0 | SHA-256 identical (`2b648d84…c51b`) |
| `audio-subtitles-1440.png` | panel rect `318x367+728+472` | 0 | Pixel-identical |
| `audio-subtitles-390.png` | panel rect `318x367+13+256` | 0 | Pixel-identical |
| `options-1440.png` | panel rect `318x230+776+609` | 8 (max channel delta 7) | All 8 pixels within 8px rounded corners (video frame behind corner alpha); 0 outside corners |
| `options-390.png` | panel rect `318x230+13+393` | 16 (max channel delta 2) | All 16 pixels within 8px rounded corners; 0 outside corners |
| `goto-time-1440.png` | dialog rect `318x154+563+437` | 0 | Pixel-identical |

Full-frame player captures differ outside those rects because the playing
synthetic video advances between captures; the panel/dialog regions above are
the geometry-bearing surfaces. OCR confirmed panel/dialog text (`Audio &
subtitles`, `Playback options`, `Go to time`, profile menu, search results) in
the after captures; the before captures show the same surfaces.

## UNTESTED

- Shortcuts overlay real-window screenshot was not captured: synthetic X11
  `?` (`shift+slash`) did not open the overlay under the capture harness.
  `settings::shortcuts::shortcuts_accessibility_flow` passes and now asserts
  the overlay stays inside the viewport and keeps the 44rem max width.
- Notifications popover real-window screenshot was not captured; the e2e
  `library::home::overlay` flow asserts profile, notifications, and search
  panels stay inside the viewport.
- Narrow 390px go-to-dialog real-window screenshot was not captured (the
  keyboard automation did not consistently open it at that size in either
  binary); the GPUI test asserts the narrow dialog stays within the viewport
  and <= 320px wide.
- Other player menu panels (chapters, video, audio effects, info, bookmarks)
  were not separately re-captured; they share `panel_root`/`panel_width` and
  cover the same shared constants, and existing unit/GPUI tests cover them.
- 820px tablet width, text-scale zoom, non-default themes, `native-player`
  feature builds, macOS, Windows, and unrelated concurrent worktree changes
  were not verified here.
