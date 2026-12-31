# Stage 2 video adjustments and history page helpers

Date: 2026-12-31. Findings 6 (video commands) and 8 (history render inputs) in `docs/maintainability/evidence/reusability-stage0/state-tasks.md`. Two independent refactors, one file each. No commit or push.

## Change 1: video adjustments helper (`#6`)

File: `crates/vistora/src/app_player/commands/video.rs`.

Replaced the eight repeated `mutate_video_adjustments` + `backend.set_video_adjustments` pairs (`CycleAspect`, `CycleCrop`, `CycleZoom`, `CycleRotation`, `CycleFlip`, `CycleDeinterlace`, `ToggleHighQualityScaling`, `Adjust`) with one private `VistoraView::apply_video_adjustments` that takes the mutation closure. `apply_video_adjustments` calls `player_ctl.mutate_video_adjustments` and then `backend.set_video_adjustments` in the same order as before. Each arm keeps its own mutation expression and next-value function.

Unchanged:
- `VideoCommand::Reset` still uses `reset_video_adjustments`, syncs the video filter input to empty, then calls the backend.
- `VideoCommand::ApplyCustomFilters` still sanitizes the draft, validates the filter chain, syncs the input, and sets the custom filters; validation failure still sets `video_note` without touching the backend.
- `VideoAdjustments` is imported from `state::player_ui_state` only to type the private closure parameter.

| File | Added | Removed | Net |
| --- | ---: | ---: | ---: |
| `crates/vistora/src/app_player/commands/video.rs` | 22 | 35 | -13 |

## Change 2: history page render helper (`#8`)

File: `crates/vistora/src/app_render/page_views.rs`.

Extracted one private `VistoraView::render_history_with(continue_only, handlers, watchlisted, cx)` that builds the history enrichment pool and stats and calls `pages::history::render`. `render_continue_watching_page` calls it with `true`; `render_history_page` calls it with `false`.

At HEAD both pages compute `let pool = self.enrichment_refs();` and pass `pool: &pool`; the helper preserves that for both calls instead of reverting history to `&[]`. `continue_only` is the only per-page difference, passed by the two public wrappers. Stats, inputs, handlers, and `watchlisted` wiring are unchanged.

| File | Added | Removed | Net |
| --- | ---: | ---: | ---: |
| `crates/vistora/src/app_render/page_views.rs` | 12 | 18 | -6 |

Combined: 2 source files, 34 added, 53 removed, net -19 lines.

## Commands and results

Commands ran in a detached git worktree at HEAD `72f2a9d` under `/tmp/opencode/playr-stage2-vh` with only the two changed source files copied in. The main working tree had concurrent unrelated edits that did not compile (for example `truncate_display` missing in `components/search_panel.rs`), so it could not be used for this verification. The worktree was removed afterwards. `CARGO_TARGET_DIR` pointed at `/home/playground/Projects/playr/target` to reuse build artifacts. `INSTA_UPDATE=no` was set for tests.

| Change | Command | Result |
| --- | --- | --- |
| both | `cargo fmt --all -- --check` | exit 0; no output |
| video | `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked state::player_ui_state::tests::video` | exit 0; `3 passed; 0 failed; 0 ignored; 0 measured; 1970 filtered out` |
| video | `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked pages::player::tests` | exit 0; `63 passed; 0 failed; 0 ignored; 0 measured; 1910 filtered out` |
| history | `xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked pages::history` | exit 0; `11 passed; 0 failed; 0 ignored; 0 measured; 1962 filtered out` |
| history | `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked history_origin_back_flow` | exit 0; `1 passed; 0 failed; 0 ignored; 0 measured; 105 filtered out` |
| history | `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked continue_watching_back_flow` | exit 0; `1 passed; 0 failed; 0 ignored; 0 measured; 105 filtered out` |
| both | `cargo clippy -p vistora --features vistora-tests --all-targets --locked -- -D warnings` | exit 0; no warnings |

## UNTESTED

- Full `cargo test -p vistora --features vistora-tests` (all lib and E2E tests) was not run; only the focused video, player, history, and two back-navigation E2E tests above ran.
- Video change: no backend-spy test asserts the exact `set_video_adjustments` call count or argument sequence; `PlayerBackend::set_video_adjustments` is a no-op default at `player_backend.rs:743`. Existing `pages::player::tests` cover video panel commands and custom-filter notes but do not dispatch every `VideoCommand` arm against a real player backend.
- History change: no separate `app_render` unit test calls `render_history_with` directly; rendering is covered by `pages::history` UI tests and the two E2E page tests. Complete rendering of both pages with a non-empty enrichment pool on a native window was not screenshot-checked.
- `native-player` feature builds, non-Linux targets, and runtime playback were not compiled or exercised.
- Clippy and format checks ran in the detached worktree, not on the main tree with concurrent unrelated edits.
