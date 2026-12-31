# Stage 4: typed settings sections

## Goal and scope

- Goal: replace the `SECTION_TITLES` string array and magic-index callers with
  typed Rust definitions, with no visible or behavior change.
- Base commit: `f7d97a6` (`refactor(vistora): share settings rows and download dialogs`).
- Date: 2026-12-31.
- Scope: `crates/vistora/src/pages/settings/{accessibility,general,playback,profiles,section,shortcuts,storage}.rs`
  and this evidence file. No commit or push.
- Concurrent unrelated Stage 4 working-tree edits were present in the shared
  tree (`nav`, `profile_menu`, `page_chrome`, `states`, `watchlist`, explore
  filters, and others). Verification and screenshots ran in an isolated
  worktree at `f7d97a6` with only this task's diff
  (`/tmp/opencode/stage4-settings-sections-worktree`). The seven task files in
  the shared working tree match the worktree byte-for-byte.
- `state/settings_form_state.rs` was reviewed and left unchanged.

## SettingsTab vs SettingsSection decision

`SettingsTab` is the tab taxonomy. `SettingsSection` is the section-header
taxonomy. They are distinct and were not merged.

- `SettingsTab` has 8 tabs; `SettingsSection` has 13 rendered section headers.
- One tab holds multiple sections: General has Accessibility/Library/Discovery,
  Playback has Playback/Audio/Capture, Network & Safety has Network/Security.
- General also renders the `PLAYBACK`/`LIBRARY` overview frame cards, which are
  not `section_header` sections and stay separate.
- Existing help expansion state in `SettingsNavigationState` is keyed by the
  section title string (`expanded_help: Vec<&'static str>`) and was kept as-is
  to avoid a state-to-pages dependency or behavior change.

### Tab mapping (unchanged render order)

| Tab | Section headers rendered in that tab |
| --- | --- |
| General | Accessibility, Library, Discovery (plus PLAYBACK/LIBRARY overview panels) |
| Playback | Playback, Audio, Capture |
| Subtitles | Subtitles |
| Network & Safety | Network, Security |
| Profiles | Profiles |
| Storage | Storage |
| Shortcuts | Shortcuts |
| Diagnostics | Diagnostics |

### Old index/literal mapping

| Old access | New typed access |
| --- | --- |
| `SECTION_TITLES[0]` Profiles | `SettingsSection::Profiles` |
| `SECTION_TITLES[1]` Playback | `SettingsSection::Playback` |
| `SECTION_TITLES[2]` Subtitles | `SettingsSection::Subtitles` |
| `SECTION_TITLES[3]` Library | `SettingsSection::Library` |
| `SECTION_TITLES[4]` Discovery | `SettingsSection::Discovery` |
| `SECTION_TITLES[5]` Network | `SettingsSection::Network` |
| `SECTION_TITLES[6]` Security | `SettingsSection::Security` |
| `SECTION_TITLES[7]` Storage | `SettingsSection::Storage` |
| `SECTION_TITLES[8]` Diagnostics | `SettingsSection::Diagnostics` |
| literal `"Audio"` | `SettingsSection::Audio` |
| literal `"Capture"` | `SettingsSection::Capture` |
| literal `"Accessibility"` | `SettingsSection::Accessibility` |
| literal `"Shortcuts"` | `SettingsSection::Shortcuts` |

## Changed files and net lines

| File | Added | Removed | Net |
| --- | ---: | ---: | ---: |
| `crates/vistora/src/pages/settings/accessibility.rs` | 2 | 1 | +1 |
| `crates/vistora/src/pages/settings/general.rs` | 6 | 6 | 0 |
| `crates/vistora/src/pages/settings/playback.rs` | 5 | 5 | 0 |
| `crates/vistora/src/pages/settings/profiles.rs` | 2 | 2 | 0 |
| `crates/vistora/src/pages/settings/section.rs` | 130 | 51 | +79 |
| `crates/vistora/src/pages/settings/shortcuts.rs` | 2 | 1 | +1 |
| `crates/vistora/src/pages/settings/storage.rs` | 2 | 2 | 0 |
| **Total** | **149** | **68** | **+81** |

This evidence file is untracked and not counted.

## What changed

- Added `SettingsSection` in `pages/settings/section.rs`, covering all 13
  rendered section headers: Profiles, Playback, Subtitles, Audio, Capture,
  Accessibility, Shortcuts, Library, Discovery, Network, Security, Storage,
  Diagnostics.
- Added exhaustive `title()` and `summary()` methods with the exact previous
  titles and summaries from `SECTION_TITLES` and `help_summary` (the old
  `_ => ""` fallback is gone because every section is enum-typed).
- Added `help_toggle_id()` and `help_body_id()` returning the existing
  `settings-help-toggle-{title}` and `settings-help-body-{title}` selectors.
  `section_header` now takes `SettingsSection`, derives the title/summary/IDs
  from it, and keeps the same Details/Hide details labels, accessibility label,
  help text, and expansion behavior.
