# VISTORA UI component and typed data-list audit

Scope: committed HEAD `7dbfbb1` snapshot extracted at `/tmp/opencode/vistora-audit-head/crates/vistora`, read-only. All paths below are relative to that snapshot and reference `crates/vistora/...`. Nothing in the project or snapshot was changed.

## Existing shared components (inventory)

- `components/controls.rs`: `primary_button`, `secondary_button`, `chip`, `neutral_chip`, `pill`, `panel`, `popover_panel`, `skeleton`, `ToastKind`/`status_toast` (controls.rs:15-199). Used by hero, search panel, details, downloads, filters, player episodes.
- `components/page_chrome.rs`: `heading_block`, `heading_with_optional_subtitle`, `stat_panel`, `stat_card`, `tracked_entries_sub`, `media_cover_layer`, `portrait_artwork`.
- `components/poster_card/`: `PosterCard`/`poster_card` builder plus shared artwork layers, scrim, caption, progress, overlay, watchlist/play buttons, labels, handlers.
- `components/poster_row.rs`: `RailVariant`, `RailAction`, `RailInputs`, `PosterRowInputs`, `rail_id_from_title`, `rail_heading`, `rail_track`, `rail`, `poster_row`, `poster_row_with_play`.
- `components/episode_card.rs`: `EpisodeCard` (landscape episode card, reuses poster-card artwork/caption helpers).
- `components/states.rs`: `loading_state`, `empty_state`, `empty_state_with_icon`, `error_state`, `skeleton_row`, skeleton card dimensions and helpers.
- `components/no_vpn.rs`: `no_vpn_badge`/copy constants (used in topbar, player, downloads, settings).
- `components/profile_menu.rs`: profile overlay menu using `popover_panel` and local `menu_item` helper.
- `components/nav.rs`: `NavDestination`, `PRIMARY_NAV`, `is_active`; consumed by `topbar` and `mobile_tabs`.
- Other shared UI modules: `topbar`, `mobile_tabs`, `search_panel`, `command_palette`, `shortcuts_overlay`, `hero`, `collections`, `filter_bar`, `sidebar` (only `SelectHandler`).
- GPUI/gpui-kit primitives already used: `Button` variants/custom variants, `Input`/`InputState`, `Icon`, `Popover` (only `explore_filters/primary.rs`), `ScrollHandle`, `Spinner`, `deferred`, `Role`/`aria_*`/`test_support`. No `AlertDialog`, `Tabs`, `DropdownMenu` or `ContextMenu` are used in this snapshot; dialogs/menus are custom `Role::Dialog` div surfaces and custom popover panels.

## Ranked findings summary

| Rank | Finding | Main files | Est. net lines saved | Risk | Visible change? |
| --- | --- | --- | --- | --- | --- |
| 1 | Compact panel/row surface chain duplicated 19 times | controls + downloads/settings/library/stats | ~55 | Low | No |
| 2 | Player menu note/status boxes duplicated 10 times | player_menu_panel + child modules | ~120 | Low | No |
| 3 | Tracks audio/subtitle row content and delay rows duplicated | tracks_audio, tracks_subtitles | ~40 | Low | No |
| 4 | Player menu value/choice rows duplicated 4 times | audio_effects, video, tracks_audio, tracks_subtitles | ~55 | Medium | No (IDs/aria must stay exact) |
| 5 | Player menu step rows + labeled input block duplicated | audio_effects, video | ~50 | Medium | No |
| 6 | Player menu header/toggle metadata split across transport and panels | player_transport + 7 menu panels | ~45 | Medium | No (IDs/labels exact) |
| 7 | Settings section title array uses magic indices; row label repeated | settings/section + callers | ~18 | Low | No |
| 8 | Downloads action presentation and inline status rows split/duplicated | downloads.rs, downloads/cards.rs | ~30 | Medium | No if labels/variants preserved |
| 9 | Rail skeleton/note/episode-rail wrappers duplicated | home_sections, tv_shows/rails, states | ~40 | Low | No |
| 10 | Navigation destination metadata duplicated across UI modules | nav, command_palette, navigation_state, profile_menu | ~22 | Medium | No if IDs/labels preserved |
| 11 | Watchlist tab and filter option lists hand-written | watchlist, watchlist_state, explore_filters, filter_bar | ~20 | Low | No |
| 12 | Chunked poster-grid row layout repeated | explore/local, library/series, watchlist, search/ready, tv_shows/local, downloads | ~20 | Low–Medium | No if gap/w_full preserved |
| 13 | Radius tokens defined twice (rem constants vs px Theme radii) | theme, controls, rounded_lg callers | 0 | Medium | At non-100% text scale only |

## Detailed findings

### 1. Compact panel/row surface chain duplicated 19 times (rank 1)

Exact occurrences of the identical five-line chain `.p_3().rounded_lg().bg(cx.theme().secondary).border_1().border_color(cx.theme().border)`:

- `components/controls.rs:132-139` already has `panel(cx)`, but it uses `p(rems(1.5))` and `rounded(rems(1.125))`; no compact variant exists.
- `pages/downloads.rs:288-292` (share_dialog), `540-544` (export_dialog), `617-621` (remove_confirm), `784-788` (share_row).
- `pages/library/duplicates.rs:72-76` (duplicate_group_section).
- `pages/statistics.rs:172-176` (untracked_note).
- `pages/library/highlights.rs:90-94` (highlight_card).
- `pages/library/series.rs:71-75` (local_series_section).
- `pages/settings/section.rs:49-53` (row), `93-97` (edit_row), `119-123` (cycle_row), `165-169` (retained_panel).
- `pages/settings/confirmations.rs:45-49` (profile_panel_shell).
- `pages/settings/accessibility.rs:52-56` (accessibility_row).
- `pages/settings/profiles.rs:165-169` (profile_row).
- `pages/settings/shortcuts.rs:260-264` (preset_row).
- `pages/settings/playback.rs:71-75` (subtitle_delay_row).
- `pages/settings/general.rs:184-188` (allow_no_vpn_row), `319-323` (limit_row).

Evidence: every occurrence repeats the same rounded card surface with 12px padding and hairline border; 10 are vertical containers (`v_flex`), 9 are horizontal rows (`h_flex`). `profile_panel_shell` (confirmations.rs:40-57) additionally repeats the shell then adds a title; `retained_panel` (section.rs:160-170) is the same shell without gap.

Proposed shared pieces: in `components/controls.rs`, add compact siblings next to `panel`:
- `pub(crate) fn compact_panel(cx: &App) -> Div` returning `v_flex().p_3().rounded_lg().bg(cx.theme().secondary).border_1().border_color(cx.theme().border)`.
- `pub(crate) fn compact_row(cx: &App) -> Div` returning the same chain on `h_flex()` (keeps `h_flex` item centering).
Existing shared pieces: `controls::panel` and `controls::popover_panel` exist but intentionally carry different padding/elevation and should not be replaced by these. `profile_panel_shell` can compose `compact_panel(cx).gap_2().child(title)`, and `retained_panel` becomes `compact_panel(cx).gap_3()`.

What stays different per caller: content inside each panel, `gap_*`, widths, roles/IDs/test-support annotations, click/cursor behavior, and the separate default `panel` (24px/18px) and `popover_panel` treatments. Do not fold `p_4`/`p_5` panels into the compact helper.

Estimated net lines saved: 55 (19 sites × ~4 lines removed minus two helper bodies and imports; conservative 50–65).

