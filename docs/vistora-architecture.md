# VISTORA — architecture & Phase 1 inspection

VISTORA is the GPUI desktop front-end for `playr` ("Your movies. Your streams.
One player."). This document is the Phase 1 deliverable: what exists, what is
reused unchanged, how the GPUI app is layered on top, and what to watch.

## Current architecture (playr core crate + vistora member)

Flat capability modules in `crates/playr/src/` behind a thin `lib.rs` seam.
The `playr` crate exposes only `cli`, `error`, `media`, `player`, `util`,
`backend`, the `run`/`Error`/`Result` re-exports; every engine module
(including `backup` and `embedded`) is `pub(crate)`. The documented
`playr::backend` facade exposes core APIs to external frontends; the
non-GUI `frontend-api` feature gates the facade APIs used by the workspace
member and adds no dependencies.

`VISTORA` is the `crates/vistora` workspace member (package
`vistora`, library crate `vistora`, binary `vistora`). Its
`crates/vistora/src/lib.rs` exposes `vistora::run` plus a
`#[doc(hidden)]` `vistora::test_api` module, only under the member's
`vistora-tests` feature; all other modules are private and use crate-local
`crate::...` paths. Services call the root core through `playr::backend`. The
root core library never calls `process::exit` and never installs a `tracing`
subscriber (`crates/playr/src/main.rs` owns that; the member's binary shim delegates to
`vistora::run`, which owns VISTORA logging/TLS startup). Errors are one
`thiserror` enum with documented exit codes. Core operations block the caller:
network (ureq), process spawning (yt-dlp/player/ffmpeg), and filesystem walks
are synchronous APIs. The embedded torrent session contains a small set of
async helpers driven by its own tokio runtime and `block_on`, never by GPUI's
executor.

| Module | Reused for | Blocking? |
| --- | --- | --- |
| `media.rs` | target classification (`is_url`, `is_magnet`, `is_direct_media`, `is_existing_path`), `Height` caps | pure (path probe excepted) |
| `engine.rs` | ordered search registry: Knaben (includes 1337x trackers) → torrent group (direct YTS) → archive fallback, ranking/caps re-applied | network |
| `search.rs` / `torrent.rs` / `knaben.rs` | `Hit`/`HitSource`/`Source`, `best_source` resolution | network |
| `library.rs` | `directories()` (`--library`/`PLAYR_LIBRARY`/`~/Videos|Movies|Downloads`), filename scoring walk | filesystem |
| `history.rs` | JSON dedup history, `latest()`, resume positions, subtitle prefs | filesystem (tiny) |
| `tvmaze.rs` | show/episode metadata, season rollover for `--next`, 7-day disk cache | network (cached) |
| `embedded.rs` + `embedded/` submodules | librqbit magnet playback over a localhost range server; **VPN active-route gate `vpn_gate_status` and per-session resolver `resolve_vpn_protection`** (`VpnPolicy`/`VpnProtection`; split into magnet/VPN/pick/range/session/subtitle/subtitle-pick modules) | network+process, owns a tokio runtime |
| `player.rs` | `Player::parse/build*/play*` (VLC/mpv), mpv-IPC position capture | process (blocks until exit) |
| `ytdlp.rs` / `tools.rs` | yt-dlp probe/fetch/download; managed checksum-verified tool copies | process+network |
| `run.rs` + `run/` submodules | CLI orchestration (`run(cli)` dispatch in `run.rs`; setup/doctor/history/find/serve/record/moderation/playback/pipe/temp in `run/` submodules), the only sanctioned playback path today | everything |

The VPN gate lives in `crates/playr/src/embedded/vpn.rs`. `vpn_gate_status`
inspects active egress routes, `vpn_present` is diagnostic name matching only,
and `resolve_vpn_protection(wanted, policy)` resolves one session's
`VpnProtection` in one probe: `VpnProtection::Protected { interface }` when the
gate detects a VPN, or `VpnProtection::Unprotected` for a direct manual start
under `VpnPolicy::AllowNoVpn` when no VPN is detected. `VpnPolicy::Required` is
the default and fails closed. A failed route probe resolves as
`VpnProtection::Unprotected` only under `AllowNoVpn`; under `Required` it fails
closed with the probe failure. `VpnGateStatus::connected` requires every
evaluated active IPv4/IPv6 egress route to use the same up interface whose name
matches the pinned interface or default VPN rules. Linux parses
`/proc/net/route` and `/proc/net/ipv6_route` and applies longest-prefix-match
for fixed public probes (IPv4 `1.1.1.1` and `151.101.1.69`, IPv6
`2606:4700:4700::1111` and `2001:4860:4860::8888`) with metric tie-breaks and
fail-closed ambiguity. Missing, unreadable, or malformed route data or sysfs
fails closed, an IPv6 route via a non-VPN interface fails closed, and no IPv6
route allows IPv4-only operation. The probe checks the main route table only:
policy-routing rules outside it are unverified, a split-tunnel WireGuard tunnel
with the physical interface as default fails detection, and `tailscale0` on
Linux or the `Tailscale` adapter on Windows counts only when the active default
egress route exits through that interface. A Tailscale exit node passes; an
idle tunnel with default `eth0` fails `TorrentVpnNotRouted`. Windows combines
adapter (Name/Status/ifIndex/InterfaceMetric) and active IPv4/IPv6 route
(DestinationPrefix/ifIndex/RouteMetric) queries in one bounded PowerShell
invocation with `CREATE_NO_WINDOW` and a 10 s deadline, sums effective metrics,
and evaluates the same longest-prefix model, failing closed on query or parse
failures, truncation, unmapped ifIndex, or metric overflow. macOS and other
platforms fail closed with a `route verification not implemented` failure. DNS
lookup and resolver traffic is not checked and can leak to a physical DNS or
ISP resolver even when route probes pass.

Embedded preflight enforces the gate. Engine-backed `play_magnet`,
`serve_magnet`, and `serve_magnet_subtitled` all enter `start_embedded`
(`crates/playr/src/embedded/session/start.rs`), where `ensure_preflight`
(`start/setup.rs`) calls `resolve_vpn_protection` before creating the runtime or
adding any torrent; that preflight is the single VPN gate owner for those paths,
including root `run::serve::magnet` engine builds and VISTORA's
`start_served_magnet` via the backend facade. The no-engine CLI keeps its
explicit `ensure_vpn` before returning `EmbeddedTorrentDisabled` in
`run::serve::magnet` so `TorrentVpnDown` and `TorrentVpnNotRouted` retain
precedence over the disabled error. VISTORA relies on the embedded preflight
and classifies `TorrentVpnDown` and `TorrentVpnNotRouted` as fatal VPN-down
failures that stop fallback; malformed magnet parsing still returns a
recoverable retry before preflight. `EmbeddedSession`, torrent download handles,
and share handles expose the resolved `VpnProtection` through
`vpn_protection()`. Sessions resolved as `VpnProtection::Protected` recheck the
VPN every 2 s (`VpnWatch`, `wait_served_vpn`, and `recheck_vpn`) and stop when
the VPN is lost; they never switch to no-VPN mode automatically. Sessions
resolved as `VpnProtection::Unprotected` do not recheck or upgrade. Resolving a
session as `VpnProtection::Unprotected` emits `ALLOW_NO_VPN_WARNING` once.

Manual opt-in is the only way to start a torrent without a detected VPN.
`VpnPolicy::AllowNoVpn` maps from CLI `--allow-no-vpn` and VISTORA's
per-profile `allow_torrents_without_vpn` setting, and only for direct manual
actions (`TorrentStartIntent::Manual`). Automatic starts always use
`VpnPolicy::Required`: auto-resume on load, auto-seeding on load, after
completion, and seed-after-complete, next episode, up-next, autoplay, and CLI
`--next` and `--continue`. CLI `--next` and `--continue` ignore `--allow-no-vpn`
and print a warning that the flag does not apply. VISTORA's setting is off by
default; turning it on opens a confirmation dialog that warns other people in
the torrent can see your IP address and associate it with torrents you play,
download, seed, or share, and that if a VPN was detected and drops, Vistora
stops the torrent instead of continuing without a VPN. Turning the setting off
takes effect immediately with no confirmation, stops active torrent downloads, seeds,
shares, and served playback running without a VPN while keeping downloaded
files, and leaves sessions with a detected VPN running. VISTORA reads the
exposed `VpnProtection` to show `No VPN` in the header when the setting is on
with diagnostics reporting no VPN or while no-VPN torrent work is active, and on
download and share cards and player and mini-player chrome for active no-VPN
work. An already-running external player process cannot be cancelled by
VISTORA; later manual and automatic starts require a VPN.

Socket and DNS binding was assessed but is not implemented. The locked
`librqbit` 9.0.1 exposes `SessionOptions::bind_device_name` with no new
dependency or vendor edit to bind torrent TCP and uTP, HTTP and HTTPS tracker,
DHT, LSD, and UPnP discovery sockets. Linux uses `SO_BINDTODEVICE`; hyper-util
documents root or `CAP_NET_RAW` as a requirement, though an unprivileged run
worked on the tested host. Windows is unsupported and the UPnP SOAP HTTP client
remains unbound. DNS cannot be bound in-process with the current `librqbit` API
and existing direct dependencies because tracker and DHT hostnames use unbound
`getaddrinfo` or `tokio::net::lookup_host`. Only OS-level namespaces, firewall
rules, or a system resolver can constrain DNS, or patching `librqbit` and adding
and implementing a DNS client.

## Decision: in-process service layer (not Shape-B subprocess)

The former frozen `playr-gui` shelled out to the `playr` binary
(`find --list --json`, `history --json`, …) until it was removed (see
the 2026-12-16 decision below). VISTORA instead links the
library and calls the backend through services, because the brief requires
reusing `search/engine/library/history/tvmaze/embedded/player/ytdlp/tools/run`
directly, and the CLI contract cannot list the local library or return
structured history beyond `--json`. Trade-offs accepted and tracked below
(tokio-in-process, dual GUI/backend builds). If linking proves untenable on
a platform, the service layer is the seam to swap for the subprocess
contract — UI code must never bypass it.

## Decision (2026-12-16, issue #88): remove the frozen egui front-end

**Status:** Accepted (user decision, 2026-12-16). Removal over keeping
or deprecating.

**Context.** Two GUI front-ends were built and CI'd in parallel: the
frozen egui `playr-gui` (`src/bin/playr-gui.rs`, feature `gui`, pinned
`eframe =0.32.0`, shelling out to the `playr` CLI) and VISTORA
(then `src/vistora/**` under feature `vistora`, now the
`crates/vistora` member, GPUI via gpui-kit), the active front-end.
Keeping both split dependency, CI, packaging, and
documentation cost across two user interfaces doing the same job, and
the egui binary was explicitly frozen — no owner, no new features —
while still pulling the whole eframe/egui/glutin/winit subtree into
`Cargo.lock` and the supply-chain graph.

**Decision.** Remove the egui front-end entirely: delete
`src/bin/playr-gui.rs`, the `gui` cargo feature, the `eframe`
dependency, `packaging/playr-gui.desktop`, and the CI `gui` job.
VISTORA (GPUI) is the sole GUI. The CLI, the library, VISTORA, and the
in-VLC Lua extension are unchanged.

**Alternatives considered.**

- *Keep `playr-gui` as a supported feature* — rejected: it would need
  an owner and full maintenance (pins, CI, docs) for a frozen duplicate
  of VISTORA.
- *Advisory deprecation* — rejected: a deprecated-but-built binary
  keeps the dependency/CI/docs cost indefinitely (zombie code) with no
  migration benefit, since no code depends on it and VISTORA already
  covers the GUI role. The former implementation remains available in
  git history if ever needed.

**Consequences.**

- Breaking for anyone building `--features gui` / the `playr-gui`
  binary: both no longer exist (recorded under `Removed` in
  `CHANGELOG.md` `[Unreleased]`).
- The eframe/egui/glutin/winit subtree leaves `Cargo.lock`; the
  `librqbit` and gpui pins are untouched.
- CI loses the `gui` job; packaging and docs no longer reference the
  egui binary. No persisted state was produced exclusively by
  `playr-gui` (it shelled out to the CLI and shared its state files),
  so no data migration is needed.

## Proposed GPUI architecture (as implemented)

The VISTORA member lives in `crates/vistora`; its sources are under
`crates/vistora/src/`, and the binary is a three-line shim
(`crates/vistora/src/main.rs` → `vistora::run()`). Its only public
surface is `run` plus the feature-gated `test_api`. No global
`models/`/`views/` tree: each capability owns its model, view and service
slice. From the workspace root, check it with
`cargo check -p vistora --all-targets --locked` (also run by the
`msrv` job at the 1.100 MSRV), run clippy both with default features
(`cargo clippy -p vistora --all-targets --locked -- -D warnings`) and
with `vistora-tests`
(`cargo clippy -p vistora --features vistora-tests --all-targets --locked -- -D warnings`),
build docs with `cargo doc -p vistora --no-deps --locked` under
`RUSTDOCFLAGS="-D warnings"`, run the feature-off library tests
`cargo test -p vistora --locked --lib` and the feature-gated library
tests `cargo test -p vistora --features vistora-tests --lib --locked`
under `xvfb-run -a` on Linux, and run the three headless UI suites there
too: `vistora_e2e`, `vistora_player_fallback`, and `vistora_embedded_open`
(`--features vistora-tests`).

CI on Linux runs default, `vistora-tests`, and `native-player` clippy,
rustdoc, and library-test configurations and the UI suites under `xvfb-run`.
The `native-player` backend core builds on Linux, macOS, and Windows; GPU
presentation remains Linux Wayland-specific while macOS and Windows use the
dynamic-texture baseline. CI `vistora-macos` (macos-latest, native arm64) runs
default, `vistora-tests`, and `native-player` clippy/docs/library-test
configurations, the UI suites without Xvfb, and a release build. CI
`vistora-windows` (Windows MSVC) runs default, `vistora-tests`, and
`native-player` checks/clippy and compiles test targets without executing UI
suites: gpui-kit 0.13's headless renderer is macOS/Linux-only and no Windows
headless UI run is documented, so Windows GUI proof remains
compile/lint/release-package plus manual capture. The separate
`vistora-package` workflow (`v*` tag push or `workflow_dispatch`) builds
WebView and native release archives with SHA-256 sidecars for Linux x86_64,
macOS aarch64, and Windows x86_64; see `packaging/README.md` for artifact
layout and limitations (unsigned artifacts; macOS native app bundle is not
notarized; no distribution signing, `.dmg`, or Windows installer/MSIX).

```
crates/vistora/src/
├── lib.rs            bootstrap: application(), init, theme, keybindings, window; run/test_api
├── main.rs           binary shim -> vistora::run()
├── theme.rs          design tokens + bundled Fraunces/Manrope -> Theme::update (the only raw rgb() site)
├── navigation.rs     Page enum, actions!, key contexts
├── app.rs            VistoraView (shell fields + extracted `*_ctl` cluster states), PageHandlers and root Render
├── app_boot.rs       input/form constructors, controller-state construction and boot sequence (issue #126)
├── app_events.rs     shell events, keyboard/pointer routing, fullscreen sync, navigation and palette (issue #126)
├── app_handlers.rs   page/shell handler builders (issue #126)
├── app_helpers.rs    pure shell helpers (issue #126)
├── app_loading.rs    search, catalog/library loads, details hydration and collection actions (issue #126)
├── app_persistence.rs off-thread user-action persistence helpers (issue #112)
├── app_playback.rs   playback routing, serve/remux/embedded-session lifecycle and external handoff (issue #126)
├── app_player.rs     player commands, IPC/polling, snapshots, Up-Next and episode navigation (issue #126)
├── app_profiles.rs   profiles, PIN gate/panel, settings seeding and storage actions (issue #126)
├── app_remux.rs      local/remote remux orchestration entry, progressive control, pending/failure presentation
├── app_render.rs     page-render shell methods (issue #126)
├── app_serve_test.rs feature-gated scripted serve/stream-remux test seam (vistora-tests)
├── accessors.rs      test-accessor getters (issue #104)
├── persistence.rs    coalescing off-thread persistence queue (issue #112)
├── player_backend.rs object-safe PlayerBackend trait + typed backend/source shapes
│                     and native-player flag parser;
│                     player_backend/progressive_state.rs shares progressive
│                     stream/timeline ownership; player_backend/native/ holds the
│                     native libmpv FFI, worker, render thread, snapshot
│                     mapping, and dynamic-texture surface (all platforms);
│                     Linux adds Wayland/EGL presentation;
│                     player_backend/webview.rs implements WebViewBackend
│                     (surface/IPC/build outcome/poll decode) with
│                     webview/scripts.rs owning bridge JS formatting
├── player_snapshot.rs  bridge player snapshot parse/reconcile + gesture dedup
├── player_shell/     player shell state slices: autoplay, chrome, fallback, fullscreen, prefs, state, snapshot (issue #99)
├── state/            15 extracted cluster-state modules (`*_state.rs`, issue #127):
│                     collections_state.rs details_state.rs downloads_state.rs
│                     explore_state.rs history_state.rs home_state.rs library_state.rs
│                     navigation_state.rs palette_state.rs player_ui_state.rs
│                     profiles_state.rs search_state.rs settings_form_state.rs
│                     trending_state.rs watchlist_state.rs
│                     plus load_state.rs (shared Loading/Ready enum) and
│                     ui_copy.rs (shared user-facing copy/format helpers)
├── components/       collections.rs command_palette.rs controls.rs episode_card.rs
│                     filter_bar.rs hero.rs mobile_tabs.rs nav.rs page_chrome.rs
│                     poster_card.rs poster_row.rs profile_menu.rs search_panel.rs
│                     sidebar.rs (SelectHandler alias only) states.rs topbar.rs
├── pages/            home.rs home_sections.rs tv_shows.rs explore.rs
│                     explore_filters.rs search.rs downloads.rs
│                     details.rs collection.rs watchlist.rs history.rs
│                     library.rs statistics.rs settings.rs + settings/,
│                     player.rs + player_*.rs
│                     details_episodes.rs (episode list/rows/play helpers),
│                     details_layout.rs (responsive details geometry)
└── services/         mod.rs (domain groups + compatibility aliases, issue #105)
    ├── dto.rs             MediaRef/MediaKind/ExternalIds/kind_label_for,
    │                      ProfileContext, profile_scoped_path
    ├── entities.rs        shared subtitle/NFO HTML entity decode policy
    ├── store.rs           save_json_to (atomic JSON writes + containment)
    ├── string_recents.rs  profile-scoped string recents list/record/clear/save policy
    ├── test_support.rs    #[cfg(test)] StateHomeGuard, corrupt_backups, state-home override
    ├── catalog/           mod.rs + catalog_service/ (folder module: filters,
    │                      genres, presets, source, watched), display_title.rs
    │                      (clean release titles), episode_label.rs (episode
    │                      label/line formatting), query_translation.rs,
    │                      search_recents.rs, search_service.rs
    ├── downloads_service.rs  Engine download handles, dedicated folder
    │                      allocation, profile JSON persistence, input
    │                      classification, and media download plans
    ├── library/           mod.rs + episode_service.rs, library_service/ (folder
    │                      module: directories, duplicates, duplicate_types,
    │                      hashing, index, media_ref, nfo, recently_added, scan,
    │                      search, series)
    ├── metadata/          mod.rs + artwork_service.rs, metadata_service/
    │                      (folder module: cache, details, model, poster, search)
    ├── personalization/   mod.rs + collections_service.rs, history_service.rs,
    │                      recommender/ (folder module: ids, rank, signals),
    │                      stats_service.rs, watchlist_service.rs
    ├── playback/          mod.rs + metadata_resolution.rs (targetless metadata
    │                      and target-bearing pack Play resolution), playback_decision.rs,
    │                      playback_service/ (attempts, download_source, magnet,
    │                      requests, serve, title_hits), player_html.rs, player_subtitle.rs
    │                      (managed WebVTT temp materialization/cleanup),
    │                      range_proxy.rs +
    │                      range_proxy/ (budgeted loopback direct-remote proxy),
    │                      ratings_service.rs, remux_service.rs,
    │                      stream_format_service.rs, subtitle_service.rs +
    │                      subtitle_service/clean.rs (cue/ASS text cleanup),
    │                      title_match.rs (fallback title/magnet match helpers)
    ├── profile/           mod.rs + profile_service/ (folder module: model, pin,
    │                      store), settings_service/ (folder module: model, paths,
    │                      sanitize, store), state_lock.rs, storage_service.rs +
    │                      storage_service/backup.rs
    └── system/            mod.rs + command_palette.rs, diagnostics_service.rs,
                           error.rs (error::ServiceError / error::Result),
                           report_service.rs, visibility_service.rs
```

Rules enforced by construction:

- UI components receive DTOs (`MediaRef`, `HistoryItem`, `WatchlistItem`,
  `RatingItem`, `Collection`); backend types (`Hit`, `HistoryEntry`) never leak
  into render code. The shared primary DTO is `MediaRef` in `services/dto.rs`,
  with structured `MediaKind` + `ExternalIds` as its kind/identity signal;
  sibling persisted DTOs keep a derived `kind_label` string via
  `kind_label_for`. There is no global service instance: callers invoke
  service modules directly, and per-profile store services take an explicit
  `ProfileContext` (the boot-validated profile slug; `None` = default).
- Persistent per-profile JSON stores (watchlist, collections, ratings,
  search recents, command-palette recents, downloads, settings) resolve their files with
  `ProfileContext::path` / `profile_scoped_path` — beside the canonical
  history path for the default profile, under `profiles/<slug>/` for a
  named one — and write through `save_json_to`, which checks profile
  containment, creates the parent directory, and atomically renames a
  unique temp file over the target (`save_json_to(..., FileMode::OwnerOnly)`
  gives settings its `0600` file). History resolves its file via
  `ProfileContext::history_path`.
  Fallible service operations return
  `error::Result<T>` (`error::ServiceError`: `Io`, `Json`, `Containment`,
  `InvalidProfile`, `IncorrectPin`, `NotFound`, `Validation`, `External`); the
  pure decision/filter services (catalog, playback decision, query
  translation, recommender, statistics) do no I/O and return plain values.
- Cross-process state locking (`crates/playr/src/state_lock.rs`, exposed through
  `playr::backend::state_lock`) uses one dedicated lock file at
  `<state root>/playr/playr-state.lock` (created `0600` on Unix and never
  unlinked) with non-blocking OS file locking, so acquisition never blocks
  the UI thread. VISTORA acquires the guard at boot before any
  settings, profile, or state read and carries it in `ProfilesState` for the
  view/process lifetime whenever acquisition succeeds, including
  boot-validation errors, PIN unlock, and profile-switch restart;
  a busy or I/O lock failure returns the existing boot-error plan with no
  state reads or writes and no default/profile mutation, keeps
  `writes_blocked` active, and skips background state loads. CLI backup
  export/import and history recording hold the lock through their whole
  critical section; history recording reloads the history file under the
  lock, merges the new entry, and saves only when changed. Same-process
  acquisitions for the same state root are reentrant through a process-global
  registry, with the OS lock released only when the last guard drops;
  different OS processes still conflict.
- Backup (`crates/playr/src/backup.rs`, VISTORA Settings Storage actions): export writes
  envelope version 2 with history, watchlist, settings (without `tmdb_api_key`
  or `pin_phc`), search recents, collections, ratings, command recents, and
  allowlisted profile metadata (`display_name`, `avatar`, `created_at`; all
  other keys stripped, and empty/invalid/secret-only profile metadata exports
  as absent). Import accepts envelope versions 1 and 2; sections absent from
  version 1 backups and absent/null sections leave their target files
  untouched. Shape validation runs before any write, `RefuseExisting` refuses
  when a present section's target file exists, and profile import under
  `Overwrite` fails closed before any write when an existing target
  `profile.json` is unreadable or not a JSON
  object while preserving that target's `pin_phc` value verbatim (including
  corrupt values); a missing target receives only sanitized fields and no PIN.
  VISTORA flushes pending persistence writes before both export and import,
  surfaces flush failures without exporting stale state, and blocks new
  persistence writes while a storage operation is in flight so nothing can
  enqueue after the pre-op flush and race it. Import reloads search recents,
  command recents, watchlist, history, collections, ratings, and the current
  profile metadata/list while keeping local PIN status from the preserved
  `profile.json`. When the backup has no settings section (absent or null),
  `vistora-settings.json` and the settings UI stay untouched; when settings
  are restored, the normalized settings, inputs, Explore query field,
  catalog filters, library scan, trending rows, and Home pools reload.
