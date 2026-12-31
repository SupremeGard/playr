# Stage 5: typed video framing rows

## Goal and scope

- Goal: replace the repeated manual aspect, crop, and zoom (and the same-shaped
  rotation and flip) video framing rows with one typed Rust row table, with no
  visible or behavior change.
- Base commit: `d806175` (`refactor(vistora): type watchlist and filter controls`).
- Date: 2026-12-31.
- In scope: `crates/vistora/src/pages/player_menu_panel/video.rs` and this
  evidence file. No commit or push.
- Concurrent unrelated Stage 5 edits were present in the shared tree
  (`player.rs`, `player_controls.rs`, `player_menu_panel.rs`, `style.rs`,
  `theme.rs`). Verification ran in an isolated detached worktree at
  `/tmp/opencode/stage5-video-rows-worktree` at `d806175` with only this task's
  `video.rs` change. The shared tree's `video.rs` matches the worktree
  byte-for-byte. No shared files were edited by this task.

## Typed framing table

`video.rs` now defines `VideoFramingKind` (Aspect, Crop, Zoom, Rotation, Flip)
and a `[VideoFramingRow; 5]` const table with explicit descriptor fields:

| Kind | Row ID | Visible label | ARIA label | Value ID | Icon | Value field | Selected field | Command |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Aspect | `player-video-aspect` | Aspect ratio | Aspect ratio | `player-video-aspect-value` | `MonitorPlay` | `aspect_label` | `aspect_selected` | `CycleVideoAspect` |
| Crop | `player-video-crop` | Crop | Crop | `player-video-crop-value` | `Square` | `crop_label` | `crop_selected` | `CycleVideoCrop` |
| Zoom | `player-video-zoom` | Zoom | Zoom | `player-video-zoom-value` | `Maximize` | `zoom_label` | `zoom_selected` | `CycleVideoZoom` |
| Rotation | `player-video-rotation` | Rotate | Rotate | `player-video-rotation-value` | `RotateCw` | `rotation_label` | `rotation_selected` | `CycleVideoRotation` |
| Flip | `player-video-flip` | Flip / mirror | Flip or mirror | `player-video-flip-value` | `SlidersHorizontal` | `flip_label` | `flip_selected` | `CycleVideoFlip` |

- The plan named aspect, crop, and zoom; rotation and flip use the identical
  `video_choice_row` shape in the same ordered Framing section, so they are in
  the same table. Row order is unchanged.
- `VideoFramingRow::value`, `selected` (const), and `command` (const) use one
  explicit `match` on the row kind instead of function pointers, closures, or
  flags. `choice_spec` assembles the existing `VideoChoiceSpec`.
- `video_framing_rows` iterates `&VIDEO_FRAMING_ROWS` after the existing
  `"Framing"` section label and calls the unchanged `video_choice_row`.
- Disabled behavior stays in `video_choice_row`: `enabled: model.can_embed`.
  Toggle state (`toggle: true`), muted icon tone, value formatting, ARIA labels,
  tooltips/affordances, and click commands are unchanged.
- Deinterlace, high-quality scaling, pan, color, custom filters, and reset rows
  are untouched.

## Changed files and net lines

| File | Production added | Production removed | Test added | Test removed | Net |
| --- | ---: | ---: | ---: | ---: | ---: |
| `crates/vistora/src/pages/player_menu_panel/video.rs` | 116 | 75 | 230 | 0 | +271 |

Production net: +41. Test net: +230. This untracked evidence file is not
counted.

## Tests added

- `framing_rows_pin_labels_values_and_commands`: pure test asserting every
  table row's `id`, visible `label`, `aria_label`, `value_id`, current `value`,
  `selected`, `icon`, and `command` against the fixture (`16:9`, `4:3`, `2:1`,
  `90°`, `Horizontal`).
- `framing_rows_clear_selection_at_defaults`: asserts default values are
  `["Auto", "Off", "Fit", "None", "None"]` and all rows are unselected.
