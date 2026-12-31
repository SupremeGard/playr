# Stage 5 cover image review: collection and page chrome covers stay separate

## Goal and scope

- Goal: share cover image and fallback construction between `components/collections.rs` and `components/page_chrome.rs` only if layout, sizing, fallback, gradient, and badge behavior match, with no visible change.
- Base commit: `d806175` (`refactor(vistora): type watchlist and filter controls`).
- Date: 2026-12-31.
- Scope inspected: `crates/vistora/src/components/collections.rs` and `crates/vistora/src/components/page_chrome.rs`.
- Outcome: helper skipped. No production or test changes remain.

## Summary

- Inspected `components/page_chrome.rs::media_cover_layer`, `portrait_artwork`, and `components/collections.rs::render_artwork`.
- Kept the two cover constructions separate. They differ in fallback padding, fallback text size, line clamp, wrapper height, wrapper surface, and input shape. A shared helper would need style and geometry parameters for every difference, not only data.
- Reverted the temporary construction and geometry tests. Both scoped source files are restored to `HEAD` exactly.

## What differs and stays separate

| Aspect | `collections.rs::render_artwork` | `page_chrome.rs::media_cover_layer` and `portrait_artwork` |
| --- | --- | --- |
| Poster input | `CollectionSummary.poster_path`; `collections_state.rs:342-350` resolves member poster or backdrop before this point. | `MediaRef.poster_path.as_ref().or(MediaRef.backdrop_path.as_ref())`. |
| Loaded image layer | `gpui_kit::img(path.clone()).absolute().inset_0().w_full().h_full().object_fit(ObjectFit::Cover)`. | Same chain. |
| Fallback gradient | 180 degree `theme.sidebar` to `theme.secondary` at `0.` and `1.`, absolute `inset_0`, centered flex. | Same gradient and centering. |
| Fallback padding | `px_2()`. | `px_3()`. |
| Fallback text size | `text_sm()`. | `text_base()`. |
| Fallback line clamp | Fixed `line_clamp(2)`. | Parameter `line_clamp`, called with `3` in `portrait_artwork` and `2` in `pages/library/highlights.rs:102`. |
| Fallback copy | `summary.name`. | `media.title`. |
| Cover wrapper | `relative().w_full().h(rems(8.25)).overflow_hidden().bg(secondary)` inside a `15.375rem` card whose outer `v_flex` owns `rounded_lg`, background, border, and clipping. | `portrait_artwork` uses `panel_surface(cx).relative().w(rems(10.)).h(rems(15.)).flex_shrink_0().overflow_hidden()`. `panel_surface` adds radius, background, and border. Highlight cards wrap `media_cover_layer` in `w_full().h(rems(11.25)).rounded_lg().overflow_hidden().bg(secondary)`. |
| Overlay, badge, accessibility, IDs | No overlay, badge, role, or aria label on the cover. The clickable card owns `collection-card-{id}` and its test-support marker. | No overlay, badge, role, or aria label on the cover. No IDs inside the cover layer. |
| Loading and missing poster | Missing `poster_path` shows the text fallback. No skeleton or error placeholder inside the artwork. | Missing poster and backdrop shows the text fallback. No skeleton or error placeholder inside the layer. Failed image load is not swapped to fallback. |

Sharing the cover helper would require passing padding, text size, clamp, wrapper geometry, and surface policy. That breaks the audit rule to add a helper only where layout matches and the Stage 5 guard to keep them separate when behavior differs beyond data. The image layer and gradient stops alone are identical. Extracting those two micro-layers would not share fallback construction, would add a `collections` to `page_chrome` dependency for a few lines, and would not make call sites clearer. They stay in place.

## Files changed

None. Both scoped files are restored to `d806175` content. This evidence file is new and untracked.

## Verification

| Command | Result |
| --- | --- |
| `git diff --exit-code -- crates/vistora/src/components/collections.rs crates/vistora/src/components/page_chrome.rs` | exit 0; both files match `HEAD` exactly |

No tests were added or changed after the revert, so no Rust test, clippy, or format run was needed for source code that matches the base commit.

## UNTESTED

- No before/after screenshots or pixel comparison were produced for this final no-change state. Earlier inspection screenshots showed the current collection fallback and History covers rendering, but production code matches `HEAD` so no visual regression surface exists.
- 820px tablet width and non-100% text scale were not part of the inspection.