- Blocking work (network, walks, subprocesses) runs via
  `cx.background_spawn` or a dedicated `std::thread` (playback), never on
  the GPUI main thread; results return as one coherent state update with a
  revision counter so stale searches are dropped. The narrow synchronous
  exceptions are path probes on the play path: `app_playback/routing.rs`
  calls `library_service::missing_local_file_reason` (one `Path::exists`)
  and `library_service::classify` (via `media::is_existing_path`), alongside
  the pure target assessment and decision logic; they run before any
  background work starts and do no network or subprocess I/O.
- External playback goes through `playback_service::play` →
  `playr::backend::run` with a constructed `Cli` on a thread, preserving
  terminal yt-dlp resolution and history recording. Embedded/title playback
  goes through `playback_service::serve_title` on a serve thread and the
  `playr::backend::embedded` facade (`serve_magnet_subtitled`), with the
  embedded preflight VPN gate, subtitles, and GUI stream limits. TMDB
  metadata refs carry no `play_target`, so cards omit quick play; explicit
  Details Play resolves metadata-only movies/series on demand by clean title
  (explicit episode defaults for series and seasons) through the title-serve
  pipeline, while unplayable metadata keeps Play disabled. Target-bearing
  series/season packs without an explicit episode resolve to an explicit
  episode (next unwatched in that season, then lowest episode) while keeping
  the pack target, and episode-row/next/previous playback keeps a pack's
  magnet target. Torrent title searches fetch a wider candidate window than
  the requested result limit, apply exact-title and season/episode filtering
  (retrying once untagged when tagged filtering leaves no hit, using the same
  wider window and the original episode coordinates), and truncate survivors
  to the requested limit; archive search keeps its own limit and fallback
  semantics. Loopback-served MP4-family streams (`.mp4`, `.m4v`, `.mov`) are
  inspected first by bounded HTTP Range requests over top-level MP4 box order;
  `mdat`-before-`moov` layouts route straight to progressive stream remux,
  while faststart layouts probe codecs and also remux browser-unsupported
  codecs. Probe/layout failure falls back to direct open. Player snapshot emptiness treats zero position/duration/buffered as
  empty even while `paused=false`, and progressive startup suppresses the
  empty-poll stall error until media arrives. Explicit title plays keep honest
  progress and distinct no-source vs VPN-down/not-routed failure messages.
- Theme literals (`rgb(0x…)`) exist only in `theme.rs`; components read
  `cx.theme()` semantic tokens and rem-based helpers. The architecture guard
  (`python3 scripts/check_architecture.py`, tested by
  `python3 scripts/test_check_architecture.py` and run in CI beside
  `scripts/size-budget.py`; both scan the workspace layout) enforces the
  boundaries through a shared token/path scanner on sanitized sources with
  exact line numbers, so grouped `use` brace trees, relative `super::` chains,
  whitespace-split `::`, and bare module prefixes cannot bypass them. Core
  modules (`crates/playr/src/**`) never reference the VISTORA crate
  (`crate::vistora`, `vistora`, or legacy `playr_vistora`), including
  whitespace-split paths. Production files under
  `crates/vistora/src/`
  outside `services/` only reference internal `crate::...` paths or the exact
  `playr::backend::normalize` path (grouped imports that expand only to that
  leaf pass; any other cross-crate `playr::...` leaf, or an alias of that
  normalize import, is forbidden there).
  Production files under `services/` never reference UI modules
  (`navigation`, `pages`, `components`, `state`, `theme`, `player_shell`,
  `player_snapshot`, `persistence`, `accessors`, `app`, or `app_*`) and never
  import/path the UI-framework crates `gpui_kit`, `gpui_webview`, or `wry`.
  Production files under `state/` follow the state layer boundary: they never
  reference `navigation`, `pages`, `components`, `theme`, `player_shell`,
  `player_snapshot`, `persistence`, `accessors`, or `app`/`app_*` by crate,
  relative, grouped, or bare module path, and only depend on state, services,
  and external crates. Production files under `components/` never reference
  `pages`. Non-service UI production files (`crates/vistora/src/`
  outside `services/`) never call `std::env`, except the boot boundary
  (`lib.rs` and `app_boot.rs`); never call `std::fs`, `std::net`, `ureq`,
  `std::process`, or `std::io`, except `std::io` in `lib.rs` startup logging;
  never call `std::thread::sleep` or `thread::sleep` (other thread APIs such
  as `std::thread::panicking` stay allowed); and never call Path probe methods
  `.exists(`, `.is_file(`, or `.metadata(`. Raw color literals exist only in
  `crates/vistora/src/theme.rs`: the guard checks the sanitized token
  stream for `rgb`/`rgba`/`hsl`/`hsla` calls whose top-level arguments start
  with a numeric literal and for `Rgba`/`Hsla` struct literals with numeric
  field values, case-insensitively, while allowing identifier expressions,
  imports, type annotations, strings, and comments. Explicit root aliases
  (`use crate as ...`, `use playr as ...`, and `use super... as ...`,
  including grouped `self as` forms) are rejected in UI production code.
  Test-only exemptions are declaration-aware: an external module file is
  exempt only when its parent module declares it with a test-only cfg
  attribute (`#[cfg(test)]`, `#[cfg(all(test, ...))]`, or for this member
  `#[cfg(feature = "vistora-tests")]`/all-and combinations), and children
  recursively inherit test-only status from a test-only parent module; inline
  `#[cfg(test)] mod` bodies are blanked by the lexer. Filenames alone
  (`tests.rs`, `tests/**`, `test_*.rs`, `*_test.rs`, `*_fixture.rs`) do not
  exempt a production file without that declaration. Test-only files are
  skipped by the UI crate-path, UI alias, env, UI I/O, thread-sleep,
  path-probe, services-to-UI, services UI-framework, state-to-UI, and
  components-to-pages rules; core-vistora and theme-literal checks still run
  on every scanned file.
- No fake data: Home rows come from real history/library/search; empty
  sources render honest empty states. TMDB trending (Phase 3+) needs an API
  key + attribution and is deliberately not stubbed with invented titles.

### Async task lifetime policy

Accepted task-lifetime rationale lives in this architecture document, not in
inline code comments, matching the stripped-code policy.

Stored handles now cover the cancellable UI work. On `VistoraView`,
`search_debounce_task` is set by `on_search_text_changed` (replacing any
previous handle) and taken/dropped by `cancel_search_debounce`; `status_task` is
replaced by `schedule_status_dismiss`, with the search revision and
`status_generation` rejecting stale callbacks. `player_poll_task` and
`player_ipc_task` on `PlayerShellState` are stored by `start_player_polling`
and `start_player_ipc_task` and cleared on teardown/replacement in
`terminate_embedded_session` and `note_surface_built` (after a fresh
`PlayerBackend::open_surface` build). The shell's `terminate_embedded_session`
calls `PlayerBackend::detach_surface`, and `cleanup_tracked_remux` calls
`PlayerBackend::cleanup_progressive`; the `WebView` entity, IPC command stream,
build outcome, and shared `ProgressiveState` are owned by the backend while
the shell owns the task handles and generation counters. `NativeBackend`
(Linux `native-player` feature) owns its dynamic-texture `NativeSurface`
entity, coalesced frame-signal task, and libmpv `SessionHandle`; `detach_surface`
stops and joins the worker, the worker joins the render thread before
terminating the mpv core, and dropping the surface removes the texture.
Direct-media opens use a foreground generation-checked completion task and
never write temp HTML. Local direct sidecar subtitles materialize to managed
`vistora-subtitle-*.vtt` temp files tracked alongside player HTML and cleaned
by the same session/teardown asset path. `spawn_progressive_monitor`
returns the monitor task; `finish_progressive_stream` and
`seek_progressive_stream` store/replace `progressive_monitor_task` (seek
explicitly clears it when shutting down the old stream), and it is cleared by
`reset_session`, `cleanup_tracked_remux`, `supersede_previous`, and
`finish_progressive_at_end`; `fail_progressive_stream` clears it through
`cleanup_tracked_remux`. The pending serve pair `serve_pending_task` +
`serve_cancel` is installed by `begin_serve`; `cancel_pending_serve` cancels
the token and drops the task on reset, supersede, not-embeddable presentation,
`open_embedded_player` (before its serve-generation bump),
`fail_embedded_html_prepare`, and `impl Drop for PlayerShellState`, while
`finish_pending_serve` clears `serve_cancel` and detaches the finished task.
`source_proxy` is replaced by a successful direct-remote open completion
or progressive stream finish and cleared by `reset_session`,
`cleanup_tracked_remux`, `supersede_previous`, `present_not_embeddable`,
failed-prep cleanup, and close paths.
Dropping a GPUI task cancels its future, and `forward_serve_outcome` closes a
late `Serving` handle after cancellation. Failed embedded HTML preparation
cancels the pending serve and bumps `serve_generation`, so a late serve
outcome is rejected. Accepted `play_external` claims the external-launch
guard, validates the play target, then runs `teardown_player_session`;
`reset_session` bumps `serve_generation`, so late serve outcomes after the
handoff are rejected.

