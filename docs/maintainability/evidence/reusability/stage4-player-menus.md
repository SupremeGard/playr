# Stage 4 items #15 and #17: player menu chrome and row specs

## Goal and scope

- Goal: replace split player menu title/icon/slug/close metadata with one typed
  `PlayerMenuChrome` table, and share the identical value, step, and labeled-input
  row shapes, with no visible or behavior change.
- Base commit: `f7d97a6` (`refactor(vistora): share settings rows and download dialogs`).
- Date: 2026-12-31.
- In scope: `crates/vistora/src/pages/player_menu_panel.rs`,
  `crates/vistora/src/pages/player_menu_panel/**` (including new `chrome.rs` and
  `rows.rs` split modules), `crates/vistora/src/pages/player_transport.rs`,
  `crates/vistora/src/pages/player/tests.rs`, and this evidence file.
- No commit or push. Stage 3 `menu_note_box`, `two_line_row_content`,
  `track_row_content`, and `delay_row` were reused unchanged.
- Concurrent unrelated Stage 4 working-tree edits were present in the shared tree.
  Initial verification ran in an isolated worktree; after a combined-verification
  size-budget failure on `player_menu_panel.rs`, cohesive code was moved into
  `player_menu_panel/chrome.rs` and `player_menu_panel/rows.rs`, and the final
  verification commands below ran in the shared working tree
  (`/home/playground/Projects/playr`).

## Changed files and net lines

| File | Production added | Production removed | Test added | Test removed | Net |
| --- | ---: | ---: | ---: | ---: | ---: |
| `crates/vistora/src/pages/player_menu_panel.rs` | 20 | 0 | 269 | 0 | +289 |
| `crates/vistora/src/pages/player_menu_panel/chrome.rs` | 114 | 0 | 0 | 0 | +114 |
| `crates/vistora/src/pages/player_menu_panel/rows.rs` | 175 | 0 | 0 | 0 | +175 |
| `crates/vistora/src/pages/player/tests.rs` | 0 | 0 | 128 | 0 | +128 |
| `crates/vistora/src/pages/player_menu_panel/audio_effects.rs` | 76 | 130 | 0 | 0 | -54 |
| `crates/vistora/src/pages/player_menu_panel/video.rs` | 60 | 112 | 0 | 0 | -52 |
| `crates/vistora/src/pages/player_transport.rs` | 72 | 137 | 0 | 0 | -65 |
| `crates/vistora/src/pages/player_menu_panel/info.rs` | 4 | 21 | 0 | 0 | -17 |
| `crates/vistora/src/pages/player_menu_panel/options.rs` | 6 | 22 | 0 | 0 | -16 |
| `crates/vistora/src/pages/player_menu_panel/tracks.rs` | 4 | 20 | 0 | 0 | -16 |
| `crates/vistora/src/pages/player_menu_panel/bookmarks.rs` | 10 | 19 | 0 | 0 | -9 |
| `crates/vistora/src/pages/player_menu_panel/tracks_subtitles.rs` | 23 | 30 | 0 | 0 | -7 |
| `crates/vistora/src/pages/player_menu_panel/chapters.rs` | 7 | 13 | 0 | 0 | -6 |
| `crates/vistora/src/pages/player_menu_panel/tracks_audio.rs` | 13 | 14 | 0 | 0 | -1 |
| **Total** | **584** | **518** | **397** | **0** | **+463** |

Production net: +66. Test net: +397. This untracked evidence file is not counted.
New split files are counted by physical lines above; the size-budget measured
production line counts are in the layout table below.

## Final file layout and size-budget

Size-budget splits run with `python3 scripts/size-budget.py` (production lines
blank comments, literals, and inline test-only items):

| File | Physical lines | Production lines | Contents |
| --- | ---: | ---: | --- |
| `crates/vistora/src/pages/player_menu_panel.rs` | 1170 | 754 | Module root, `MenuPlacement`, `menu_chrome`, panel dispatch/placement/backdrop, panel primitives, notes/track/delay helpers, inline tests |
| `crates/vistora/src/pages/player_menu_panel/chrome.rs` | 114 | 108 | `PlayerMenuChrome`, ordered `PLAYER_MENU_CHROME`, `menu_header`, `menu_panel_root` |
| `crates/vistora/src/pages/player_menu_panel/rows.rs` | 175 | 166 | `ValueRowSpec`, `RowIconTone`, `StepRowSpec`, `LabeledInputSpec`, `menu_value_row`, `menu_step_row`, `labeled_input_block` |

