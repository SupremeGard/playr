# Stage 5 first-run experience review

Date: 2026-12-28
Repository: `/home/playground/Projects/playr`, branch `chore/maintainability-pass`
Host: Linux 7.3.10-6-omarchy x86_64, Hyprland/Wayland session, Ryzen/Intel+NVIDIA
host from `docs/maintainability/evidence/stage4/environment.txt`
Scope: first-run instructions, diagnostics and error text for the `playr` CLI and
VISTORA desktop; README quick start. No production source, messages, behavior,
exit codes, UI, dependencies, or `temp/` were changed. All proposed changes below
are approval-gated per `temp/START.md`.

## Method

- Live CLI probes in isolated temporary HOME/XDG directories with the workspace
  `target/release/playr` (1.9.0, sha256
  `8ba6be64a83aecda9a29babd3bb97d81972a712ad8fd6b7249fc00b7c00c8058`), including
  a normal PATH, an empty PATH (missing tools), and loopback URL overrides for
  provisioning failures. Full transcript:
  [`cli-first-run-probes.txt`](cli-first-run-probes.txt).
- VISTORA first-run code-path review of boot/profile/settings/downloads/storage
  diagnostics and error copy. Existing clean first-run Downloads screenshot:
  `docs/screenshots/vistora-downloads.png`
  (`docs/maintainability/evidence/stage3b-1/verification.md`).
- README quick start and platform/install wording reviewed while rewriting
  `README.md`; installation commands exercised where safe (see
  [`verification.md`](verification.md)).

## Live probe summary

All isolated commands used `HOME=/tmp/opencode/stage5/home` and
`XDG_STATE_HOME`/`XDG_CONFIG_HOME`/`XDG_CACHE_HOME`/`XDG_DATA_HOME` under
`/tmp/opencode/stage5/`.

| Probe | Exit | Observed result |
| --- | --- | --- |
| `playr --version` | 0 | `playr 1.9.0` |
| `playr doctor` (tools present) | 0 | `player: vlc (found)`, `yt-dlp: yt-dlp (system) 2026.12.14.235905`, `ffmpeg: ffmpeg (system)` (no version), `vpn route: not present`, history path |
| `playr doctor --json` (tools present) | 0 | Valid JSON; `ffmpeg.version: null`; `vpn.failure` explains `wlp59s0` route; `vpn.interfaces` contains `lo` and `wlp59s0` |
| `playr doctor` (empty PATH) | 0 | `player: vlc (not found)`, `yt-dlp: MISSING (run \`playr setup\` to install one)`, `ffmpeg: MISSING (run \`playr setup\` to install one)`, `vpn route: not present` |
| `playr doctor --json` (empty PATH) | 0 | Valid JSON with `found: false` and null bin/kind/version |
| `playr setup` (tools present) | 0 | `yt-dlp: yt-dlp (system) 2026.12.14.235905`, `ffmpeg: ffmpeg (system)` (no version) |
| `playr setup` (missing ffmpeg, loopback archive URL) | **0** | `ffmpeg: MISSING (could not provision a managed copy: failed to download ffmpeg: ...; install ffmpeg manually for merging support)` on stdout, still success |
| `playr setup` (missing yt-dlp, loopback URL) | 1 | `playr: downloading yt-dlp ...` then `playr: failed to download yt-dlp: ... Connection refused` |
| `playr --ytdlp-bin /nonexistent/yt-dlp setup` | 1 | `yt-dlp is not installed; needed to resolve web pages (try --no-ytdlp for direct URLs)` |
| `playr https://example.com/watch?v=1` (empty PATH, `PLAYR_NO_AUTO_DOWNLOAD=1`) | 1 | Same `yt-dlp is not installed ... (try --no-ytdlp ...)` |
| `playr --player definitely-not-a-player-stage5 README.md` | 1 | `player not found: definitely-not-a-player-stage5 (try --player mpv)` |
| `playr` (no arguments) | 2 | `nothing to play` plus example usage |
| `playr https://example.com/porn/video.mp4` | 3 | `blocked by adult-content filter: "porn video.mp4" from example.com` + strict family-safe mode note |
| `PLAYR_BLOCKED_SOURCES=blocked.example playr https://blocked.example/watch` | 3 | `blocked by adult-content filter: source "blocked.example"` |
| `playr --allow-adult https://example.com/porn/video.mp4` (no admin env) | 3 | Still blocked; matches help text |
| `playr --vpn-iface definitely-not-a-vpn-stage5 magnet:?xt=urn:btih:...` | 2 | `VPN is not connected: no definitely-not-a-vpn-stage5 interface found` + connect/pin/`--allow-no-vpn` hint |
| `/usr/bin/ffmpeg --version` | **8** | Prints version banner then `Unrecognized option '-version'.` on stderr |
| `/usr/bin/ffmpeg -version` | 0 | Prints version banner |