Remaining tasks are detached. Most use stale-state or teardown guards; the
unguarded or silently discarded cases are recorded as known gaps in
`docs/maintainability/STATUS.md` (Stage 3c and Stage 0 M4/L12/L14):

- **Persistence (`app_persistence.rs`, `persistence/{writer,queue,flush}.rs`).**
  Off-thread coalesced writes (`PersistQueue::schedule`, `run_worker`,
  `flush_pending`) must run to completion for durability. Closed-view
  completion updates fail harmlessly: `spawn_persistence_worker` ignores
  `this.update` on closed views, while `switch_profile_flushing_pending` logs
  a closed-view result at debug. `writes_blocked` and
  `begin_profile_mutation` gate writes and concurrent profile operations.
  `register_quit_flush` (`on_app_quit`) spawns
  `flush_pending(FlushMode::Write)` and awaits it, so quit intentionally waits
  for background flush work.
- **Boot temp sweep (`app_boot.rs`).** `finish_boot` detaches the one-shot
  `sweep_task` around `storage_service::sweep_expired_temps()`; it only logs
  removed/refused counts and performs no UI update.
- **Profiles, storage, and PIN (`app_profiles.rs`,
  `app_profiles/storage.rs`, `app_profiles/pin_gate.rs`).** File and profile
  operations run to completion behind operation-busy state: `pin_panel_busy`
  via `begin_profile_mutation`, `begin_storage_operation`, and
  `begin_pin_panel_op`; the PIN gate uses `PinGateState::begin_submit`
  (`PinSubmitGate::Busy` while `verifying` or corrupt). Closed-view completion
  updates are ignored with debug logs (`spawn_background_task`,
  `spawn_storage_op`, `submit_pin_gate`, `switch_profile_flushing_pending`);
  stale profile action completions check `expected_slug` and the current
  rename, delete, or PIN target. Known gaps (STATUS Stage 3c/M4):
  `spawn_storage_op` has no explicit captured profile/context check on
  completion, and storage tasks are not awaited on quit (the `on_app_quit`
  hook in `persistence/writer.rs` awaits only the persistence queue flush).
- **External player wait (`app_playback/external.rs` +
  `services/playback/playback_service.rs`).** `play_external` calls
  `playback_service::play`, whose dedicated `std::thread` runs
  `playr::backend::run`. The root player path waits in `command.status()` until
  the external process exits and the shell keeps no child handle, so the
  external player is intentionally not killable. The detached UI task awaits
  `rx.recv()`, applies only inside a view update (closed views ignore it), and
  `begin_external_launch`/`finish_external_launch` prevent overlapping
  launches. The wait lasts for the external program's lifetime, not a shell
  timeout.
- **Library scan/hash pollers (`app_loading/library.rs`, 150 ms cadence).**
  Detached progress pollers stop when `is_scan_current(generation)` or
  `hash_poll_active(generation)` becomes false (generation change or terminal
  loading/running state) or when a view update fails (`unwrap_or_default()`).
  Workers receive `CancelToken`s from `begin_scan`/`begin_hashing` and the
  `duplicate_hash_playback_blocked` abort flag; `begin_scan` cancels the
  previous scan token before replacing it, and `cancel_scan`, `cancel_hashing`,
  and `stop_hashing` cancel them. Outcomes are guarded by `apply_scan_outcome`
  and `apply_duplicate_hash_outcome` generation checks, and closed-view updates
  are ignored.
- **Hero rotation (`components/hero/rotation.rs`, 8 s cadence).** The detached
  loop starts only when `HeroState::sync` sees `auto_rotate && slide_count > 1`
  (from `rotation_allowed(cx.reduce_motion(), env_reduce_motion)` in
  `components/hero/render.rs`) and runs for the entity lifetime.
  `advance_on_tick` sets `timer_started = false` and stops when `auto_rotate` is
  disabled; `this.update(...).unwrap_or(false)` stops the loop when the view is
  gone or the update fails.
- **Downloads (`app_downloads.rs`, `app_downloads/{actions,poll,share}.rs`).**
  Detached tasks: `load_downloads` and `start_title_resolution` plus
  `spawn_delete_download_folder` (`app_downloads.rs`), `cancel_download` and
  `confirm_remove_keep` (`actions.rs`), and `submit_share` (`share.rs`).
  `load_downloads` applies only when `profile_ctx` still matches the captured
  context; `start_title_resolution` uses per-entry `pending_titles`
  `ServeCancel` tokens and checks cancellation plus `Resolving` status;
  `submit_share` gates overlap with `share_busy`. Known gaps (STATUS Stage
  3c/M4/H6/L14): `finish_submit_share` and `finish_cancel_download` have no
  stale profile or generation guard; `pending_titles` tokens are dropped
  without `cancel()` on view drop and on remove keep/delete; closed-view
  completions are silently dropped (`let _ = this.update`, or debug-logged
  for background cleanup); folder cleanup failures are only debug-logged
  and cancel still removes the entry; background stop/cleanup tasks are not
  awaited; `poll.rs::ensure_download_poll` stores `poll_task` but never
  clears the field after the loop exits; and a successful share handle
  returned after view closure is dropped with the failed update closure,
  whose backend `Drop` joins the share worker.
- **Player capture, pickers, and speed hold (`app_player/capture.rs`,
  `app_player/commands.rs`, `app_player/commands/audio_effects.rs`,
  `app_player/speed_hold.rs`).** `begin_capture_action` detaches an outcome
  receiver gated by `embedded_session_generation`
  (`embedded_session_is_current`) and silently ignores a closed view.
  `pick_player_subtitle_file` and `pick_player_audio_file` detach
  `prompt_for_paths` awaits but capture no `embedded_session_generation` or
  serve generation, so a late choice can load into a newer or closed
  session; prompt errors and closed-view updates are silently dropped
  (known gap, STATUS Stage 3c/M4). `press_player_speed_hold` detaches the
  hold-delay timer; `SpeedHold` generations reject stale engages and reset
  clears the hold, while closed-view update errors are silently ignored.
- **Feeds, details, episodes, and search (`app_loading/feeds.rs`,
  `app_loading/details.rs`, `app_player/episodes.rs`,
  `app_loading/search.rs`).** `load_trending`, `start_explore_fetch`,
  `load_diagnostics`, and `load_history` detach bounded network/background
  work. `start_explore_fetch` checks the explore generation via
  `apply_fetch_outcome`; details use selection/title checks
  (`apply_enrichment`, `apply_local_copy`, `apply_episodes_result`); episodes
  use generation/title/completion checks (`serve_generation_is_current`,
  `apply_episode_nav_flags`, `nav_completion_media`,
  `autoplay_generation_consumed`). Search uses the stored
  `search_debounce_task` with `search_debounce_should_fire` plus the
  `ShellSearchState` revision and cancel token; the detached
  `spawn_title_search` task checks cancellation between local, catalog, and
  enrichment stages, so cancellation prevents later phases but cannot
  interrupt one in-flight blocking call. Known gap (STATUS Stage 3c/M4):
  `load_trending`, `load_diagnostics`, and `load_history` have no
  profile/generation guard, so an older in-flight load can overwrite a newer
  result; closed-view completions are silently discarded (`let _ =` /
  `.ok()` / `unwrap_or_default`).
- **Embedded open, direct probe, remote prepare, and remux
  (`app_playback/embedded.rs`, `app_playback/embedded_html.rs`,
  `app_playback/embedded_remote.rs`, `app_remux.rs`,
  `app_remux/stream.rs`).** `spawn_open_embedded_player_url` (HTML write
  task) and `spawn_direct_media_open` check `serve_generation` in their
  completion handlers; the HTML task cleans its temp file on a closed view,
  while the direct task logs a closed-view debug message.
  `start_local_direct_probe` and `start_direct_crop_probe` check
  `serve_generation_is_current` before applying; `prepare_remote_embedded_open`
  checks it in `finish_remote_embedded_open` and drops stale proxy/served
  handles. `spawn_player_html_cleanup` and `spawn_player_subtitle_cleanup`
  are detached background cleanup tasks with no UI update. Local and stream
  remux preparation (`start_local_remux`, `start_stream_remux_job`) observe
  `remux_cancel` and `serve_generation_is_current` via
  `take_current_prepared_remux`; closed-view cleanup is debug-logged, and
  `PreparedRemuxGuard` / `cleanup_prepared_remux` clean stale output. Known
  gap (STATUS Stage 3c/M4/L12): cleanup runs synchronously on the UI thread
  when the guard drops or stale results are taken
  (`cleanup_remux_output`, `cleanup_player_subtitle_file`), and
  `load_subtitle_path` / `local_playback_subtitles` subtitle materialization
  plus `finish_stream_remux` subtitle copy run synchronously in UI handlers;
  the `embedded_html` cleanup tasks themselves are detached background work.
- **Test seam (`app_remux/test_seam.rs`).** `spawn_view_update` detaches a
  test-only completion task compiled only with the `vistora-tests` feature
  and logs closed views at debug; it is not part of the production binary.
- **Range-proxy workers (`services/playback/range_proxy.rs`,
  `range_proxy/server.rs`).** `RangeProxySession::start` spawns the named
  `vistora-media-proxy` accept thread, and each accepted loopback connection
  gets a detached `vistora-media-proxy-conn` worker bounded by the 16-slot
  shared limiter. The session is owned by `PlayerShellState::source_proxy` or
  `PreparedProgressive.source_proxy`, not stored as a GPUI task. Its `Drop`
  sets shutdown, wakes the accept loop, shuts down tracked active sockets,
  clears upstreams, then hands the accept-thread join to a background reaper
  instead of joining on the dropping thread; detached connection workers
  observe shutdown through those sockets. If the reaper thread cannot start,
  Drop logs and detaches the join rather than joining on the UI thread.
  Test-only `live_session_count()` decrements after the reaper join and
  asserts cleanup.
- **Progressive stream server
  (`services/playback/remux_service/progressive.rs`).** Each progressive
  stream owns a detached named `vistora-progressive-stream` OS thread
  running the loopback server and remux media child. Shell handles are still
  tracked by `progressive_monitor_task` and the cleanup paths above;
  `ProgressiveSession::drop` signals its `shutdown` flag and `RemuxCancel`
  and hands the stream-thread join to a background reaper, which logs a
  worker panic; test-only `shutdown_and_join` still joins synchronously.
  `PlayerShellState::cleanup_tracked_remux`, reset, seek, and stale-remux
  cleanup paths therefore retire progressive sessions without blocking the
  UI thread.

The detached-task gaps above are unfixed and approval-gated; file:line
evidence, proposed fixes, and tests are in
`docs/maintainability/STATUS.md` (Stage 3c) and
`docs/maintainability/evidence/stage3c/verification.md`.

### Redesign implementation (issue #79, T9)

> Historical: the split shell/sidebar described in this section was later
> replaced by the Bold redesign (B7) and then the current Vistora UI redesign
> below, which owns the shell and Home screens.

The approved Figma redesign (T8 gate) is implemented in the shell and
pages as follows. Element ids and handler paths are unchanged throughout;
this was a presentation pass over the existing state machines.

- **Split shell (T9a).** Root render is TitleBar full-width on top, then
  a row: sidebar beside a right column holding the topbar, the command
  palette panel (a layout row, never an overlay over a WebView rect),
  the status strip, and the scrolling page. In OS fullscreen the
  sidebar/topbar are omitted and the column spans the full width, so the
  palette still mounts as a row. Status messages carry a kind
  (`Info` = primary text, `Error` = danger text) set at the error sites;
  info call sites keep the default. `grid_columns` budgets the content
  width (viewport − sidebar lane − page padding) at a 204px pitch, so
  1280px expanded yields 4 columns and the collapsed rail 5.
- **Home & browse states (T9b/T9c).** `empty_state` gained the approved
  panel chrome (secondary/border/radius-lg) via `empty_state_with_icon`
  at the drawn icon sites; the Home hero shows a progress bar under the
  resume chip, poster cards reserve an empty progress slot so spines
  never move, and Continue items are enriched from the hero pool. Card
  bookmark toggles are icon-only with the watch label as tooltip and
  accessibility name; search recents are a wrapped chip row; preset
  delete is named for its preset (`Delete preset {name}`).
- **Danger & details (T9d).** `theme.rs` pins the danger tokens
  (text family at the crate Dark defaults; solid button family red-400
  with background-colour text, AA in every state). Only irreversible
  commit buttons are `.danger()`: collection delete confirm and profile
  delete permanently (via the settings `ActionButtonKind` enum).
- **Player (T9e/T9f).** The transport button row wraps (`flex_wrap`)
  instead of overflowing. The bar keeps its natural height while chrome
  is visible or fading. Chrome fades opacity only, and no fixed-height
  wrapper collapses or clips the bar. The right-side controls form one
  non-wrapping cluster, and `player-open-external` hides its visible
  label below the 1100px tablet breakpoint while keeping its accessible
  name. Player controls carry accessible names instead of GPUI hover
  tooltips so hovering the controller never opens a separate native
  popup window. The seek track's unfilled remainder uses the border
  token (muted equalled the bar background, so it was invisible); fill
  and chapter ticks are unchanged. The player's single Back button lives
  in the layout-row transport bar (never over the WebView), so it stays
  legible and reachable without a floating video scrim.
- **Accepted deltas (no code change).** NavItem rows keep the crate
  28px menu-item geometry (no size variant exists in gpui-component
  0.13.0; the design drew 32px); the topbar keeps its `py_3` paddings
  (≈68px vs the drawn 64px); sidebar section headings keep the crate's
  0.7-opacity label treatment; the TitleBar is the crate component
  as-is, gradient included (the solid fill in the drawings was an
  approximation). Below-fold content (Search Catalog row, Statistics
  activity, Settings tail) remains scrollable in `page-scroll` rather
  than squeezed into the 900px design frame.

### Bold redesign implementation (issue #80, B7)

> Historical for the shell and Home: the solid title bar, desktop sidebar,
> collapsed rail and Ctrl/Cmd+B toggle described below were removed by the
> current Vistora UI redesign section that follows. The B7 styling still
> applies to the not-yet-ported pages.

The nine `figma/bold/` frames (B1–B6, owner-verdicted) replaced the
T9 split shell. `app.rs` restacks the root: the crate `TitleBar`
itself is the 70px global header (`window_controls(false)`, app-drawn
caption buttons), the flat 148px all-caps sidebar sits below it with
a designed 48px collapsed rail, and palette/status are full-width
layout rows. Visible labels are caps at construction (`label()` in
`navigation.rs` is caps/short; `canonical_label()` keeps sentence
case for tooltips, accessible names, and the palette) — buttons
only; headings, tabs, placeholders, tooltips and label fns keep
their case. `format_position` zero-pads minutes (`09:06`).

- **Home/browse (B7c/B7d).** Flush hero (cream PLAY scoped to
  hero/featured actions via `poster_card::cream_button`, scrims from
  `theme.rs` tokens), 246px landscape cards with on-artwork
  progress/badge overlays, typographic no-artwork tile fallback,
  session metrics strip bound to `stats_service`, SEE ALL → Continue
  Watching, duplicate-`InputState` search fields, watchlist tabs
  over persisted `added_at`, history grouped by day with resume
  enrichment, Statistics frame layout over the same counts.