`player_menu_panel.rs` is 246 production lines below the 1000-line budget.
`chrome.rs` and `rows.rs` expose `pub(super)` items (with
`pub(crate)` chrome type/table and `menu_chrome` re-exported from the module root
to preserve existing crate-internal paths and exports).

## #15 PlayerMenuChrome

`PlayerMenuChrome` and the ordered `PLAYER_MENU_CHROME` table live in
`pages/player_menu_panel/chrome.rs`, keyed by the existing `PlayerMenuKind`;
`menu_chrome` remains at the module root and `menu_header`/`menu_panel_root` live
in `chrome.rs`:

| Kind | Title | Icon | Toggle ID | Close ID | Close label | Panel ID |
| --- | --- | --- | --- | --- | --- | --- |
| `Tracks` | Audio & subtitles | `Captions` | `player-toggle-tracks` | `player-tracks-close` | Close audio & subtitles | `player-tracks-panel` |
| `Options` | Playback options | `SlidersHorizontal` | `player-toggle-options` | `player-options-close` | Close playback options | `player-options-panel` |
| `Chapters` | Chapters | `List` | `player-toggle-chapters` | `player-chapters-close` | Close chapters | `player-chapter-list` |
| `Video` | Video adjustments | `Clapperboard` | `player-toggle-video` | `player-video-close` | Close video adjustments | `player-video-panel` |
| `AudioEffects` | Audio effects | `AudioLines` | `player-toggle-audio-effects` | `player-audio-effects-close` | Close audio effects | `player-audio-effects-panel` |
| `Info` | Media information | `Info` | `player-toggle-info` | `player-info-close` | Close media information | `player-info-panel` |
| `Bookmarks` | Bookmarks | `Bookmark` | `player-toggle-bookmarks` | `player-bookmarks-close` | Close bookmarks | `player-bookmarks-panel` |

- `menu_chrome(PlayerMenuKind)` returns the typed entry with an explicit panic
  message if a future kind is missing. The `Info` title uses `INFO_PANEL_TITLE`.
- `menu_header(kind, meta, on_command, cx)` builds the existing `HeaderSpec` from
  the table. `menu_panel_root(kind, placement, children, cx)` uses the table's
  `panel_id` and `title` for the existing `panel_root` ID/ARIA arguments.
- All seven menu panels (`audio_effects`, `bookmarks`, `chapters`, `info`,
  `options`, `tracks`, `video`) now use `menu_header` and `menu_panel_root`.
- `player_transport.rs` replaces the seven bespoke toggle functions with
  `menu_toggle_button(menu, command, enabled, state, on_command)` and
  `menu_toggle_label`. The table supplies `toggle_id`, `icon`, and the static
  title; chapters keeps the dynamic `Chapters ({count})` label. Availability
  conditions stay at the existing `menu_toggle_controls` call sites:
  `audio_effects_available`, `video_adjust_available`, `bookmarks_available &&
  can_embed`, `media_info_available`, nonempty chapters, and always-present
  tracks/options. Commands stay explicit at the call sites, including
  `PlayerCommand::AudioEffects(AudioEffectsCommand::ToggleMenu)`. Existing
  disabled behavior is preserved (`can_embed` for audio effects, video, info,
  bookmarks, chapters; always enabled for tracks/options).
- `PlayerMenuChrome` stores explicit `toggle_id`, `close_id`, and `panel_id`
  fields instead of a slug. The chapters panel ID is `player-chapter-list` rather
  than `player-chapters-panel`, and explicit static IDs avoid runtime formatting
  and keep every selector literal.
