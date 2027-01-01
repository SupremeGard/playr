# Stage 8 item #25: rem-based radius conversions

## Goal and scope

- Goal: replace fixed px radius conversions of rem radius tokens so radii follow
  text-scale zoom, with identical rendering at 100% text scale.
- Base commit: `8f845bd` (`refactor(vistora): share no-VPN policy predicates`).
- Date: 2026-12-31.
- In scope: `components/topbar.rs`, `pages/player_episodes.rs`,
  `pages/player_menu_panel.rs`, `pages/player_menu_panel/style.rs`, and the
  shared radius test in `theme.rs`.
- Out of scope and unchanged: theme fixed `theme.radius`/`theme.radius_lg`
  policy, pills, popover surface unification, and the raw `px(6.)` literal on
  the header `/` shortcut chip (a raw literal, not a rem-token conversion).
- No commit or push. The shared working tree carried concurrent Stage 8 edits
  from the episode-skeleton and grid-pitch tasks; verification ran in an
  isolated detached worktree at `/tmp/opencode/stage8-rem-radii-worktree`
  containing only these five files.

## Changes

- `components/topbar.rs`: search field radius changed from
  `px(RADIUS_CARD_REMS * REM_BASE_PX)` to `rems(RADIUS_CARD_REMS)`.
- `pages/player_episodes.rs`: episode card radius changed from
  `px(RADIUS_CARD_REMS * REM_BASE_PX)` to the GPUI Styled rem value for
  `RADIUS_CARD_REMS`.
- `pages/player_menu_panel.rs`: `close_button`, `icon_button`, and `action_row`
  radii changed from `px(style::MENU_ROW_RADIUS_PX)` to rems for
  `style::MENU_ROW_RADIUS_REMS`.
- `pages/player_menu_panel/style.rs`: removed `MENU_ROW_RADIUS_PX`; it existed
  only for the fixed-px conversion and was not used by measured geometry.
- `theme.rs`: added a test pinning `RADIUS_CARD_REMS`, `RADIUS_PANEL_REMS`, and
  `RADIUS_POPOVER_REMS` at their old 100% px values and their 150% text-scale
  values.
- GPUI component `Button` exposes an inherent `.rounded(impl Into<ButtonRounded>)`
  that only accepts `Pixels`, shadowing `Styled::rounded` (which accepts
  `AbsoluteLength`/`Rems`). The three Button-based sites therefore call
  `gpui_kit::Styled::rounded(button, rems(token))`; it writes the same
  `corner_radii` style that `Button` refines after its own `ButtonRounded`
  value, and it keeps the rem unit through render. The search field is a `Div`
  and uses `.rounded(rems(token))` directly.

## What stayed separate and why

- Menu placement constants (`MENU_WIDTH_PX`, `MENU_MAX_HEIGHT_PX`,
  `MENU_EDGE_PX`, `MENU_TOP_PX`, `MENU_GAP_PX`) were not converted; they are
  measured placement geometry and are not radius token conversions.
- `components/topbar.rs` `.rounded(px(6.))` for the `/` shortcut hint remains
  a raw px literal outside the rem-token conversion scope; the separate radius,
  pill, and popover vocabulary item can decide its token.
- Theme fixed px radii, `rounded_full`/pill usages, and popover surface radius
  or shadow unification were not changed.

## Changed files and net lines

| File | Production added | Production removed | Test added | Test removed | Net |
| --- | ---: | ---: | ---: | ---: | ---: |
| `crates/vistora/src/components/topbar.rs` | 2 | 2 | 51 | 0 | +51 |
| `crates/vistora/src/pages/player_episodes.rs` | 7 | 8 | 59 | 0 | +58 |
| `crates/vistora/src/pages/player_menu_panel.rs` | 10 | 11 | 35 | 5 | +29 |
| `crates/vistora/src/pages/player_menu_panel/style.rs` | 0 | 1 | 0 | 0 | -1 |
| `crates/vistora/src/theme.rs` | 0 | 0 | 28 | 0 | +28 |
| **Total** | **19** | **22** | **173** | **5** | **+165** |

Production net is `-3` lines; test net is `+168`. This evidence file is new
and not counted.

## Tests added

- `theme::tests::radius_tokens_match_old_pixels_at_100_percent_and_scale_with_text_zoom`:
  constructs a GPUI `div().rounded(rems(token))` and asserts the resolved
  corner radius equals the old 12/18/14 px values at 16px base and scales to
  18/27/21 px at `text_scale_font_px(150)` (24px).
- `components::topbar::tests::search_field_uses_rem_card_radius_that_scales_with_text_zoom`:
  constructs the real `search_field` and asserts 12px at 100% and 18px at 150%.
- `pages::player_episodes::tests::episode_card_uses_rem_radius_that_scales_with_text_zoom`:
  constructs a real `episode_card` and asserts 12px at 100% and 18px at 150%.