Risk: Low. The chain is exactly identical; retaining the same builder types/order means no visible change. Only risk is confusion if `compact_row` is applied to a `v_flex` site, so keep the two helpers named by orientation.

Small no-visible-change step: Yes — mechanical replacement, one commit, one subsystem at a time (settings/downloads/libraries).

Typed Rust recommendation: no data table needed; this is a style helper. Optionally add a small `PanelDensity`/`compact_panel` doc comment recording the two density tiers so future cards do not invent a third.

Test impact/coverage: existing selector-based e2e tests (`tests/vistora_e2e/downloads/mod.rs`, `settings/*`, `library/*`) must still find the same IDs; `controls::tests::shared_controls_construct_with_theme` should also construct `compact_panel`/`compact_row`. No snapshot text changes expected.

### 2. Player menu note/status boxes duplicated 10 times (rank 2)

Exact files and ranges:

- `pages/player_menu_panel.rs:543-560` (`video_note_box`).
- `pages/player_menu_panel/options.rs:356-372` (`transport_hint_row`), `467-497` (`capture_menu_note_row`), `572-602` (`loop_status_box`), `696-723` (`sleep_timer_status_box`).
- `pages/player_menu_panel/tracks_audio.rs:418-435` (`audio_note_row`).
- `pages/player_menu_panel/tracks_subtitles.rs:476-493` (`subtitle_note_row`), `495-512` (`subtitle_search_note_row`).
- `pages/player_menu_panel/bookmarks.rs:161-178` (`bookmark_note_row`), `180-201` (`bookmarks_hint_row`).
- Usage sites: `audio_effects.rs:391-405` (three `video_note_box` calls); `video.rs:442-456` (three `video_note_box` calls).

Repeated pattern: every function builds a `div()` with the same chain: unique `id`, `role(Role::Status|Note)`, `aria_label`, `flex_shrink_0`, `mt(MENU_NOTE_TOP_REMS)`, `mx(MENU_NOTE_SIDE_REMS)`, `px(MENU_NOTE_PADDING_X_REMS)`, `py(MENU_NOTE_PADDING_Y_REMS)`, `rounded(MENU_ROW_RADIUS_REMS)`, `text_size(MENU_SMALL_TEXT_REMS)`, `text_color(...)`, `child(text)`, `test_support()`, `into_any_element()`. Variants: neutral/no background with optional clamp (transport hint, bookmarks hint), primary/danger tinted background (capture note, audio/subtitle notes, search note, bookmark note), active conditional primary background + semibold (loop/sleep status).

Proposed shared piece: in `pages/player_menu_panel.rs` (already parent-accessible to private children) add a shared helper, e.g.
- `enum MenuNoteTone { Neutral, Info, Danger, Active }` or a small `MenuNoteSpec { id, role, text, tone, active, clamp, line_height? }`,
- `fn menu_note_box(spec: MenuNoteSpec<'_>, cx: &App) -> AnyElement` that emits the common chain and only sets `.bg(...)`, `.font_semibold()`, `.line_clamp(...)` for the variant. Existing `video_note_box` can be replaced by it; `loop_status_box`/`sleep_timer_status_box` can share an active-status branch.

What stays different per caller: IDs, `Role::Status` vs `Role::Note`, text color/tone (danger vs primary vs muted), active background and line clamp, and whether the text is static/hint/status. Keep role/aria/IDs untouched.

Estimated net lines saved: 120 (10 functions total ~210 lines -> one helper ~50 lines plus 10 short calls; conservative 110–140).

Risk: Low. This is literal copy-paste; all values come from existing constants and existing per-call parameters. Only trap is `loop_status_box`/`sleep_timer_status_box` applying `.when(active, ...)` conditionally; preserve those exact conditions.

Small no-visible-change step: Yes. Replace one pair first (e.g. `audio_note_row` + `subtitle_note_row`) then the rest.

Typed Rust recommendation: `MenuNoteTone` enum plus `MenuNoteSpec` struct if the helper exceeds a few parameters; avoids a loose `&str` tone/color switch. No new dependencies.

Test impact/coverage: `tests/vistora_e2e/player/*` and `src/pages/player/tests.rs` reference test-support nodes and IDs (`player-audio-note`, `player-subtitle-note`, `player-benchmark-note`, etc.); keep IDs/roles/aria and add a unit/GPUI construction test for each tone if the helper branches.

### 3. Tracks audio/subtitle row content and delay rows duplicated (rank 3)

Exact files and ranges:

- Track content: `pages/player_menu_panel/tracks_audio.rs:55-110` (`audio_track_row`, content construction 67-96) vs `pages/player_menu_panel/tracks_subtitles.rs:102-140` (`subtitle_track_row_content`, 109-139; also used by secondary subtitle rows 204-224).
- Delay rows: `pages/player_menu_panel/tracks_audio.rs:205-248` (`audio_delay_row`) vs `pages/player_menu_panel/tracks_subtitles.rs:262-305` (`subtitle_delay_row`).

Repeated pattern:
- Track rows both build `[menu_icon(icon, selected_color), v_flex().flex_1().min_w_0().gap(MENU_FOOTNOTE_GAP_REMS).child(div().line_clamp(1).text_color(primary/foreground).child(label)).child(div().line_clamp(1).text_size(MENU_SMALL_TEXT_REMS).text_color(muted).child(detail)))]`, optionally push `IconName::Check` when selected. Only the leading icon (`AudioLines` vs `Captions`) differs.
- Delay rows both build a fixed-width `div` value (`id`, `Role::Label`, `aria_label`, `min_w(MENU_DELAY_VALUE_MIN_WIDTH_REMS)`, centered, `MENU_VALUE_TEXT_REMS`, semibold, muted), minus/plus `icon_button`s with `AUDIO_EARLIER/LATER` or `SUBTITLE_EARLIER/LATER`, then `static_row(row_id, aria, children, cx)`. Only IDs/labels/step commands/disabled flags differ.

Proposed shared pieces in `player_menu_panel.rs` (or a small `player_menu_panel/rows.rs` child):
- `fn track_row_content(icon: IconName, label: &str, detail: &str, selected: bool, cx: &App) -> Vec<AnyElement>`; both track row functions call it before `action_row`.
- `fn delay_row(spec: DelayRowSpec<'_>, on_command: &PlayerHandler, cx: &App) -> AnyElement` with `row_id, aria_label, value_id, value, earlier_id/label, later_id/label, earlier_command, later_command, enabled` (or two `enabled` flags).

What stays different: selected colors and check icon position, audio vs subtitle labels/ids/aria, commands (`AdjustAudioDelay` vs `AdjustSubtitleOffset`), disabled conditions, and static-row vs action-row semantics.

Estimated net lines saved: 40 (track content ~25, delay row ~15–20 after helper cost; conservative 35–45).

Risk: Low. Both render identical styling today; exact IDs/aria labels must be passed through unchanged. Do not merge `audio_track_row` and `subtitle_track_row` into one row builder at first; just share content/delay primitives.

Small no-visible-change step: Yes.

Typed Rust recommendation: `DelayRowSpec`; no table for two callers. Keep IDs as explicit fields so selectors stay stable.

Test impact/coverage: `tests/vistora_e2e/player/player_tracks.rs` and `player_feel.rs`; keep exact IDs/aria labels. Existing unit tests do not cover these renderer functions directly; a small construction test for both audio and subtitle delay IDs would protect the refactor.

### 4. Player menu value/choice rows duplicated 4 times (rank 4)