- Exception unchanged: `subtitle_search.rs` still builds its own `HeaderSpec`
  (`SUBTITLE_SEARCH_PANEL_LABEL`, `IconName::Search`, `player-subtitle-search-close`,
  `SUBTITLE_SEARCH_CLOSE_LABEL`) and `panel_root("player-subtitle-search-panel", ...)`
  because it is a subpanel of `Tracks`, not a `PlayerMenuKind`.

## #17 Value, step, and labeled-input specs

All new specs and helpers live in `pages/player_menu_panel/rows.rs`, re-exported
from the module root for the menu submodules and existing tests.

### `ValueRowSpec` and `menu_value_row`

`ValueRowSpec` carries `id`, `label`, `aria_label`, `value_id`, `value`, `icon`,
`icon_tone`, `selected`, `toggle`, `enabled`, `command`, and `on_command`.
`menu_value_row` builds `[menu_icon, row_label_text, value_text]` and calls the
existing `action_row`.

- `RowIconTone::FollowSelection` keeps the audio-effects toggle rows' selected
  accent icon (primary when selected, muted otherwise).
- `RowIconTone::Muted` keeps the muted leading icon used by video choice rows,
  cycle rows, style rows, and the migrated plain value rows (`Stereo mode`,
  `High-quality scaling`, `Text size`).
- `selected` and `toggle` are passed unchanged to `action_row`, preserving
  persistent toggle rows vs non-toggle cycle/style rows and all selected colors.
- Thin adapters `audio_toggle_row`, `video_choice_row`, `audio_cycle_row`, and
  `subtitle_style_row` stay in their owner modules. They map local specs and
  `model.can_embed`/explicit `enabled` into `ValueRowSpec`; audio effects wraps
  `AudioEffectsCommand` into `PlayerCommand::AudioEffects` in the adapter, and
  all IDs, labels, ARIA text, values, and command values stay unchanged.

### `StepRowSpec` and `menu_step_row`

`StepRowSpec` carries the row/value/button IDs, labels, ARIA strings, icon,
per-side `decrement_command`/`increment_command`, per-side enabled flags, and
`on_command`. `menu_step_row` builds `[menu_icon, row_label_text, value_text,
minus icon_button, plus icon_button]` and calls `static_row`.

- `audio_step_row` and `video_step_row` remain thin adapters. Audio computes
  `PlayerCommand::AudioEffects(AudioEffectsCommand::Adjust(control, -step/+step))`
  and `model.can_embed && !decrement_disabled`/`!increment_disabled`; video
  computes `PlayerCommand::AdjustVideo(control, -step/+step)` and
  `model.can_embed`. Step constants, signs, units, and audio bank bounds stay in
  the existing model/adapters.
- `StepRowSpec` keeps per-side commands and enabled flags rather than deriving
  them inside the shared helper, so command mapping and disabled policy stay
  with the audio and video owners.

### `LabeledInputSpec` and `labeled_input_block`

`LabeledInputSpec` carries `id`, `label`, `aria_label`, and the input entity.
`labeled_input_block` owns the shared `v_flex` block, muted semibold label,
`Input::new(input).id(id).aria_label(aria_label)`, and spacing. Migrated call
sites: audio filters input, audio preset-name input, and video filters input.
Subtitle-search inputs keep their separate form layout.

### What stayed separate

- Audio preset rows (optional selected check, dynamic ID/ARIA, dynamic label),
  audio default/track/device rows (trailing chevron, check, message row), and
  audio device option rows keep their bespoke builders.
- Subtitle off/secondary/track rows (two-line track content, selected check,
  secondary ARIA wrapper), subtitle toggle row (pill), and reset/apply action
  rows keep their existing builders.
- Options speed/loop/sleep/capture/transport rows and the audio equalizer preset
  static row keep their existing layouts.
- `subtitle_search` panel header and form inputs remain separate as above.

## Behavior-pinning tests

- `pages::player_menu_panel::tests::player_menu_chrome_covers_every_menu_kind`:
  asserts the full ordered `PLAYER_MENU_CHROME` table (kind, title, icon, toggle
  ID, close ID, close label, panel ID) and `menu_chrome` lookup for all 7 kinds.