- `pages::player_menu_panel::tests::menu_row_radius_scales_with_text_zoom`:
  constructs a real menu `close_button` and asserts 8px at 100% and 12px at
  150%; also checks the bottom-right corner at 100%.
- `pages::player_menu_panel::tests::player_menu_placement_constants_stay_unchanged`:
  keeps the placement constant assertions and drops the removed
  `MENU_ROW_RADIUS_PX` assertions.

## Real-window screenshot comparison (100% text scale)

Harness: `/tmp/opencode/stage8-rem-radii-capture/capture.py` on the seeded Xvfb
harness (`/tmp/opencode/reusability-baseline/harness.py`,
`PLAYR_VISTORA_NATIVE_PLAYER=0`, VLC fixture) with a local `Signal Lost`
series seeded with three playable episodes from the synthetic Probe Film clip.
Capture inputs and scripts live under `/tmp/opencode/stage8-rem-radii-capture/`;
no PNGs were added to the repository.

Binaries under `target/stage8-rem-radii/`:

- `vistora-before` (base worktree at `8f845bd`): SHA-256
  `44df6b5cce9542b01dc5b7fb3e5e6e16c9b14c1c8aae292374a7a8a224db7b75`
- `vistora-after` (isolated worktree with only these five files): SHA-256
  `dc2b1d4bcf20b520d9ad7bc4812c53ba795d2487bbe1df56d72a7586c9fec061`

Comparison used `magick` raw RGB pixel diffs:

| Capture | Compared surface | Diff pixels | Result |
| --- | --- | ---: | --- |
| `header-rest-1440.png` | full frame (header, logo, search rest) | 0 | SHA-256 identical |
| `header-narrow-390.png` | full frame (narrow header, logo, search) | 0 | SHA-256 identical |
| `tvshows-1440.png` | full frame (static TV shows page) | 0 | SHA-256 identical |
| `header-search-focused-1440.png` | full frame | 17 | Only the focused input caret blink at `x=904, y=24..41`; search field/dropdown pixels otherwise identical |
| `player-episodes-1440.png` | full frame (episode sheet/cards, 1440) | 0 | SHA-256 identical |
| `player-episodes-390.png` | full frame (episode sheet/cards, 390) | 0 | SHA-256 identical |
| `menu-tracks-1440.png` | panel rect `(677,549)-(997,840)` | 0 | Interior, rows, buttons, outer radius identical |
| `menu-tracks-390.png` | panel rect `(12,333)-(332,624)` | 15 | All 15 within 14px outer corner notches (moving video behind rounded panel); 0 elsewhere |
| `menu-options-1440.png` | panel rect `(725,608)-(1045,840)` | 53 | All 53 within 14px outer corner notches; interior/rows/buttons 0 |
| `menu-options-390.png` | panel rect `(12,392)-(332,624)` | 0 | Panel, rows, buttons identical |
| `menu-tracks/options` header strips | top 68px at 1440 / 58px at 390 | 0 | Header/logo/search unchanged across menu captures |

`player-controls-1440.png` and `player-controls-390.png` differ in the video
area because the synthetic test pattern advances between captures; their top
header strips have 0 diff pixels. Episode sheet screenshots are hash-identical
in full, and menu panels are pixel-identical apart from exposed video in the
unchanged outer panel corner notches.

## Commands and results

All commands ran in `/tmp/opencode/stage8-rem-radii-worktree` with
`CARGO_TARGET_DIR=/home/playground/Projects/playr/target`, except where noted.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; no output |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked -- components::topbar components::controls pages::player theme::` | exit 0; 101 passed, 0 failed, 1965 filtered out; 9.02s |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- player:: shell::search shell::chrome search::` | exit 0; 47 passed, 0 failed, 59 filtered out; 105.05s |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings (forced clean worktree rebuild after a concurrent shared-target diagnostic cache replay; log: `/tmp/opencode/stage8-clippy.log`) |
| `cargo build -p vistora --locked` | exit 0; built `vistora-after` |
| `python3 scripts/size-budget.py` | `size-budget: OK`; baseline 0 file(s), 3 function(s); measured 875 file(s), 6375 function(s) |
| `python3 scripts/check_architecture.py` | `architecture: OK`; checked 769 file(s), 0 violation(s) |
| `git diff --check` | exit 0; no output |

## UNTESTED

- Real-window screenshots cover 100% text scale only; 150% scaling is covered
  by GPUI construction tests, not a 150% real-window capture.
- 820px tablet width, non-default themes, native-player builds, macOS, Windows,
  and full repository test suites were not run.
- The topbar `/` shortcut chip `.rounded(px(6.))` remains a raw px literal and
  is intentionally left for the separate radius/pill vocabulary work.