## Findings (all unfixed and approval-gated)

### FR-1 (Medium) `ffmpeg` version probe fails with ffmpeg 9.1

- Files: `crates/playr/src/tools/paths.rs:86-104` (`probe_version` always runs
  `--version`, requires success status), `crates/playr/src/run/doctor.rs:89-103`
  (`ffmpeg.version` from that probe), `crates/playr/src/run/doctor.rs:160-172`
  (omits version when `None`), `crates/playr/src/run/setup.rs:27-46`
  (`version_suffix`), `crates/vistora/src/services/system/diagnostics_service.rs:206`
  (`ffmpeg_version = tools::probe_version("ffmpeg")`),
  `crates/vistora/src/pages/settings/general.rs:74-78` (renders `Not detected`).
- Observed: this host's ffmpeg n9.1 exits 8 for `--version` (banner then
  `Unrecognized option '-version'.`); `-version` exits 0. `playr doctor` prints
  `ffmpeg: ffmpeg (system)` with no version, JSON has `ffmpeg.version: null`, and
  `playr setup` omits the ffmpeg version. The VISTORA Settings Diagnostics row
  for ffmpeg shows `Not detected` whenever the version is `None`.
- Impact: first-run users and support see ffmpeg as installed in `playr doctor`
  but not detected in VISTORA diagnostics; version details and troubleshooting
  are missing. `probe_version` is re-exported as `playr::backend::tools::probe_version`
  (`crates/playr/src/backend.rs:178-181`), so keeping its signature is safe.
- Proposed fix (approval-gated): make the version flag tool-aware (use
  `-version` for ffmpeg, keep `--version` for yt-dlp) or try `--version` then
  `-version` fallback; update/extend tests with a fake ffmpeg that rejects
  `--version`; verify doctor human/JSON, setup, and VISTORA diagnostics rows.

### FR-2 (Medium) `playr setup` exits 0 when ffmpeg is missing after provisioning failure

- Files: `crates/playr/src/run/setup.rs:5-26` (`setup` calls `setup_ffmpeg()`
  and returns `Ok(())`), `crates/playr/src/run/setup.rs:27-43`
  (`setup_ffmpeg` prints `ffmpeg: MISSING (...)` and returns `()`), caller
  `crates/playr/src/run.rs:43`.
- Observed: with no ffmpeg and a failing loopback archive URL, `playr setup`
  printed the MISSING message to stdout and exited 0.
- Impact: onboarding scripts or users can treat setup as successful while the
  required ffmpeg/ffprobe tools for merging/remux/streaming are absent; the next
  download or remux fails later.
- Proposed fix (approval-gated): return a failure from `setup_ffmpeg` and make
  `playr setup` exit non-zero (or documented distinct code) when ffmpeg remains
  missing after a provisioning attempt; add a test for missing ffmpeg with both
  successful and failed provisioning. (Runtime error message text change is also
  approval-gated if the `MISSING` wording changes.)

### FR-3 (Medium) VISTORA boot and state-lock errors are only a 3-second toast