- **Details/Collection (B7e).** Flush hero, cream Play/Play-next,
  80×45 episode tiles (initial fallback), collection header stack.
  Both heroes use `min_h` (not fixed `h`): the Details hero uses
  `justify_between` with the Back control top-left and the info block
  anchored bottom-left, so it grows past the design height when the
  info stack needs it; absolute layers fill the grown box.
- **Details/Collection Back navigation.** Details shows an on-scrim
  ghost `BACK` control (left arrow + caps label, origin-aware
  accessible name such as `Back to Home`/`Back to Movies`/`Back to
  Continue Watching`, focused when the route opens, Enter/Space
  activates) in the hero top-left at desktop/tablet/phone widths; the
  empty-state branch keeps the Back control too. Collection's Back row
  is origin-aware (`BACK TO HOME`/`BACK TO LOCAL LIBRARY`, matching
  accessible name). `state/navigation_state.rs` holds a bounded LIFO
  origin stack: opening Details or Collection captures the origin page,
  the current `ScrollHandle` offset, and a restorable snapshot for
  nested Details (selection/resume/episodes/local copy) or Collection
  (selected collection id), then starts the new surface at scroll 0.
  Back restores the exact page, controller state (filters, watchlist
  tab, search results/query), and vertical scroll offset, focusing the
  shell root; collection cards and member Details
  compose naturally through the same stack. Top-level navigation clears
  the stack and resets scroll; the Player's existing
  `player_return_page` behavior and mini-player mount invariant are
  unchanged.
- **Details content quality.** Catalog/torrent hits clean release names for
  display (`services/catalog/display_title.rs`) while preserving the raw
  play target and compact season/episode/quality/seeds facts; clicking a
  search result opens Details without playing, and explicit Play keeps
  clean-title progress copy. TMDB details resolve by clean title with the
  existing exact title/kind/year match (series/season/episode → TV), and
  TVMaze episode/local-copy lookups use the clean title.
  `pages/details_layout.rs` + `details_episodes.rs` provide responsive padding,
  scalable Fraunces titles, compact phone episode tiles, shared controls,
  wrapping actions, and honest no-details/no-episode-metadata states while
  preserving Back/return-to-origin and all action handlers/ids.
- **Player (B7f).** Transport bar rendered in the main GPUI window above the
  native WebView by clipping the WebView's composition surface above the
  overlay bounds while keeping its document viewport full-page (GPUI Fast
  overlay layers would create a transparent ARGB window that compositors
  blur behind, blurring the whole app); controls and the up-next card sit
  above the picture in both windowed and fullscreen playback instead of
  reserving a layout row, and the embedded `<video>` fills its actual
  WebView surface at `100% × 100%` with `object-fit: contain` plus the page
  crop of detected baked bars, so playback never overflows and preserves
  the source aspect with no app-added black padding. Restyled to the solid
  `PLAYER_BAR_SCRIM` band; CC shows an amber on-state
  (`.selected()` + `.toggled()` + primary instance text) with a
  dynamic "Subtitles on/off" accessible name.
- **Settings (B7f).** Frame heading + PLAYBACK/LIBRARY summary
  panels lead; Profiles, then every retained code section in
  panels, Save after Network. Frame pills map onto code: quality
  = the existing cycle row (`AUTO` iff best-available), Subtitles
  = derived from the subtitle-language field (`OFF` when blank),
  MANAGE/CONFIGURE scroll-and-focus the retained edit rows
  (`ScrollHandle` + `ScrollAnchor`), REVIEW navigates to History.
  Omitted with rationale: Resume (unconditional — no persisted
  toggle), Theme/Accent (no such settings exist).
- **Accepted deltas.** Crate 28px menu rows and topbar-in-header
  geometry stand as drawn-off; window controls are app-drawn
  caption buttons (A′); wide transport bars clip only during the
  mid-fade collapse at narrow widths; hero scrims are two-stop
  (the frames' mid-stops have no GPUI equivalent).

### Vistora UI redesign (current shell + Home + Movies, 2026-12-17)

The approved redesign (`DESIGN.md`, visual reference
`reference/vistora-redesign.html` — sample data only, never ported as HTML or
shipped) replaced the B7 shell and Home styling. `reference/shots/` holds the
prototype screenshots at 1440/820/390 wide and the native-app screenshots
(1440×900 desktop, 820×1035 tablet, 390×844 phone). All
changes are presentation/state reachability only; backend, data structures,
auth, scanning, streaming, transcoding, playback integration and dependencies
are untouched.

- **Theme & fonts.** `theme.rs` remains the only raw `rgb(0x…)` site and owns
  the redesign tokens: background `#080706`, surfaces `#13110f`/`#1d1a16`,
  hairline `rgba(255,255,255,.08)`, text `#f5efe6`, muted `#a0968a`, amber
  accent `#f2a93b` (dark ink `#1a1005`), cream primary button `#f5efe6`
  (ink `#14100a`), 12px card/18px panel/pill radii, translucent pill and
  hover alphas, and rem breakpoints/padding. Tokens are mapped onto the
  gpui-kit `Theme` semantic fields (`background`, `popover`, `primary`,
  `button_primary*`, `ring`, `border`, `font_family`, `radius*`).
  `crates/vistora/assets/fonts/Fraunces.ttf` and `Manrope.ttf` are bundled via
  `include_bytes!` and registered at startup; `FONT_DISPLAY` (Fraunces) is
  used for headings/titles and `FONT_UI` (Manrope) for UI text. If font
  registration fails, a warning is logged and GPUI falls back to system fonts.
- **Shell.** The desktop sidebar is removed (`components/sidebar.rs` keeps
  only the `SelectHandler` alias; `collapsed` state, the sidebar toggle action
  and `PaletteAction::ToggleSidebar` are gone). The 68px full-width `TitleBar`
  (`window_controls(false)`) hosts the redesigned header: amber tick + serif
  VISTORA wordmark button (Home), primary nav links Home / Movies / TV shows /
  My list mapped to routes `Home` / `Explore` / `TvShows` /
  `Watchlist` (active underline + toggled accessibility state; `Page::TvShows`
  is also in the command palette Go-to list), an inline
  retained `InputState` search field with one stable width in rest and
  focused states (320px desktop/wide, 230px tablet; `/` focuses it off inputs
  on non-Player pages and the `/` hint keeps its reserved slot while fading
  out on focus), avatar button opening the profile menu, and app-drawn
  caption buttons off macOS through desktop and tablet widths. Search focus
  does not resize the layout (focused styling is the amber border/background
  only). On phones the header keeps logo, a flexible inline search field and
  avatar mounted, so focusing/blurring never swaps the header or jumps the
  field bounds. Every interactive header control (search field, wordmark,
  nav links, avatar, caption buttons) occludes and consumes Left MouseDown so
  single/double-clicks perform only that control's action; the uncovered
  empty header background keeps TitleBar drag and double-click window zoom.
  - **Inline search dropdown** (`components/search_panel.rs`) is an
    absolutely-positioned overlay anchored directly beneath the header
    search field (matching its stable desktop/tablet width or full phone
    content width and right inset; never pushes page content or overlaps a
    WebView). Empty query shows recent
    searches with clear action and a paste-link tip; non-empty shows instant
    local-library matches (**In your library**) while the full search runs,
    then loading/error/no-match copy, up to six result rows (poster thumb or
    icon fallback, title, type pill, year/genre meta), and a primary **Play
    this link** action for URL/file/magnet queries. Search publishes only
    playable results with `play_target` present. TMDB metadata-only hits
    (`play_target: None`) are not appended to the dropdown or the Search
    page. TMDB posters and ratings still enrich playable core results.
    Targetless metadata cards on Home, Explore and Details are unchanged.
    Enter on a title query navigates to `Page::Search` and shows all
    playable matches in the result grid. Ready results for that query stay
    without refetching. Otherwise, the query is submitted there. Direct
    URL/file/magnet queries still play the first result from non-Search
    pages. On the Search page itself, Enter
    submits to the page's result list. Row clicks dismiss the dropdown and
    open or play the clicked row, returning focus to the shell root; Escape
    blurs/closes and `/` focuses. The focused field uses an amber border. The
    header search stays inline on every page; only Enter on a title query
    moves to the Search page.
  - **Avatar menu** (`components/profile_menu.rs`) is an absolutely-positioned
    overlay anchored under the avatar trigger with Activity and stats
    (`Statistics`), Continue watching, History, Local library (`Library`),
    Notifications (honest empty panel "No notifications yet", also anchored
    under the avatar), My settings (`Settings`) and Switch profile
    (`Settings` profiles section). Opening the menu moves focus to its first
    item (Activity and stats), and Tab stays within the open menu. Header
    panels are mutually exclusive with each other and with search focus;
    Escape closes the topmost panel and returns focus to the avatar trigger.
    Opening any header panel/search dropdown/status toast never changes page
    layout bounds.
  - **Status toast** is an absolutely-positioned bottom-center overlay; each
    status arms a one-shot GPUI timer ([`app_helpers::STATUS_TOAST_DURATION`],
    3s) that auto-clears it and notifies, and setting a new status replaces
    the timer so its 3s window restarts.
  - **Phone layout** (< 760px): desktop nav and caption buttons are hidden;
    the bottom tab bar (`components/mobile_tabs.rs`) shows Home / Movies / TV
    shows / My list with icons and an amber, bold, toggled active state; the
    search field collapses to an icon and expands to a full-width header field
    when focused, with the overlay dropdown directly under it. The command
    palette row, mini-player strip, fullscreen chrome hiding and PIN gate
    suppression are unchanged.
  - **Command palette layout** (`components/command_palette.rs`): the palette
    stays a shell layout row below the header and above the page. Its height
    is capped to one third of the viewport by
    `theme::layout_row_panel_max_height_rems`, with a fixed input and an
    internally scrolling command list tracked by
    `PaletteShellState::palette_scroll`. Opening, filtering, and arrow-key
    selection keep the selected row in view, so the full unfiltered palette
    leaves the player video visible on narrow tiled windows.
- **Shared components.** `components/controls.rs`: cream primary pill,
  translucent secondary pill, selectable chip, static pill, panel, raised
  popover panel, neutral skeleton slab, status toast. `components/hero.rs`:
  cinematic hero (416px desktop / 400px tablet / 360px phone minimum height;
  Fraunces title 72/56/40px) from up to five real history slides (newest
  unfinished first, deduped by title, enriched from the display-filtered
  library/catalog pool; cached backdrop/poster or theme gradient fallback,
  left/bottom scrims, honest eyebrow, meta row built only from real
  rating/year/runtime/genres/episode fields, overview clamped to three lines
  inside the padded content width, resume progress block with `Resume
  at`/`% watched`, cream `Resume`/`Play` + secondary `More info` buttons, dot
  buttons). Rotation runs on a window-keyed timer
  every 8s, pauses on hover, swaps slides instantly (GPUI fallback for the
  prototype cross-fade) and is disabled when `cx.reduce_motion()` or
  `VISTORA_REDUCE_MOTION` is set truthy. `components/poster_card.rs`: 2:3
  poster with cached art or theme gradient fallback, Fraunces overlay title,
  rating or quality pill (only when known), `New` badge, bottom-edge progress
  when known, hover accent border + brighten + centered decorative play
  overlay, always-visible accessible watchlist bookmark and optional quick
  play button, compact episode code above the overlay title when known,
  caption title + honest subline (episode and resume → year/genre →
  unavailable), and an accessible card/play label that includes the episode
  code. The card itself is a focusable Button-role surface with
  focus ring and Enter/Space activation. `components/episode_card.rs`: 16:9
  landscape card with progress, watchlist/quick-play controls, season/episode
  subline and the same keyboard-open behavior. `components/poster_row.rs`:
  Fraunces rail heading, optional `See all` ghost action, axis-locked
  native horizontal track (`.overflow_x_scroll()` + `.min_w_0()`, no wheel
  mask; vertical wheel over a rail bubbles to the page and horizontal input
  scrolls only the rail), and ranked variant with oversized display numerals.
  `app_render.rs` page scrolling is vertical-only (`overflow_y_scroll`) inside
  a `min_w_0` shell row so pages never scroll horizontally or jump.
  `components/states.rs` supplies named loading skeletons, empty states
  (optionally with icon/action) and recoverable error panels.
- **Home** (`pages/home.rs`, `pages/home_sections.rs`,
  `state/home_state.rs`). Sections in order: rotating hero; Continue watching
  (or honest "Nothing played yet" / "Nothing to continue" empty states);
  Recently added movies (New badges, `See all` → Movies/`Explore`, skeleton
  while scanning, empty state with Local Library action); Trending now (real
  TMDB movies/TV interleaved, deduped and ranked; skeleton while loading,
  honest empty/TMDB-key note with attribution); Popular TV shows (`See all` →
  `TvShows`, same loading/empty/key note); Recently added episodes (16:9
  cards, `See all` → `TvShows`, skeleton while scanning, omitted when no
  episode metadata exists); Continue watching `See all` → `ContinueWatching`;
  Recommended for you (recommender over enriched history/watchlist/ratings
  signals, flattened/deduped, omitted when no evidence); Collections row when
  collections exist. Every section derives from existing services/DTOs only
  (memoized by `HomeKey` revisions) and every action routes to an existing
  handler; no mock rows, metrics or fabricated progress were added.
- **TV shows** (`pages/tv_shows.rs`). BROWSE heading with honest local
  series/episode counts; local library section groups episode files with
  `library_service::group_local_library` into series sections with real
  watched marks and excludes plain movies/local videos (lone episode-ish refs
  appear as Local episodes); loading skeleton, scan-gap line, and empty state
  with a Local Library (`Page::Library`) action. Real TMDB `trending_tv` and
  `popular_tv` rails appear when loaded, with loading skeletons and honest
  empty / missing-TMDB-key notes otherwise; a Recently added episodes 16:9
  rail uses local episode metadata when present. Cards open details / toggle
  watchlist / quick-play through the existing handlers; no network or sample
  data is fabricated on the UI thread.
- **Downloads** (`pages/downloads.rs`). Magnet, video-link, and title-search
  downloads render as a responsive grid of poster cards at the Library poster
  width (`11.875rem`, 2:3 artwork) using `grid_columns(...)` from the shell:
  cached poster or a theme-gradient kind placeholder, status badge, active
  percent chip, bottom-edge progress bar, clamped title and metadata, status
  line, and compact Play/Pause/Resume/Retry/Cancel/Remove actions with
  accessible names. All existing `downloads-*` and per-entry `download-*` IDs
  remain stable; empty folders show an honest empty state.
- **Responsive.** Breakpoints at 760px (phone) and 1100px (tablet); page
  padding 16/32/56px via rem tokens; hero title 40/56/72px and min heights
  360/400/416px (phone/tablet/desktop); poster cards 140px
  compact / 190px standard (ranked 116/150px); episode cards 216/270px;
  desktop keeps header nav + caption controls, tablet tightens padding while
  keeping nav + caption controls, phone switches to bottom tabs, icon search
  expanding full width, and horizontally scrolling rails.
- **Movies** (`pages/explore.rs`, `pages/explore_filters.rs`). Fraunces
  "Movies" heading with an honest subtitle (local library total/visible count,
  or remote loaded count / key / loading / error state). Primary toolbar:
  source chips (Library / Trending / Popular), search-within field, Filters
  toggle, genre chips from the active source's real genres (filtered by the
  active kind), and a truthful sort cycle (`Recently added` =
  `library_service::recently_added_top` order for the Library source; TMDB
  rank order labelled Trending/Popular order remotely; Year/Quality/Seeds/
  Title map to the existing `SortOrder` values). The responsive 2:3
  `PosterCard` grid uses prototype-equivalent column math (2/4/7 columns at
  390/820/1440 with `page_padding_rems` and equal-width cards); the two newest
  local titles carry `New` badges (remote cards never do) and confirmed-playable cards
  offer quick play; TMDB metadata-only cards omit quick play, while explicit Details Play resolves movies/series on demand by clean title (default episode for a bare series) through the title-serve pipeline. Advanced filters are closed by default and open in a
  compact anchored popover (`gpui_kit::component::popover`) under the Filters
  trigger's trailing edge, so opening never shifts page layout. The popover is
  27rem wide on desktop/tablet and full content width (viewport minus page
  padding) on phone, capped at 30rem / 36rem tall with internal vertical
  scrolling; headers show the panel title, applied-filter count when non-zero,
  `Clear filters` and a close action. Sections (Kind; Quality & year; Genre &
  status; Show only; Presets) stack compact 32px chips in wrapping rows with a
  balanced two-column availability grid, and Presets keeps save/apply/delete.
  Every `CatalogFilters` capability is preserved under the existing
  `explore-*` IDs: kind, quality/year/seeds and genre/rating/watched cycles,
  missing-metadata/artwork/local-only/available-only toggles, named presets
  save/apply/delete, Clear filters and search-within (toolbar only, never
  duplicated in the panel). Clicking outside, Escape, the close action and the
  Filters trigger all dismiss the popover, and focus returns to the Filters
  trigger; the open trigger paints the active cream state with the applied
  count. Remote sources keep honest no-key /
  loading (skeleton) / error / empty / filtered-empty states, the
  loaded-pages-only note, Load more/Retry and end-of-list notes. Legacy
  featured/genre/popular panels were retired.
