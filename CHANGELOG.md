# Changelog

All notable changes to this project are documented here, following
[Keep a Changelog](https://keepachangelog.com/) loosely. Releases before
1.0.0 followed Cargo's 0.x semantics; entries marked breaking call out
API breaks explicitly.

## [Unreleased]

## [2.0.0] - 2027-01-01

### Changed

- Updated direct Linux `zbus` 5.19.2 -> 5.19.3 and transitive `zbus`
  6.10.0 -> 6.12.0, with matching `zbus_macros` 5.19.3 and 6.12.0 and
  supporting crates `zbus_utils` 6.2.1 -> 6.3.0, `zocket` 0.2.1 -> 0.3.0,
  and `zruntime` 0.3.0 -> 0.3.1, covering RUSTSEC-2026-0752 (zbus service
  object-tree deadlock).
- Split the workspace into `crates/playr` (CLI and core library) and
  `crates/vistora` (desktop crate and `vistora` binary); the root manifest
  is now workspace-only. Behavior, binary name, app identity, state paths,
  and environment variables are unchanged. Install commands now target the
  crate path or `--package playr`.
- VISTORA UI tests no longer send the local-enter search flow to public
  catalog providers; `local_enter_flow` points provider URLs at loopback
  `MockServer` routes and asserts both Knaben and Archive requests reached
  the mock.
- Consolidated the `vistora_ui` and `vistora_redesign_ui` headless suites into
  one feature-organized `vistora_e2e` target with 97 isolated flows. Each flow
  runs with fresh temp state, profile seeds, and mock lifecycles, restores
  process environment on normal return and panic, and reports the broken flow
  in its test path. CI and validation docs now run `vistora_e2e`.
- Updated direct Linux `zbus` 5.19.1 -> 5.19.2 and transitive `zbus`
  6.9.0 -> 6.10.0, with matching `zbus_macros` 5.19.1 -> 5.19.2 and
  6.9.0 -> 6.10.0, `zvariant` 5.15.1 -> 5.15.2, `zvariant_utils`
  4.2.0 -> 4.2.1, `zbus_utils` 6.2.0 -> 6.2.1, and `zruntime`
  0.2.5 -> 0.3.0 (via targeted `cargo update -p ... --precise ...`
  commands). This covers RUSTSEC-2026-0740 (zbus message memory and
  handshake DoS plus panic) and RUSTSEC-2026-0741 (zvariant signature
  memory use plus panic), and the RUSTSEC-2026-0724 exception is no longer
  needed, so it was removed from `deny.toml`.
- Updated direct Linux `zbus` 5.19.0 -> 5.19.1 and `zbus_macros` 5.19.0 ->
  5.19.1 (via `cargo update -p zbus@5.19.0 --precise 5.19.1`), picking up
  the 5.x backport of the malformed D-Bus header field and unknown flag fixes
  (RUSTSEC-2026-0724). RustSec metadata still lists only `>=6.9.0` as
  patched, so the narrow dated exception in `deny.toml` now names zbus
  5.19.1 until advisory-db updates. Earlier, transitive `zbus` 6.6.0 -> 6.9.0
  (via `cargo update -p zbus@6.6.0 --precise 6.9.0`) covered `notify-rust`
  through the pinned `gpui-fast-linux 0.1.22` stack, and transitive
  `field-offset` 0.3.6 -> 0.3.8 (via
  `cargo update -p field-offset --precise 0.3.8`) replaced the yanked 0.3.6
  used by `gtk 0.18.2` in the pinned GPUI/WebKit stack (same `^0.3` API; no
  source changes).
- VISTORA now has cross-platform native GPUI + libmpv playback for Linux,
  macOS, and Windows. Native-player builds load libmpv dynamically at runtime,
  select it by default when the library is available, and fall back to the
  WebView backend with a warning when it is missing; `PLAYR_VISTORA_NATIVE_PLAYER=0`
  forces the WebView backend. The floating tracks, playback-options, and
  chapters menus now render directly in GPUI for native sessions using the
  existing typed `PlayerMenuModel` and player commands, with focusable native
  button rows, Enter/Space activation, and a reduced-motion-aware entrance
  fade, without the HTML menu, `setMenu` bridge, or 100ms menu polling. Native
  subtitles report track state and lift above visible controls with the
  control inset. Native macOS and Windows release archives bundle runtime
  libraries alongside the existing WebView archives, and Linux native archives
  load system libmpv instead of linking it at process start.

### Fixed

- VISTORA's avatar menu now moves keyboard focus to its first item (Activity
  and stats) when opened from the avatar trigger, so Tab stays in the menu
  instead of traversing the whole page, and closing the menu returns focus to
  the avatar trigger.
- VISTORA now closes Wayland windows with open popups by backporting upstream
  `gpui-fast-linux 0.1.22` commit `4fa7df6f51` into `vendor/gpui-fast-linux`,
  avoiding the `RefCell already borrowed` teardown panic while closing a
  window with an open popup.
- Continue Watching and other VISTORA poster cards now show the episode code
  (for example `S01E01`) above the series title on the artwork and ahead of
  the resume time in the subline, with matching accessible labels. Series
  episodes are distinguishable at a glance instead of repeating only the
  series name; the Continue Watching featured panel also includes the
  episode code in its metadata.
- VISTORA's embedded player now lets the video fill the full player page in
  both windowed and fullscreen playback without a reserved control-bar row
  shrinking the picture or leaving black margins around it. While controls
  are visible, the native WebView surface is clipped above the control
  overlay while its document stays full-page, so controls render in the
  main window above the picture without a transparent GPUI overlay window
  that compositors blur along with the app. Hidden controls restore the
  full-page surface without resizing or shifting the video. Player controls
  keep normal in-window pointer hit-testing, root focus, and keyboard arrow
  routing after pause/play or arrow-button clicks.
- The embedded player keeps `<video>` at `object-fit: contain` within its
  actual WebView surface (removing the fixed full-viewport `wx-fs-fill`
  sizing) and crops baked letterbox/pillarbox bars without re-encoding.
  Direct local and loopback HTTP sources run the ffmpeg `cropdetect` probe
  and send normalized insets to the page, while progressive transcodes crop
  before aspect-preserving scaling, so non-16:9 sources keep their true
  aspect ratio without app-added black borders; declaring the page's
  `cropRect` state fixes the runtime `ReferenceError` that previously kept
  the generated insets from applying.
- VISTORA player keyboard shortcuts now reach GPUI when the pointer is over
  the embedded video: the local `zed-xim` patch strips the XCB
  `send_event` bit when deserializing XIM `ForwardEvent` key presses, so
  escaped synthetic keys forwarded by `gpui-webview` are dispatched instead
  of dropped. Escape exits fullscreen even with hidden controls and whether
  fullscreen was entered from GPUI, the F key, or a WebView double-click.