Exact files and ranges:

- `pages/player_menu_panel/audio_effects.rs:30-82` (`AudioToggleSpec` + `audio_toggle_row`, repeated call sites at 193-243, 274-288, 314-350, 446-497, 552-568).
- `pages/player_menu_panel/video.rs:21-66` (`VideoChoiceSpec` + `video_choice_row`, call sites 203-278, 348-362).
- `pages/player_menu_panel/tracks_audio.rs:336-379` (`AudioCycleSpec` + `audio_cycle_row`, call sites 132-195).
- `pages/player_menu_panel/tracks_subtitles.rs:333-373` (`StyleRowSpec` + `subtitle_style_row`, table at 381-436).

Repeated pattern: each defines a large spec struct with `id, label, aria_label, value_id, value, icon, command` (plus `selected`/`enabled` in some), then builds `vec![menu_icon(icon, muted), row_label_text(label, selected?, cx), value_text(value_id, value, selected?, cx)]` and calls `action_row(ActionRowSpec { ... selected, toggle, enabled, command, ... })`. `audio_toggle_row` and `video_choice_row` use `toggle: true`, while `audio_cycle_row`/`subtitle_style_row` use `toggle: false`; all use the same visual row.

Proposed shared piece: one `ValueRowSpec<'a>` and `fn menu_value_row(spec: ValueRowSpec<'_>, on_command: &PlayerHandler, cx: &App) -> AnyElement` in `player_menu_panel.rs` (or `rows.rs`) with fields for `id`, `aria_label`, `label`, `value_id`, `value`, `icon`, `command`, `selected: bool`, `toggle: bool`, `enabled: bool`, `control_color`/value style if needed. `AudioCycleSpec`, `StyleRowSpec`, etc. can become thin constructors or call the shared spec directly; `VideoChoiceSpec` becomes the same. Keep `AudioToggleSpec` only if its toggle-specific wrapping (`PlayerCommand::AudioEffects(command)`) needs a small adapter function.

What stays different per caller: whether row is a toggle/selected row or a plain cycling row (`toggle` and text color), enabled condition (`model.can_embed`, subtitle enabled), command wrapper (`PlayerCommand::AudioEffects(...)` vs direct `PlayerCommand::Cycle*`), and value strings. Do not share action closure/behavior, only row construction.

Estimated net lines saved: 55 (4 structs/row functions ~240 lines -> shared ~75 plus call-site adapters; conservative 45–70).

Risk: Medium. Several accessibility labels/IDs and selected-color variants differ; erroneous `toggle` or selected color would be visible and could break `test_support` expectations. Preserve each spec field verbatim.

Small no-visible-change step: Yes per family; migrate one row family and compare selectors/rendered output before migrating the other three.

Typed Rust recommendation: `ValueRowSpec` with `toggle: bool` is preferable to four near-identical structs; avoid `&str` command IDs—use the existing `PlayerCommand` enum.

Test impact/coverage: `player_menu_panel` renderer tests/e2e (`tests/vistora_e2e/player/player_tracks.rs`, `player_feel.rs`, `player_menu` tests in `src/pages/player/tests.rs`) cover aria labels, roles and IDs. Add a construction test asserting each row's ID and role for selected/unselected.

### 5. Player menu step rows and labeled input block duplicated (rank 5)

Exact files and ranges:

- Step rows: `pages/player_menu_panel/audio_effects.rs:84-151` (`AudioStepSpec` + `audio_step_row`, call sites 223-264, 314-334, 477-497, 582-602) vs `pages/player_menu_panel/video.rs:68-131` (`VideoStepSpec` + `video_step_row`, call sites 289-326, 486-558).
- Labeled input block: `pages/player_menu_panel/audio_effects.rs:672-695` (`audio_input_block`) vs `pages/player_menu_panel/video.rs:400-423` (inline `v_flex` input block).

Repeated pattern:
- Both step spec structs carry `row_id, label, aria_label, value_id, value, decrement_id/label, increment_id/label, icon, control, step` plus disabled flags (audio only); both build `[menu_icon, row_label_text(... false), value_text(... false), icon_button(Minus), icon_button(Plus)]` and call `static_row`; only the command constructor (`PlayerCommand::AudioEffects(AudioEffectsCommand::Adjust(control, ±step))` vs `PlayerCommand::AdjustVideo(control, ±step)`) and disable checks differ.
- Both input blocks build `v_flex().flex_shrink_0().w_full().min_w_0().gap(MENU_FOOTNOTE_GAP_REMS).px(MENU_SECTION_SIDE_REMS).pt(MENU_SECTION_TOP_REMS).child(label styled SMALL_TEXT muted semibold).child(Input::new(input).id(id).aria_label(aria))`.

Proposed shared pieces: in `player_menu_panel.rs`/`rows.rs`:
- `StepRowSpec` + `fn menu_step_row(spec: StepRowSpec<'_>, on_command: &PlayerHandler, cx: &App) -> AnyElement` where commands/enable booleans are computed by the caller (or pass `decrement_command`/`increment_command` values) so audio/video remain the owners of their command mapping.
- `fn labeled_input_block(id: &'static str, label: &'static str, aria_label: &'static str, input: &Entity<InputState>, cx: &App) -> AnyElement`.
Keep audio's `decrement_disabled`/`increment_disabled` as caller-provided booleans rather than putting audio policy into the shared helper.

What stays different: command emission, enable/disable policy, ids/aria labels, `MENU_VALUE_TEXT_REMS` vs other text sizes, and whether input id/aria are passed separately. Do not fold the audio equalizer band loop into the helper's logic.

Estimated net lines saved: 50 (step row structs/builders ~132 lines -> shared ~70; input block ~15; conservative 40–60).

Risk: Medium. `AudioStepSpec` and `VideoStepSpec` use different id types (`ElementId` vs `&'static str`) and audio has per-side disabled flags; normalize without changing rendered IDs. Wrong command sign or disabled propagation is behavior-visible.

Small no-visible-change step: Yes: extract `menu_step_row` first and call it from both; then replace the inline video input block.

Typed Rust recommendation: `StepRowSpec` using `ElementId` (or `String`) consistently; keep command construction outside via two command values or a small enum. `labeled_input_block` is a plain function, no table needed.

Test impact/coverage: same player e2e suite (`player_tracks.rs`, `player_feel.rs`) and `src/pages/player/tests.rs`; check decrement/increment enabled state and IDs. Add construction tests for a disabled audio step row and a video color step row.

### 6. Player menu header/toggle metadata split across transport and panels (rank 6)

Exact files and ranges:

- Transport toggle buttons (`pages/player_transport.rs`): `tracks_toggle_button` 340-357, `audio_effects_toggle_button` 359-381, `video_toggle_button` 383-401, `info_toggle_button` 403-421, `bookmarks_toggle_button` 423-441, `options_toggle_button` 443-460, `chapters_toggle_button` 560-578; assembled in `menu_toggle_controls` 608-643.
- Panel headers (`pages/player_menu_panel/*.rs`): `audio_effects.rs:159-169`, `bookmarks.rs:27-38`, `chapters.rs:27-37`, `info.rs:23-33`, `options.rs:34-44`, `tracks.rs:25-36`, `video.rs:140-150`; subtitle search subpanel `subtitle_search.rs:166-175`.
- State enum already exists: `state/player_ui_state/state.rs:226` `PlayerMenu`, `state/player_ui_state/menu.rs:52-78` `PlayerMenuKind` + `From<PlayerMenu>`.