- **Remaining screens not yet ported (Phase 3):** My list (`Watchlist`),
  Activity (ContinueWatching/History/Statistics remain separate legacy pages),
  My settings, Login/Profile picker/404 (only backend-backed profiles/PIN
  exist), Player chrome restyle (existing playback/transcoding engine
  unchanged), and admin pages only where the backend provides data. Home,
  Movies (`Explore`), TV shows (`TvShows`), and Movie/Show details are now
  redesigned; Local Library remains reachable via the avatar menu
  (`Local library` → `Page::Library`).
  Unported screens keep the prior B7
  styling and remain reachable via header nav, avatar menu and command
  palette; prototype-only metrics/features (CPU/RAM/streams/logs/users/
  network-only admin) were not added.
- **Verification.** `crates/vistora/tests/vistora_e2e/` is the single headless
  UI integration suite, organized into feature modules (`shell`, `search`,
  `player`, `settings`, `library`, `downloads`) with shared `harness` fixtures.
  Its 97 isolated flows cover shell nav/avatar menus/notifications/inline and
  phone search/palette/responsive resize, overlay layout-bound stability,
  status-toast auto-dismiss and restart, vertical/horizontal rail-vs-page wheel
  behavior, local/top search matching, search latency, TV shows/details
  (loading, grouped local series, watched marks, excluded movies, empty/no-key
  notes, injected TMDB rows, Local Library action, episode and playback states),
  Movies/Explore (header route/active state, honest subtitles, New badges,
  genre/sort/advanced-filter/search-within/preset/clear interactions, anchored
  filters popover open/close/outside-click/Escape/close-action/focus-return,
  compact desktop/tablet/phone bounds and no content shift, remote
  loading/empty/error/no-key/injected rows/Load more/end states, keyboard
  focus, responsive grids), Home loading/empty/seeded/error notes/hero/card
  actions/keyboard focus/reduced motion, Details/Collection Back navigation
  (visible origin-aware Back control at desktop/tablet/phone, focus and Enter
  activation, exact origin page/state + scroll restoration from Home rails,
  Movies with genre filter, TV shows, Watchlist tab, Continue Watching, History
  via inline search, legacy Search results, nested Details → Details,
  Collection → Details → Collection and Home/Library Collection Back), player
  search/back/fullscreen/feel/tracks, downloads, and the existing
  shell/pages/PIN/palette/settings/shortcuts/player flows through the new
  shell. Native screenshots at 1440/820/390 are in
  `reference/shots/app-home-*.png`, `reference/shots/app-movies-*.png`,
  `reference/shots/app-movies-filters-*.png`,
  `reference/shots/app-details-*.png` and
  `reference/shots/app-tv-details-*.png` (searched TV show Details:
  clean title, kept facts, episode rows, honest metadata states, wrapping
  phone actions, clean-title-only loopback metadata queries).

**Headless UI suite roles.** The three harnesses are separate binaries.
`vistora_e2e` is the feature-organized headless integration suite; each
isolated flow holds a serialized fixture lock, uses fresh temp state and mocks,
restores process environment on normal return and panic, and names itself in
the test path. `vistora_player_fallback` and `vistora_embedded_open` are
focused embedded/remux and embedded-open session suites. Separate binaries give
independent CI timing and failure signals for the focused traces.

## Required dependencies

- The `crates/vistora` member manifest owns the GUI stack:
  `gpui-kit = { version = "=0.13.0", default-features = false, features = ["gpui-fast", "component", "assets", "x11", "web-threads"] }`
  (the single GUI framework; `use gpui_kit::*;`, `gpui_kit::component`,
  `::assets`),
  `gpui-webview = { version = "=0.13.0", default-features = false, features = ["gpui-fast"] }`,
  `wry = "=0.57.4"`, `argon2 = "=0.6.0"`, and member-only direct
  dependencies; shared runtime/test crates inherit from root
  `[workspace.dependencies]` and common
  package metadata from `[workspace.package]`. The matched `gpui-fast`
  features select the GPUI Fast 0.1.22 engine and leave no upstream
  `gpui-pre` engine in the resolved graph; `gpui-pre-*` utility and macro
  crates remain through the `gpui-kit` facade and shared crates. It
  depends on the core crate as
  `playr = { version = "2.0.0", path = "../playr", features = ["frontend-api"] }`;
  the `crates/playr` manifest has no GPUI/WebView/PIN dependencies.
  `[patch.crates-io]` maps `zed-xim 0.4.0-zed` (MIT, the XIM client used by
  GPUI Fast) to `vendor/zed-xim`, which differs by masking the XCB
  `send_event` bit in `ForwardEvent` deserialization (plus its unit test)
  and two trivial compiler-warning fixes in `src/client.rs`.
  The local patch is required because the public GPUI APIs cannot intercept
  synthetic X11 key events before XIM dispatch; see `docs/dependencies.md`.
- Nothing else beyond the optional `gpui-fast-wgpu = "=0.1.22"` and
  `libloading = "=0.8.9"` direct dependencies enabled by the cross-platform
  `native-player` feature (already present in the lockfile through the GPUI
  stack). That feature loads libmpv at runtime through hand-written FFI
  (`player_backend/native/ffi.rs` and `library.rs`) and has no libmpv link
  dependency; Linux needs `libmpv2` on Debian/Ubuntu or `mpv-libs` on Fedora
  at runtime, while macOS/Windows native release archives bundle libmpv and
  runtime libraries. A `native-player` build selects native playback by
  default when the runtime library is available and honours
  `PLAYR_VISTORA_NATIVE_PLAYER=0` as the WebView opt-out. Default builds and
  WebView release archives do not compile the native backend. Separate native
  release channels exist for Linux, macOS, and Windows; see
  `docs/PACKAGING.md` and `THIRD_PARTY_NOTICES.md`.

## Compatibility issues (load-bearing)

1. **MSRV is now 1.100** (raised from 1.85 solely for gpui-kit 0.13,
   which needs Rust 1.100+; `gpui-pre-macros`, still pulled in through the
   `gpui-kit` facade, uses post-1.85 std APIs and crates.io declares no
   `rust_version`). The `vistora` member stays
   opt-in and **never** part of root default/release builds — the GUI stack
   is large and platform-specific — while the dedicated `vistora-package`
   workflow builds VISTORA release archives; root `cargo check/test --locked`
   at the 1.100 MSRV must stay green without the member or GUI deps.
   Dependency pins originally chosen for 1.85 (`librqbit`, `proptest`) are
   unchanged and build on 1.100; relaxing them is optional future cleanup.
2. **In-process tokio.** `embedded` builds its own multi-thread tokio
   runtime and `block_on`s inside it. Playback must run on a dedicated OS
   thread (it does: CLI through `run()`, VISTORA through
   `playback_service::serve_title`), never on GPUI's executor;
   `serve_magnet_subtitled` runs only on a serve thread, never from the UI
   thread.
3. **Non-Linux VPN enumeration.** Linux reads `/sys/class/net`; Windows
   now enumerates adapter names via PowerShell `Get-NetAdapter`
   (fail-closed empty on any failure, and Windows adapter names often
   don't match the `tun*`/`wg*` patterns unless the tunnel is named so).
   macOS route verification is not implemented, so the gate fails closed
   there; only a manual no-VPN opt-in (`--allow-no-vpn` or VISTORA's
   per-profile setting) can start a torrent without a detected VPN.
4. **Windows paths.** `history::resolve_state_home` and
   `library::directories` key off `$HOME`/`$XDG_STATE_HOME`; on Windows
   with no `HOME` they degrade to relative/empty results. Services reuse
   them verbatim for CLI consistency (Phase 8: settings-owned paths).
5. **Release profile.** The workspace-root `opt-level="z"`, LTO, `panic="abort"`
   profile applies to the member binary too — slow builds, and GPUI
   test-support dislikes abort. Consider per-package overrides if build times
   hurt; debug test builds unwind.
6. **Crypto/link.** playr installs one rustls `ring` TLS provider; note
   that the default `embedded-torrent` build also links `aws-lc-sys` via
   `librqbit-sha1-wrapper` for SHA-1, so the binary contains both ring and
   `aws-lc-sys`. Re-audit `cargo tree -d` for a
   `cargo ... -p vistora` build; root musl release targets must
   never gain the GUI (glibc/X11/Wayland/fontconfig assumptions).

## Embedded playback (Phase 9, in progress)

Goal: Play inside VISTORA instead of always launching VLC/mpv. No new
decoder is written; the routes were evaluated as follows:

- **WebView first (this phase):** gpui-kit's WebView component hosts an
  HTML5 `<video>` surface. The embedded torrent engine already serves
  streams over a localhost range HTTP server, and direct/local
  MP4/WebM/MOV URLs and local files are browser-playable, so those play
  in-app immediately with custom controls (play/pause, seek, volume,
  fullscreen, keyboard shortcuts) driven through evaluated JS. Direct
  remote HTTP(S) non-loopback playback (single-file media and HLS
  playlists/segments) routes through the loopback capability-token
  `range_proxy` backed by one shared per-session `MediaByteBudget`;
  local files, loopback torrent/progressive URLs, and proxy URLs bypass
  it.
  Remuxable containers (`.mkv`/`.ts`) — local files, direct URLs, and
  torrent-served localhost range URLs while their session stays live —
  run through `remux_service` on a background thread. H.264 MKV stays on
  the copy path: complete faststart MP4 copy/audio transcode for local
  files, progressive H.264 fragmented MP4 with stereo AAC for remote/
  torrent streams; AC3/EAC3/DTS audio is downmixed to stereo AAC, while
  other video codecs (e.g. MPEG-4/VC-1) take the complete H.264/AAC
  transcode capped at 1080p under a 5-minute deadline. AV1/VP9/HEVC
  sources — including 4K 10-bit HDR AV1, where WebKitGTK's software decode
  was measured at 0.58 fps, and 10-bit HDR/SDR HEVC/H.265 (probed as
  `hevc` or `h265`) — use the progressive loopback server: `libdav1d` CPU
  decode for AV1 (native CPU decoder for VP9 and HEVC), capped at 1920×1080
  with aspect-preserving fast-bilinear downscale for every source aspect
  (no letterbox pad is baked into the output; before a video transcode
  `progressive::options_for_input` samples keyframes through
  `cropdetect=limit=24` with a bounded normal-decode fallback, unions
  full-width/full-height content bounds into `ProgressiveOptions::crop`,
  and `progressive_filter` emits `crop=w:h:x:y` before the aspect-preserving
  scale so baked letterbox/pillarbox bars are removed without stretching.
  Direct-played local files and loopback HTTP streams run the same probe
  after codec classification (only for the direct-play disposition) and pass
  normalized fractions to the WebView page through `setCrop`, which scales
  and clips the `<video>` inside the overflow-hidden page so active content
  is contain-fit without re-encoding; `zscale` HDR tone-map only
  for PQ/HLG transfer, never for SDR), stereo AAC (downmixing
  DTS/DTS-HD MA/AC3/EAC3 5.1), and H.264
  encoding through the runtime-selected hardware backend (`GpuBackend`:
  dedicated NVIDIA NVENC GPU 0 after a bounded detection + real encode
  probe; CPU `libx264 ultrafast` fallback when NVENC is unavailable/OOM).
  Sources above 30 fps are capped at 24 fps output, preserving every unique
  frame for 48 fps streams carrying show-existing duplicates while halving
  scale/encode/WebView work. AV1 progressive transcode passes an explicit
  dav1d `-max_frame_delay 12` before `-i`: libdav1d's automatic frame delay
  underused this 16-thread laptop (~4 cores), while 12 keeps ~7 logical
  cores busy and let the actual 4K 48 fps SDR/DTS stream sustain ~1.4×
  realtime wall throughput at idle clocks instead of ~0.8×, keeping the
  embedded WebKit video continuously fed. The GUI integrated torrent session
  caps background download/upload rates (16 MiB/s / 1 MiB/s) while streaming
  so piece hashing, disk writes and seeding CPU do not compete with software
  4K AV1 decoding; explicit `close` stops the range server, cancels the
  session token, runs `librqbit::Session::stop().await` through the session
  runtime handle on a scoped thread (so callers inside an active tokio
  runtime never nest `block_on`), removes the session directory unless
  `keep` is set, and shuts the runtime down in the background. `Session::stop`
  owns the torrent pause and grace wait after the token cancel; `close` adds
  no fixed sleep. `Drop` never blocks or calls `block_on`: it stops the
  server, cancels the token, removes the directory unless `keep` is set, and
  shuts the runtime down in the background, with `cleaned_up` making cleanup
  idempotent after `close`.
  Range-server setup failure runs the same graceful torrent stop before
  dropping the runtime and cleaning the session directory. Fragmented MP4
  flows over an authenticated
  loopback-only chunked HTTP server with bounded queue/backpressure, a
  30 s first-output timeout, progress-aware stream inactivity bounds, and
  prompt cancellation that kills/reaps ffmpeg on Back/close/supersede.
  The same backend seam is ready for a future generic
  dedicated/integrated auto-selector without changing the streaming
  pipeline. Chunked live MP4 reports `duration=Infinity`, but source
  metadata (duration/fps/resolution/color transfer) is probed up front:
  the host overrides the segment's unknown duration with the source
  duration on a virtual timeline (`base_secs + segment currentTime`,
  clamped to the source), enabling seek buttons, arrow keys, digit keys
  and the seek bar. Seeking clamps to `0..duration`, maps end targets to a
  graceful stop, and otherwise shuts down the old ffmpeg/server, restarts
  a fresh progressive session at the target (`-ss` before `-i`), and
  switches the existing page's `<video>` source through
  `loadSource(url, autoplay, token)`. The monotonic seek generation is
  that page-side source token; snapshots/failure events carrying a stale
  token are ignored while the new segment buffers, then segment time maps
  back onto the source timeline. Play after an end-clamped stop starts a
  fresh stream from 0.
  Direct local files are probed after opening: browser-decodable codecs keep
  the direct stream, while remuxable unsupported video/audio codecs switch
  into local remux/progressive transcode instead of offering the external
  player. Runtime WebView decoder/media errors on direct local or remote
  file targets retry through remux once; truly unremuxable media (and
  failures after that retry) surface the exact fallback reason and explicit
  external-player offer, while `.avi` and other external-only/unknown
  containers and web-page targets keep their existing fallback path with no
  silent launches.
- **Magnets and titles serve first:** a magnet target is `Unknown` to
  the lexical classifier, and so is a bare title (Home hero, Continue
  Watching, History rows carry title targets). When the embedded-player
  setting is on, `play_media` therefore resolves before playing:
  magnets and bare titles (incl. `Title s01e02` tokens) go through
  `playback_service::serve_title`: a magnet is passed as
  `preferred_magnet` and served via parse → fail-closed route-verified VPN
  gate → `embedded::serve_magnet_subtitled` with the request subtitle options
  (no player); titles mirror `run::find`'s resolution (episode token
  parse → torrent-group search → archive fallback → `best_source`,
  dead copies falling through to the next hit, season/episode threaded
  into the serve) and then serve the winner the same way. The
  served/direct URL is then re-classified:
  `Embeddable` (e.g. `…/Sintel.mp4`) plays in-app with the session held
  by a `ServeCloseHandle` (closing it — Back/Close, retry,
  supersede/remux teardown, accepted “Open in external player”,
  embedded-open failure, quit, or navigation away when no live WebView
  is mounted — stops the session; with a live WebView, navigation away
  keeps it in the mini-player, and the session itself never leaves its
  serve thread); `Remuxable` (`.mkv`/`.ts`) keeps the session
  live while the background remux reads the localhost range URL, then
  closes it and opens the temp faststart MP4 (subtitles are copied out
  of the session dir before close); `ExternalOnly`/`Unknown` closes the
  session and offers the external player with the precise reason; and a
  serve failure (VPN gate, engine disabled, bounded metadata timeout
  covering `add_torrent` and metadata init, with session-dir cleanup) is
  surfaced without retrying externally.
  Embedded plays record history on close/supersede via
  `record_facts_inner` → `history_service::play_entry_with_facts` → the
  off-thread persistence queue, deriving Movie/Episode from
  `episode_label`; MediaRef carries structured `MediaKind` +
  `episode_label` string but no numeric season/episode fields
  and no `kind_label` field (shim removed, #90 final `1172a3f`;
  sibling DTOs keep persisted `kind_label` via `kind_label_for`);
  serve requests derive season/episode from `MediaRef.episode_label`
  (`tv_episode_coordinates`) or the parsed title, leaving engine defaults
  when absent.