- Replaced every magic-index and literal-title `section_header` caller in
  profiles, storage, general, playback, accessibility, and shortcuts with a
  `SettingsSection` variant.
- Removed `SECTION_TITLES` and `help_summary`.
- Updated `section.rs` tests:
  - `section_order_and_titles_match_the_existing_page` pins the ordered table
    of all 13 sections and exact titles (Profiles, Playback, Subtitles, Audio,
    Capture, Accessibility, Shortcuts, Library, Discovery, Network, Security,
    Storage, Diagnostics), checks title uniqueness, and asserts the exact
    toggle/body IDs including `settings-help-toggle-Accessibility` and
    `settings-help-body-Accessibility`.
  - `every_settings_section_has_a_concise_summary` iterates all 13 enum variants.
- `row_label` from Stage 3 is already used by `section::row`, `edit_row`,
  `cycle_row`, `general::limit_row`, and `playback::subtitle_delay_row`; no
  duplicate label builder was introduced.

## Commands and results

All Rust commands ran in `/tmp/opencode/stage4-settings-sections-worktree`
against `f7d97a6` plus this diff, with the shared build target directory.
`INSTA_UPDATE=no` for tests.

| Command | Result |
| --- | --- |
| `cargo fmt --all -- --check` | exit 0; no output |
| `cargo clippy -p vistora --all-targets --features vistora-tests --locked -- -D warnings` | exit 0; no warnings (46.35s) |
| `cargo clippy -p vistora --all-targets --locked -- -D warnings` | exit 0; no warnings (default features also checked, 45.03s) |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --lib --locked pages::settings::` | exit 0; 17 passed, 0 failed, 0 ignored, 1977 filtered out |
| `INSTA_UPDATE=no cargo test -p vistora --lib --locked pages::settings::` | exit 0; 17 passed, 0 failed, 0 ignored, 1654 filtered out |
| `INSTA_UPDATE=no cargo test -p vistora --features vistora-tests --lib --locked settings` | exit 0; 115 passed, 0 failed, 0 ignored, 1880 filtered out (includes `state::settings_form_state` and settings-related app tests) |
| `INSTA_UPDATE=no xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_e2e --locked -- settings::` | exit 0; 16 passed, 0 failed, 0 ignored, 90 filtered out; 64.06s; log `/tmp/opencode/stage4-settings-e2e.log` |
| `git diff --check` | exit 0; no output |
| `python3 scripts/size-budget.py` | `size-budget: OK`; measured 872 files, 6349 functions; budgets file <= 1000 lines, function <= 100 lines, args <= 5 |
| `python3 scripts/check_architecture.py` | `architecture: OK`; checked 766 files, 0 violations |

Targeted settings test total: 17 settings section/panel lib tests passed;
115 settings-filtered lib tests passed; 16 settings e2e tests passed.

## Screenshot comparison

- Harness: `/tmp/opencode/stage4-settings-capture/capture.py` using the Stage 0
  Xvfb harness with isolated root `/tmp/opencode/stage4-settings-capture/capture-root`
  on display `:147`, screen `1440x960x24`, resized to `390x844` for narrow captures.
- Binaries:
  - before: `/tmp/opencode/stage4-settings-sections-bin/before`, built with
    `cargo build -p vistora --locked` in a clean `f7d97a6` worktree
    (`/tmp/opencode/stage4-settings-sections-base`).
  - after: `/tmp/opencode/stage4-settings-sections-bin/after`, built with
    `cargo build -p vistora --locked` in the isolated worktree.
- Screens reached through the real window via the profile menu, clicking the
  General tab, and Right/Return keyboard tab navigation across all 8 tabs. The
  pointer was parked at a neutral position before each capture.
- Captured all 8 settings tabs at `1440x960` and `390x844`: General, Playback,
  Subtitles, Network & Safety, Profiles, Storage, Shortcuts, Diagnostics.
- Result: all 16 before/after pairs are byte-identical (`compare -metric AE` =
  0 and matching SHA-256). Screenshots live in
  `/tmp/opencode/stage4-settings-capture/{before,after3}/`; no PNGs were added
  to the repository.
- Two earlier after runs showed unrelated async diagnostics text variance:
  `Artwork cache size` (`Not created yet` vs `1342 KB`) and `Moderation verdict
  cache` (`18` vs `19 entries`). The final `after3` run matched before byte-for-byte
  on all 16 pairs. The diff regions are live diagnostics values, not section
  title/summary/ID output.

## UNTESTED

- 820px tablet width, non-100% text-scale zoom, non-default themes, and the
  native-player feature build were not visually captured.
- Expanded help body visual states, confirmation dialogs, PIN panels, and
  profile edit forms were not separately screenshot-captured; existing unit and
  e2e tests cover the help toggle and settings tab behaviors.
- Full `vistora` lib/e2e suites were not rerun; only the filtered settings
  commands above ran.
- macOS and Windows were not run.