- Files: `crates/vistora/src/app_boot.rs:166` maps `profile_boot_error` to
  `StatusMessage::error`; `crates/vistora/src/app.rs:205-230` shows it and
  schedules auto-dismiss; `crates/vistora/src/app_helpers.rs:38`
  (`STATUS_TOAST_DURATION = 3s`); `crates/vistora/src/state/profiles_state/boot.rs:122-134`
  builds the lock error text; `crates/vistora/src/app_boot.rs:95-105` skips
  history/downloads/library/diagnostics/trending loads when boot is blocked;
  `crates/vistora/src/app_render/overlays.rs:266-282` gates content only for a
  PIN gate, not for boot errors. UI test
  `crates/vistora/src/app_profiles/tests.rs:354-398` asserts the error appears as
  a status message.
- Impact: startup problems such as another process holding the state lock,
  an unwritable state directory, or invalid `PLAYR_PROFILE`/canonical profile
  value show the normal empty shell with writes silently blocked; after 3
  seconds the only explanation disappears. This is the first thing a new user
  or launching user sees when the app cannot use its state.
- Proposed fix (approval-gated): render a persistent boot-error panel/overlay
  (like the PIN gate) with the message and recovery actions (close the other
  process / Retry / check `PLAYR_PROFILE` or state-directory path); keep it
  visible until dismissed; add UI test and screenshot. Note H4/3f-3 remain
  separate approval-gated security fixes in `STATUS.md`.

### FR-4 (Medium) Library-folder empty states point to a page without folder editing