- **30 GiB page/selection media cap:** the limit is
  `media_limit::MAX_REMOTE_VIDEO_BYTES` (30 GiB = 32,212,254,720 bytes;
  displayed as `30 GiB (32.2 GB)`), applied to the chosen video file, not
  a torrent pack's total size. Known oversized movie search results from
  Knaben (`bytes`) and YTS (`size_bytes`/`size`) are filtered at the
  engine parse boundaries, so they never reach
  search/catalog rankings, truncation, or CLI/UI listings; episodes and
  packs are not hidden by total advertised size (the selected file may
  still fit), and unknown/missing sizes stay visible. Archive metadata,
  direct links, and unknown/direct playback remain guarded at playback.
  Embedded torrent setup first adds the
  magnet with `list_only: true` to resolve metadata only, runs file
  selection/moderation/disk preflight on that listing, then performs the
  live add with `only_files` restricted to the selected video and subtitle.
  The disk preflight requires selected video + subtitle + 512 MiB headroom
  (`disk_space`). Serving the selected file draws from one shared
  `media_limit::MediaByteBudget` per embedded session, created from
  `remote_video_limit()` at range-server start: a plain limit plus atomic
  used counter shared through `Arc`, where readers atomically reserve up
  to the next 64 KiB chunk (or the remaining request length, clamped to
  the remaining budget) before reading, refund unused reservation on
  short read/read error/timeout, and keep payload bytes read from the
  torrent stream charged even if the client disconnects. The embedded
  range server enforces this cumulative per-session payload cap across
  repeated, partial, suffix, overlapping, and concurrent requests; a GET
  with no budget left gets `503 Service Unavailable`, in-flight bodies
  stop/truncate at the cap, and HEAD/416 responses cost nothing. Direct
  remote WebView playback (single-file media and HLS playlists/segments)
  uses the same `MediaByteBudget` model through `range_proxy`: a
  loopback-only capability-token proxy (`/p/<token>/<id>/<safe-filename>`,
  32-byte random token, exact Host check, bounded connections and id map)
  starts from `remote_video_limit()`, proxies GET/HEAD/CORS OPTIONS with
  Range/206 forwarding and allowlisted response headers, and charges
  actual upstream payload bytes read across all requests including
  concurrent ranges and playlist/segment fetches. Automatic redirects
  are disabled; 301/302/303/307/308 are followed manually for GET/HEAD up
  to 10 hops, resolving `Location` against the current URL, requiring
  HTTP(S), validating each next target before connecting, rejecting
  loopback redirects (fixture mode permits only same-origin loopback
  fixture redirects), and tracking the final URL for playlist rewriting.
  One strict boundary validator rejects `localhost`, `.localhost`, and
  trailing-dot aliases, `0.0.0.0`/unspecified, all 127/8 loopback, `::1`,
  IPv4-mapped/compatible IPv6 loopback and unspecified forms,
  noncanonical numeric IPv4 forms (`127.1`, `2130706433`, `0x7f000001`,
  octal `0177.0.0.1`, 1-4 numeric components), invalid numeric-looking
  hosts, and non-HTTP(S)/control/unsafe characters; a production
  connect-time resolver rejects DNS answers containing loopback,
  unspecified, or mapped loopback addresses while still allowing private
  LAN addresses, and fixture resolver mode allows only literal loopback
  fixture sources with DNS rules still applied. Agent transport sets
  per-read inactivity (`timeout_per_read`, 30 s production / 250 ms
  tests) and resolve timeouts (10 s / 250 ms) alongside connect, send,
  and response-header timeouts so stalled upstream body reads release
  connection slots. Any GET when the budget is zero, including
  unknown-length/chunked and zero-length responses, returns
  `503 Service Unavailable` before response headers; known
  `Content-Length` exceeding the remaining budget also returns 503,
  unknown-length streams truncate cleanly at the cap without overshoot,
  HEAD/OPTIONS/upstream error statuses cost nothing, and bytes already
  read stay charged if the local client disconnects. The upstream source
  registry deduplicates by resolved URL through id-to-URL and URL-to-id
  maps so repeated HLS reloads and duplicate references reuse the same
  id and capability URL without growing the bounded unique-source map,
  and both maps clear on drop. HLS playlists (detected by `.m3u8` path or
  `mpegurl` content type) are read fully through the budget under a
  4 MiB bound and rewritten against the final upstream URL, using
  RFC 3986 dot-segment resolution that preserves interior empty path
  segments and trailing slashes and preserving a leading UTF-8 BOM so a
  BOM-prefixed `#EXTM3U` is never rewritten as a URI; URI lines and
  `URI="..."` attributes become new proxy URLs while non-HTTP schemes
  stay untouched and loopback playlist targets are rejected. A GET with
  a client Range that receives or redirects to an HLS playlist with 206
  retries once without Range from the original URL and requires a full
  200 playlist, never rewriting a partial 206 playlist; failures return
  502/503 rather than a partial playlist. Local files and loopback URLs
  bypass the proxy and are never double-proxied. Remote non-loopback
  remux/progressive URLs are wrapped only after the strict known-size
  preflight succeeds: the wrapper starts one `RangeProxySession` from the
  `remote_video_limit()` budget captured on the UI thread before the
  background job, registers the original URL, and replaces the job input
  with the loopback capability URL while preserving its safe
  filename/extension. Codec/metadata probes, complete remux ffmpeg,
  progressive initial ffmpeg, GPU→CPU fallback, and every seek restart
  share that one proxy URL and `MediaByteBudget` and charge actual
  upstream payload bytes only. Local files and loopback torrent/
  progressive sources stay unwrapped and never double-proxy. A complete
  remux keeps the proxy guard until ffmpeg finishes, drops it before
  returning the output, and still guards the local temp output with the
  source-size disk check; the output file itself is local and is not
  charged as upstream proxy payload. A progressive remux attaches the
  proxy session to `PreparedProgressive.source_proxy`, installs it into
  `PlayerShellState::source_proxy` when the stream opens, and keeps it
  alive through seek restarts, GPU→CPU fallback, replay after end, and
  cleanup/close/reset/supersede paths so only remote sources own a proxy
  and local progressive playback leaves `source_proxy` empty.
  Internet Archive selection keeps
  quality/preview tiers and then checks the chosen file: unknown `size: 0`
  stays streamable,
  known over-cap files are skipped, and an all-oversized pool yields
  `RemoteVideoTooLarge` (never a preview fallback). Serve fallback treats
  oversize as a recoverable skip and continues to later hits; if only
  oversize failures remain it returns `ServeOutcome::TooLarge`, and the UI
  shows the 30 GiB (32.2 GB) 4-hour streaming-limit copy suggesting a lower
  quality or smaller source. Direct non-loopback remux URLs preflight
  their size from HEAD `Content-Length` (falling back to `Range: bytes=0-0`
  / `Content-Range`) before ffmpeg/probe; unknown or failed probes fail
  closed, and known over-cap sizes are rejected. Local files and
  loopback-served torrent URLs skip the remote size probe (local files are
  exempt; embedded selection enforced the file cap and the session range
  server enforces the payload budget). Complete remux
  checks free space in the temp filesystem for source size + headroom
  (local metadata length, remote known size, or best-effort localhost
  `Content-Length` for served torrents; progressive streams need no temp
  output copy). Direct remote WebView playback runs an async background
  preparation step that captures `remote_video_limit()` on the UI thread,
  runs `direct_remote_size_check` (local/loopback exempt; known remote
  oversize rejected with the standard `RemoteVideoTooLarge` message;
  unknown size or probe failure allowed because the range proxy enforces
  actual bytes), starts the range proxy session, registers the source,
  and opens the player with the loopback capability URL; stale
  completions drop the proxy without opening, failures use the embedded
  prepare error cleanup, and `source_proxy` ownership is cleared on
  reset/remux cleanup/supersede/not-embeddable/close paths. Successful
  direct-remote serving outcomes install their served handle only with
  the ready open and close the handle on stale/failure cleanup. Local
  direct WebView opens share the async HTML write and add the local codec
  probe; only remote proxy preparation is skipped.
- **Native player spike (Loop 13), GPUI Fast migration (Loop 14), opt-in
  native backend (Loop 15), native interaction proof (Loop 16), local remux
  sidecar proof (Loop 17), hardware audio/sync proof (Loop 18), and
  viewport/fullscreen/long-soak proof (Loop 19):** a
  standalone Linux libmpv 2.6 + GPUI
  dynamic-texture spike (`gpui-fast 0.1.22`, SW render into a 1920x1080
  BGRA texture, custom `Element` plus normal GPUI overlay) passed 1080p60
  sustained paint cadence (~60.0 fps, p95 ~17.3 ms), real-screenshot
  overlay, non-silent PCM audio, subtitle cue/toggle, seek (~49 ms to
  `PLAYBACK_RESTART`), and local HLS. Loop 14 migrated VISTORA itself to
  GPUI Fast 0.1.22 with matched `gpui-kit` and `gpui-webview` features
  and verified the Linux build, both clippy configurations, both library
  test runs, all four then-existing headless UI suites, and real X11 shell rendering
  with composed-WebView H.264 MP4 playback. Loop 15 added the optional
  Linux `native-player` feature (`NativeBackend` with hand-written libmpv
  FFI, a command/poll worker thread, an SW `bgr0` render thread into a
  64-byte aligned 1920x1080 mailbox, a foreground `NativeSurface`
  dynamic-texture `Element`, shared `ProgressiveState`, and snapshot/state
  mapping). `PLAYR_VISTORA_NATIVE_PLAYER` is read at the boot boundary;
  truthy `1`/`true`/`yes` selects the native backend when the feature and
  Linux are present, otherwise selection warns and stays on WebView.
  DirectMedia opens bypass the temp HTML write, while the default
  HTML/WebView path keeps its async write and cleanup. A real X11/XWayland
  VISTORA window proved native dynamic-texture playback of a 1920x1080
  H.264/AAC clip: the surface became ready, UI progress advanced `0:00`
  to `0:08` to `0:10 / 0:10`, video frames differed across captures, and
  the ended/PLAY state rendered. Loop 16 added local direct sidecar subtitle
  selection/materialization and proved native-window interaction on Linux:
  converted per-stem SRT cues rendered in the 1920x1080 surface, CC toggle
  removed and restored the cue pixels, pause froze identical frames, digit
  key seek moved to the matching cue, subtitle offset `+0.5s` and size
  `125%` controls updated the UI, a 30 s soak clip reached `0:30 / 0:30`
  with stable RSS, and Back/close removed the tracked temp subtitle. Loop 17
  extended sidecar wiring to local remuxed playback: complete remux passes
  the selected sidecar into the embedded open, progressive remux carries the
  managed temp through `PreparedProgressive.local_subtitle_temp` and
  `EmbeddedOpenArgs.subtitle_temp_path`, and stale/drop cleanup removes it;
  real-window proofs played both a Matroska H.264/AAC complete-remux clip and
  a HEVC/AAC progressive-transcode clip with their rendered sidecar cues and
  removed temps/remux dirs on Back. Loop 18 closed the native hardware-audio
  and A/V-sync gap: libmpv logs (`info`) are requested and routed through
  tracing (`warn` for mpv fatal/error/warn, debug for info), the audio client
  is named `VISTORA`, and the SW renderer passes `BLOCK_FOR_TARGET_TIME=0`
  so frames reach the GPUI queue ahead of target display time (native sync
  was ~54 ms late before; after a brief startup warmup with first-three-pulse
  offsets 59-76 ms, steady-state offsets measured 9.2-9.5 ms on track 1 and
  6.1-6.2 ms on track 2). UI volume now maps linearly to amplitude through
  mpv's cubic volume curve with the cubic inverse for state polling, matching
  the WebView player. A real-window proof drove the PipeWire/ALSA hardware
  sink (`AO: [pipewire]`, ALSA PCM `RUNNING` with `hw_ptr` advancing at
  48 kHz), verified 1200 Hz -> 1800 Hz monitor audio on the `AUDIO 1/2 -> 2/2`
  switch, digital silence on mute, and UI 80% -> 0.800 amplitude. Loop 19
  added native contain-fit, a fullscreen overlay layout, and fullscreen state
  reconciliation. `contain_video_bounds`
  (`player_backend/native/surface.rs`) centers a 16:9 box in arbitrary bounds
  with invalid-container guards and draws the dynamic texture in the fitted
  bounds, so non-16:9 windows letterbox or pillarbox with the theme
  background. Typed `PlayerLayout { Windowed, Fullscreen }`
  (`pages/player.rs`) keeps windowed flex flow and, in fullscreen, keeps the
  video full-page while the up-next card and chrome sit as an absolute bottom
  overlay. `set_player_fullscreen` (`app_events/player.rs`) toggles the
  platform window only when `window.is_fullscreen() != value` before stamping
  the cached flag, preventing cached-flag and window inversion on compositor
  exit or external entry. A real-window proof on the rebuilt debug binary
  measured 16:9 contained content at tiled, floating, large, small, and
  restored geometries (888x500 at 1.7760 in 888x1044; 2062x1160 at 1.7776 in
  2520x1380), full 1920x1080 video with the 118 px bottom bar overlaying it
  in fullscreen (in-video bar 159x777 unchanged while chrome was visible,
  hidden, and returned), Escape restoring tiled 987 18 888 1044, live
  windowed resize and restore, and external fullscreen entry reconciled by
  pressing `f` (staying fullscreen and adopting fullscreen layout) followed
  by Escape exit. Hyprland refused resize while fullscreen and
  `XResizeWindow` was ignored; the synthetic 1024x640 fullscreen resize path
  is covered by the headless UI test. The final 600 s soak on the same binary
  (~626 s continuous) held RSS 450,868 -> 456,248 kB (+1.19%, front-loaded
  then plateau-like), ALSA PCM `RUNNING` at 48,000 fps, PipeWire sink-input
  `#5427` as the only VISTORA stream, 70 threads, clean logs, clean
  `WM_DELETE_WINDOW` close, and unchanged host sink mute/volume. WebView
  remains the production default and release archives do not link libmpv;
  `hwdec=no` is the SW baseline. Loop 20 fixed the large-windowed native
  latency by changing window selection: a Linux `native-player` build uses
  the platform default when `PLAYR_VISTORA_NATIVE_PLAYER` is truthy (Wayland
  when available, X11 fallback), while WebView keeps its X11 restriction and
  `PLAYR_VISTORA_WAYLAND=1` still forces the platform default. On the rebuilt
  debug binary (sha256
  `1a6791dff772519a47a615dd50add8810e36abe1e126ddcbde27e3f0248d7ece`),
  native playback ran in a Wayland window (`xwayland: false`) at tiled
  888x1044 and large 2520x1380. A/V probes measured mean 39.51 ms, median
  36.14 ms (28.01-70.06) at tiled and mean 48.45 ms, median 41.26 ms
  (29.06-86.67) at large, a +8.94 ms mean and +5.12 ms median difference
  inside probe spread. That is far below the earlier X11 large 119.88 ms
  mean on the same grim path with 25-28 ms reference bias. Keyboard `f`
  entered fullscreen at 1920x1080 and Escape restored tiled; a WebView launch
  without the native flag stayed XWayland; clean close left zero sink-inputs,
  processes, or temp files, and host sink mute and volume stayed unchanged.
  Loop 21 reduced software-path cost and moved the native surface to a
  GPU-written `WgpuDynamicTexture` path. `FrameMailbox` now reuses buffers
  and fills `bgr0` plus alpha outside a short lock; `NativeTexture` uses
  `gpui_wgpu::wgpu_context()` with a staging texture and blit pipeline
  (`gpu_texture.rs`), replacing per-frame GPUI CPU backing copies and
  full-tree `window.refresh()`, with the CPU dynamic texture as creation
  fallback. Real-window Wayland proof on the rebuilt debug binary (sha256
  `41b9c9a6d80a7b7f4a35a1747f502e5789fe3dd2ceebb12f05d306d607f1c0c1`)
  confirmed `gpu-written` logs, red/green orientation without flip or channel
  swap, fullscreen enter and exit, and a main-thread drop from 0.478/0.485
  core to 0.180/0.172 core at tiled/large while process cores fell
  1.744 to 1.497 and 1.706 to 1.485; the render thread stayed limiting at
  0.885/0.897 core. A/V probes were noisier (tiled mean 36.560, late tiled
  75.644; large combined mean 59.768, median 61.718) under rising host load.
  X11-only large latency stayed high (mean 126.068 ms), so true zero-copy GPU
  decode and hardware decode remain open. Loop 22 added packaging and license
  records (`docs/PACKAGING.md`, `THIRD_PARTY_NOTICES.md`), a separate
  `vistora-native-<version>-linux-x86_64` package channel (now loaded
  dynamically with `libloading` rather than linked), and an archive verifier
  that keeps WebView archives free of libmpv
  (`scripts/verify-vistora-archive.py`). Local release archives initially
  verified with zero libmpv lines in WebView ldd and one `libmpv.so.2` line
  in native ldd; the current verifier requires no libmpv link line in either
  channel and supports macOS app-bundle and Windows runtime-DLL native
  archives. Loop 25 added canonical Apache-2.0,
  Fraunces OFL, and Manrope OFL texts under `licenses/` and packages the
  existing hls.js license as `licenses/hls.js-LICENSE.txt` in every archive,
  with verifier content checks (33 packaging tests). Loop 27 added
  `scripts/generate_third_party_notices.py`, which generates the 1,061-row
  transitive crate table in `THIRD_PARTY_NOTICES.md` from
  `cargo metadata --locked --all-features --format-version 1` and fails CI on
  drift. Full license text files for transitive SPDX
  families, native libmpv/FFmpeg release-specific terms, a remote Actions
  run, and macOS/Windows native builds remain open. Loop 23 removed the per-frame software copy and
  alpha pass from the native render handoff: `RenderBuffer` is now a safe
  Vec-backed 64-byte-aligned buffer, libmpv renders directly into a
  mailbox-owned buffer, and publish/take/recycle move that buffer without
  copying; the GPU shader forces alpha 1.0 while the CPU fallback forces
  alpha 255 in place. Real-window Wayland proof on the rebuilt debug binary
  (sha256 `436afa907c147ea092034e977e695b73cdeda4545d3754d8ba8b76b11ef0401b`)
  dropped render-thread CPU from 0.885/0.897 core to 0.044/0.040 core and
  process cores from 1.497/1.485 to 0.580/0.513 at tiled/large, with main
  at 0.148/0.138 core; orientation, fullscreen, clean close, and host sink
  unchanged all passed. A/V probes measured -12.181 ms tiled and -10.687 ms
  large means (video early under grim timing, inside one 30 fps frame).
  Loop 24 added repository benchmark tooling (`scripts/av_sync_probe.py`,
  `scripts/thread_sample.py`, `scripts/make_playback_fixture.py`, 16 tests)
  and verified it on real Wayland windows in debug and release profiles. The
  release binary (31,174,096 bytes) measured process 0.542/0.504 cores, main
  0.106/0.104, render 0.038/0.040, RSS 361,164/361,844 kB at tiled/large;
  debug measured process 0.591/0.570, main 0.158/0.154, render 0.046/0.044.
  A/V means were -23.259/-12.917 ms debug and -14.274/-17.649 ms release
  (8 pairs each, within grim timing spread). Clean close left zero
  processes/sink-inputs/temp files and host sink unchanged. Loop 28 measured
  the release binary on realistic high-bitrate fixtures: 1080p60 H.264 at
  20.3 Mbps raised process CPU to 0.985/1.245 cores at tiled/large, and 4K30
  H.264 at 40.7 Mbps raised it to 1.163/1.181 cores with 640-697 MB RSS
  versus the 0.542/0.504-core low-bitrate baseline. The measurement gate
  therefore selected S108b. Loop 29 implemented S108b: `PLAYR_VISTORA_PRESENTATION=auto|software|gpu`
  selects presentation; Wayland `auto`/`gpu` creates a foreign Wayland
  `wl_surface`/viewport/desynchronized subsurface below GPUI and renders
  libmpv through EGL/OpenGL with `hwdec=auto-safe` and zero CPU frame copies,
  falling back to the existing SW `WgpuDynamicTexture` path on X11 or setup
  failure. `theme::set_root_underlay` clears the component `Root` wrapper
  background only while the native underlay is visible, and video
  ancestors/backdrop leave the fitted video rect transparent while painting
  theme background in surrounding bands. Release proof on Wayland hardware
  decode (`vaapi`) measured 0.060/0.064 process cores at 1080p60 and
  0.046/0.048 cores with 358-386 MB RSS at 4K30, meeting all targets;
  orientation, tiled/large/fullscreen placement, overlays, mini-player,
  forced software, and X11 fallback passed. Loop 30 capped layout-row
  palette height with internal list scrolling and covered missing-EGL,
  EGL-init, and one-time swap-failure paths; X11 large-window latency,
  transitive license text files, native libmpv/FFmpeg release-specific
  terms, and macOS/Windows native builds remain open. Details and
  measurements are in `docs/libmpv-gpui-spike.md`.