Repeated pattern: each menu's label, icon and close-id/label are split between a bespoke transport function and a bespoke `HeaderSpec` literal. Toggle functions are near-identical:
`hit_target(Button::new(id).ghost().small().icon(icon).accessibility_label(label).selected(open).toggled(open).aria_expanded(open)[.disabled(...)].on_click(...))`
and panel headers repeat `title`, same `IconName` as the toggle, `close_id` derived from a menu slug, `close_label = "Close {lower-title}"`, and `meta` only for chapters/bookmarks. `chapters_toggle_button` also synthesizes `Chapters (N)` from model data.

Proposed shared piece: a typed metadata table in `pages/player_menu_panel.rs` or `player_transport.rs`:
```
struct PlayerMenuChrome {
    menu: PlayerMenu,
    title: &'static str,
    icon: IconName,
    id_slug: &'static str, // "tracks", "audio-effects", "video", "info", "bookmarks", "options", "chapters"
    close_label: &'static str,
}
const PLAYER_MENU_CHROME: &[PlayerMenuChrome] = &[...];
```
Then:
- derive toggle IDs `player-toggle-{slug}` (except keep explicit existing mappings if any slug differs, e.g. tracks icon etc; verify `player-toggle-chapters`, `player-toggle-options` match), label/icon/enabled via a parameter or small `MenuToggleSpec`;
- add `fn menu_toggle_button(spec: MenuToggleSpec, state: &PlayerUiState, on_command: &PlayerHandler, cx: &App) -> Button` collapsing the seven functions;
- add `fn menu_header_spec(menu: PlayerMenu, meta: Option<(&'static str, String)>, on_command: &PlayerHandler) -> HeaderSpec<'_>` (or `panel_header_for`) for the seven panel headers; subtitle search remains an override header (separate subpanel).

What stays different: `PlayerMenu::Tracks` opens subtitle search subpanel conditionally (`player_menu_panel.rs:100-107`); chapters adds count meta and dynamic toggle label; each toggle has different availability condition (`can_embed`, `audio_effects_available`, `video_adjust_available`, `media_info_available`, `bookmarks_available`, chapters nonempty); audio effects command is nested inside `PlayerCommand::AudioEffects(...)`. Keep those conditionals in callers; do not derive them from menu metadata.

Estimated net lines saved: 45 (7 toggle functions ~120 lines -> spec table + one helper ~70; 7 header specs ~70 -> helper saves ~15; conservative 35–55).

Risk: Medium. IDs, close labels, icons and `aria_label` text are asserted in player tests/e2e; `player-toggle-chapters` label is dynamic, and subtitle search has a different header. A mismatch is user-visible/keyboard visible.

Small no-visible-change step: Yes if done one menu at a time, leaving every ID/label literal unchanged in the first pass; then remove the old functions only after both toggle and panel use the table.

Typed Rust recommendation: `PlayerMenuChrome` table keyed by existing `PlayerMenu`/`PlayerMenuKind`; add `const fn` lookup if possible. Avoid a parallel string registry.

Test impact/coverage: `tests/vistora_e2e/player/player_tracks.rs`, `player_feel.rs`, `player_search/*` and `src/pages/player/tests.rs`; keep `player-toggle-*`, `player-*-close`, `aria_expanded` and chapter count text exact. Add unit tests asserting table covers all `PlayerMenuKind` variants and ids/labels.

### 7. Settings section title array uses magic indices; row label repeated (rank 7)

Exact files and ranges:

- `pages/settings/section.rs:16-26`: `pub(super) const SECTION_TITLES: [&str; 9] = ["Profiles", "Playback", "Subtitles", "Library", "Discovery", "Network", "Security", "Storage", "Diagnostics"];`
- Numeric callers: `pages/settings/profiles.rs:217-221` (`[0]`), `pages/settings/playback.rs:180-181` (`[1]`), `237-238` (`[2]`), `pages/settings/general.rs:108-112` (`[3]`), `132-137` (`[4]`), `249-254` (`[5]`), `375-377` (`[6]`), `pages/settings/storage.rs:89-95` (`[7]`), `pages/settings/general.rs:391-398` (`[8]`).
- Literal section headings not represented in the array: `pages/settings/playback.rs:272-274` `"Audio"`, `326-328` `"Capture"`, `pages/settings/accessibility.rs:97-102` `"Accessibility"`, `pages/settings/shortcuts.rs:221-226` `"Shortcuts"`. The page renders all of these in a different order from `SECTION_TITLES` (`pages/settings.rs:85-153`).
- Repeated left label block (`.w_56().flex_shrink_0().text_sm().font_semibold().text_color(foreground)`): `settings/section.rs:45-70` (`row`), `90-107` (`edit_row_with_input_id`), `116-138` (`cycle_row`), `settings/general.rs:316-364` (`limit_row` label 324-332), `settings/playback.rs:68-84` (`subtitle_delay_row` label 76-84).

Proposed shared pieces:
- `pub(crate) fn row_label(label: &str, cx: &App) -> impl IntoElement` in `settings/section.rs`; use in `row`, `edit_row`, `cycle_row`, `limit_row`, `subtitle_delay_row`. The surface chain for those rows is covered by finding 1 (`compact_row`), so do not double-count lines.
- Replace `SECTION_TITLES` with a typed `SettingsSection` enum or `SectionSpec` table in `settings/section.rs` covering all rendered sections, with `const fn title(self) -> &'static str` and optional `help: &'static str`/`id` metadata. Keep the titles/order exactly as today; callers use `SettingsSection::Profiles.title()` etc. If order is meaningful for tests, expose `const SETTINGS_SECTIONS: &[SettingsSection]` and keep the existing ordering test in `section.rs:385-400` updated to assert enum/title order. Do not change the actual render order in `settings.rs` in the same step.

What stays different: the actual page render order (Profiles, Playback..., Accessibility, Shortcuts, Library..., Storage, Diagnostics) is not the `SECTION_TITLES` array order and must remain unchanged for this refactor; help paragraphs live in their owning modules; `frame_heading_block`/`frame_panel` titles (`"PLAYBACK"`, `"LIBRARY"`, section.rs:317-377) are a separate overview card, not section headers.

Estimated net lines saved: ~18 (row label ~15; `profile_panel_shell` composition via finding 1 ~5; `SettingsSection` enum likely neutral or +5 lines, so total conservative 10–20).

Risk: Low for helper/section enum if titles stay exact; current test `section.rs:385-400` explicitly asserts the 9-item array, so update the assertion to the typed source without changing rendered text. Help-copy tests in `pages/settings.rs:197-327` must keep passing.

Small no-visible-change step: Yes — row label helper first; then typed section enum with a compatibility test for order/titles.

Typed Rust recommendation: `#[derive(Clone, Copy, Debug, PartialEq, Eq)] enum SettingsSection { Profiles, Playback, Subtitles, Audio, Capture, Accessibility, Shortcuts, Library, Discovery, Network, Security, Storage, Diagnostics }` with `title()`; or `struct SectionSpec { section: SettingsSection, title: &'static str, help: Option<&'static str> }`. Prefer enum methods over string-indexed arrays and magic `[N]` indices.

Test impact/coverage: `settings/section.rs` order test; `pages/settings.rs` caveat tests; e2e `tests/vistora_e2e/settings/shell_settings.rs`, `pin.rs`, `shortcuts.rs` assert section/test IDs. Keep all `section_header` text/help and IDs identical.