- Files: `crates/vistora/src/pages/home_sections.rs:231-241` ("Add folders
  under Local Library (or set PLAYR_LIBRARY)..."), `crates/vistora/src/pages/explore/local.rs:102-113`
  ("Add folders in Local Library..."), `crates/vistora/src/pages/tv_shows/local.rs:257-264`
  ("Add folders with episode files ... under Local Library..."), and
  `crates/vistora/src/pages/library.rs:84-95` ("No library folders resolved. Set
  PLAYR_LIBRARY or place films in ~/Videos, ~/Movies or ~/Downloads."). The
  folder input lives in Settings: `crates/vistora/src/pages/settings/general.rs:95-120`
  (`Library folders`), reachable from the Settings frame's `Local folders`
  `MANAGE` pill (`crates/vistora/src/pages/settings/section.rs:342-353`).
  Local Library has only `Duplicates`/`Rescan` actions
  (`crates/vistora/src/pages/library.rs:96-119`) plus a `MANAGE SOURCES` button
  that navigates to `Page::Settings` without scrolling to the folder row
  (`crates/vistora/src/pages/library/highlights.rs:153-160`).
- Impact: a first-run user sees "Add folders under/in Local Library", lands on
  the Local Library page, and has no add-folder control there; they must find
  `MANAGE SOURCES` or Settings -> Library folders, and the Settings page opens
  at the top, not on the Library section. The default folder locations are also
  omitted from the Home/Explore copy.
- Proposed fix (approval-gated): change empty-state copy to name
  `Settings -> Library folders` (and the default scanned folders or
  `PLAYR_LIBRARY`); make the empty-state action and `MANAGE SOURCES` navigate
  to Settings and scroll/focus the Library folders row (anchor already exists at
  `pages/settings/general.rs:108-112`); update tests for the copy.

### FR-5 (Low) `playr doctor` output and schema gaps

- Files: `crates/playr/src/run/doctor.rs:140-201` (human text),
  `crates/playr/src/run/doctor.rs:204-242` (JSON), `DoctorVpn.interface_up` at
  `crates/playr/src/run/doctor.rs:53` but not emitted at `:224-232`;
  `"player": { ..., "version": None::<String> }` at `:210`.
- Observed: JSON reported
  `"failure":"IPv4 route for 1.1.1.1 uses wlp59s0, which does not match a VPN interface"`
  while human output printed only `vpn route: not present`, hiding the route
  detail. JSON includes `playr_version` and `features.embedded_torrent` that the
  human view omits; JSON lacks `interface_up`; `player.version` is always null;
  no `ffprobe` or libmpv runtime check is reported (requirements include both,
  `docs/REFERENCE.md:177-187`); `player: vlc (not found)` has no install/hint
  text while the runtime error says `(try --player mpv)`.
- Impact: first-run troubleshooting is more confusing than the JSON data; users
  with a configured route but not on VPN cannot tell why `playr doctor` says
  "not present", and missing ffprobe/libmpv is invisible until playback/remux.
- Proposed fix (approval-gated): include the failure detail in the human
  `not present` branch, include the up-interface status in JSON, add human
  version/feature or document the intentional difference, check `ffprobe` and
  report libmpv availability (or document that doctor covers core tools only),
  and add a hint for missing players. Update doctor snapshot/unit tests with any
  output change. `doctor` always exiting 0 is documented
  (`docs/REFERENCE.md:82`) and is not proposed to change here.

### FR-6 (Low) Loopback `lo` appears as an up VPN diagnostic adapter

- Files: `crates/playr/src/embedded/vpn.rs:187-201` lists every up interface
  under `/sys/class/net` including loopback; `crates/vistora/src/pages/settings/general.rs:44-52`
  formats `Not detected (Up adapters: ...; failure)`.
- Observed: `playr doctor --json` returned `"interfaces":["lo","wlp59s0"]`,
  and `vpn_interface_up` is false even though two interfaces are listed; the
  VISTORA diagnostics row would show `Up adapters: lo, wlp59s0`.
- Impact: noisy/misleading first-run VPN diagnostics; loopback looks like a
  candidate VPN adapter.
- Proposed fix (approval-gated): exclude loopback (`lo`) from the diagnostic
  up-interface list (keep it if a legitimate `--vpn-iface lo` pin exists? or
  filter in display only); add unit test.

### FR-7 (Low) CLI-specific hints leak into VISTORA error text

- Files: `crates/playr/src/error.rs:135-143` (`PlayerMissing` -> `(try --player mpv)`,
  `YtDlpMissing` -> `(try --no-ytdlp for direct URLs)`);
  VISTORA surfaces:
  `crates/vistora/src/services/downloads_service.rs:552-568` (link download
  returns the raw error), `crates/vistora/src/app_downloads/actions.rs:170`
  -> `crates/vistora/src/app_downloads.rs:196-198,265-273` and
  `crates/vistora/src/pages/downloads/formatting.rs:180` (`Failed · ...`);
  external playback `crates/vistora/src/app_playback/external.rs:121-131`
  concatenates `Stopped “{title}”: {error} Install VLC or choose mpv in Settings.`
  where `{error}` already ends with `(try --player mpv)`.
- Impact: VISTORA users see CLI flags (`--no-ytdlp`, `--player mpv`) they cannot
  pass to the desktop app, and the missing-player sentence runs together
  (`(try --player mpv) Install VLC...`). `playr --ytdlp-bin
  /nonexistent/yt-dlp setup` also suggests `--no-ytdlp`, which does not fix
  setup.
- Proposed fix (approval-gated message changes): add VISTORA-facing mapping for
  missing tools (for example mention installing VLC/mpv, choosing the player in
  Settings, Settings -> Network -> yt-dlp binary, or running `playr setup`),
  fix the sentence punctuation, and make the `playr setup` custom-binary error
  point at `--ytdlp-bin`/`PLAYR_YTDLP`; keep CLI messages compatible or adjust
  tests. `error.rs` variants are public API (`non_exhaustive`); changing Display
  strings is behavior/message work and needs approval.

### FR-8 (Low) Storage page reports refused or unreadable caches as "Not created yet"

- Files: `crates/vistora/src/services/profile/storage_service.rs:51-74`
  (`RootCheck::Refused` and read failure return `None` from `dir_stats` /
  `matching_files_stats`), `crates/vistora/src/pages/settings/storage.rs:41-55`
  (maps `None` to `Not created yet`), `:75-88` (artwork, TVMaze, tools rows).
- Impact: when a cache path is a symlink, is not a directory, or is unreadable,
  Settings -> Storage says `Not created yet` instead of explaining the refusal;
  only clicking clear would reveal an error.
- Proposed fix (approval-gated): return a status enum (missing / ok / refused
  with reason) and show the refusal/unreadable reason in the storage rows; add
  a test for symlink/permission-refused cache roots.

### FR-9 (Low) Share dialog copy uses "Playr" capitalization

- File: `crates/vistora/src/pages/downloads.rs:294`
  (`"Playr hashes the source in memory..."`).
- Impact: inconsistent product naming in a first-use Downloads dialog ("Playr"
  vs "playr" CLI and VISTORA).
- Proposed fix (approval-gated copy change): `"VISTORA hashes..."` or
  `"playr hashes..."` consistent with chosen naming; update the corresponding
  UI test snapshot if any.

### FR-10 (Low) Settings reports "Settings saved" before the write completes

- Files: `crates/vistora/src/app_persistence.rs:474-487` sets the success
  status (`Settings saved` / `Settings saved (artwork cap kept: not a number)`)
  before `schedule_state_write` queues the background write; persistence errors
  later arrive as a 3 s status toast (`app_persistence.rs:124-145`, e.g.
  `Couldn’t save settings: {message}`; see also `app.rs:212-229`,
  `app_helpers.rs:38`).
- Impact: on a read-only or permission-denied state directory, first-run
  configuration shows success first, then a short-lived error, and changes do
  not persist. The user can easily miss the failure. (Boot-time lock/state
  errors are covered by FR-3; storage actions already show `Working…` until the
  result in `state/settings_form_state.rs:224-231`.)
- Proposed fix (approval-gated behavior/message change): wait for the settings
  write result before setting the success status, or show a saving/failed state
  and keep the error until dismissed; add tests for save failure.

### FR-11 (Low) CLI silently ignores an invalid `PLAYR_PROFILE`

- Files: `crates/playr/src/history/paths.rs:8-18` (`env_profile` parses
  `PLAYR_PROFILE`, logs only at debug level, and returns `None` on invalid
  input, so `default_history_path()` falls back to the default profile);
  `crates/vistora/src/services/profile/settings_service/store.rs:70-75` rejects
  the same invalid value with `ServiceError::Validation`; `env_profile` is also
  re-exported via `playr::backend::history::env_profile`
  (`crates/playr/src/backend.rs:74`).
- Observed: `PLAYR_PROFILE='../bad slug' target/release/playr history --json`
  exited 0 and returned `{"entries":[]}` with no stderr warning; the code path
  resolves that to the default profile's history.
- Impact: a typo in `PLAYR_PROFILE` silently uses the default profile in the
  CLI (and any frontend using `env_profile`) while VISTORA boot rejects the
  value; a user can read/write default-profile state while expecting a named
  profile.
- Proposed fix (approval-gated message/behavior change): emit a clear stderr
  warning for an invalid `PLAYR_PROFILE` in the CLI (and/or return a usage
  error), matching VISTORA's strict validation; add tests for invalid/blank
  values.

## Reviewed and clear (no change proposed)

- **CLI missing-tool guidance:** `playr doctor` tells users to run `playr setup`
  for missing yt-dlp/ffmpeg (`run/doctor.rs:153-172`); `playr setup` yt-dlp
  failure prints the download URL/error clearly (`run/setup.rs:16-22`,
  transcript probes 9-10); web-page resolution missing yt-dlp exits 1 with a
  clear message (probe 11); player missing exits 1 and names the missing binary
  (probe 12); no-argument usage exits 2 with an example (probe 13).
- **Moderation messages:** blocked URL-path and blocked-source messages are
  explicit and exit 3; `--allow-adult` without `PLAYR_MODERATION_ADMIN=1` stays
  blocked (probes 14-16); `playr --help` and `docs/REFERENCE.md:61,89-95`
  describe the rule and exit codes accurately.
- **VPN gate message:** fail-closed refusal is clear, names the wanted
  interface, and lists the three supported paths (probe 17; matches
  `docs/REFERENCE.md:69-70,124,257-279`).
- **VISTORA empty/help states:** Downloads empty state and saving path label
  (`pages/downloads.rs:161-166,923-927`; clean screenshot); no-TMDB Explore
  messaging (`pages/explore/remote.rs:20-32`); Home TMDB placeholder
  (`pages/home_sections/remote.rs:84-107`); Explore remote errors and load-more
  retry (`pages/explore/remote.rs:54-121`); TV/Home empty-state visuals;
  Storage/Profiles/Diagnostics/Playback/Capture/Shortcuts help copy is detailed
  and matches the code paths checked; PIN gate/panel/help copy explains the
  threat model and lock/reset behavior (`pages/settings/pin.rs:16-53,89-135`,
  `pages/settings/profiles.rs:17`; existing PIN security proposals H4, M5, 3f-1
  to 3f-4 remain approval-gated in `STATUS.md`).
- **VISTORA diagnostics/reporting details:** `Settings -> Diagnostics` reports
  WebView build outcome, torrent live status, moderation cache, watch history
  and watchlist paths (`services/system/diagnostics_service.rs:50-83,124-155`,
  `pages/settings/general.rs:56-92`); network help mentions active-route
  verification and false-negative caveats (`pages/settings/general.rs:18-22`).
- **Download/Storage error text:** folder-creation and backup/flush errors name
  the failing action and underlying error (`services/downloads_service/paths.rs:191-197`,
  `app_profiles/storage.rs:74-80,136-152`); clear/sweep reports include failed
  removals (`app_helpers.rs:185-196`); refusing symlink/non-directory storage
  roots is explicit when an action runs (`services/profile/storage_service.rs:130-139`).
- **Config/state paths:** `docs/REFERENCE.md:142-175` and
  `packaging/README.md` match the code; README quick start now links them and
  states the first-run defaults.

## Existing findings that affect first-run (already recorded in STATUS.md)

- **H5:** synchronous engine/filesystem work on the UI thread means a first
  link download or resume, including managed tool provisioning, can freeze the
  UI; `run/setup.rs` auto-provision logs only to stderr
  (`crates/playr/src/tools/provision.rs:64`), so desktop users get no visible
  provisioning progress. Not re-proposed here; H5 remains approval-gated.
- **L14:** downloads load swallows corrupt JSON as an empty list
  (`services/downloads_service/storage.rs:294-302`), so a corrupt state file
  looks like a fresh downloads page. Already recorded.
- **H4, M5, 3f-1 to 3f-4:** PIN gate fail-open/strength/recovery issues and
  corrupt-metadata behavior; not re-proposed here. Existing STATUS entries
  include exact file/line proposals.
- **3f-3:** `state/profiles_state/boot.rs:23-24` maps profile load errors to a
  default unprotected profile; related boot-error visibility is FR-3 above.

## Not exercised live in Stage 5

- VISTORA Settings -> Diagnostics row for ffmpeg was verified by live probe of
  the underlying probe plus code path, not by clicking the Settings page in a
  real window this session; the Stage 4 real-window screenshots cover the
  player/downloads pages only.
- VISTORA boot-error toast auto-dismiss and boot-blocked empty shell were
  code-inspected and covered by the existing unit test
  `boot_lock_busy_blocks_state_writes_and_surfaces_boot_error`; no new live GUI
  screenshot was captured for a blocked boot (requires holding the state lock
  while launching; not needed for the message review).
- Permission-denied directory cases (state root, download root, cache roots)
  were reviewed from code paths rather than exercised with chmod/chown on this
  host; FR-3/FR-8 proposals include tests to add when approved.
- A live VISTORA GUI download/profile/PIN click-through is still manual per
  Stage 4/STATUS; first-run copy for those pages was reviewed from code and the
  clean empty-state screenshot.