- `gpui_video_framing_rows_preserve_ids_labels_values_and_commands`: GPUI render
  test asserting the accessibility label/ARIA label, value label, checked
  state, enabled state, and click command order for all five rows through
  `video_framing_rows`. Its test-only version was run against the base code
  first and passed before the production refactor.

Existing `pages::player::tests::gpui_video_panel_renders_controls_and_emits_commands`
continues to pin the full Video adjustments panel IDs, labels, values,
checked state, and commands.

## Commands and results

All final Rust commands ran in `/tmp/opencode/stage5-video-rows-worktree` with
isolated target `/home/playground/stage5-video-rows-target`; logs are in
`/home/playground/stage5-video-rows-logs/`.

| Command | Result |
| --- | --- |
| Pre-refactor: test-only `video.rs` at base `d806175`, `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked video::tests` | exit 0; 1 passed, 0 failed, 2006 filtered out; 0.13s |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked -- pages::player_menu_panel` | exit 0; 8 passed, 0 failed, 2001 filtered out; 0.13s |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked -- pages::player` | exit 0; 82 passed, 0 failed, 1927 filtered out; 11.65s |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked player::` | exit 0; 29 passed, 0 failed, 77 filtered out; 73.55s |
| `cargo fmt --all -- --check` | exit 0; no output |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings (33.66s). The first run flagged `clippy::missing_const_for_fn` on `VideoFramingRow::selected`; it is now `const fn` and the final run is clean. |
| `python3 scripts/size-budget.py` | exit 0; `size-budget: OK`; baseline 0 file(s), 3 function(s); measured 874 file(s), 6362 function(s); budgets file <= 1000 production lines, function <= 100 lines, args <= 5 |
| `python3 scripts/check_architecture.py` | exit 0; `architecture: OK`; checked 768 file(s), 0 violation(s) |
| `git diff --check` | exit 0; no output |

The first `player::` e2e run failed at harness seeding with
`create profile shell: Disk quota exceeded` while `/tmp` was full; after moving
the baseline binary copy out of `/tmp`, the rerun above passed 29/29.

## Screenshot comparison

- Harness: copied Stage 0 Xvfb harness at
  `/home/playground/stage5-video-rows-capture/harness.py` with isolated capture
  root on `/home`, seeded fixture, `PLAYR_VISTORA_NATIVE_PLAYER=1`.
- Why native-player: the default WebView backend does not expose the
  `VideoAdjustments` capability, so the Video adjustments toggle is hidden in
  the WebView build. Both before and after binaries were built with
  `cargo build -p vistora --features native-player --locked` from `d806175`
  and from the task worktree respectively; libmpv is installed on this host.
- Captures live outside the repository in
  `/home/playground/stage5-video-rows-capture/{before,after}/`; crops are in
  `/home/playground/stage5-video-rows-capture/crops/`. No PNGs were added to
  the repository.
- Panel rectangle: `300x420` at `+275+368` in `video-1440.png` and at `+41+204`
  in `video-390.png`. `compare -metric AE` between the cropped before and after
  panels reported `0 (0)` pixels at both widths. Full-frame differences outside
  the panel are video-frame timing/timecode only.

| Capture | Width | Panel crop | Diff result |
| --- | ---: | --- | --- |
| `video-1440.png` | 1440x960 | `300x420+275+368` | 0 pixels; pixel-identical panel |
| `video-390.png` | 390x844 | `300x420+41+204` | 0 pixels; pixel-identical panel |

## UNTESTED

- The Video adjustments panel was not screenshot-captured with the default
  WebView backend because that backend hides the toggle; captures used the
  `native-player` feature builds as described above.
- 820px tablet width, non-default themes, text-scale zoom, default-feature
  screenshot comparison, and macOS/Windows were not run.
- Full `vistora` lib/e2e suites were not rerun; only the focused commands above
  ran.
- Concurrent unrelated Stage 5 working-tree edits outside this task's two files
  were not verified by this task.