Stream classification and the embed HTML/JS bridge live in
`stream_format_service`; the player page shell is `pages/player.rs`.
The integrated player sits behind an object-safe `PlayerBackend` trait
(`player_backend.rs`) held by `PlayerShellState` as `Box<dyn PlayerBackend>`.
`SurfaceKind` (`HtmlPage`/`DirectMedia`) and `SurfaceSource` make the surface
contract explicit. `WebViewBackend` (`player_backend/webview.rs` plus
`webview/scripts.rs`) implements `HtmlPage` and owns the `WebView` entity, the
IPC command stream, the `WebViewBuildOutcome`, and shared `ProgressiveState`
(`player_backend/progressive_state.rs`). Its typed API covers surface open
(`SurfaceOpenRequest` to `SurfaceOpenOutcome::Loaded | Built | Failed`), mount
query and surface element, detach/teardown, typed transport/prefs/loop/retry/
audio/viewport/resume actions, batch prefs application, poll request/state
decode (`request_state` / `decode_state` with explicit `StaleSession` and
`StaleProgressive` outcomes), IPC body mapping to `PlayerCommand`, and
progressive seek/end/load-source ownership. The native `NativeBackend`
(`player_backend/native/`) implements `DirectMedia` behind the Linux
`native-player` feature with its own dynamic-texture surface element, poll
decode, transport actions, libmpv worker/render pipeline, and shared
progressive state; it needs no bridge JS, `gpui-webview`, or `wry`. All
`window.__vistora` bridge script formatting/evaluation (including
`SeekPreview`), poll JSON unwrapping/parsing, loop and `loadSource` scripts,
progressive snapshot mapping, and the poll script live in the WebView
backend; shell command,
polling, prefs, state, and progressive-control code carries no bridge JS
strings.

The shell remains the orchestrator: playback routing, serve/remux
preparation, external-player handoff (`OpenExternal`), fullscreen/chrome,
episodes/up-next/autoplay, history/persistence, session generation counters,
async poll/IPC/progressive-monitor/HTML-write tasks, tracked temp player HTML
and subtitle cleanup, and `source_proxy` are shell-owned.
`app_playback/embedded_html.rs` keeps the async temp HTML write task (with its
generation guard, cleanup, and test env hooks) for `HtmlPage` sources and
calls `open_surface`; for `DirectMedia` sources it skips the HTML build/write
and uses a generation-checked foreground completion with
`SurfaceSource::Media` and `SurfaceKind::DirectMedia`, sharing the post-open
tail. Local direct and local remuxed library opens discover same-stem and
`stem.*` subtitle sidecars (`.srt`, `.vtt`, `.ass`, `.ssa`, `.sub`,
case-insensitive) in the video directory plus sibling `Subs/` and `Subtitles/`
folders, merge and dedupe them with library-indexed `media.subtitle_sidecars`,
and select one through `select_local_sidecar` (`subtitle_lang` match first,
then an untagged sidecar, no attachment otherwise, with `none` disabling
selection), convert it to a managed `vistora-subtitle-*.vtt` temp via
`player_subtitle`, and track cleanup with the player asset lifecycle; root
temp naming and the startup sweep recognize that temp family. The Audio &
subtitles panel can also load a picked subtitle file at runtime
(`PlayerCommand::PickSubtitleFile` through `cx.prompt_for_paths`), converting
and tracking it the same way and swapping the `<track>` live through
`PlayerBackend::set_subtitle_source` without restarting playback; failures
surface a concise note and keep the previous working track. Complete remux
passes the prepared track through `EmbeddedOpenArgs`; progressive remux records
the managed temp in `PreparedProgressive.local_subtitle_temp` so stale/drop
cleanup can remove it and `finish_progressive_stream` hands it to the same
tracked asset slot.
On `Built` the shell clears stale tasks and bumps the session generation, and
on `Failed` it applies the playback-mode/external fallback policy. The shell owns the
session generation counter and passes its freshness check into
`decode_state`; stale session and progressive source-token handling return
explicit decode outcomes before the shell applies a snapshot.
WebView-specific page/open machinery stays isolated in
`player_backend/webview.rs`.

While a WebView session is live, the backend keeps the same `WebView` entity
mounted on every page (full-size on the Player page, mini-player elsewhere;
see `mini_player_should_show`): a `WebView` omitted from the tree never gets
gpui-webview's prepaint and would leave its last native child surface on
screen over the new page on Windows. Navigation away from the Player page
therefore closes the player only when no live surface is mounted
(`navigation_away_should_close_player` via `PlayerBackend::is_mounted`);
dropping the entity hides that surface via `WebView::drop`. The native
`NativeSurface` entity stays available through the same `surface_element()`
slot on Player and mini-player; its texture is removed when the entity drops.

### Player page invariants (`pages/player.rs`)

