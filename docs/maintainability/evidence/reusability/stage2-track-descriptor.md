# Stage 2: shared player track descriptor

- Base commit: `72f2a9d`.
- Date: 2026-12-31.
- Scope: `crates/vistora/src/state/player_ui_state/` and this evidence file. No commit or push. No behavior change.

## Descriptor analysis

`audio_track_descriptor` in `state/player_ui_state/audio.rs` and `subtitle_track_descriptor` in `state/player_ui_state/menu.rs` had the same 40-line body. The only difference was the fallback prefix: `Audio {index + 1}` vs `Subtitle {index + 1}`.

Common logic now shared:

- Trim `language` and `title`; ignore `None` and empty or whitespace-only values.
- Label parts: language, then title unless the trimmed title equals the language ASCII case-insensitively.
- Fallback label when both are blank: `<kind> {index + 1}`.
- Detail parts: trimmed non-empty codec, then `External` when `external_path.is_some()` or `Embedded` otherwise.
- Join parts with ` · `; preserve label then detail ordering.

Legitimate difference kept explicit with `TrackDescriptorKind::{Audio, Subtitle}`. Both wrappers keep their existing signatures and return `(String, String)` so callers and existing assertions are unchanged. The unrelated `media.rs::audio_track_descriptor` (compact playback label, different shape and purpose) and `audio_track_aria_label` were left alone.

## Shared helper

New `crates/vistora/src/state/player_ui_state/track_descriptor.rs` holds `TrackDescriptor`, `TrackDescriptorKind`, and the single `TrackDescriptor::new` implementation. `audio_track_descriptor` and `subtitle_track_descriptor` are thin delegating wrappers. No flags or hidden differences; the two kinds differ only in fallback label text.

## Tests first

Added before the refactor and run against the old duplicated code:

- `state::player_ui_state::tests::audio::audio_track_descriptor_trims_blank_fields_and_falls_back_by_index`
- `state::player_ui_state::tests::menu::tracks_payload_subtitle_track_labels_trim_blank_fields_and_keep_order`

Coverage added alongside existing descriptor tests: empty and whitespace-only language/title/codec, title-only label, trimmed duplicate title equal to language case-insensitively, missing codec, external vs embedded detail, language-only label, and index-based fallback (`Audio 1`, `Subtitle 3`; existing tests also cover `Audio 4` and `Subtitle 2`).

Pre-refactor runs on the new tests:

| Command | Result |
| --- | --- |
| `cargo test -p vistora --lib --features vistora-tests state::player_ui_state::tests::audio` | exit 0; 10 passed; 0 failed; new test passed on old code |
| `cargo test -p vistora --lib --features vistora-tests state::player_ui_state::tests::menu::tracks_payload_subtitle_track` | exit 0; 2 passed; 0 failed; new and existing fallback tests passed on old code |

## Changed files

| File | Added | Removed | Net | Change |
| --- | ---: | ---: | ---: | --- |
| `crates/vistora/src/state/player_ui_state/track_descriptor.rs` | 73 | 0 | +73 | New typed shared descriptor helper. |
| `crates/vistora/src/state/player_ui_state/audio.rs` | 2 | 39 | -37 | Import helper and delegate `audio_track_descriptor`. |
| `crates/vistora/src/state/player_ui_state/menu.rs` | 2 | 39 | -37 | Import helper and delegate `subtitle_track_descriptor`. |
| `crates/vistora/src/state/player_ui_state.rs` | 1 | 0 | +1 | Declare private `track_descriptor` module. |
| `crates/vistora/src/state/player_ui_state/tests/audio.rs` | 45 | 0 | +45 | New behavior-pinning audio descriptor test. |
| `crates/vistora/src/state/player_ui_state/tests/menu.rs` | 60 | 0 | +60 | New behavior-pinning subtitle menu descriptor test. |
| `docs/maintainability/evidence/reusability/stage2-track-descriptor.md` | new | 0 | new | This evidence file. |

Source and test files: +183 / -78, net +105 lines including the new helper and tests. Production code only: +78 / -78, net 0 lines; the typed helper removes the duplicated implementation without adding flags or changing behavior.

## Final verification

All commands ran from `/home/playground/Projects/playr`:

| Command | Result |
| --- | --- |
| `cargo test -p vistora --lib --features vistora-tests state::player_ui_state::tests::audio` | exit 0; 14 passed; 0 failed; 1970 filtered out |
| `cargo test -p vistora --lib --features vistora-tests state::player_ui_state::tests::menu` | exit 0; 19 passed; 0 failed; 1965 filtered out |
| `cargo test -p vistora --lib --features vistora-tests pages::player::tests::gpui_tracks_panel` | exit 0; 9 passed; 0 failed; 1975 filtered out |
| `cargo test -p vistora --lib --features vistora-tests pages::player::tests::gpui_menu` | exit 0; 5 passed; 0 failed; 1979 filtered out |
| `cargo fmt --all -- --check` | exit 0; no output |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings |
| `rustfmt --edition 2024 --check` on the 6 touched Rust files | exit 0 |
| `git diff --check` on touched files | exit 0 |

The first clippy run flagged `clippy::missing_const_for_fn` on the new `TrackDescriptorKind::label`; it is now `const fn` and the full clippy command passes.

Working tree note: other concurrent edits outside this task's scope were present and were not modified by this task.

## UNTESTED

- Full `cargo test -p vistora --features vistora-tests` was not run; only the affected audio, menu, tracks panel, and player menu test filters ran.
- Feature combinations other than `--features vistora-tests` and non-Linux targets were not compiled or run.
- No visual or screenshot check was needed; output strings and UI test assertions are unchanged.
