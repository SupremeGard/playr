# Stage 3 items 2 and 16: player menu note boxes, track content, and delay rows

## Goal and scope

- Base commit: `cff8d89` (`refactor(vistora): share player track descriptors`).
- Date: 2026-12-31.
- Scope: `crates/vistora/src/pages/player_menu_panel.rs`, `crates/vistora/src/pages/player_menu_panel/**`, and this evidence file.
- No visible or behavior change. No commit or push.
- Concurrent unrelated Stage 3 working-tree edits were present during builds, screenshots, and test runs; this task changed only the files below plus this evidence file.

## Summary

- Added `MenuNoteTone`, `MenuNoteSpec`, and `menu_note_box` in `pages/player_menu_panel.rs`. Migrated all 17 note/status/hint box sites across `player_menu_panel.rs`, `options.rs`, `tracks_audio.rs`, `tracks_subtitles.rs`, `bookmarks.rs`, `subtitle_search.rs`, `audio_effects.rs`, and `video.rs`.
- Removed `video_note_box`; its six audio/video filter note calls now use the shared helper with `MenuNoteTone::Subtle`.
- Added `two_line_row_content` for the shared two-line label/detail block and `track_row_content` with typed `TrackRowHighlight` for selected/unselected audio and subtitle track rows.
- Migrated `load_audio_row`, `tracks_find_subtitles_row`, `tracks_load_row`, and `subtitle_search_result_row` to `two_line_row_content`.
- Added `DelayRowSpec` and `delay_row`; migrated `audio_delay_row` and `subtitle_delay_row`.
- Added one GPUI construction test covering all note tones, two-line/track row helpers, and the delay row helper.

## Changed files and lines

Production source: `+454 / -504` (net `-50`). Tests: `+49 / -0` (net `+49`). Total source diff: `+503 / -504` (net `-1`).

| File | Production lines | Test lines | Change |
| --- | ---: | ---: | --- |
| `crates/vistora/src/pages/player_menu_panel.rs` | `+212 / -10` | `+49 / -0` | Added `MenuNoteTone`, `MenuNoteSpec`, `menu_note_box`, `TrackRowHighlight`, `two_line_row_content`, `track_row_content`, `DelayRowSpec`, `delay_row`; removed `video_note_box`; added GPUI helper construction test. |
| `crates/vistora/src/pages/player_menu_panel/options.rs` | `+41 / -99` | `0` | `transport_hint_row`, `capture_menu_note_row`, `loop_status_box`, and `sleep_timer_status_box` use `menu_note_box`. |
| `crates/vistora/src/pages/player_menu_panel/tracks_audio.rs` | `+40 / -114` | `0` | `audio_track_row`, `audio_delay_row`, `load_audio_row`, and `audio_note_row` use shared helpers. |
| `crates/vistora/src/pages/player_menu_panel/tracks_subtitles.rs` | `+48 / -114` | `0` | `subtitle_track_row_content`, `subtitle_delay_row`, `subtitle_note_row`, and `subtitle_search_note_row` use shared helpers. |
| `crates/vistora/src/pages/player_menu_panel/bookmarks.rs` | `+23 / -37` | `0` | `bookmark_note_row` and `bookmarks_hint_row` use `menu_note_box`. |
| `crates/vistora/src/pages/player_menu_panel/subtitle_search.rs` | `+27 / -68` | `0` | `subtitle_search_message_box`, `subtitle_search_hint_row`, and the two-line block in `subtitle_search_result_row` use shared helpers. |
| `crates/vistora/src/pages/player_menu_panel/tracks.rs` | `+14 / -40` | `0` | `tracks_find_subtitles_row` and `tracks_load_row` use `two_line_row_content`. |
| `crates/vistora/src/pages/player_menu_panel/audio_effects.rs` | `+27 / -11` | `0` | Three custom-filter notes use `menu_note_box` with `MenuNoteTone::Subtle`. |
| `crates/vistora/src/pages/player_menu_panel/video.rs` | `+22 / -11` | `0` | Three custom-filter notes use `menu_note_box` with `MenuNoteTone::Subtle`. |
| `docs/maintainability/evidence/reusability/stage3-player-menus.md` | new | new | This evidence file. |

## Note boxes and tones

`MenuNoteTone` variants and preserved styling:

- `Subtle`: muted background (`MENU_SELECTED_ALPHA`), muted foreground, rounded. Used by audio/video custom-filter notes, invalid-filter notes, and effect notes.
- `Hint`: muted foreground only (no background, no rounding). Used by transport hint, subtitle-search hint, and bookmarks hint.
- `Info`: primary tint (`MENU_SELECTED_ALPHA`), primary foreground, rounded. Used by capture info, bookmark note, and subtitle-search status/info messages.
- `Danger`: danger tint (`MENU_DANGER_ALPHA`), danger foreground, rounded. Used by capture errors, audio note, subtitle note, and subtitle-search error messages.
- `Active`: primary tint, primary foreground, rounded, semibold. Used by active loop and sleep-timer statuses.
- `Inactive`: muted foreground, rounded, no background or semibold. Used by idle loop and sleep-timer statuses.

`MenuNoteSpec` carries `id`, `role`, `tone`, `text`, optional `aria_label`, and optional `line_clamp`. Shared margins, padding, radius, text size, child, `test_support`, and `Role` are applied once. Per-site differences preserved:

- `Role::Note` vs `Role::Status` stays explicit in every spec (including capture success `Status` vs bookmark `Note`, both `Info`).
- Transport hint keeps its distinct visible text and accessible label, plus `line_clamp(3)`.
- Bookmarks hint keeps its `line_clamp(3)`; subtitle-search hint keeps its unclamped text.
- `loop_status_box` and `sleep_timer_status_box` keep their active/inactive model checks and `Role::Status`.
- All IDs, visible strings, accessible labels, clamps, and tone/role pairings are unchanged.