### 8. Downloads action presentation and inline status rows split/duplicated (rank 8)

Exact files and ranges:

- `pages/downloads/cards.rs:236-271` already has a typed `action_presentation(&DownloadAction) -> (&str, &str, IconName)` table; `action_button` 273-306 consumes it, but contextual action UI re-encodes the same labels/icons elsewhere:
  - `pages/downloads.rs:194-273` (`controls_row`: Share…, Pause all, Resume all, Seeding: …, limit controls; all labels/icons hand-written for `DownloadAction::OpenShare`/`PauseAll`/`ResumeAll`/`CycleSeedingPolicy`/`Adjust*`).
  - `pages/downloads.rs:866-935` (`share_actions`: Copy magnet, Export .torrent, Pause/Resume, Stop; these exact variants already exist in `action_presentation` at cards.rs:252-256).
  - `pages/downloads.rs:700-742` (`remove_confirm_actions`: Keep files, Delete files, Cancel; variants already exist at cards.rs:246-248).
  - `pages/downloads/cards.rs:320-377` (`seeding_prompt`: Seed/Stop seeding; variants already exist at cards.rs:259-260).
- Inline status/error rows duplicated in `pages/downloads.rs`: `341-361` (share busy/error), `462-487` (`feedback_rows`), `590-601` (export error), `689-697` (`remove_confirm_error`), plus similar status node in `822-834` (`share_row` status). They all repeat `.id(...).role(Role::Status).aria_label(...).test_support().text_xs().text_color(muted/danger).child(text)`.

Proposed shared pieces:
- Turn `ActionPresentation` into a named struct (in `pages/downloads.rs` or `pages/downloads/cards.rs`, `pub(super)`/shared):
  `struct ActionPresentation { prefix: &'static str, label: &'static str, icon: IconName, emphasis: ActionEmphasis }` with a `const fn action_presentation(action: &DownloadAction) -> ActionPresentation` or per-variant metadata method. Use its `label`/`icon`/`prefix` in `action_button`, `share_actions`, `remove_confirm_actions`, `seeding_prompt`, and toolbar controls wherever the label/icon matches; keep contextual variations (e.g. `Seeding: {policy}`, `remove-*` ID prefixes, `outline` vs `ghost`, label visibility) as explicit caller arguments rather than widening the table with layout policy.
  - Note: existing `action_presentation` already handles `CopyShareMagnet`, `PauseShare`, `ResumeShare`, `StopShare`, `ExportShare`, `RemoveKeep`, `RemoveDelete`, `CancelRemoveConfirm`, `SeedPromptAccept`, `SeedPromptDecline`; unused there today.
- Add a local `fn inline_status(id: &str, text: &str, color: Hsla, cx: &App) -> impl IntoElement` (or a small `StatusTone` enum) in `pages/downloads.rs` for the repeated status/error rows; keep status text and tone mapping per site.

What stays different per caller: button variant (`outline` for Share…/Keep files/Copy magnet, `ghost` for icon-only/other actions, `danger` for Delete files), whether the label is shown, tooltip/accessibility copy, dynamic labels (seeding policy, remove confirmation paths, export title), and whether a row is a `.id` status or clickable label. Do not merge `share_row`/`download_card` layout, which differs (horizontal share row vs poster card).

Estimated net lines saved: ~30 (action table reuse ~15–20; status row helper ~12–15; conservative 25–35).

Risk: Medium. IDs and casing are asserted by e2e downloads tests (`tests/vistora_e2e/downloads/mod.rs`); `action_button` derives IDs as `download-{prefix}-{row_id}`, while fixed controls use IDs like `downloads-remove-keep`, and `show_label`/primary rules differ. Centralizing labels/icons is safe; forcing one button builder without preserving these rules can change visuals/IDs.

Small no-visible-change step: Yes — add `inline_status` first, then reuse `action_presentation` only for matching label/icon lookups in `share_actions` while leaving IDs/variants/click handlers untouched.

Typed Rust recommendation: `ActionPresentation` struct plus `ActionEmphasis` enum and a single match over `DownloadAction`; this is the typed table for download actions. Avoid storing closures in the table; action execution is already `app_downloads/actions.rs:54-139`.

Test impact/coverage: `tests/vistora_e2e/downloads/mod.rs`, `pages/downloads/tests.rs` (formatting/action tests), plus `app_downloads/*` tests; verify every variant's ID prefix/label unchanged. Add a test that `action_presentation` covers all `DownloadAction` variants (match exhaustiveness already enforces compile-time coverage; assert a few share/remove labels).

### 9. Rail skeleton/note/episode-rail wrappers duplicated (rank 9)

Exact files and ranges:

- Skeleton section: `pages/tv_shows/rails.rs:40-65` (`skeleton_section`) reimplements `components/states.rs:55-85` (`skeleton_row`) with its own heading/loading/skeleton cards; `pages/home_sections.rs:69-78` (`poster_skeleton_row`) wraps `skeleton_row` with the same `Role::Status`/`aria_label`/`test_support` pattern.
- Empty remote note: `pages/home_sections/remote.rs:32-62` (`empty_remote_section`) vs `pages/tv_shows/rails.rs:67-86` (`note_section`): both render `rail_heading`-style heading (`id "rail-{slug}-heading"`, `Role::Heading`, `FONT_DISPLAY`, 1.375rem bold, line-height 1.1) + a max-width 46rem note (`0.875rem`, line-height 1.5, muted); only heading source (`rail_heading` vs inline) and note id differ.
- Episode rails: `pages/home_sections.rs:307-333` (`local_episodes_section` builds `EpisodeCard` list + `rail_heading` + `rail_track`) vs `pages/tv_shows/rails.rs:144-210` (`recent_episodes_rail`; card construction 185-210, wrapper 202-209). Both compute `episode_card_width_rems(narrow)`, map items into `EpisodeCard::new(...).with_focus_key(...).with_play(...).with_width_rems(...)`, then wrap in `v_flex().w_full().min_w_0().gap(RAIL_SECTION_GAP_REMS).child(rail_heading(...)).child(rail_track(...))`. Differences: home supplies `see_all`, tv uses no see-all and has a loading-empty skeleton branch; focus-key prefixes differ.