- Seek is a custom drag track, not gpui-kit 0.13.0 `Slider`:
  `Slider::new(&Entity<SliderState>)` has no range/value/on_change
  builder, and the retained entity's mutators (`&mut Window` + owner
  `Context`) and change events (`subscribe_in`) cannot be driven from
  `render`, which gets only `&mut App`. The one active drag is the
  shell-owned `PlayerUiState::seek_drag` slot (#87), forwarded as
  `PlayerCommand::SeekDrag`. A hit-area div captures bounds at
  prepaint; press seeks (`SeekTo`), dragging with the left button
  held previews fill + time label only, release commits one `SeekTo`,
  leave/release-outside cancels; pure `reduce_seek_drag` decides and
  the shell clears the slot on release/cancel. A future shell-owned
  `SliderState` could replace the track without changing
  `PlayerCommand`.
- The player transport is an icon-first floating control card: ghost
  icon buttons for Back, prev/next episode, −10 s/+10 s seeks (`SeekBy`),
  speed, Audio & subtitles (`player-toggle-tracks`), Playback options
  (`player-toggle-options`), chapters, episodes, mute, and external handoff,
  a circular primary play/pause button (press-and-hold 2x), keyboard-focusable
  buttons with accessible names, a clickable volume slider kept in compact
  layouts, and fullscreen. Tracks, options, and chapters are mutually
  exclusive floating menu panels rendered inside the WebView page above the
  video, anchored bottom-right 16px and `var(--wx-controls-inset) + 8px` with
  a 320px max width, 420px max height, dark surface, border, and shadow. They
  have their own identity instead of occupying the control bar: no extra
  native popup window, no deferred GPUI overlay surface, and no compositor
  blur. `PlayerUiState::active_menu: Option<PlayerMenu>` (`Tracks | Options |
  Chapters`) makes the single-open-menu invariant structural; `is_menu_open`,
  `toggle_menu`, and `close_menus` replace synchronized booleans.
  `state/player_ui_state/menu.rs` builds a typed `PlayerMenuModel` (including
  the host-derived `current_chapter`, never playback time), and
  `WebViewBackend` caches serialized payloads so `setMenu` runs only on change.
  `embed_menu.rs` owns all panel CSS/markup/JS; the JS is a self-contained
  `createPlayerMenu()` controller with an explicit interface. Menu actions do
  not depend on WebKitGTK's best-effort IPC: the page appends bounded
  `[seq, action]` entries to `state().me`, the host parses them defensively and
  dedups with `last_menu_event_id` in order, and polling runs at 100ms while a
  menu is open. Chrome stays visible while a menu is open. Closing uses the
  close button, outside backdrop, trigger toggle, switching menus, or Escape
  (dismissing the menu before up-next or fullscreen). Reset on a new session.
- The video area fills the full player page (windowed: below the title bar;
  fullscreen: the full viewport) using the theme `background` token (there is
  no black token, so the buffering label keeps contrast in both themes). The
  control bar — including the single Back button — sits on solid
  `PLAYER_BAR_SCRIM` with `border_t` as an absolute bottom overlay painted in
  the main GPUI window, with the up-next card above it. A styled `canvas`
  records the overlay bounds each frame; while visible, the video wrapper
  clips an absolute surface container above the overlay and keeps an inner
  full-height wrapper around the WebView, so GPUI Fast clips the native
  composition surface above the overlay while the WebView document bounds
  stay full-page. This avoids the transparent full-window ARGB overlay
  surface that Hyprland-style compositor blur treats as a blurred popup and
  avoids resizing the `<video>` document when chrome appears or hides;
  controls therefore hit-test in the main GPUI window, restore root focus on
  click, and keep arrow-key routing after pause/play or arrow-button clicks.
  At
  `chrome_progress == 0` and no up-next card, the recorded bounds clear to
  `None` and the native surface restores full-page bounds; because the
  document viewport never changes, auto-hide never resizes the video slot
  or jumps playback toward fullscreen, and hidden controls neither paint nor
  take input. The page's `<video>` uses
  `width/height:100%` with `object-fit: contain` (and a `setCrop`-driven
  scale/clip when baked bars are detected), so it stays inside its actual
  surface and never overflows.
  The bar keeps its natural height while chrome changes opacity, and the
  right-side controls form one non-wrapping cluster. Loading and playing
  states share the same controller layout: the play/pause button and time
  slot have fixed widths and compact spacing is shared, so wrapping, bar
  height, and control positions do not shift when playback metadata
  arrives. Chrome
  auto-hides after `CHROME_IDLE_HIDE` idle seconds on the Player page
  (GPUI pointer moves and page-reported `idle` both refresh the
  activity instant; clicks refresh it too), and mini playback keeps
  normal 100% layout.
- **Player feel (Flick-inspired; no Flick files copied).** Control chrome fades
  in over 120 ms and out over 100 ms with the shared `motion.rs` cubic-bezier
  ease-out, snapping instantly to Visible/Hidden under reduce motion. Any
  non-hover player command wakes hidden controls immediately while pointer
  moves keep the faded wake; `SeekHover` never wakes. There is no transient OSD
  banner, status row, or command toast: volume/mute only moves the volume
  slider and mute icon, speed updates the short speed button (highlighted while
  non-1x, including hold-to-2x), seeks update the timeline/time display,
  subtitle and audio actions update the floating Audio & subtitles panel (and
  the video), and loop markers update the seek track and Playback options
  panel. The Audio & subtitles panel shows an audio-track cycle row (`n/N`,
  `player-cycle-audio-track`) when multiple tracks are known, or honest
  "Default audio track" text, plus subtitle On/Off, offset, and size controls
  when a track is available, honest "No subtitles for this video." text
  otherwise, and an always-visible "Load subtitle file…" action that opens
  the native file picker and attaches a converted WebVTT subtitle live. Embedded
  subtitle cues lift by the visible control overlay's height so they stay
  readable above the GPUI control card and return to the video's bottom
  edge when chrome hides. Playback options holds only the A-B loop controls;
  the chapter list is its own scrolling row panel with the current chapter
  supplied by the host model. ±10 s arrows/buttons and key seeks accumulate through `SeekRun` across
  repeats within one second, summing movement actually made at duration bounds
  and showing the signed total (`+20 s`), with unknown duration clamping only
  at zero. The seek track draws a 10 px knob at the display fraction and a
  subtle hover marker while previewing. For the WebView player, hovering or
  dragging renders a real-frame preview card inside the page (`#wx-preview`,
  a second muted `<video id="wx-preview-video">` seeking and coalescing to
  the hovered time) with the time/chapter label from the shared
  `seek_preview_text` helper, a content-sized compact time/chapter pill before
  the first decoded frame, on error, or for single-use progressive transcode
  streams, positioned above the control overlay from the recorded overlay
  height; progressive stream restarts capture the last frame into
  `#wx-freeze` until the new stream paints its first frame. The host sends
  `SeekPreview` only when the request
  changes (`time_secs`/`fraction`/`bottom_px`/`label`) through
  `PlayerBackend::set_seek_preview` and `BridgeScript::SeekPreview`, and clears
  it on hover leave, hidden chrome, page leave, session reset, and
  `loadSource`; the control bar keeps its natural height while previewing (no
  black GPUI band). The fixed-width `player-seek-preview` GPUI bubble remains
  only for the native DirectMedia backend (`seek_preview_fallback`), time plus
  chapter at Regular density, positioned at the fraction and flipped before
  the midpoint. Polling runs at 200 ms while
  playing with visible/animating Player chrome or a visible mini strip, else
  700 ms idle. Press-and-hold on Space/K or the full play/pause button for
  350 ms while playing below 2x (`HOLD_DELAY`, `HOLD_SPEED` with 0.01 epsilon)
  plays at 2x until release and restores the exact prior speed without toggling
  pause; the speed button reflects the held 2x state. The volume slider stays visible in Compact layouts at a shorter width beside the mute icon. Quick taps still toggle play/pause, presses while
  paused or at 2x+
  toggle immediately on key press, and choosing another speed during a hold
  keeps the chosen speed (the pointer click is swallowed, the key-up clears the
  spent state). Space/K are no longer `KeyBinding` entries; root keydown/keyup
  listeners own them and stop propagation while a hold is active. Window
  inactive, leaving the Player page, and session reset/teardown interrupt the
  hold and restore; snapshot polls cannot overwrite the held 2x speed.
- Shortcuts (#67): ↑/↓ volume, `</>` speed, `n`/`p` episodes, digits
  1–9 seek — wired in shell GPUI actions/digit keydown and the bridge
  JS keydown (host-owned gestures deduped; see below). Space/K go through the
  root keydown/keyup press-and-hold handlers instead of keybindings (a tap
  still toggles play/pause). There is no
  `?` overlay: Windows lacks composition, so the native surface would
  occlude it there; player controls keep their accessible names without
  hover tooltip popups.
- Episode navigation: a verified series play seeds
  `PlayerUiState::episode_label`, and the transport places compact ghost
  prev/next icon buttons (`player-prev-episode` / `player-next-episode`,
  `SkipBack` / `SkipForward`, with accessible names and the same
  `PrevEpisode`/`NextEpisode` commands) around Play/Pause, followed by the
  `SxxExx · Episodes` chip (`player-episodes-button`, `ListVideo`) when the
  label is present; the mini-player transport reuses the compact prev/next
  buttons and adds an icon-only Episodes button. The `p`/`n` bindings, Up
  Next countdown/autoplay, and verified-neighbour rules are unchanged.
- Episodes sheet (`pages/player_episodes.rs`): the chip opens a full-window
  native GPUI Kit `Sheet` (`size(relative(1.0))`, non-resizable, `p_0`) whose
  presentation surface is temporarily hidden and restored on close so cards
  render above video without interrupting playback. The content has a display
  header with the show title and `SxxExx · N of M watched` subtitle, wrapping
  season chips (`player-episode-season-{season}`, `Role::Tab`) when multiple
  seasons exist (a single season heading otherwise), an episode-count summary
  (`player-episodes-season-summary`), and a responsive episode-card grid
  (`player-episodes-list`, two columns at 900px and wider, one below).
  Click-to-play cards (`player-episode-{season}-{episode}`) show 16:9
  cached/fetched thumbnail artwork with a code fallback, title,
  code/runtime, an accent border and Playing badge for the current episode,
  and Watched status for watched episodes, plus loading, error with
  `player-episodes-retry`, and empty states. Preloaded Details series open
  ready; otherwise the sheet loads watched episodes with lightweight
  metadata, prefetches missing artwork off-thread, and falls back to a
  synthesized local-library series. `episode_service::playable_episode_media`
  resolves row playback (local file, metadata target, then pack/title ref).
  Clicking a non-current card plays in place and closes the sheet; the
  current card just closes it. The full-window sheet uses `sheet.margin_top = 0`
  and hides both the WebView composition surface and native-underlay video
  while open. Escape closes only the sheet (preserving the player and
  fullscreen state) and other player commands are ignored.
- Keyboard layering: the root context is palette-while-open, else
  `PLAYER_CONTEXT` on this page. Esc (`PlayerCommand::Escape` via
  `PlayerBack`) dismisses Up-Next, else exits fullscreen only, never
  leaves the player (leaving is Back's job); a notifications-popover
  Esc must not steal it here. On Linux, `gpui-webview` forwards keys that
  reach the page without X11 focus to the GPUI host with `XSendEvent`
  (setting the XCB `response_type` send-event bit); the local `zed-xim`
  patch masks that bit when deserializing XIM `ForwardEvent` key presses,
  so GPUI Fast's XIM handler dispatches Esc/F/transport shortcuts while
  the pointer is over the video, including after fullscreen entered from
  the toolbar, `f`, or a WebView double-click and while chrome is hidden.

### Embedded HTML/JS bridge contract (`stream_format_service`)

`build_embed_html_with_subtitles` emits a standalone page with a main
`<video id="v" playsinline preload="metadata">` filling the WebView surface
at `100% × 100%` with `object-fit: contain` (deliberately no native
`controls` — the host UI owns transport), a hidden `#wx-preview` real-frame
preview card containing a second muted `<video id="wx-preview-video">` and
`#wx-preview-label`, a hidden `#wx-freeze` canvas overlay for holding the last
frame across progressive source restarts, plus a `window.__vistora` bridge
driven by the host `WebViewBackend` via JS evaluation:

- Members: `play()` (promise rejection swallowed, so autoplay
  `NotAllowedError` never surfaces as an unhandled rejection),
  `pause()`, `seek(t)` (clamped to `[0, duration]` when known;
  non-finite ignored), `setCrop(crop)` (normalized `{l,t,r,b}` baked-bar
  fractions; resizes/repositions `<video>` within the overflow-hidden page
  to contain-fit the active region, `null` restores the default contain
  layout; re-sent with every state poll while known), `setVolume(v)`
  (`[0, 1]`), `toggleMute()`,
  `setSpeed(r)` (`0.25..=4.0`, non-finite ignored), `setLoop(a, b)` /
  `clearLoop()` (A–B loop #67; `timeupdate` seeks back at B for a
  valid `a < b`, invalid B clears bridge-side mirroring host marker
  validation), `selectAudioTrack(i)` (engine `audioTracks` when
  exposed, safe no-op otherwise), `setSubtitles` / `setSubOffset`
  (clamped ±10s; host snaps to 0.1s steps) / `setSubSize` (clamped 50..=300%),
  `setSubtitleSource(url, enabled)` (removes existing `<track>` elements,
  adds a default `kind="subtitles"` WebVTT track when a runtime-picked
  subtitle URL is supplied, resets the offset baseline, and reapplies
  subtitle mode/offset/size without restarting playback),
  `setControlsInset(px)` (non-negative CSS px height of the visible bottom
  control overlay, written to the document's `--wx-controls-inset` custom
  property; CSS lifts WebKit's text-track container above the control card
  while chrome is visible and returns cues to the video's bottom edge when
  chrome hides at 0), `ready()`
  (`readyState >= 1`), `preview(spec)` (host `SeekPreview` card:
  `{time, fraction, bottom, label}` or `null` to hide; attaches the current
  main source, or a second `Hls` instance on HLS pages, seeks/coalesces the
  muted preview video to the clamped time, positions the fixed card above
  `bottom + 8` px using the clamped fraction, starts in the compact
  label-only state before the first seeked frame or after an error, and only
  removes `compact` once a frame is ready; single-use progressive transcode
  URLs (`/s/<token>/stream.*`) skip the second video, stay compact so they
  never steal the stream's one connection, and skip page-local arrow/digit
  seeks so the host restarts them; progressive pages request media with
  `crossorigin="anonymous"`, progressive responses send
  `Access-Control-Allow-Origin: *`, and the compact pill shrinks to its
  label instead of keeping a fixed card width. `loadSource` captures the
  current frame into `#wx-freeze` before hiding and resetting the card, then
  hides the freeze canvas once `loadeddata`/`canplay`/`playing` reports a
  ready frame, and the page's `cropRect` state is declared so baked-bar
  insets apply without a runtime error), and `state()` — `{t, d, paused,
  buffered, error, errorMessage}` (`d` 0 while unknown/NaN, error fields let
  the host tell genuinely unplayable media from a loading failure)
  plus `vol`, `muted`, `ended`, `rate`, `ac`/`aa` (audio tracks,
  `-1` when unsupported), `vw`, `vt` (`-1` unsupported; `vt == 0`
  with advancing playback means audio-only decode), `loopA`/`loopB`
  (`null` unset), and command counters `esc`/`fs`/`spd`/`nxt`/`prv`
  and `lastKey` (below).
- The page owns mouse/keyboard handling because the native WebView
  surface owns focus and events over the video during playback —
  GPUI keybindings/clicks never reach the host then. Single click
  toggles play/pause page-locally after a 500 ms `pendingClick`
  disambiguation delay (host learns via its ~700 ms state poll); a second
  click (odd/even `event.detail` split) cancels the pending timer and posts
  `IPC_FULLSCREEN` exactly once through the shared `postFullscreen` helper
  (`dblclick` is a deduplicated fallback for environments that don't deliver
  the second `click`; a single click after a double-click only toggles play
  and never exits fullscreen). The capture-phase `keydown`
  listener ignores form-field/`contentEditable` targets and maps:
  Esc → `IPC_BACK` (host exits fullscreen, then leaves), `f`/`F`
  (no ctrl/meta/alt) → `IPC_FULLSCREEN`, Space → local toggle,
  ←/→ → local seek ∓/+10s, `m` → local mute, ↑/↓ → local volume
  ±0.1, digits 1–9 → local seek to that tenth, `</>`/`,`/`.` →
  `IPC_SPEED_CYCLE`, `n`/`p` → `IPC_NEXT_EPISODE`/`IPC_PREV_EPISODE`
  (host gates episodes on verified-neighbour flags and persists speed).
- IPC posts go through guarded `postToHost` (`window.ipc` when wry's
  `with_ipc_handler` provided it, silent no-op otherwise — e.g. the
  page opened in a plain browser). Bodies are exactly the IPC
  constants with no payload; routing is the host's job. Local actions
  never post; the host observes them by polling.
- Command counters are the polling fallback: IPC delivery is
  best-effort (WebKitGTK keydown delivery is unreliable and
  `postMessage` can silently no-op), while the `state()` poll is
  known to reach the host. `esc`/`fs` (and `spd`/`nxt`/`prv` for the
  host-owned keys) increment per gesture alongside the IPC post; the
  host dedups against the IPC fast path so a gesture delivered both
  ways fires once. Counters start at 0 on (re)load, so the host
  re-baselines on reload — a backwards value means reload, not
  un-fired commands. `lastKey` is the last received `event.key`
  (`''` initially) for diagnostics.
- Progress is mirrored to `data-wx-*` dataset attributes (ready,
  time, duration, paused, buffered, error, error-message), refreshed
  on `loadedmetadata`/`timeupdate`/`play`/`pause`/`seeked`/`error`;
  the error listener is capture-phase because `<source>` errors
  don't bubble everywhere.
- `title` and `source_url` are escaped for their contexts (title as
  HTML text; URL as an attribute and, for HLS, as a JS string literal
  that cannot break out of its `<script>` block), so hostile
  titles/URLs cannot inject markup. For `.m3u8` (by extension or HLS
  `mime`) the page embeds a pinned inline hls.js 1.5.13 bundle
  (Apache-2.0) and its bootstrap owns the element (native HLS as
  fallback), so player scripts load without a network request; media
  segments still load over the network. No `<source>` element is emitted.

## Implementation plan (phases)

1. ✅ Inspect + this document.
2. ✅ Shell: redesigned header nav, inline search dropdown, avatar menu,
   mobile bottom tabs (desktop sidebar removed; legacy routes reachable via
   header/menu/palette), theme tokens + bundled fonts, navigation
   actions/shortcuts, page routing, honest placeholders; real History +
   Library pages; Home from real history/latest item. See the Vistora UI
   redesign section above.
3. ✅ Home: redesigned rotating hero, Continue watching, Recently added
   movies/episodes, TMDB Trending now and Popular TV shows when
   `TMDB_API_KEY` is set (honest key notes otherwise), Recommended for you;
   artwork disk cache (`artwork_service`), cached posters render in cards.
4. ✅ Explore filters (kind/quality/sort over the local library via
   `catalog_service`) + universal Search that returns playable local and
   catalog results with TMDB poster and rating enrichment when configured.
   Classification, source labels, loading, empty and error states are
   included.
5. ✅ Details: backdrop/overview/rating/genres from TMDB when available,
   local copies, TVMaze season/episode lists with watched flags and
   next-up episode (`episode_service`). Local-library series resolve
   matching episode files from the scanned library before falling back to
   TVMaze/title targets, including Details rows and player Next/Prev and
   autoplay (`library_service::local_episode_neighbors` /
   `local_series_episode_map`).
6. ✅ Watchlist persistence; editable library directories in Settings
   (`settings_service`, applied to library/search/details resolution).
7. ◐ Play via `run()` with typed status events; player/quality/subtitle/
   yt-dlp settings threaded into every play. Next-episode playback from
   Details (SxxExx token target). In-player transport (play/pause, seek,
   volume/mute, speed, A-B loop, audio tracks, subtitles, fullscreen,
   keyboard shortcuts) is owned by the embedded WebView player (host GPUI
   transport bar plus page bridge); VLC/mpv remain the explicit external
   player offer/fallback (or `AlwaysExternal` mode), never a silent
   substitute. A `native-player` build provides the native GPUI + libmpv
   player on Linux, macOS, and Windows, selecting it by default when the
   runtime library is available with `PLAYR_VISTORA_NATIVE_PLAYER=0` as the
   WebView opt-out; WebView remains the fallback.
8. ✅ Settings: editable preferences (persisted JSON) + live diagnostics
   (`diagnostics_service`). UI integration test
   (`crates/vistora/tests/vistora_e2e/`, feature `vistora-tests`).
   Screenshots/driver: gpui-kit 0.13.0 has no
   `driver` feature and its headless renderer is macOS/Linux-only (Linux CI
   runs under Xvfb, macOS natively), so Windows CI compiles the interaction
   suite but does not run it; Windows UI verification remains compile proof
   plus manual capture.
   TMDB details enrichment (cast/overview/backdrop) on opening a
   TMDB-sourced title; Popular rows on Home when a key is configured.