- VISTORA local direct MP4/M4V/MOV files whose browser-incompatible codecs
  (for example HEVC or AC-3 audio) were probed after opening now switch into
  the local remux/progressive transcode path instead of immediately offering
  the external player. Runtime decoder/media errors on remuxable direct
  sources retry through remux once before the fallback page, while truly
  unplayable containers still offer the external player.
- VISTORA player controller controls no longer request hover tooltips, which
  GPUI Fast presents as separate native popup windows; hovering the
  controller no longer opens an extra blurred/invisible window. Accessible
  names remain on icon-only controls. The now-unused `ShortcutHints` cache
  added in Stage 3d was removed with its tests and benchmark helpers.
- VISTORA's player playback-options menu now sizes itself to stay within the
  player page and places Capture actions first, so screenshot, copy-frame, and
  recording controls are visible without scrolling.
- VISTORA torrent playback now routes browser-incompatible or non-faststart
  MP4 releases through progressive remux instead of opening a black embedded
  player that never receives media, checking MP4 layout before codec probing
  so fresh torrents still route while the initial piece downloads, and a
  stalled zero-state load now surfaces a loading error instead of appearing to
  play.
- VISTORA TV title searches now fetch a wider torrent candidate window and
  filter to the requested title and episode coordinates before capping
  results, so original shows with many spin-off or movie collisions are no
  longer lost before matching.
- VISTORA TV episode playback now resolves metadata and pack plays to explicit
  episode coordinates (S01E01 instead of season-only or largest-file picks),
  keeps a pack's magnet target for episode-row/next/previous playback, retries
  tagged title searches once untagged when filtering leaves no hits, and keeps
  episode labels when replaying History episode rows.
- VISTORA local TV playback now resolves the next/previous episode, Details
  episode-row Play actions, and Play next episode from the matching files in
  the local library instead of falling back to a title-stream query that
  failed with "No playable source found". Catalogue and metadata-only series
  keep the TVMaze verified-list flow.
- VISTORA's embedded player auto-hides its transport chrome after idle in
  both windowed and fullscreen playback. Moving the pointer, clicking, or
  returning from idle brings the controls back; the video fills the visible
  player slot beneath the overlaid controls without overflowing or clipping.
- `playr --next` no longer invents `episode + 1` when TVMaze fails, does
  not know the show, or returns no episodes. It now fails with a typed
  "no verified next episode" error (exit 3), matching the GUI's
  verified-list-only rule. A verified next episode (including season
  rollover) still plays exactly as before, and a confident end-of-series
  still reports `SeriesFinished`.
- Library scans can no longer race: a slower earlier scan finishing after
  a fresher one is discarded instead of overwriting the library. Missing
  or unreadable configured library folders are now reported on the
  Library page instead of looking like an empty library.
- Remote poster enrichment now requires an exact title/kind match (and
  year, when known) instead of accepting the first poster-bearing result
  for a different title.
- Profile handling hardened: an invalid explicit profile (env var or
  settings file) now fails closed with a visible error instead of
  silently recording into the default profile; symlinked
  `profiles/<slug>` directories are rejected; state files are written
  via unique `O_EXCL` temp names with the settings file `0600` from
  creation. (Vistora; the CLI keeps its tolerant slug handling.)
- Resume positions and watched state again apply to local files whose
  history was recorded under pre-clean-title file stems (matching is
  now release-clean-title based, while never crossing different
  release years).
- Search now hides metadata-only entries with no play target from the
  header dropdown and Search page. Playable local and catalog results
  remain searchable and keep TMDB poster and rating enrichment.
- Windowed Player controls keep their natural height during chrome fade,
  with the fullscreen control grouped in the non-wrapping right-side
  cluster. Below the 1100px tablet breakpoint, the external-player button
  shows only its icon while keeping its accessible name.
- The Player controller no longer shifts layout when loading finishes:
  loading and playing states use the same fixed-width play/pause button,
  fixed-width time slot, and compact toolbar spacing, keeping wrapping,
  height, and control positions identical across both states.

### Changed

- VISTORA's embedded player now borrows Flick's player feel (behaviour only;
  no Flick files copied): controls fade in over 120 ms and out over 100 ms
  (instant under reduced motion), any player action wakes hidden controls
  immediately, and volume/mute, speed, subtitle, audio-track, loop and
  relative-seek actions update their own controls and panels with no
  transient OSD text, banner, or extra row, keeping the control bar height
  stable. Rapid ±10 s arrows/buttons accumulate
  within one second and report the signed movement, clamped at media bounds.
  The seek track keeps its knob and hover marker, while hovering or dragging
  the WebView player shows a real-frame preview card inside the page above the
  controls: a second muted `<video>` seeks and coalesces to the hovered time
  with the time/chapter label, falling back to a content-sized compact
  time/chapter pill before the first frame, on error, or for single-use
  progressive transcode streams, and hiding on leave, hidden chrome, page
  leave, reset, and source switches without growing the control bar.
  Progressive stream restarts hold the previous video frame in a canvas
  overlay until the new stream paints its first frame, so seeking no longer
  flashes a full black screen. The native DirectMedia backend keeps the
  fixed-width GPUI time/chapter preview bubble as its fallback. Playback polls
  at 200 ms while playing with visible chrome or mini-player (700 ms
  otherwise). Press-and-hold on Space/K or the
  full play/pause button for 350 ms while playing below 2x plays at 2x until
  release and restores the exact prior speed without toggling pause; the
  speed button highlights the held 2x state, quick taps
  still toggle play/pause, presses while paused or already at 2x+ toggle
  immediately, and choosing another speed during a hold keeps the chosen speed.
- Moved VISTORA into the `crates/playr-vistora` workspace member
  (breaking): the package is `playr-vistora` (library crate
  `playr_vistora`, binary `vistora`), and owns the GPUI stack
  (`gpui-kit`, `gpui-webview`, `wry`, `argon2`), assets, build helper,
  and headless UI tests. The root `playr` package has no GPUI, WebView,
  or PIN dependencies and exposes the documented `playr::backend`
  facade; the non-GUI `frontend-api` feature gates the facade APIs used
  by the member. Maintainer commands move from root `--features
  vistora`/`vistora-tests` to `-p playr-vistora` with the member's
  `vistora-tests` feature for UI tests; CLI and library builds are
  unchanged.