## Track content and delay rows

- `two_line_row_content(label, detail, label_color, cx)` owns the shared `v_flex().flex_1().min_w_0().gap(MENU_FOOTNOTE_GAP_REMS)` two-line block with `line_clamp(1)`, label color, small muted detail, and nested text matching the old layout. Used by audio track rows, subtitle track rows, `Load audio file…`, `Find subtitles online…`, `Load subtitle file…`, and subtitle search result rows.
- `track_row_content(icon, label, detail, highlight, cx)` owns the leading icon + two-line content + optional selected `IconName::Check` for audio and subtitle track rows. `TrackRowHighlight::{Unselected, Selected}` replaces the old conditional color logic; selected label/icon use primary, unselected use muted icon and foreground label.
- Audio and subtitle track row functions stay separate: IDs (`player-audio-track-{id}` vs `player-subtitle-track-{id}`), ARIA labels (`track.aria_label()` vs `subtitle_track_aria_label`), commands (`SelectAudioTrack` vs `SelectSubtitleTrack`), enabled flags, and selected toggle state are unchanged. Secondary subtitle rows keep their `Second subtitle …` ARIA wrapper and separate ID/command.
- Subtitle search result rows keep their exact-match leading icon choice, primary/foreground label color, exact-match badge, and result ID/ARIA/command; only the inner two-line block is shared.
- `DelayRowSpec` keeps `row_id`, row `aria_label`, visible `label`, `value_id`, `value`, earlier/later IDs, ARIA labels, commands, enabled flags, and the `PlayerHandler`. `delay_row` builds the shared fixed-width centered value label (`Role::Label`, `test_support`, `MENU_VALUE_TEXT_REMS`, semibold muted) and the minus/plus `icon_button`s, then calls `static_row`. Audio uses `AdjustAudioDelay` with ±`AUDIO_DELAY_STEP_SECS`; subtitles use `AdjustSubtitleOffset` with ±`SUBTITLE_OFFSET_STEP_SECS`; IDs (including `player-sub-offset-*`), disabled predicates, and labels are unchanged.
- Left separate: info panel rows/empty note, plain static/action rows, audio device message rows, style/size/cycle rows, and the existing button/action/static row helpers.

## Commands and results

All commands ran from `/home/playground/Projects/playr`.

| Command | Result |
| --- | --- |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked pages::player_menu_panel` | exit 0; 3 passed, 0 failed, 1988 filtered out. Includes new `menu_note_tones_and_row_helpers_construct_with_theme`. |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked pages::player` | exit 0; 75 passed, 0 failed, 1916 filtered out. Existing menu/tracks/options/bookmarks/search rendering, keyboard, focus, click, ID and label tests passed unchanged. |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked player::` | exit 0; 29 passed, 0 failed, 77 filtered out; 65.08s. Log: `/tmp/opencode/stage3-player-e2e.log`. |
| `cargo fmt --all -- --check` | exit 0; no output. |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings. The first run flagged `clippy::missing_const_for_fn` on the three new `MenuNoteSpec` methods; they are now `const fn` and the final run is clean. |
| `git diff --check -- crates/vistora/src/pages/player_menu_panel.rs crates/vistora/src/pages/player_menu_panel` | exit 0; no output. |

## Screenshot comparison

Capture harness: `/tmp/opencode/stage3-player-menus/capture.py` (adapted from the Stage 0 Xvfb harness; isolated `Xvfb :126`, screen 1440x960x24, seeded fixture, `PLAYR_VISTORA_NATIVE_PLAYER=0`; 390x844 narrow window captured via window target). Captures were taken from the rebuilt binary after the final source edit and saved under `/tmp/opencode/stage3-player-menus/final-shots/`; no PNGs were added to the repository.

| Capture | Size | Result |
| --- | --- | --- |
| `audio-subtitles-1440.png` | 1440x960 | Baseline `07-player-audio-subtitles-1440.png`: panel interior crop `300x346+5+5` inside `310x356+732+478` has difference mean `0` / max `0` after a 2px horizontal panel-position offset (`roll -2+0`). Panel contents are pixel-identical. |
| `audio-subtitles-390.png` | 390x844 | Baseline `07-player-audio-subtitles-390.png`: panel interior crop `280x320+10+20` inside `300x404+20+258` has difference mean `0` / max `0` at zero offset. Panel contents are pixel-identical. |
| `options-1440.png` | 1440x960 | Visually inspected: Playback options panel renders with A–B loop rows and inactive status note; no baseline screenshot exists for pixel diff. |
| `options-390.png` | 390x844 | Visually inspected at narrow width; no baseline screenshot exists for pixel diff. |
| `player-1440.png` | 1440x960 | Context capture used to verify player and menu anchoring; not compared. |

The Audio & subtitles panel captures include the rendered `Info`-tone subtitle-search note, track/list rows, delay row value, and icon buttons. Playback frame content and subtitle overlay timing differ between runs outside the panel, so comparisons are restricted to the panel interior.

## UNTESTED

- Full `vistora` lib/e2e suites were not rerun; only the focused player unit/GPUI and `player::` e2e filters above ran.
- Options menu has no Stage 0 baseline screenshot; it was visually inspected only at 1440 and 390, not pixel-diffed.
- 820px tablet width, non-default themes, text-scale zoom, `native-player`/default feature variants, and macOS/Windows were not run.
- Only the `Info` note tone is visible in the captured Audio & subtitles panel; `Subtle`, `Hint`, `Danger`, `Active`, and `Inactive` tones were verified by existing player rendering tests and the new helper construction test, not by separate pixel diffs.
- Concurrent unrelated Stage 3 working-tree edits outside this task's files were not verified by this task.