Proposed shared pieces in `components/poster_row.rs` or a small `components/rail.rs` (existing rail helpers live in poster_row):
- `pub(crate) fn rail_note_section(heading_id: &str, title: &str, note_id: &str, message: &str, cx: &App) -> AnyElement` building `rail_heading(title, None, cx)` + the standard note div (use for both home and tv remote notes).
- `pub(crate) fn rail_skeleton_section(id: &str, title: &str, narrow: bool, cx: &mut App) -> AnyElement` that wraps `skeleton_row` (or `rail_heading` + skeleton_row) with the `Role::Status`/aria wrapper; update both `poster_skeleton_row` and tv `skeleton_section` to call it (preserve each caller's ID/aria prefix).
- `pub(crate) struct EpisodeRailInputs<'a> { id, title, items, watchlisted, on_open, on_toggle_watchlist, on_play, narrow, focus_prefix, see_all }` and `pub(crate) fn episode_rail(inputs, cx) -> AnyElement`; both home and tv call it. Keep the existing `EpisodeCard` as-is; only wrap construction/rail.

What stays different: `see_all` action (home only), loading-empty branch (tv recent episodes returns a skeleton wrapper when no episodes and loading), focus-key namespace strings, card count/data source, and `rail_heading` styling for callers. Do not merge `poster_row::rail` (PosterCard-based) with EpisodeCard rail; only factor the wrapper/card construction.

Estimated net lines saved: ~40 (note section ~18, skeleton ~15, episode rail ~15; conservative 35–45).

Risk: Low. The duplicated chains are structurally identical; keep exact IDs/aria strings and test IDs. Note home's `empty_remote_section` currently inlines heading rather than calling `rail_heading`; verify generated ID matches (`rail-{slug}-heading`) before switching.

Small no-visible-change step: Yes — start with `rail_note_section` and `rail_skeleton_section`, then episode rail.

Typed Rust recommendation: `EpisodeRailInputs` struct (or reuse/extend `poster_row` inputs pattern) rather than many positional arguments; `RailAction` already exists for see-all. No data table needed.

Test impact/coverage: `src/components/poster_row.rs` tests, `pages/home/tests/*` (`ui.rs`, `recommendations.rs`) and `pages/tv_shows/tests.rs`; e2e home/overlay tests check home rail IDs/skeletons. Keep IDs and test-support markers.

### 10. Navigation destination metadata duplicated across UI modules (rank 10)

Exact files and ranges:

- `components/nav.rs:5-44` defines `NavDestination` + `PRIMARY_NAV` (5 primary destinations with page/label/id/icon); `46-56` `is_active` uses a five-arm `matches!` that is equivalent to `destination.page == current` for the five table entries.
- `services/system/command_palette/commands.rs:31-98` separately enumerates all 11 destinations (`PaletteDestination`), `SIDEBAR` order, stable `id()` and `canonical_label()`.
- `state/navigation_state.rs:45-60` maps `PaletteDestination` -> `Page` variant by variant; `71-97` `NavEntry::back_label` separately matches `Page` -> surface label (`"Movies"`, `"My list"`, `"Activity"`, `"Local library"`, etc.).
- `components/profile_menu.rs:61-110` hand-lists account menu items and pages (`Activity and stats` -> Statistics, Continue Watching, History, Local library, Settings, Switch profile -> Settings) with duplicate `menu_item`/`nav_item` calls; `nav_item` 114-122 and `menu_item` 124-141 are local helpers.
- Topbar/mobile consume `PRIMARY_NAV` (`topbar.rs:672-680`, `mobile_tabs.rs:30-65`).

Repeated pattern/data duplication: the same top-level destinations have hand-maintained labels/ids/pages in nav, palette, back-label, and profile menu. Labels intentionally differ by surface (`Movies` vs `Explore`, `My list` vs `Watchlist`, `Activity` vs `Statistics`), and IDs differ for surface test selectors (`header-nav-movies` / `bottom-nav-movies` vs palette `go-explore`), so a naive single label/id table would break copy/selectors. The truly duplicate part is destination membership/page mapping and the `is_active` match; profile menu's list is also a hand-written data list.

Proposed shared pieces (staged):
1. Immediate low-risk: in `components/nav.rs:46-56`, replace the five-arm `matches!` with `destination.page == current` (Page derives PartialEq at `navigation_state.rs:11-43`; only `PRIMARY_NAV` pages can match, so behavior is identical; keep/extend the existing tests at nav.rs:63-91).
2. Typed UI destination metadata in `navigation.rs` or `components/nav.rs` / `state/navigation_state.rs`:
   `pub(crate) struct DestinationMeta { pub page: Page, pub nav_label: Option<&'static str>, pub nav_id: Option<&'static str>, pub back_label: &'static str, pub palette_label: Option<&'static str>, pub palette_id: Option<&'static str> }` with a single `const DESTINATIONS: &[DestinationMeta]` (or `Page` methods for `back_label`/surface labels) preserving per-surface strings. Use it for `PRIMARY_NAV` (via filter/const), `NavEntry::back_label`, and optionally palette generation if the services/state dependency direction can be kept intact. If touching palette requires moving `PaletteDestination` or introducing a service-side table, defer that part; keep palette ids/labels exact.
3. In `profile_menu.rs`, replace the six `nav_item(...)` literal calls with a typed `const PROFILE_NAV_ITEMS: &[ProfileNavItem]` (id, label, page) and a list `menu_item` for the Activity/notifications special entries; keep the separator and notification handler special. A simple table removes repeated capture blocks and records the duplicated `Page::Settings` entries deliberately.

What stays different: surface-specific labels and IDs, the palette's canonical labels, primary nav icons (only in `NavDestination`/components layer), profile menu entries/ordering/separator and notifications callback, and `Page::Details`/`Collection`/`Player` which are not top-level destinations. Do not merge `PaletteDestination` into `Page` in the UI if it requires widening services dependencies.

Estimated net lines saved: ~22 (nav is_active ~9, profile menu list ~15–20, back-label/metadata ~10 offset by table ~15; conservative 15–30).

Risk: Medium for the shared metadata table (selectors, back labels, and palette labels are covered by tests/e2e); Low for the `is_active` equality and profile-menu table.

Small no-visible-change step: Yes for step 1 and for profile menu table; the cross-module destination table should be a separate commit with label/id snapshot tests.

Typed Rust recommendation: `DestinationMeta`/`ProfileNavItem` tables; `Page::back_label` derived from the same table; keep `PRIMARY_NAV` tests asserting exact labels/pages. Existing `PaletteDestination::SIDEBAR` is already a typed list — prefer deriving/mapping from it rather than creating a second parallel service enum if dependency direction allows.

Test impact/coverage: `components/nav.rs:63-91` tests, `navigation_state.rs:141-163` back-label tests, `services/system/command_palette/commands.rs` tests and `state/palette_state.rs` tests, `components/profile_menu.rs:279-318` overlay tests, `tests/vistora_e2e/shell/navigation.rs` / `chrome.rs`, `library/back_navigation/*`. Keep every ID/aria string byte-for-byte.

### 11. Watchlist tab and filter option lists hand-written (rank 11)

Exact files and ranges:

- `state/watchlist_state.rs:9-14`: `WatchlistTab` enum has `All, Movies, Recent` but no `ALL` const or label/id methods.
- `pages/watchlist.rs:20-58` defines `TabButtonInputs`/`tab_button`; `60-96` manually builds three identical `tab_button` calls in `tabs_row`; `28-58` repeated button formatting.
- `pages/explore_filters/primary.rs:25-29` hand-writes `[ExploreSource::Library, Trending, Popular]`; `pages/explore_filters/groups.rs:52` hand-writes `[KindFilter::All, Movies, Series]`; `42-48` matches `KindFilter` to IDs (`kind_id`); `pages/explore.rs:21-27` matches `ExploreSource` to `source_button_id`; `components/filter_bar.rs:36-68`, `203-273` separately repeat kind/filter control construction with slightly different button styling; `explore_filters/groups.rs:180-194` `toggle_spec` uses a string `id` match with `_ => next.available_only`, which is an untyped fallback for four concrete toggles.

Proposed shared pieces:
- `impl WatchlistTab { pub(crate) const ALL: [Self; 3] = [Self::All, Self::Movies, Self::Recent]; pub(crate) const fn label(self) -> &'static str; pub(crate) const fn id(self) -> &'static str; }` in `state/watchlist_state.rs`; `pages/watchlist.rs` builds tabs by iterating `WatchlistTab::ALL` with a small `tab_spec`/`TabButtonInputs`. Preserve existing IDs (`watchlist-tab-all`, `-movies`, `-recent`) and labels (`All titles`, `Movies`, `Recently added`).
- For filters: add `KindFilter::ALL`/`ExploreSource::ALL` const arrays and `const fn id(self) -> &'static str` (or a local `FilterOption` table) so source chips/kind chips/filter_bar loop the enum rather than repeating arrays; replace `toggle_spec`'s string fallback with a typed `enum FilterToggle { MissingMetadata, MissingArtwork, LocalOnly, AvailableOnly }` with `id()`, `label()`, `is_on(&CatalogFilters)`, `toggle(&mut CatalogFilters)` (or an array of four specs). Keep the two render surfaces (`filter_bar` buttons vs `explore_filters` chips) separate; they intentionally use different visual components and layout.

What stays different: tab styling (bordered container + selected primary-alpha fill) vs `controls::chip` pill style; filter-bar buttons vs explore chips; label case/strings and prefixing (`explore-*`, `library-*`, `search-filter-*`); filter behavior/state transitions continue using existing `services/catalog_service` helpers (`next_quality_floor`, `next_year_preset`, etc.).

Estimated net lines saved: ~20 (watchlist tabs ~18–22; filters ~5–10 conservative 12–25 total).

Risk: Low for WatchlistTab; Low–Medium for filter loops because `filter_bar` has test-pinned historical IDs (`components/filter_bar.rs:305-338`) and `explore_filters` tests/e2e pin chip IDs. `toggle_spec` typed enum is Low risk if all four IDs/labels preserved.

Small no-visible-change step: Yes. Start with `WatchlistTab::ALL`/label and watchlist loop; then `KindFilter::ALL`/`ExploreSource::ALL`; leave `toggle_spec` conversion as its own small change.

Typed Rust recommendation: `WatchlistTab::ALL` + `label`/`id`; `KindFilter::ALL`/`ExploreSource::ALL` + `id`; `FilterToggle` enum replacing string dispatch. Existing `FilterPreset`, `CatalogFilters`, `KindFilter`, `SortOrder`, `WatchedStatus` already typed; do not invent string-based registries.

Test impact/coverage: watchlist state tests, `tests/vistora_e2e/library/*`, `components/filter_bar.rs:305-338` historical ID test, `pages/explore_filters/tests.rs`, catalog filter tests (`services/catalog/catalog_service/filters/tests`). Keep all table IDs/labels exact.

### 12. Chunked poster-grid row layout repeated (rank 12)

Exact files and ranges:

- `pages/explore/local.rs:50-77` (`grid_for`: `items.chunks(columns)` -> `h_flex().w_full().min_w_0().items_start().gap(rems(MOVIES_GRID_GAP_REMS))...`; outer `v_flex` gap row).
- `pages/library/series.rs:25-42` (`single_rows`: `chunks(columns.max(1))` -> `h_flex().items_start().gap_3()`).
- `pages/library/series.rs:100-113` (season episodes chunk -> `h_flex().items_start().gap_3()`).
- `pages/watchlist.rs:172-190` (watchlist chunk -> `h_flex().items_start().gap_3()`).
- `pages/search/ready.rs:124-136` (search result cells chunk -> `h_flex().items_start().gap_3()`).
- `pages/tv_shows/local.rs:100-120` (`poster_grid` -> `h_flex().w_full().min_w_0().items_start().gap_3()`), `135-158` (season rows same).
- `pages/downloads.rs:103-124` (download cards chunk -> `h_flex().w_full().min_w_0().flex_wrap().items_start().gap_3()`).

Repeated pattern: chunking a slice into rows and wrapping each chunk in an `h_flex` with `items_start` + uniform gap + children mapping; several add `w_full`/`min_w_0`, downloads adds `flex_wrap`, explore uses `MOVIES_GRID_GAP_REMS` instead of `gap_3`.

Proposed shared piece: in `components/poster_row.rs` or `components/controls.rs`, add a small `card_grid` helper, e.g. `pub(crate) fn card_grid_rows<T>(items: &[T], columns: usize, gap_rems: Option<f32>, full_width: bool, mut render: impl FnMut(&T, usize) -> AnyElement) -> Vec<AnyElement>` or simpler `pub(crate) fn card_grid_row(children: Vec<AnyElement>, gap_rems: f32) -> Div`. Keep card construction in caller closures so each surface retains its own `PosterCard`/`EpisodeCard`/download card behavior and focus-key rules. For a strict no-visible-change step, first only replace the identical `.w_full().min_w_0().items_start().gap_3()` TV/library/rows, leaving explore's responsive gap and downloads' `flex_wrap` as explicit parameters/variants.

What stays different: `PosterCard` vs `EpisodeCard` vs download card vs search result cell; columns calculation (`movies_grid_columns` vs fixed state columns vs episode grid columns); row gaps (`MOVIES_GRID_GAP_REMS` vs `gap_3`), flex-wrap, outer spacing and focus-key prefixes; explore's custom card width/new badge/play logic. Do not make a universal grid component that takes over card rendering.

Estimated net lines saved: ~20 (8 repeated chunk loops × 3–5 layout lines; conservative 15–25).

Risk: Low–Medium. Layout differences (`w_full`/`min_w_0`/gap) are visually meaningful; parameterization or grouping only identical call sites avoids regressions. `explore` needs its own gap value; `downloads` needs wrap; `search` intentionally omits `w_full`/`min_w_0` (keep as-is unless verified). Tests/e2e screenshot checks (library/home/search) would catch unintended row layout shifts.

Small no-visible-change step: Yes for the identically styled TV/local + library/series row chains only; leave explore/search/downloads unchanged until parameterized and visually checked.

Typed Rust recommendation: no data table needed; a generic `card_grid_rows` function with explicit `columns`/`gap` is enough. Do not use `usize` as a semantic type beyond local columns.

Test impact/coverage: `pages/home/tests/ui.rs`, `pages/tv_shows/tests.rs`, `pages/library/tests.rs`, `tests/vistora_e2e/library/movies/*`, `search/*`, `downloads/mod.rs`; check grid alignment at 1440/820/390 widths per project rules.

### 13. Radius tokens defined twice (rank 13; token consistency note)

Exact files and ranges:

- `theme.rs:78-85`: `RADIUS_CARD_REMS: 0.75`, `RADIUS_PANEL_REMS: 1.125`, `RADIUS_PILL_REMS: 99.`.
- `theme.rs:378-379`: `theme.radius = px(12.); theme.radius_lg = px(18.);` (fixed pixels, not rem-derived; `apply_palette` does not update these from rem/text scale, though `theme.font_size` changes).
- Views split between the two systems: rem-based `rounded(rems(RADIUS_CARD_REMS))`/`rounded(rems(RADIUS_PANEL_REMS))` (e.g. controls.rs:135,143; poster_card/card.rs:114,181; player_menu_panel.rs:194) and `rounded_lg()` / `rounded(cx.theme().radius)` / `rounded_md()` (e.g. page_chrome.rs:55; controls.rs:152; settings section rows; search_panel.rs:292; profile_menu.rs:131; topbar.rs:413,469; many `rounded_lg` compact panels). Also direct pixel radius repeats in `player_menu_panel.rs:291,323,376` (`px(MENU_ROW_RADIUS_REMS * REM_BASE_PX)`) and `player_episodes.rs:647`.

Repeated definition: the design brief declares card/panel radii in rem tokens; `theme.rs` separately defines px values for GPUI's `radius`/`radius_lg`. At default 100% (16px base) `0.75rem = 12px` and `1.125rem = 18px`, so current visuals match; at 85–150% text scale rem radii scale with the base while theme `radius`/`radius_lg` remain fixed px, so `.rounded_lg()` and `.rounded(rems(RADIUS_PANEL_REMS))` diverge.

Proposed piece: choose one ownership rule. Minimal safe option: keep theme radii as the scale and convert rem-radius sites to theme tokens; stronger design-token option: update `apply_palette` to derive `theme.radius`/`theme.radius_lg` from `REM_BASE_PX`/text scale (probably `px(RADIUS_CARD_REMS * text_scale_font_px(percent))`? Actually rem base is `theme.font_size`, so compute `px(RADIUS_CARD_REMS * text_scale_font_px(text_scale_percent))`), then use `RADIUS_*_REMS` only as documentation/constants for non-theme math. Do not change both systems in one unverified step.

What stays different: pill radii (`RADIUS_PILL_REMS`) and intentionally large/small radii (`rounded_sm`, `rounded_md`, `rounded_full`), plus `px` geometry exceptions documented by the guides (hairlines, probes). This is a token-consistency change, not a component merge.

Estimated net lines saved: ~0 (neutral; may add a few lines to derive tokens). Value is eliminating two sources of truth for card/panel radii.

Risk: Medium. At default text scale no visible change, but at non-100% text scale radii will visibly change for rem sites or bordered panels; screenshots/visual review and text-scale tests are required. `theme.rs` accessibility tests (theme.rs:450-631) currently assert palette/colors/size; add radius assertions.

Small no-visible-change step: No, not under zoom. At 100% text scale only it is visually unchanged, but do not batch it with mechanical deduplication without visual verification.

Typed Rust recommendation: no new type needed; keep radius constants in `theme.rs` as the single source and document whether radii scale with base font. Consider `const` helper `radius_card_px(font_size_px)` if theme update needs it.

Test impact/coverage: theme tests (theme.rs:407-448, 602-631), visual comparison at 1440/820/390, and text-scale screenshots/manual checks. Existing `theme::accessibility_settings_apply_theme_tokens_live` can be extended with radius assertions.

## What looks similar but should stay different

- **PosterCard vs EpisodeCard vs download/collection/highlight/player-episode cards.** `poster_card/card.rs:106-186` and `episode_card.rs:95-190` already share artwork/label/button helpers; downloads (`pages/downloads/cards.rs:24-142`), collections (`components/collections.rs:50-144`), library highlights (`pages/library/highlights.rs:75-120`), and player episode cards (`pages/player_episodes.rs:470-668`) have different interaction models, badges, progress, actions, and aspect ratios. Keep them separate; share only atomic helpers (downloads already reuses `artwork_scrim`/backdrop constants).
- **`panel` vs compact surfaces vs `popover_panel`.** `controls::panel` has 24px padding/rem radius, compact surfaces use `p_3`/`rounded_lg` compact density, `popover_panel` has popover background + `shadow_md`. Do not collapse these into one generic `card`.
- **Player overlay menus vs GPUI menus/dropdowns.** `player_menu_panel.rs:157-211`, `profile_menu.rs`, and `shortcuts_overlay.rs` are custom deferred layers for overlay priority above native video (profile_menu tests explicitly assert paint in deferred layer at profile_menu.rs:279-318). Share rows/notes/headers, not replace with a generic `DropdownMenu`/`AlertDialog` unless overlay layer behavior is proven compatible.
- **Downloads share/export/remove panels vs settings confirmations.** They share the compact surface/title/body shape, but downloads panels are inline full-width form panels with file/path-specific fields and path lists; settings confirmations use typed `ProfileAction`/`StorageAction` enums and profile-specific focus/validation. Share visual surface only, not action logic.
- **Explore chips vs library/search filter bar.** Same `CatalogFilters` state and labels/transition helpers in `services/catalog_service`; different visual components and responsive layouts (`explore_filters/*` chips vs `components/filter_bar.rs` buttons). Keep renderers separate; share only typed option metadata.
- **Search page results vs search-panel dropdown rows.** `pages/search.rs:25-177` and `components/search_panel.rs:60-350` differ in recent-row visuals (arrow vs clock), thumbnail sizing, direct-link behavior, and click semantics; do not merge rows.
- **Page headings.** `page_chrome::heading_block` (1.875rem semibold, eyebrow/subtitle) is used by Search/Watchlist/Library/History/Statistics; Explore/TV shows use responsive `FONT_DISPLAY` display headings (`explore/header.rs:83-118`, `tv_shows/render.rs:15-55`), Downloads/Collection have custom eyebrow blocks, and player episodes has its own heading. They share a pattern but intentionally differ in typography/responsiveness; do not normalize in this cleanup.
- **Settings overview frame vs settings rows.** `settings/section.rs:140-159` `frame_panel` uses `p_5`/`gap_3` with uppercase titles; compact rows use `p_3`. Keep separate.
- **Nav labels across surfaces.** Primary nav uses `Movies`/`My list`, palette uses `Explore`/`Watchlist`, back labels use `Movies`/`My list`/`Activity`/`Local library`. Preserve these strings and IDs; centralize only destination membership/metadata with surface-specific fields.

## Top recommendations and suggested order

1. **Do first, low risk/no visible change:** add `compact_panel`/`compact_row` in `components/controls.rs` and remove the 19 duplicate compact surface chains; then extract player menu note boxes (`menu_note_box`) and track-content/delay-row helpers. These are exact duplicates with strong line savings and little behavior risk.
2. **Next, same-file or same-feature refactors:** player menu `ValueRowSpec`/`StepRowSpec`/input block helpers, then menu chrome metadata table (`PlayerMenuChrome`); settings `row_label` and typed `SettingsSection`; rail wrappers (`rail_note_section`, `rail_skeleton_section`, `episode_rail`).
3. **Data-table cleanup after selectors are pinned by tests:** navigation `DestinationMeta` + `ProfileNavItem` table (start with `is_active` equality and profile menu), `WatchlistTab::ALL`/labels and filter enum `ALL`/`FilterToggle`, downloads `ActionPresentation` struct reuse plus `inline_status`, and card grid helper only after checking responsive gaps.
4. **Separate visual-token change:** radius system (theme px vs rem constants) needs deliberate visual verification at text scales; do not include in the mechanical dedup batch.

## Test impact summary

- Unit/GPUI construction tests: `components/controls.rs:209-226`, `components/state` helpers, `components/nav.rs:63-91`, `components/profile_menu.rs:279-318`, `components/poster_row.rs:252-261`, `pages/settings/section.rs:384-400`, `pages/settings.rs:196-327`, `pages/explore_filters/tests.rs`, `pages/player/tests.rs`.
- E2E selector coverage to preserve: `tests/vistora_e2e/shell/navigation.rs`, `shell/chrome.rs`, `shell/search.rs`, `settings/shell_settings.rs`, `settings/shortcuts.rs`, `settings/pin.rs`, `downloads/mod.rs`, `library/*`, and `player/player_tracks.rs`, `player_feel.rs`, `player_search/*`, `player_fullscreen/*`.
- For every helper extraction, keep existing `id`, `role`, `aria_label`, `test_support`, visible labels, casing, and order identical; add focused construction tests for new shared helpers and run `cargo fmt --all -- --check`, `cargo clippy -p vistora --tests -- -D warnings`, and targeted `cargo test -p vistora` + e2e/fixture tests for touched surfaces.