- Code-review hygiene (issue #93): clippy suppressions converted from
  `#[allow]` to reasoned `#[expect]` where the lint verifiably fires,
  stale suppressions removed (24 attributes), and three casts fixed in
  code instead of suppressed; long design-journal comment blocks in the
  player page, the shell view struct, and the embedded HTML bridge were
  condensed to current invariants with the durable rationale moved to
  `docs/vistora-architecture.md`. No behaviour changes.
- Vistora render paths no longer do filesystem I/O or per-frame
  recomputation (issue #82): Details resume positions are cached in
  `details_state` (a regression test proves rendering never loads or
  quarantines the history file), completed watched-key sets and the
  watchlist enrichment pool are collected only on cache misses keyed
  by history/pool revisions, collection page members are cached by
  revision key, and episode thumbnails are pre-resolved when episodes
  load instead of stat-ing artwork files during render. Displayed
  values are unchanged.
- Continued decomposing the Vistora shell (`app.rs`, issue #84) into
  domain controllers in slice-sized, behaviour-preserving steps: the
  player controller now owns its pure UI state alongside the session
  state and carries the autoplay-attempt gate and seeded-prefs apply
  as window-free transitions (later slices apply the same pattern to
  library, search/explore, settings/profile, and
  collections/ratings/watchlist orchestration). No element ids,
  labels, keybindings, IPC, or task/generation semantics changed.
- Vistora now resolves all profile-scoped state from an explicit
  boot-captured context instead of process-global environment
  variables (issue #85, finishing slice): `ProfileContext` carries
  the state root resolved once at boot, and settings/profile/report/
  diagnostics/library paths, profile operations, and the PIN-unlock
  reload all thread that root explicitly — no per-call
  `$XDG_STATE_HOME`/`$PLAYR_PROFILE` reads remain in services after
  boot (the env is read only at the boot boundary, plus the
  documented one-time `WEBKIT_DISABLE_DMABUF_RENDERER` set before
  launch). The TMDB env-key fallback and the artwork cache directory
  are likewise captured once per process instead of on every
  resolution/render. Resolved paths are byte-identical for the same
  inputs (default-profile paths especially), invalid explicit
  profiles still fail closed at boot, playback args still take UI
  settings over `PLAYR_SUB_*`/`PLAYR_YTDLP` exactly as before, and
  CLI behaviour is unchanged.
- Finished the typed service-error migration in Vistora (issue #86):
  the remaining `ServiceError::Message` strings in the ratings,
  collections, subtitle, remux, profile, settings, storage, report,
  search, and episode services now return classified variants —
  `Validation` for caller-correctable input/state rule violations,
  `NotFound` for unknown collections/members/shows, `Containment` for
  refused roots and profile-delete containment, `Io` (with context,
  kind preserved) for filesystem failures, and `External` for
  subprocess (ffmpeg), network-service (TVMaze/archive),
  crypto-library, and other unmodelled core failures — and the
  transitional `Message` variant is removed. Every error's Display
  text is byte-identical to the string it replaces, so UI messages
  are unchanged; tests that matched on the old variant now match on
  the new variant plus the same message text. Artwork
  `fetch`/`cached` and the TVMaze poster lookup keep returning
  `Option` (documented in their rustdoc): absence is the normal case
  there and no caller can act on a typed cause.
- Deduplicated the profile-scoped JSON store boilerplate across the
  Vistora services (issue #89): watchlist, collections, ratings,
  search recents, command-palette recents, and the library index now
  load/save through the shared `services::store` helpers
  (`load_json_from`, `guarded_profile_path`, `save_json_array_to`
  alongside the existing `save_json_to`), which own path
  containment, atomic writes, and corrupt-file quarantine. Each
  service keeps only its JSON shape/decode and sanitizers: public
  APIs, file names, on-disk JSON, and corruption behaviour
  (exists-but-unparseable quarantined once to `.corrupt-<unix>.bak`,
  missing/unreadable loads empty) are unchanged. Internal refactor;
  no persisted format change.
- Finished the `MediaKind` migration in Vistora (issue #90): runtime
  logic (watchlist tabs, history resume grouping, recommender
  same-kind scoring and episode gates, Home enrichment) now matches
  on the structured `MediaKind` everywhere instead of `kind_label`
  strings. `HistoryItem` and the recommender signals
  (`WatchedSignal`, `RatingSignal`) no longer carry a label string
  at all. The persisted watchlist/ratings/collections DTOs keep
  `kind_label` only as a serialization mirror at the storage
  boundary: on-disk JSON keys and spellings are unchanged, old
  files load exactly as before, and every loaded spelling
  (including legacy `episode` and unknown labels) round-trips
  byte-for-byte. No persisted format change.
- Captured the display-moderation policy once in the Vistora shell
  (issue #83 finishing slice): `VistoraView` now holds the
  `VisibilityPolicy` taken from the environment at construction and
  threads it through boot (`ProfilesState::boot_plan`) and every
  list/play gate, replacing the per-call `from_env()` re-reads and
  the two direct `crate::moderation::admin_override()` derives in
  `app.rs` (now the service's `safe_filter()`/`allow_adult()`
  derivations of the captured mode). No verdict changed: the env
  override is process-static, moderation stays fail-closed, and
  existing visibility tests keep their expectations.
- Moved the shared play-button label helpers (`play_button_label` and
  its `episode_resume_label` dependency, with their tests) from the
  Details page into `components::poster_card` (issue #91). The History
  page no longer reaches sideways into `pages::details` via
  `super::details::…`; both pages now import the label rule from
  components. Move-only: identical labels, tests, and visual output.
- Added headless shell-flow coverage for the Vistora player
  (issue #92): the UI integration test now PLAYs a direct result
  through the real `build_handlers`/`play_media` path and drives
  play/pause, seek, volume, mute, speed, fullscreen, Esc, episode
  gating and Back-to-origin through the shell, plus a unit test for
  movie-kind playback-facts recording. Test-only change; no
  behaviour, output, or persisted-format change.
- Migrated the crate from edition 2021 to edition 2024 (issue #107):
  `edition` is now `"2024"` in both `Cargo.toml` and `rustfmt.toml`
  (rustfmt's edition-2024 formatting is accepted verbatim). The MSRV
  floor is unchanged at Rust 1.100 — edition 2024 has been stable
  since 1.85, so this is not a breaking change for downstream users
  and no dependency pin changed. Edition-forced adaptations only:
  `env::set_var`/`remove_var` are now unsafe and are wrapped at the
  audited call sites (lock-serialized tests, Vistora startup, the
  single UI integration test) under a `#![deny(unsafe_code)]` library
  policy with narrow reasoned `#[expect]` exceptions, two
  `impl IntoElement` returns use precise `use<>` capture, and nested
  `if`s collapse to let-chains. No behaviour, output, JSON, argv or
  persisted-format change.
- Regrouped `crates/playr-vistora/src/services/` by domain (issue #105,
  move-only): the flat service bucket now lives under `catalog/`,
  `library/`, `metadata/`, `playback/`, `profile/`, `personalization/`
  and `system/`, and `services/mod.rs`'s DTOs, JSON persistence helper
  and test utilities moved to `dto.rs`, `store.rs` and `test_support.rs`.
  Every pre-existing `services::<name>` path still resolves through
  compatibility aliases in `services/mod.rs`; no behaviour changed.
- Deliberately narrowed the library's public API (issue #104,
  breaking): the `playr_vistora` module tree is private except the
  `#[doc(hidden)]` `playr_vistora::test_api` module under the member's
  `vistora-tests` feature; only `playr_vistora::run()` and that surface
  are public. Root `playr` keeps `backup`/`embedded` (including
  `ImportMode` and `VpnPolicy`) `pub(crate)` and exposes the
  `playr::backend` facade for frontends. Internal items moved to
  `pub(crate)`, and a small number of dead service wrappers with no
  in-crate caller were removed. No behaviour or GPUI wiring changed.
- Replaced bare `bool` mode flags in shared signatures with small
  semantic enums (issue #102), with no behaviour change: visibility
  moderation now threads `Visibility::{Enforce, Allow}` (fail-closed
  default `Enforce`), the player takes `Audio::{WithVideo, Only}` and
  `Plan::{Print, Execute}` plus `BuildOptions`/`PlayOptions`, the VPN
  gate takes `VpnPolicy::{Required, AllowNoVpn}` (fail-closed
  default), atomic writes take `FileMode::{User, OwnerOnly}`, title
  scoring takes `PreviewPolicy::{Allow, Reject}`, and backup import
  takes `ImportMode::{RefuseExisting, Overwrite}`. Player argv, VPN
  decisions, visibility verdicts, file modes, and scores are
  unchanged; existing tests keep their expectations.
- Split `src/run.rs` (4,273 lines) into a `src/run/` module tree
  (`setup`, `doctor`, `history_cmd`, `find`, `serve`, `record`,
  `moderation`, `playback`, `temp`, plus the existing `pipe`);
  `src/run.rs` is now dispatch-only and `crate::run::run` is unchanged.
  No behaviour change.
- Split `src/embedded.rs` into focused submodules under `src/embedded/`
  (`magnet.rs`, `vpn.rs`, `pick.rs`, `range.rs`, `session.rs`,
  `subtitle_pick.rs`, plus `subtitle.rs`), keeping the
  `crate::embedded::*` re-exports and behaviour unchanged.
- Split `services/library_service.rs` (4,111 lines) into a
  `services/library_service/` folder module (`directories`, `scan`,
  `recently_added`, `duplicates`, `hashing`, `series`, `search`,
  `media_ref`, `nfo`, `index`); `library_index` is re-exported from there
  and every `services::library_service::*` path is unchanged. No behaviour
  change.
- Split `tests/cli.rs` (3,119 lines, 94 end-to-end tests) into one
  integration-test binary with a harness root (`tests/cli.rs`, now
  module declarations only) and area modules under `tests/cli/`
  (`common`, `classify`, `play`, `find`, `download`, `serve`,
  `history`, `setup_doctor`, `moderation`, `library`). Test-only
  change: the same 94 tests keep their names (now under their area
  module), no snapshots moved or changed, and no behaviour change.
- Moved the player UI state machine out of `pages/player.rs` into a pure
  `player_ui_state.rs` (`PlayerUiState`, `PlayerCommand`, seek/loop/
  volume/speed/audio helpers and their tests, no GPUI import), leaving
  the page render-only, and split `player_shell_state.rs` into a
  `player_shell/` folder module (`fullscreen`, `chrome`, `snapshot`,
  `fallback`, `autoplay`, `prefs`). No element ids, keyboard bindings,
  playback IPC, or snapshot schema changed; no behaviour change.
- Split `crates/playr-vistora/src/pages/settings.rs` (1,817 lines)
  into a `crates/playr-vistora/src/pages/settings/` module tree
  (`section`, `storage`, `confirmations`, `profiles`, `pin`, `playback`,
  `general`); `crates/playr-vistora/src/pages/settings.rs` is now
  dispatch-only and every `pages::settings::*` path is unchanged. No
  behaviour change.
- Split `services/settings_service.rs` (2,192 lines) into a
  `services/settings_service/` folder module (`model`, `sanitize`,
  `paths`, `store`); every `services::settings_service::*` path is
  unchanged and no persisted JSON key or default changed. No
  behaviour change.
- Split `services/recommender.rs` (2,206 lines) into a
  `services/recommender/` folder module (`signals`, `rank`, `ids`)
  and split `recommend()` into named scoring stages
  (`candidate_pool`, `score_watched`, `score_watchlist`,
  `score_ratings`, `merge_categories`), each unit-testable without
  GPUI; ranking order and scores are unchanged (the 34 existing
  recommender tests still pass, plus 5 new stage tests). No
  behaviour change.
- Split `services/catalog_service.rs` (2,711 lines) into a
  `services/catalog_service/` folder module (`filters`, `genres`,
  `watched`, `presets`, `source`); every
  `services::catalog_service::*` path is unchanged. No behaviour
  change.
- Split `services/profile_service.rs` (1,844 lines) into a
  `services/profile_service/` folder module (`model`, `pin`,
  `store`); every public `services::profile_service::*` path is
  unchanged. No behaviour change.
- Split `services/metadata_service.rs` (2,423 lines) into a
  `services/metadata_service/` folder module (`model`, `cache`,
  `search`, `details`, `poster`); every
  `services::metadata_service::*` path is unchanged. No behaviour
  change.

### Added

- Optional manual no-VPN torrent mode. Torrents still require a VPN detected by
  the active-route gate by default; non-torrent features work without a VPN. CLI
  `--allow-no-vpn` permits direct manual torrent starts, prints an IP-exposure
  warning to stderr, and is ignored by `--next` and `--continue` with a warning;
  when a VPN is detected at start the session uses it and stops if the VPN
  drops. VISTORA adds the per-profile Settings → Network → **Allow torrents
  without VPN** toggle (off by default, persisted as
  `allow_torrents_without_vpn`), a confirmation dialog titled **Allow torrents
  without VPN?** with an IP-exposure warning and Cancel and Allow without VPN
  actions, immediate opt-out that stops active torrent downloads, seeds, shares,
  and served playback running without a VPN while keeping files, and `No VPN`
  indicators in the header, download and share cards, and player and
  mini-player chrome. Automatic starts (auto-resume, auto-seeding, next
  episode, up-next, autoplay, and CLI `--next` and `--continue`) always require
  a VPN. User-facing copy uses "VPN detected", "VPN not detected", and "without
  a VPN". Docs cover the fixed-probe and main-table gate limits, split-tunnel
  and Tailscale behavior, unverified DNS traffic, and the socket and DNS binding
  feasibility assessment. No dependency or vendor changes.
- VISTORA player now uses an icon-first floating control card instead of a
  text-heavy bar: a circular play/pause button, icon-only back, seek, captions,
  options, mute, external-player, and fullscreen controls, short speed and
  time labels, and a clickable volume slider (shortened in compact layouts).
  An always-available Audio & subtitles floating panel holds audio-track
  cycling, subtitle On/Off, offset, and size controls plus a Load subtitle file
  picker that converts SRT/VTT/ASS/SSA/SUB files to WebVTT and attaches them
  to the playing video without restarting it; the Playback options panel holds
  A-B loop markers, and the chapter list is its own scrolling panel. The panel
  is a separate 320px rounded dark surface with shadow, icon badge, title,
  dividers, and explicit selected rows, anchored above the control bar inside
  the WebView page without extra native windows, compositor blur, or video
  resizing. A typed `PlayerMenuModel` and cached `setMenu` bridge keep only
  the active menu synced; menu actions travel through a bounded polled
  `state().me` queue with host dedup so they work even when WebKitGTK IPC is a
  no-op. Local playback also
  auto-discovers same-stem sidecars and subtitle files in sibling `Subs/` and
  `Subtitles/` folders. Embedded subtitles lift above the visible control
  card and return to the video edge when chrome hides. The mini player uses
  the same icon controls.
- VISTORA Downloads shows each download as a poster card in a responsive
  grid (matching the Library poster width) with artwork or a kind placeholder,
  status badge, percent chip, bottom-edge progress bar, title, source/episode
  metadata, status line, and compact Play/Pause/Resume/Cancel/Retry/Remove
  actions. A new Downloads page, header/mobile navigation entry, and
  command-palette route persist magnet, video-link, and title-search downloads
  per profile (`vistora-downloads.json`). Each download gets a dedicated folder
  under `~/Downloads/Vistora` (override with `PLAYR_VISTORA_DOWNLOAD_DIR`), shows
  live progress, rate, and peer count, and supports play, pause/resume, retry,
  cancel with partial cleanup, and remove while keeping completed files.
  Completed videos join the Local library, play in the embedded player, and
  remain available after restart. Search links gain Download this link and
  Details gains a Download action. The engine adds
  `playr::backend::download` with background embedded-torrent downloads
  (pause/resume/cancel, VPN recheck, size-checked file selection) and yt-dlp
  link downloads with line-buffered progress and cancellation.
- VISTORA Player now shows an `SxxExx · Episodes` chip for verified series
  episodes that opens a full-window native sheet with season chips, a
  responsive two-column card grid, 16:9 episode artwork (cached/fetched with
  a code fallback), and click-to-play cards (playing/watched status, loading
  and retry states, metadata with local-library fallback). The sheet
  temporarily hides the active WebView or native video surface and restores
  it on close so cards stay above video without interrupting playback.
  Previous/next moved from bare `PREV`/`NEXT` labels to compact icon buttons
  in the full and mini players; `p`/`n` shortcuts, the Up Next countdown,
  and Escape (closing the sheet without leaving the player or fullscreen)
  are preserved.
- Supply-chain gates (issue #108; refreshed in #118 with `url` 2.5.9 in
  `Cargo.lock` for RUSTSEC-2026-0592): `deny.toml` (cargo-deny
  advisories/licenses/bans/sources policy with two dated, issue-linked
  advisory exceptions (`RUSTSEC-2026-0194` and `RUSTSEC-2026-0195`)
  expiring 2027-06-16) and a separate `.github/workflows/supply-chain.yml`
  running cargo-deny on push/PR plus a weekly scheduled advisory scan, and
  blocking cargo-machete for unused dependencies. Local commands and
  the exact-pin upgrade process are documented in `README.md`
  (Development and verification), `.github/workflows/supply-chain.yml`,
  and `docs/dependencies.md`.
- File/function size-budget ratchet: `scripts/size-budget.py` and
  `size-budget.toml` enforce the checked-in production-line and argument
  baselines (with per-entry issue numbers) in CI and locally. No new
  dependencies.
- History now records playback facts alongside the resume position:
  duration, completion state, accumulated watched time, and play count
  (additive format; older history files load unchanged, and unknown
  facts stay absent rather than guessed).
- Command palette: `Ctrl/Cmd+K` opens a keyboard-first palette over the
  current page (it never draws over live video) with page navigation,
  recent-title playback, library rescan, diagnostics, and sidebar
  toggle, plus persisted recent commands. The palette's "Search…"
  command preserves the old focus-search behaviour.
- Audio-track choice, subtitle size, and subtitle delay now persist
  per profile (previously session-only), and Settings gained an
  "Autoplay next episode" toggle for the existing setting.
- Premium Home: the hero shows real artwork/overview/genres/rating when
  an exact match exists among already-loaded titles (monogram fallback
  otherwise); Continue Watching lists only unfinished titles with
  resume-progress bars and a quick-play button; trending/popular rows
  show loading placeholders while fetching.
- Profile management (Settings → Profiles): list local profiles with
  bundled avatar colours, create profiles, rename display names, set
  avatar, delete a profile behind typed confirmation, and switch
  profiles (persisted selection + restart). The current profile is
  shown in the top bar.
- Optional profile PINs (Settings → Profiles → PIN): a profile can be
  protected with a PIN stored only as an Argon2id hash (salt and
  parameters included; never plaintext). A protected profile shows a
  lock gate at startup and loads none of its history or settings until
  the PIN is entered; wrong PINs get a generic error and an
  exponentially growing wait (in-memory only, resets on restart). The
  PIN gates the app only — profile files are not encrypted.
- Universal search 2.0 (Vistora): free text is translated by a fixed
  grammar into a structured query — kind words (`movies`, `series`),
  years and ranges (`after 2020`, `before 2010`, `2020s`, `1999-2005`),
  genres from the TMDB vocabulary (`sci-fi` included), people
  (`with`/`starring`/`directed by`), and episode IDs (`S01E02`,
  GUI parity with the CLI's episode tiers). All local matches (not
  just the best) are scored and filtered by those constraints, TMDB
  adds single-year title search plus person search (`known_for`)
  when a key is configured, and results merge with cross-source
  dedup into Local / Stream / Catalog sections. Debounced typing no
  longer pollutes search recents (only Enter/button/recent clicks
  record), and recents can be cleared from the Search page.
- Diagnostics & storage (Vistora Settings): the diagnostics snapshot
  now reports the integrated WebView's last build outcome, the
  torrent engine (compiled-in state plus live librqbit stats while
  a torrent is serving), TVMaze/tools cache sizes, the moderation
  verdict-cache count, and the watchlist path. Storage gained
  confirmed manual clears for the artwork and TVMaze caches
  (pattern-scoped — history/settings/watchlist are never clear
  targets; symlinked cache roots are refused), an age-gated
  expired-temp cleanup that also runs at startup, a configurable
  artwork-cache cap (16–8192 MiB, default 512), and GUI
  backup/restore over the existing CLI backup core (active profile
  only; API keys and PIN material stay stripped).
- Collections (Vistora): named, ordered collections of titles with
  create/rename/delete, reorderable members, and a dedicated
  collection page reached from Home, the Library, and per-title
  Add/Remove controls on Details. Deleting a collection never
  deletes media files.
- Library scanning is incremental (a per-profile index reuses parsed
  metadata for unchanged files), shows scan progress with a working
  Cancel, and refuses to play local files that vanished since the
  scan with an explanation instead of a dead launch.
- Smart filters (Vistora Explore/Library): genre, minimum rating,
  watched/unwatched, missing-metadata, missing-artwork, local-only,
  and available-only criteria composable with the existing filters,
  with named presets persisted per profile. Local episodes group
  into series/seasons on the Library page with watched marks, and a
  Duplicates view groups likely-duplicate files by title/year/size
  (optional background hashing verifies exact content matches;
  grouping only — playr never deletes media).
- Recommendations 2.0 (Vistora Home): watchlist saves, rewatch
  frequency, and explicit Like / Don't-recommend ratings (Details
  page) now feed the local recommender; rows explain themselves
  ("Because you watched X", "Because you saved X"), a Continue Your
  Series row surfaces unwatched episodes, disliked titles/genres are
  suppressed, and every candidate passes through the same display
  moderation as the rest of the UI before it can be recommended.
- Statistics page (Vistora): tracked watch time, movies/episodes
  completed, series in progress, top genres, monthly/yearly
  activity, average completion, and most-watched titles computed
  from recorded playback facts, labelled with how much history is
  actually tracked (legacy plays without facts are not guessed at).
- Player 2.0 (Vistora): autoplay-next now offers a cancelable
  Up-Next countdown card; the mini-player gained a seek bar;
  keyboard shortcuts extended (arrows volume, `,`/`.` speed,
  `n`/`p` episode navigation, digit keys seek by percentage) in
  both the app and the embedded page; local files with chapters
  get chapter ticks, a chapter list, and prev/next-chapter buttons;
  and A–B loop markers work on any embedded stream.

### Removed

- Removed the frozen egui front-end `playr-gui` entirely (issue #88,
  user decision 2026-12-16): the `playr-gui` binary, the opt-in `gui`
  cargo feature, and the pinned `eframe =0.32.0` dependency (with its
  eframe/egui/glutin/winit subtree in `Cargo.lock`) are gone, along
  with its CI `gui` job and `packaging/playr-gui.desktop` entry.
  Building with `--features gui` now fails to resolve. VISTORA (GPUI)
  is the sole GUI and is unchanged; the CLI and library behaviour are
  unaffected. Rationale: `docs/vistora-architecture.md` ("Decision
  (2026-12-16, issue #88)").


## [1.9.0] - 2026-12-13

### Added

- VISTORA playback manager: every Play entry point funnels through one
  decision (`playback_decision`) with three modes — integrated only,
  integrated with VLC fallback (default), always external (`playback_mode`
  setting, legacy `embedded_player` migrated). The integrated WebView
  player is always attempted first; the external player is only
  *offered* on genuine unsupported-media failures (container/codec/
  decoder, detected pre-flight via ffprobe or at runtime via WebView
  media errors and no-video-track detection), never silently launched
  and never for temporary network/stall errors (Retry instead).
  Local H.264/AAC MKV/TS files are copy-remuxed to MP4 for integrated
  playback; torrent title search tries the next hit before offering
  the fallback. Fallback launches preserve playback position
  (`--start-time`/`--start`), are duplicate-launch guarded, and report
  a missing player helpfully.
- VISTORA player interaction: click the video to pause/play,
  double-click for fullscreen, click-to-seek on the seek bar,
  keyboard (Space/arrows/F/M/Esc) working regardless of whether
  focus is in the WebView (page bridge + IPC + polling-counter
  fallback, deduped), Esc exits fullscreen only and never closes
  the player, chromeless fullscreen layout with an auto-hiding
  transport bar (220ms slide/fade), and Linux startup on X11
  windowing (required by the WebView; `PLAYR_VISTORA_WAYLAND=1`
  opts back to native Wayland).
- Resume playback: saved history positions are now applied when
  playing (embedded seek-on-ready and external start args, near-end
  and ≤3s positions start over); episode-aware lookup.
- Strict, non-disableable adult-content moderation (family-safe
  mode): expanded title classifier (de-obfuscation included),
  central fail-closed verdict service with cache and a configurable
  source denylist (`blocked-sources.txt`, `PLAYR_BLOCKED_SOURCES`),
  applied in every search provider and again as a playback gate for
  direct files/URLs/magnets/downloads/serves (`ModerationBlocked`),
  an optional env-configured NSFW thumbnail provider
  (`PLAYR_NSFW_ENDPOINT` et al., fail-closed when configured), a
  locked always-on Settings status, and a "Report adult content"
  action. `--allow-adult` is honored only with
  `PLAYR_MODERATION_ADMIN=1`.
- Playable-only picking: sample/trailer/extras files no longer win
  over the real feature in torrent/archive/local picking; Archive,
  1337x-page and TMDB hits resolve through the normal title path
  instead of dead-ending; local files get real movie/series labels.

### Changed

- The VISTORA safe-filter user toggle was removed: adult blocking is
  always on (see Added). The persisted `safe_filter` field is kept
  for file compatibility and ignored.
- `playr find` / title search now drop adult hits by default (see
  Added); `--allow-adult` requires the admin env var above.
- VISTORA: TMDB API key is now a Settings field (masked input, persisted
  in `vistora-settings.json`, winning over `TMDB_API_KEY` env) instead
  of env-only. The keyless iTunes artwork fallback was removed; remote
  artwork is TMDB-only, with Jellyfin-style local sidecar images
  (`poster.jpg`/`cover.jpg`/`.nfo`) taking precedence for library files.
- Minimum supported Rust version raised from 1.85 to 1.100 (the floor
  `gpui-kit` 0.13 requires for the new VISTORA front-end). Existing
  dependency pins chosen for 1.85 are unchanged.

### Added

- VISTORA: magnet and bare-title plays now serve first — with the
  embedded-player setting on, the target is resolved (magnet as-is;
  titles through the catalog engines like `run::find`) and the torrent
  engine serves the chosen file over localhost
  (behind the same fail-closed VPN gate, no player launched) and the
  UI re-classifies the served URL: browser-playable containers
  (`.mp4`/`.webm`/…) play in the embedded WebView player (session held
  until Back/navigation/quit; history recorded on close), while
  external-only containers (`.mkv`/…) fall back to VLC/mpv as before.
- VISTORA: a native GPUI desktop media-center front-end (`vistora`
  binary, opt-in `vistora` feature) over the existing backend —
  sidebar navigation, cinematic Home (history/library rows, TMDB
  trending/popular and artwork when `TMDB_API_KEY` is set), Explore
  filters, universal Search (titles, URLs, files, magnets), movie/
  series details with TVMaze episodes and watched state, persistent
  watchlist, editable playback settings, and live diagnostics.
  Playback reuses the CLI pipeline unchanged (VLC/mpv + yt-dlp +
  VPN-gated embedded torrent engine). See `docs/vistora-architecture.md`.
- `doctor --json`: structured diagnostics (player, yt-dlp,
  ffmpeg, VPN interface, history path, features) for GUI status
  displays; text output unchanged.

## [1.8.0] - 2026-12-12

### Added

- Subtitle-choice memory: an explicit subtitle choice (`--sub-lang`,
  `--sub-pick`, or the interactive TTY picker's answer, including
  "no subtitles") is remembered per title in watch history
  (`subtitle_pref`) and applied automatically on later plays of
  that title, including `--next`/`--continue`, unless overridden
  on the command line. The automatic best-match winner is never
  recorded, and plays with no explicit choice carry the remembered
  preference forward unchanged. History format stays version 1
  (additive optional field; older builds ignore it).

## [1.7.0] - 2026-12-12

### Added

- GUI front-end `playr-gui` (build with `--features gui`): a search
  window — type a query (`SxxExx` tokens work), Enter to search,
  arrows/`/`/click to select and play — with quality and
  season/episode controls, Next/Continue buttons, and a history panel
  with click-to-play. Playback stays in the `vlc` binary via `playr`:
  the GUI delegates searching to `find --list --json` and playback to
  `find --pick`, so the engines, VPN gate, and history are inherited
  unchanged. The `gui` feature is non-default/opt-in, with `eframe`
  0.32 pinned for the Rust 1.85 MSRV.
- `find --list --json`: print matches as one structured JSON object
  (query, effective season/episode, and per-match fields in ranked
  `--pick` order) instead of text lines; `--json` implies `--list`.
- `history` subcommand: list watch history, most recent first, as text
  (title, episode, resume position, played-at time) or with `--json`
  as one object; empty history prints an empty result and exits 0.
- In-VLC search extension (`packaging/vlc/playr.lua`): a Lua
  extension for VLC 3.0.x adding a native search dialog inside VLC
  (View menu) with quality/season/episode controls, results list,
  Next/Continue, and a history panel; playback stays inside VLC.
  Install with `packaging/vlc/install.sh`. The egui GUI above is
  frozen in favour of this direction.
- `playr --serve <target>` and `playr find --serve-find --pick N`:
  resolve and serve a target (magnet range server, merged temp
  file, or direct URL) printing `URL` + `PID` lines for external
  players such as the VLC extension, until interrupted.

### Fixed

- Series searches surface episode hits instead of season packs:
  Knaben now receives the `s01e02` token (from the title or
  `--season/--episode`) and ranking tiers exact-episode hits and
  episode ranges above matching-season packs, so a wrong-season
  pack no longer ranks first.

## [1.6.0] - 2026-12-12

### Fixed

- `--pipe` producer stderr now streams live: yt-dlp progress appears
  as the stream is produced instead of being replayed after playback
  ends. The outdated-extractor segment is retained separately for
  heal-and-retry detection (held back during the failed attempt,
  printed once when no heal happens). This closes the last
  buffered-stderr path; `--list-formats` remains captured-and-replayed
  by design.

### Internal

- v2-only (BEP-52) magnet spike concluded NO-GO
  (`docs/v2-spike-findings.md`): librqbit 8.1.1 — and 9.1.0, which
  would also need MSRV 1.88 — reject v2 torrents at the add stage.
  v2 magnets remain unsupported pending upstream support.

## [1.5.0] - 2026-12-12

### Added

- Subtitle picker for embedded torrent playback: when a torrent
  carries several subtitle files and stdin is a terminal, playr now
  prompts for a choice (Enter = best match, `0`/`n` = none), ranked
  by the existing `--sub-lang` tiers. `--sub-pick <N>`
  (`PLAYR_SUB_PICK`) selects non-interactively: `1` is the best
  match, `0` plays without subtitles, out-of-range is a usage
  error (exit 2). Non-TTY runs are unchanged.

## [1.4.0] - 2026-12-12

### Added

- Download progress is now streamed live: `--download` and the merged
  temp-file download for playback forward yt-dlp's stderr to the
  terminal as each progress update arrives instead of buffering it
  until yt-dlp exits (a long download no longer looks frozen).
  Outdated-extractor warning segments are still held back, so the
  heal-and-retry never flashes a stale warning before the retry.

### Internal

- Behaviour-preserving module splits (subagent round): subtitle
  selection extracted from `embedded.rs` to `embedded/subtitle.rs`,
  `--pipe` mode from `run.rs` to `run/pipe.rs`, and position capture
  (mpv IPC + VLC oldrc) from `player.rs` to `player/capture.rs`.
  No CLI, message, or behaviour changes.

## [1.3.0] - 2026-12-12

### Added

- Arch-aware managed-tool specs: pinned ffmpeg builds for macOS
  x86_64 (Martin Riedl) and Linux aarch64 (BtbN), plus yt-dlp assets
  for Linux aarch64 and Windows arm64 — all SHA-256 verified.
- VLC position capture during playback via the `oldrc` RC Unix
  socket (VLC 3; best-effort, failures degrade to no position), in
  both direct and `--pipe` modes, so `--continue` works with VLC too.
- mpv IPC position capture on Windows via named pipes.
- `--sub-lang <CODE>` (`PLAYR_SUB_LANG`): prefer subtitles tagged
  with a language during torrent playback.
- `scripts/install.sh`: checksum-verified installer from GitHub
  Releases (also attached to future releases).

## [1.2.0] - 2026-12-12

### Added

- ffmpeg provisioning on macOS: pinned Martin Riedl FFmpeg 9.1 arm64
  build (SHA-256 verified against upstream), extracted via system
  `tar`; `playr setup` now provisions ffmpeg on Linux, Windows, and
  macOS (Apple Silicon).
- Outdated-yt-dlp self-heal extended to `--download`, `--pipe`, and
  `--list-formats`: on an outdated-extractor failure playr
  force-provisions a fresh yt-dlp and retries once.
- Language-tagged subtitles (`Movie.en.srt`) now stem-match their
  video file during embedded torrent playback.
- `--torrent-file <TEXT>`: choose a specific file inside a torrent by
  path substring for magnet playback.
- TVMaze episode titles in `find --list` output and on-disk caching
  of episode lists (7-day TTL, stale-on-error fallback).
- Windows CI job (library tests + clippy on windows-latest).

## [1.1.0] - 2026-12-12

### Added

- ffmpeg provisioning: `playr setup` downloads the pinned BtbN ffmpeg
  archive (SHA-256 verified, extracted via system `tar`) into the
  managed tools dir on Linux/Windows; a managed ffmpeg is passed to
  yt-dlp via `--ffmpeg-location`. macOS keeps a manual-install message.
- Resume positions: mpv playback position is captured over IPC
  (including `--pipe` mode) and stored in watch history; `--continue`
  resumes the latest title at that position. Catalog `--pipe` plays
  now also resume and record positions.
- TVMaze episode lists are cached on disk (7-day TTL, stale-on-error
  fallback) under the state dir or `PLAYR_TVMAZE_CACHE_DIR`.

### Fixed

- Piping output (`playr … | head`) no longer panics on EPIPE: the
  binary resets SIGPIPE to its default disposition.

## [1.0.0] - 2026-12-12

The standalone release: movies and series from the local library, web
pages, and torrent indexes with one command and no containers or
sidecar torrent/clearance tools.

### Added

- `playr setup` / `playr doctor`: verify or provision a working yt-dlp
  (pinned, checksum-verified managed copy) and report capabilities
  (player, yt-dlp, ffmpeg, VPN interface, history path). Web plays
  auto-provision a missing default yt-dlp (opt out with
  `PLAYR_NO_AUTO_DOWNLOAD=1`) and retry once when yt-dlp reports itself
  outdated (merged-download path).
- Resume positions: mpv playback position is captured over its IPC
  socket (Unix) and recorded in watch history; `--continue` resumes
  the latest title at that position (`--start` for mpv,
  `--start-time` for VLC).
- TVMaze episode metadata (`src/tvmaze.rs`): `--next` rolls over
  season finales correctly and reports `Error::SeriesFinished` at the
  end of a series; lookups fall back to the same-season heuristic.
- Release workflow (`.github/workflows/release.yml`): tagged releases
  build musl Linux (x86_64/aarch64), macOS arm64, and Windows binaries
  with SHA-256 sidecars.

## [0.10.0] - 2026-12-12

### Breaking changes

- Search HTTP no longer shells out to `curl`: all built-in engines
  (Knaben, YTS, 1337x, Internet Archive) and managed-tool downloads now
  use in-process `ureq` (rustls). `--curl-bin` / `PLAYR_CURL` and
  `Error::CurlMissing` are removed. Engine endpoints can be overridden
  with `PLAYR_KNABEN_URL`, `PLAYR_YTS_URL`, `PLAYR_ARCHIVE_API`,
  `PLAYR_ARCHIVE_METADATA`, and `PLAYR_X1337_BASE`.

## [0.9.0] - 2026-12-12

### Added

- Subtitle support for embedded torrent playback: a stem-matched (else
  largest) subtitle file from the torrent is downloaded in bounded time
  and passed to the player as `--sub-file`; failures play without it.
- Watch history (`src/history.rs`) with automatic recording of catalog
  plays and a `--next` flag that continues the most recently watched
  series at its next episode. New `Error::NoWatchHistory` (exit 2).
- Managed-tools module (`src/tools.rs`): checksum-verified provisioning
  of pinned yt-dlp releases (2026.12.06, upstream SHA-256) into
  `$XDG_DATA_HOME/playr/tools`, used automatically when no `yt-dlp` is
  on PATH. ffmpeg spec/resolution recorded; extraction deferred.

## [0.8.0] - 2026-12-12

### Added

- Embedded torrent playback for magnet links (`src/embedded.rs`, behind
  the default-on `embedded-torrent` feature): an in-process `librqbit`
  session (pinned 8.1.1, the newest line building on MSRV 1.85), a 120s
  metadata timeout, episode-aware/largest-video file choice, and a
  localhost HTTP range server streaming the file to the player.
- `--vpn-iface <NAME>` (`PLAYR_VPN_IFACE`) and `--allow-no-vpn`: torrent
  traffic is fail-closed unless a VPN interface (`tun0`/`tun1`/`wg0`/
  `wg1`/`tailscale0`, or the named one) is present in `/sys/class/net`.
  VPN-down is a usage error (exit 2). Dry-run needs neither VPN nor
  network.
- Structured torrent errors: `InvalidMagnet`, `TorrentVpnDown`,
  `TorrentMetadataTimeout`, `TorrentNoPlayableFile`, `TorrentFailed`,
  `EmbeddedTorrentDisabled`.

### Breaking changes

- Magnet links no longer need (or accept) an external torrent tool:
  `--bitplay-bin` / `PLAYR_BITPLAY` and the `BitPlay*` error variants
  are removed.
- `--flaresolverr-url` / `PLAYR_FLARESOLVERR` are removed; 1337x is
  fetched directly only and skipped when Cloudflare-challenged
  (Knaben covers the same trackers).

## [0.7.0] - 2026-12-12

### Added

- Knaben meta-search engine (`api.knaben.org/v2/search`), tried first
  among the torrent engines; failures are debug-logged and skipped like
  YTS/1337x. Its hits show as `[… · Knaben · …]` in `find --list`.
- `--season <1..=99>` and `--episode <1..=999>` (episode requires
  season) flags for `find`: hits for the requested episode rank first.
  An `S01E02`-style token in the search title is detected the same way
  and stripped from the engine query.
- Release-name parser (`src/release.rs`, crate-private): season,
  episode (incl. ranges and season packs), year and quality height for
  torrent/Knaben hits; `Hit::describe` shows `SxxExx` when present and
  not already spelled out in the title.

### Internal

- Crate-private `SearchEngine` trait seams (`src/engine.rs`) over the
  torrent group and the archive fallback; behaviour unchanged.
- `error::Engine` gains a `Knaben` variant.

## [0.6.0] - 2026-12-11

### Breaking changes

- `--quality` is now a validated `media::Height` newtype (144..=4320)
  instead of a raw `u32`, in both `Cli::quality` and `FormatSpec::quality`.
  Invalid values return `Error::InvalidHeight` (exit code 2) from the
  clap value parser.
- The `Error::Usage(String)`, `Error::YtDlp(String)`, `Error::Search(String)`
  and `Error::BitPlay(String)` variants are replaced by structured,
  matchable variants with named fields (`PickOutOfRange { pick, available }`,
  `NoMagnetOnPage { engine, url }`, `CurlMissing { bin }`, `YtDlpFailed { detail }`,
  `BitPlayPlayFailed { status }`, and unit variants for the fixed-message
  cases). `error::Engine` is now public. Error messages and exit codes
  are unchanged.

### Fixed

- Dry-run (`-n`) no longer requires the player/yt-dlp to be installed.

## [0.5.0] - 2026-12-11

### Breaking changes

- The library now only *emits* `tracing` events; installing the subscriber
  moved from `playr::logging::init` (removed, with `is_verbose`) into the
  binary's `main.rs`. Embedders install their own subscriber.
- Public API shrunk to `cli`, `error`, `media`, `player`, `util`.
  `library`, `search`, `torrent` and `ytdlp` are now `pub(crate)`, as are
  their public items (`Hit`, `YtDlp`, `search_all`, `magnet_from_hash`, …)
  and the `util` helpers `describe`, `error_line`, `is_unsupported`,
  `command_exists`. `Hit::identifier` was removed.
- `Probe`, `HitSource` and `FormatSpec` are now `#[non_exhaustive]`.
- Torrent hits carry an `Engine` enum (`Yts` / `X1337`) instead of an
  `&'static str` engine name.

Binary behaviour, CLI surface, exit codes and error messages are unchanged.

### Added

- `FromStr` for `player::Player` (`Player::parse` delegates to it).
- `ytdlp::YtDlp::with_args` accepting any `IntoIterator<Item = String>`.
- `error::Error::SearchJson`, preserving the `serde_json` error as a
  `#[source]` instead of stringifying it.

### Internal

- Crate docs are the README (`#![doc = include_str!("../README.md")]`).
- `# Errors` doc sections and doctests on public functions; proptest
  properties and insta snapshots for CLI output.
- CI: rustdoc (`-D warnings`), MSRV 1.85 check, `INSTA_UPDATE=no`,
  `CARGO_BUILD_WARNINGS=deny` instead of `RUSTFLAGS=-D warnings`.
- Discarded errors are logged (`debug!`) instead of silently dropped, and
  magnet URIs no longer appear in log events.

## [0.4.0]

Initial tracked release.