- `pages::player_menu_panel::tests::menu_value_step_and_input_helpers_preserve_behavior`:
  GPUI render test asserts value row label/checked/disabled, step row value
  label/disabled/labels, labeled input ARIA label, and emitted commands for
  enabled rows while disabled rows ignore clicks.
- `pages::player::tests::gpui_menu_toggles_use_chrome_metadata_and_emit_commands`:
  renders all 7 toggles with all menus available, asserts every toggle ID,
  label (including `Chapters (2)`), enabled/unchecked/collapsed state, and click
  command order (`ToggleTracks`, `AudioEffects(ToggleMenu)`,
  `ToggleVideoAdjustments`, `ToggleBookmarks`, `ToggleOptions`, `ToggleInfo`,
  `ToggleChapterList`).
- `pages::player::tests::gpui_menu_toggles_follow_embed_and_availability_gates`:
  asserts tracks/options stay enabled while audio effects, video, info, and
  chapters disable when `can_embed` is false, and bookmarks stays absent.
- Existing player rendering, track/audio/video/audio-effects/options/bookmarks
  tests continue to pin panel close labels, row IDs/labels/checked/disabled
  states, keyboard activation, and click commands.

## Commands and results

Final verification after the size-budget split ran in
`/home/playground/Projects/playr`.

| Command | Result |
| --- | --- |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked pages::player_menu_panel` | exit 0; 5 passed, 0 failed, 2001 filtered out; 0.08s |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked pages::player` | exit 0; 79 passed, 0 failed, 1927 filtered out; 8.81s |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked 'player::'` | exit 0; 29 passed, 0 failed, 77 filtered out; 63.17s |
| `cargo fmt --all -- --check` | exit 0; no output |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings |
| `python3 scripts/size-budget.py` | exit 0; `size-budget: OK`; baseline 0 file(s), 3 function(s); measured 874 file(s), 6358 function(s); budgets file <= 1000 production lines, function <= 100 lines, args <= 5 |
| `python3 scripts/check_architecture.py` | exit 0; `architecture: OK`; checked 768 file(s), 0 violation(s) |
| `git diff --check -- crates/vistora/src/pages/player_menu_panel.rs crates/vistora/src/pages/player_menu_panel crates/vistora/src/pages/player_transport.rs crates/vistora/src/pages/player/tests.rs` | exit 0; no output |

## Screenshot comparison

Real-window captures used the Stage 3 Xvfb harness pattern with a seeded fixture,
`PLAYR_VISTORA_NATIVE_PLAYER=0`, and isolated displays: new binary on `:139`,
base `f7d97a6` binary on `:128`. Scripts and captures are in
`/tmp/opencode/stage4-player-menus/` (`base-shots/`, `shots_new/`); no PNGs were
added to the repository.

| Capture | Panel background rectangle | Base vs final panel diff | Result |
| --- | --- | --- | --- |
| `audio-subtitles-1440.png` | `318x367` at `+728+472` | 0 pixels | Pixel-identical; matches Stage 3 final capture |
| `audio-subtitles-390.png` | `318x367` at `+13+256` | 0 pixels | Pixel-identical; matches Stage 3 final capture |
| `options-1440.png` | `318x230` at `+776+609` | 36 pixels, all in 16x16 rounded-corner regions; 0 outside corners | Panel content identical |
| `options-390.png` | `318x230` at `+13+393` | 13 pixels, all in 16x16 rounded-corner regions; 0 outside corners | Panel content identical |

The only panel-rectangle differences are antialiased/rounded-corner pixels showing
the moving player video behind the panels. Full-frame differences outside the
panels are the expected video-frame/timing differences between captures.

## UNTESTED

- Full `vistora` lib/e2e suites were not rerun; only the focused player unit,
  GPUI, and `player::` e2e filters above ran.
- Only Audio & subtitles and Playback options were captured in real windows at
  1440 and 390; chapters, video, audio effects, info, and bookmarks chrome were
  verified by unit/GPUI tests and existing per-panel tests, not separate pixel
  captures. Chapter/video/audio-effects/info/bookmarks menus also have no Stage 3
  baseline screenshots.
- 820px tablet width, non-default themes, text-scale zoom, `native-player`/default
  feature variants, and macOS/Windows were not run.
