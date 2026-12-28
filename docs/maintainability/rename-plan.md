# Stage 3.5 rename plan: `playr` -> Visto

Status: **PLAN WRITTEN — NOT CARRIED OUT (keeping `playr`)**
Date: 2026-12-28
Repository: `playr`, branch `chore/maintainability-pass`
Related records: `temp/START.md`, `temp/playr-production-readiness.md`, `docs/maintainability/STATUS.md`, `docs/maintainability/evidence/stage3.5/availability.txt`, `docs/maintainability/evidence/stage3.5/inventory.txt`

## 1. Outcome and decision

Stage 3.5 is **not carried out**. The project keeps the `playr` package, binary, env vars, paths and docs for now.

`temp/START.md` allows the rename only when both conditions hold:

1. `visto` is confirmed free everywhere the project publishes.
2. The alias and data migration tests pass.

Neither condition is met:

- Availability is not clear (section 2). `visto` and `vistora` are absent from crates.io and PyPI, but npm has `visto` and `vistora`, GitHub users `visto` and `Vistora` exist, the checked `visto.*` domains are registered/parked or unreachable, and unauthenticated GitHub repo 404s do not prove `SupremeGard/visto` is free. Trademark clearance is the owner's responsibility and has not been checked.
- No alias binary/shim, env alias layer, state migration implementation, or alias/migration tests exist in the repository today (checkout inventory in section 8 and `evidence/stage3.5/inventory.txt`). Adding them is a prerequisite of carrying out the rename, not evidence that they pass.

Do not execute any unit below until the owner approves the plan, re-runs the availability checks immediately before work, clears trademarks, and the required tests exist and pass (section 7). The safe choice under `temp/START.md` is to keep `playr` and continue to Stage 4.

## 2. Name availability (recorded 2026-12-28)

Exact commands and full outputs: `docs/maintainability/evidence/stage3.5/availability.txt`. The checks used unauthenticated public requests with `curl --connect-timeout 5 --max-time 10`; WHOIS used `timeout 8 whois`. Results are point-in-time.

| Surface | Check | Result | Interpretation |
| --- | --- | --- | --- |
| crates.io | `GET https://crates.io/api/v1/crates/visto` | HTTP 404: ``crate `visto` does not exist`` | Free at this time |
| crates.io | `GET https://crates.io/api/v1/crates/vistora` | HTTP 404: ``crate `vistora` does not exist`` | Free at this time |
| crates.io | `GET https://crates.io/api/v1/crates/playr` | HTTP 200: existing crate, 27 versions, newest `0.21.0`, updated 2026-11-18 | Current published name is taken by this project |
| GitHub repo | `GET https://api.github.com/repos/SupremeGard/visto` | HTTP 404 (`Not Found`) | **Not proof of availability** (unauthenticated 404s also cover private repos; the same API returns 404 for the known local remote `SupremeGard/playr`) |
| GitHub repo | `GET https://api.github.com/repos/SupremeGard/vistora` | HTTP 404 | Same limitation |
| GitHub repo | `GET https://api.github.com/repos/SupremeGard/playr` | HTTP 404 via unauthenticated API; local remote is `https://github.com/SupremeGard/playr.git` | Confirms 404 is ambiguous here |
| GitHub user | `GET https://api.github.com/users/visto` | HTTP 200, login `visto`, id `7001228` | Taken |
| GitHub user | `GET https://api.github.com/users/vistora` | HTTP 200, login `Vistora`, id `82969910` | Taken (GitHub logins are case-insensitive) |
| GitHub org | `GET https://api.github.com/orgs/visto`, `/orgs/vistora` | Both HTTP 404 | No org with these names found; repo/user checks above still block |
| npm | `GET https://registry.npmjs.org/visto` | HTTP 200: `latest` `0.0.0`, description `WIP`, 1 version | Taken |
| npm | `GET https://registry.npmjs.org/vistora` | HTTP 200: `latest` `1.0.9`, "Vistora game server", 10 versions | Taken |
| PyPI | `GET https://pypi.org/pypi/visto/json` | HTTP 404 | Free at this time |
| PyPI | `GET https://pypi.org/pypi/vistora/json` | HTTP 404 | Free at this time |
| Domain | `visto.io` DNS, WHOIS, HTTP/HTTPS | DNS resolves; WHOIS creation 2022-03-15, expiry 2028-03-15, Network Solutions; HTTP/HTTPS 200 parked "lander" page | Registered and parked; unavailable |
| Domain | `visto.app` DNS, WHOIS, HTTP/HTTPS | DNS resolves; HTTP 301 -> HTTPS 200 parking page; WHOIS failed (this host cannot resolve `whois.nic.app`) | Registered/parked; unavailable |
| Domain | `visto.com` DNS, WHOIS, HTTP/HTTPS | DNS resolves; WHOIS creation 1997-06-13, expiry 2027-06-12, Markmonitor; HTTP 301 to Markmonitor domain inquiry; HTTPS timed out (curl exit 28) | Registered; unavailable |
| Domain | `visto.dev` DNS, WHOIS, HTTP/HTTPS | DNS resolves; HTTP and HTTPS timed out (curl exit 28); WHOIS failed (this host cannot resolve `whois.nic.dev`) | In use/reachable? Not shown free; unavailable |
| Trademark | Manual/legal search | Not checked | Owner's job; required before any carry-out |

**Conclusion:** keep `playr`. The packagist/registry blanks (crates.io/PyPI) do not offset npm/GitHub/domain conflicts; and with no alias/data migration code or tests, the second carry-out gate fails too.

## 3. Target naming and frozen identities

Target when a future rename is approved and gated:

| Item | Current | Future target | Decision / note |
| --- | --- | --- | --- |
| Workspace member folder | `crates/playr` | `crates/visto` | Move all 190 tracked files; update root workspace members/default-members |
| Crate/package/lib name | `playr` (package, library crate) | `visto` | Update `Cargo.toml` name, `Cargo.lock`, docs.rs URL, package metadata |
| Core binary | `playr` | `visto` | Canonical command `visto`; add legacy `playr` bin alias (section 4.1) |
| Core facade path | `playr::backend` | `visto::backend` | 439 occurrences in 107 files; VISTORA uses this path exclusively for core access |
| CLI command name/help/usage/errors | `playr` | `visto` | clap `name`, about text, `playr:` prefixes, `Error` messages, `doctor` text; snapshot updated |
| CLI `doctor --json` field | `playr_version` | `visto_version` | Emit both `visto_version` and legacy `playr_version` with the same value through the transition; update tests/docs |
| Shell completions | none shipped | n/a | Repo has no completion generation/script; if later added, generate `visto` (and document `playr` alias) |
| Desktop crate/package/binary | `crates/vistora`, package/lib/binary `vistora` | unchanged | VISTORA keeps its name |
| Desktop app identity (macOS) | `CFBundleIdentifier = com.playr.vistora` | **keep unchanged** | Frozen compatibility identifier to preserve upgrades/notifications; do not break installs |
| AppStream identity | `io.github.SupremeGard.playr.vistora` | **keep unchanged** | Frozen compatibility identifier; may be revisited only with an explicit ID-migration plan |
| Desktop entry | `Exec=vistora`, `Name=VISTORA`, `StartupWMClass=vistora`, `Icon=playr` | `Exec`/name stay; **keep icon name** | Keep `packaging/playr.svg` and `Icon=playr` as a frozen compatibility asset in Stage 3.5; optional cosmetic rename later needs icon migration |
| Desktop package metadata | `VISTORA: ... front-end for playr`, `playr engine` prose | `front-end for Visto`, `Visto engine` | Text-only update; IDs/icon stay |
| Repository URL | `https://github.com/SupremeGard/playr` | coordinate with owner | Only update to a new GitHub repo URL after the owner renames the repo; do not guess or pre-create it |
| docs.rs URL | `https://docs.rs/playr` | `https://docs.rs/visto` | Update when publishing `visto` |
| Backups | `app: "playr"`, default `playr-backup.json` | `app: "visto"`, default `visto-backup.json` | Import accepts both tags (section 5.4) |
| State root | `<state>/playr` | `<state>/visto` | Migrate/copy + legacy fallback (section 5.3) |
| Data root | `<data>/playr/tools` | `<data>/visto/tools` | Canonical writes; legacy read fallback |
| Cache root | `<cache>/playr/artwork` | `<cache>/visto/artwork` | Canonical writes; legacy read fallback |
| Downloads root | `~/Downloads/Vistora` | unchanged | VISTORA name unchanged; never move downloaded media/folders |
| VLC extension | `packaging/vlc/playr.lua`, `PLAYR_BIN`, `PLAYR_LUA_SRC`, installs `playr.lua` | `packaging/vlc/visto.lua`, `VISTO_BIN`, `VISTO_LUA_SRC`, installs `visto.lua` | Keep legacy env aliases and never delete existing `playr.lua` (section 5.5) |
| Environment vars | `PLAYR_*` | `VISTO_*` (and `PLAYR_VISTORA_*` -> `VISTORA_*`) | Aliases + precedence in section 5.2 |
| Temp/thread names | `playr-*` prefixes | `visto-*` (core) / `vistora-*` (VISTORA-only) | Cleanup recognizes old `playr-*` names for aged leftovers (section 5.5) |

## 4. Scope: every place `playr` appears that changes in a future rename

### 4.1 Workspace, crate, binary, Rust API, CLI

- `Cargo.toml`: `members = ["crates/playr", "crates/vistora"]` -> `["crates/visto", "crates/vistora"]`; `default-members = ["crates/playr"]` -> `["crates/visto"]`; comments/URLs; `workspace.package.repository` coordinated as above.
- `crates/playr/` -> `crates/visto/`: `Cargo.toml` package name/description/keywords/documentation URL (`https://docs.rs/visto`), `readme` symlink and `README.md`, `LICENSE`, `THIRD_PARTY_NOTICES.md`, `licenses/` symlinks stay relative to root; sources/tests move with folder. `crates/visto/Cargo.toml` comments mentioning `crates/playr` update.
- `crates/vistora/Cargo.toml`: description `front-end for playr` -> `front-end for Visto`; dependency `playr = { version = "1.9.0", path = "../playr", features = ["frontend-api"] }` -> `visto = { version = "1.9.0", path = "../visto", features = ["frontend-api"] }` (or renamed dependency alias only if needed); workspace lock updated.
- Binary target: `crates/playr` currently has implicit `playr` binary from `src/main.rs`. Future manifest declares explicit `[[bin]] name = "visto"` (`src/main.rs` or shared entry) plus `[[bin]] name = "playr"` alias wrapper (`src/bin/playr.rs`) sharing one entry point so behavior/exit codes cannot drift. `playr` alias stays tested and installed (section 5.1).
- Imports/docs/examples:
  - `crates/playr/src/main.rs`, doctests in `media.rs`, `player.rs`, `util.rs`, and `run/*` tests: `playr::...` -> `visto::...`.
  - `crates/vistora/src/**` and `tests/**`: `playr::backend` -> `visto::backend` everywhere. Inventory: 360 occurrences in 95 `crates/vistora/src` files, 2 in 1 test file, plus 10 occurrences in 4 `crates/playr/src` files (docs/main); `crates/vistora` has 96 files with `playr::` and 158 files with actual `playr|PLAYR_` references (159 grep matches include the `crates/vistora/assets/vendor/hls/hls.min.js` `playready` false positive). No non-backend `playr::` paths exist in VISTORA; use that invariant in the guard.
  - `crates/vistora/src/services/profile/state_lock.rs`: `pub(crate) use visto::backend::state_lock::...`; backend facade unchanged in shape.
- CLI surface in `crates/playr/src/cli.rs`, `error.rs`, `main.rs`, `run/*.rs`:
  - clap `name = "playr"` -> `"visto"`; `long_about` prose `playr checks...` -> `visto checks...`; `FindArgs` doc `playr find`; `Backup` doc/help.
  - error/usage messages: `nothing to play ... playr "film title"`, `playr "show s01e01"`, `playr does not guess...`, `nothing for playr to hand to VLC`, `another playr process is using...` -> `visto`; runtime stderr prefixes `playr:` -> `visto:` in `main.rs`, `run.rs`, `run/catalog.rs`, `run/find.rs`, `run/serve.rs`, `run/record.rs`, `run/moderation.rs`, `tools/provision.rs`, `embedded/session/start/setup.rs`; logging filter default `playr={level}` -> `visto={level}` (`main.rs`, `crates/vistora/src/lib.rs`); `EnvFilter::try_from_env("PLAYR_LOG")` alias-aware.
  - `run/doctor.rs`: `DoctorReport::playr_version` -> `visto_version`; JSON emits `visto_version` (decision: also keep legacy `playr_version` alias key; update `setup_doctor` tests); text commands `playr setup` -> `visto setup`.
  - `run/setup.rs` / `run/serve/magnet.rs` test `Cli::parse_from(["playr", ...])` updates; `cli/tests.rs`; `error/tests.rs`; `tests/cli/*` helper `Command::cargo_bin("playr")` -> `visto`, add alias binary test helper; `tests/snapshots/cli__help_output.snap` (`playr` appears in long_about and Usage line); `tests/cli/common.rs` helper names and `PLAYR_TEST_LOG` env (canonical `VISTO_TEST_LOG` with legacy support); temp cleanup filter `playr-` recognizes legacy and new.
  - No shell completion artifacts exist today; no action unless added later.

### 4.2 Environment variables (`PLAYR_*`)

Mapping rule:

- Names starting `PLAYR_VISTORA_` become `VISTORA_` + suffix (desktop app keeps Vistora).
- Other names starting `PLAYR_` become `VISTO_` + suffix.
- Existing non-`PLAYR_` names (`TMDB_API_KEY`, `VISTORA_REDUCE_MOTION`, XDG vars, `PATH`, etc.) are unchanged.
- Historical removed names that appear only in `CHANGELOG.md` (`PLAYR_BITPLAY`, `PLAYR_CURL`, `PLAYR_FLARESOLVERR`, `PLAYR_X1337_BASE`) get no alias; `PLAYR_` and `PLAYR_SUB_` are doc placeholders, not variables.

Active/production and compatibility names (full grep in `evidence/stage3.5/inventory.txt`; 56 raw `PLAYR_*` tokens incl. 2 doc placeholders):

| Old (legacy alias accepted) | New canonical | Read by / locations |
| --- | --- | --- |
| `PLAYR_LOG` | `VISTO_LOG` | `crates/playr/src/main.rs`, `crates/vistora/src/lib.rs`, `Cargo.toml` comment, `docs/REFERENCE.md` |
| `PLAYR_PROFILE` | `VISTO_PROFILE` | `crates/playr/src/history/profile.rs`, `crates/vistora/src/services/profile/settings_service/store.rs`, `services/system/error.rs`; tests/docs |
| `PLAYR_LIBRARY` | `VISTO_LIBRARY` | `crates/playr/src/library/dirs.rs`, `cli.rs` help, VISTORA settings/pages, docs |
| `PLAYR_MODERATION_ADMIN` | `VISTO_MODERATION_ADMIN` | `crates/playr/src/moderation.rs`, `cli.rs`, VISTORA settings/help/tests, docs |
| `PLAYR_NO_AUTO_DOWNLOAD` | `VISTO_NO_AUTO_DOWNLOAD` | `crates/playr/src/tools/paths.rs`, docs/tests |
| `PLAYR_BLOCKED_SOURCES` | `VISTO_BLOCKED_SOURCES` | `crates/playr/src/moderation.rs`, docs |
| `PLAYR_NSFW_ENDPOINT`, `PLAYR_NSFW_API_KEY`, `PLAYR_NSFW_THRESHOLD` | `VISTO_NSFW_*` | `crates/playr/src/moderation_provider.rs`, docs |
| `PLAYR_YTDLP` | `VISTO_YTDLP` | clap env in `crates/playr/src/cli.rs`, `tools/spec.rs`; docs |
| `PLAYR_VPN_IFACE` | `VISTO_VPN_IFACE` | clap env in `cli.rs`, docs |
| `PLAYR_SUB_LANG`, `PLAYR_SUB_PICK` | `VISTO_SUB_LANG`, `VISTO_SUB_PICK` | clap env in `cli.rs`, docs |
| `PLAYR_TMDB_API_KEY`, `PLAYR_TMDB_API` | `VISTO_TMDB_API_KEY`, `VISTO_TMDB_API` | VISTORA metadata api key/model; docs/packaging README |
| `PLAYR_WIKIPEDIA_API` | `VISTO_WIKIPEDIA_API` | VISTORA metadata poster |
| `PLAYR_TORRENT_DISCOVERY` | `VISTO_TORRENT_DISCOVERY` | VISTORA `services/profile/settings_service/discovery.rs` |
| `PLAYR_ARCHIVE_API`, `PLAYR_ARCHIVE_METADATA` | `VISTO_ARCHIVE_API`, `VISTO_ARCHIVE_METADATA` | `crates/playr/src/search/http.rs`; tests/docs |
| `PLAYR_KNABEN_URL`, `PLAYR_YTS_URL` | `VISTO_KNABEN_URL`, `VISTO_YTS_URL` | `crates/playr/src/knaben.rs`, `torrent.rs`; tests/docs |
| `PLAYR_YTDLP_URL`, `PLAYR_YTDLP_SHA256`, `PLAYR_FFMPEG_ARCHIVE_URL`, `PLAYR_FFMPEG_SHA256` | `VISTO_*` equivalents | `crates/playr/src/tools/spec.rs`; tests |
| `PLAYR_TVMAZE_API`, `PLAYR_TVMAZE_CACHE_DIR` | `VISTO_TVMAZE_API`, `VISTO_TVMAZE_CACHE_DIR` | `crates/playr/src/tvmaze.rs`, `tvmaze/cache.rs`; tests |
| `PLAYR_VISTORA_NATIVE_PLAYER` | `VISTORA_NATIVE_PLAYER` | `crates/vistora/src/{lib,app_boot,player_backend,...}.rs`, settings/diagnostics UI, docs/tests |
| `PLAYR_VISTORA_PRESENTATION` | `VISTORA_PRESENTATION` | `crates/vistora/src/{lib,app_boot,player_backend,player_backend/native/mod}.rs`, docs |
| `PLAYR_VISTORA_WAYLAND` | `VISTORA_WAYLAND` | `crates/vistora/src/{lib,pages/settings,...}.rs`, docs |
| `PLAYR_VISTORA_HWDEC` | `VISTORA_HWDEC` | `crates/vistora/src/app_boot.rs`, `player_backend/native/{render,tests}.rs`, docs |
| `PLAYR_VISTORA_DOWNLOAD_DIR` | `VISTORA_DOWNLOAD_DIR` | `crates/vistora/src/services/downloads_service.rs`, download tests, docs |
| `PLAYR_VISTORA_OPENSUBTITLES_KEY`, `PLAYR_VISTORA_OPENSUBTITLES_URL` | `VISTORA_OPENSUBTITLES_*` | `crates/vistora/src/services/playback/subtitle_search_service.rs`, pages/state, docs |
| `PLAYR_INSTALL_BASE_URL`, `PLAYR_INSTALL_DIR`, `PLAYR_VERSION` | `VISTO_INSTALL_BASE_URL`, `VISTO_INSTALL_DIR`, `VISTO_VERSION` | `scripts/install.sh`, `scripts/test_installers.py`, `docs/REFERENCE.md` |
| `PLAYR_BIN` | `VISTO_BIN` | `packaging/vlc/playr.lua` -> `visto.lua`, VLC tests/docs |
| `PLAYR_LUA_SRC` | `VISTO_LUA_SRC` | `packaging/vlc/install.sh`, `test_installers.py`, VLC docs |
| `PLAYR_TEST_LOG`, `PLAYR_TEST_YTDLP_LOG` | `VISTO_TEST_LOG`, `VISTO_TEST_YTDLP_LOG` | CLI test harness/scripts; update repo tests, legacy fallback optional for external harnesses |
| `PLAYR_TEST_ARTWORK_HOOK`, `PLAYR_TEST_ARTWORK_DELAY_MS`, `PLAYR_TEST_ENRICH_HOLD_FILE`, `PLAYR_TEST_EMBEDDED_*`, `PLAYR_TEST_DIRECT_REMOTE_PROBE*`, `PLAYR_TEST_LOCAL_DIRECT_PROBE_*` | `VISTO_TEST_*` equivalents | VISTORA test seams (`embedded_html_test_hook.rs`, `artwork_service/download.rs`, `enrichment_test_hook.rs`) and UI tests; update tests |

Remove the old clap `env = "PLAYR_*"` attributes in favor of canonical `env = "VISTO_*"` plus a shared compatibility resolver so legacy names keep working. User-facing docs list canonical names and note legacy aliases; tests cover both.

### 4.3 State, profiles, data, cache, downloads, locks, backups

Current state root resolution (`crates/playr/src/history/paths.rs`): `XDG_STATE_HOME` when absolute (relative ignored with debug log), else `$HOME/.local/state`; relative fallback `playr/...` when no home/state env. State subdir is `playr` everywhere:
`crates/playr/src/history/paths.rs` lines 26/36/49; `state_lock.rs` lines 9-10; `backup.rs` line 88; `history.rs`/`run/*`; VISTORA derives state dir through `services/dto.rs::state_dir_at` -> `history_path_for_profile`, and a few direct literals (`services/dto.rs:81` fallback, `services/profile/settings_service/paths.rs` test, test support).

Files under `<state-root>/playr/` (default profile) or `<state-root>/playr/profiles/<slug>/` (named profiles) that migration must preserve:

- `profile.json` (display name, avatar, created_at, optional `pin_phc`; never parse/rewrite during migration; bytes and permissions preserved verbatim)
- `history.json` (CLI + VISTORA history, resume positions, subtitle prefs)
- `vistora-settings.json` (VISTORA settings, includes API keys; owner-only)
- `vistora-watchlist.json`, `vistora-collections.json`, `vistora-ratings.json`, `vistora-search-recents.json`, `vistora-command-recents.json`, `vistora-viewing-resume.json`, `vistora-library-index.json`, `vistora-downloads.json`
- quarantine/backup leftovers (`*.corrupt-<unix>.bak`, `profile.json.corrupt-*.bak`, etc.)
- unknown files present in the profile/state directory: copy them unchanged rather than dropping them

Global files at `<state-root>/playr/`: `blocked-sources.txt`, `moderation-reports.txt`, `tvmaze-episodes-*.json` (TVMaze default cache derives from history parent; `PLAYR_TVMAZE_CACHE_DIR` is an override and remains user-managed), `torrent-network.json`/`dht.json` (public torrent discovery state uses profile state dir), `playr-state.lock`, optional `playr-backup.json` (VISTORA default export filename), and any unknown regular files.

Other locations:

- Managed tools: `<data-root>/visto/tools` canonical; legacy `<data-root>/playr/tools` read-fallback; root resolution is `XDG_DATA_HOME`/`$HOME/.local/share`/relative `.local/share` (`crates/playr/src/tools/paths.rs`). Tools include provisioned `yt-dlp` and `ffmpeg` files/archives.
- Artwork cache: `<cache-root>/visto/artwork` canonical; legacy `<cache-root>/playr/artwork` read-fallback; resolution in `crates/vistora/src/services/metadata/artwork_service.rs` (XDG_CACHE_HOME absolute, else `$HOME/.local/cache`, else temp dir); TVMaze episode cache is in state above, not here.
- Downloads media: `crates/vistora/src/services/downloads_service/paths.rs` gives `$HOME/Downloads/Vistora` and `PLAYR_VISTORA_DOWNLOAD_DIR` override. The `Vistora` folder and every downloaded file/folder stay unchanged; JSON metadata entries keep their absolute paths.
- VISTORA services references: `crates/vistora/src/services/profile/profile_service/store/metadata.rs` (`profile.json`), `settings_service/paths.rs` (`vistora-settings.json`), `personalization/*`, `catalog/search_recents.rs`, `downloads_service.rs` (`vistora-downloads.json`), `library/library_service/index.rs`, `system/command_palette.rs`, `system/report_service.rs`, `services/playback/player_temp.rs`, `services/metadata/artwork_service.rs`, `app_profiles/test_support.rs`, and their tests. All derive from `ProfileContext::state_dir`/`path` except the direct literals found by grep; update the central path helper and every direct literal.
- State lock: `crates/playr/src/state_lock.rs` lock file `playr-state.lock` under `<state>/playr`; VISTORA acquires it before boot reads (`state/profiles_state/boot.rs`), CLI history/record acquires it per command. New file `<state>/visto/visto-state.lock`; migration lock protocol in section 5.3.
- Backups: `crates/playr/src/backup.rs` `BACKUP_APP = "playr"`, error text `expected a playr backup`, `missing "app" tag (expected "playr")`; VISTORA default export path `services/profile/storage_service/backup.rs::state_dir.join("playr-backup.json")`; CLI docs/CHANGELOG examples `playr-backup.json`.
- Temporary paths: `crates/playr/src/temp_names.rs` (`playr-{pid}-{nanos}-{seq}`, `playr-remux-*`, `playr-remux/`, `playr-torrent/`, `playr-moderation/`), `player/capture/path.rs` (`playr-mpv-`, `playr-ipc-`), `download/link.rs` (`playr-link-*`, `PLAYR` process name), `download/torrent.rs`/`share/handle.rs` (`playr-torrent-download-*`, `playr-torrent-share-*`), `embedded/range/server.rs` (`playr-range-*`), thread/test names, VISTORA `services/playback/player_temp.rs` (`playr-player-temp-*`), `services/system/report_service.rs` (`playr-report-*`). `vistora-player-*`/`vistora-subtitle-*` already use VISTORA's name and stay.
- `run/doctor.rs` reports `history: <path>` (new canonical path); `run/history_cmd.rs` uses default state dir; docs/examples state paths.

### 4.4 Documentation, changelog, validation, contributing

Active docs to update (complete path list in section 8):

- `README.md`: title, quick start commands (`playr` -> `visto`), install URL/path, `PLAYR_VISTORA_NATIVE_PLAYER`, dev commands (`-p visto`), layout/doc prose.
- `docs/REFERENCE.md`: CLI synopsis/usage examples, env table (canonical + legacy aliases), state/tools/cache paths, VLC extension details, VISTORA backend references, architecture layout, build/test commands, `docs.rs` link, install examples, `package` names.
- `docs/PACKAGING.md`: VISTORA engine references, release artifact names/binary paths, archive prefixes, icon/ID frozen notes, notices/license text.
- `packaging/README.md`: dependency name, state paths, env names, packaging assets, commands.
- `CONTRIBUTING.md`: crate name/commands, workspace layout.
- `docs/VALIDATION.md`: active verification matrix/commands (`cargo ... -p visto`, clippy/test/doc commands, install checks); dated historical validation entries keep old names as history (do not rewrite history).
- `docs/dependencies.md`: workspace/crate names, commands, env names, pinned-dependency notes.
- `docs/vistora-architecture.md`: architecture diagrams/paths (`crates/visto/src`), backend imports `visto::backend`, lock path, state paths, env names, package dependency path/name, guard rules, API notes.
- `CHANGELOG.md`: keep all historical entries verbatim; append a new top entry describing the rename, alias/migration compatibility, frozen VISTORA IDs/icon, and release notes.
- `LICENSE` (`Copyright (c) 2026 playr contributors`) and `THIRD_PARTY_NOTICES.md` (generated direct/transitive crate list + prose, `playr and VISTORA are licensed...`, `vistora depends on the workspace crate playr 1.9.0`, `### playr 1.9.0`): decide copyright/notice wording (owner sign-off) and regenerate notices with `scripts/generate_third_party_notices.py` after workspace rename.
- `deny.toml` comment, `size-budget.toml` comment, `.gitignore` `/playr/` (check target directory ignore; update if rename creates `visto` path; don't break ignored local dirs), `scripts/size-budget.py` comment, `packaging/vlc/README.md`, `packaging/vlc/playr.lua` descriptor/comments, `docs/best-of-two-plan.md`/`docs/libmpv-gpui-spike.md`/`docs/sync-design.md` (historical design docs: update live links/names where referenced or mark historical; do not rewrite technical history). `docs/maintainability/STATUS.md` and dated `docs/maintainability/evidence/**` are historical records; leave past evidence as-is, add a new stage record/verification.

### 4.5 CI, release workflows, artifacts, installers, packaging

- `.github/workflows/ci.yml` (17 `playr` lines): all package commands `-p playr` -> `-p visto` (clippy matrix lines 48/51/54/57, tests 60/63/66/118, docs 124/129, release build 134, MSRV 156, Linux comment 162, Windows tests/clippy 180/183, macOS clippy/tests 202/205). GUI isolation check uses `--workspace --exclude vistora` (no `playr` string); architecture guard/size-budget/packaging/installer/lua jobs unchanged commands but their Python fixtures/scripts update. Add steps for new compatibility/migration test suites if not already covered by cargo tests.
- `.github/workflows/release.yml` (7 lines): build `-p visto`; package binary path `target/<target>/release/visto[.exe]`; dist asset `visto-<version>-<target>[.exe]`; upload artifact name `visto-<version>-<target>`; download pattern `visto-*`; comments/prose. Alias delivery per section 5.1; release workflow tests/script checks update.
- `scripts/install.sh`: asset naming/URL, install path `visto`, alias `playr` creation, `VISTO_VERSION`/`VISTO_INSTALL_BASE_URL`/`VISTO_INSTALL_DIR` canonical with legacy aliases, messages/`cargo install` hint `--package visto`, `--path crates/visto`, temp file prefix.
- `scripts/test_installers.py`: fixture binary/asset names, env vars, alias assertions, VLC installer expectations (`visto.lua`, `VISTO_LUA_SRC`, legacy `PLAYR_LUA_SRC`).
- VISTORA packaging: `scripts/package-vistora.py` (crate metadata? `vistora` binary unchanged; `packaging/playr.svg` copied; `CFBundleIdentifier com.playr.vistora`; archive names remain `vistora-*`), `scripts/verify-vistora-archive.py` (`playr.svg`, Linux members; binary `vistora`), `packaging/vistora.desktop` (`Icon=playr` frozen; Name/Exec unchanged), `packaging/vistora.metainfo.xml` (id frozen, homepage URL coordinated, prose `playr engine` -> `Visto engine`), `packaging/playr.svg` (frozen asset; optional future branding), `packaging/README.md`, `docs/PACKAGING.md`; VISTORA archive prefixes stay `vistora-*`/`vistora-native-*`, so no archive rename for desktop; its workflow already uses `-p vistora` (0 `playr` references). `THIRD_PARTY_NOTICES.md` regenerate.
- Helper scripts/tests:
  - `scripts/check_architecture.py`: `CORE_PREFIX = "crates/playr/src/"` -> `crates/visto/src/`; `ALLOWED_UI_BACKEND_CALL = "playr::backend::normalize"` -> `visto::backend::normalize`; `GUARDED_MEMBER_DIRS` `crates/playr` -> `crates/visto`; lexer import name; `playr_boundary_hit` token prefix (`("playr",)` -> `("visto",)` plus decide whether legacy `playr` alias wrapper is allowed/ignored); core alias guard, core->VISTORA reference checks; legacy `playr_vistora` token removal/handling; tests in `scripts/test_check_architecture.py` (71 lines: fixture paths, allowed import strings, `name = "playr"` manifests, expected diagnostics) update to `visto` and adjust legacy-token tests.
  - `scripts/size-budget.py` comment; `scripts/test_size_budget.py` fixture paths if any (currently 0 playr refs; check `crates/vistora` only; plan updates if fixtures add visto).
  - `scripts/package-vistora.py`, `scripts/verify-vistora-archive.py`, `scripts/test_packaging.py` (13 lines: `com.playr.vistora`, `playr.svg`, workspace package name fixture `playr`, notices block `| playr |`).
  - `packaging/vlc/test_extension.lua`, `test_json.lua` (`dofile(dir .. "/playr.lua")`, `resolve_playr`, `PLAYR_BIN`, paths).
  - `temp/` files are operator-provided instructions: do not edit.
- `docs/maintainability/evidence/stage3.5/inventory.txt` contains every tracked path matching `playr|PLAYR_`, exact command output, and the env var-to-file map.

## 5. Compatibility design

Compatibility is not optional; the rename is complete only if all existing behavior/data access paths still work.

### 5.1 `playr` binary/command alias

- In `crates/visto/Cargo.toml` declare both binaries:
  - `visto` (default/canonical; package's lib/bin identity),
  - `playr` alias target in `crates/visto/src/bin/playr.rs` (or shared entry module) that calls the exact same entry point (arg parsing, logging, SIGPIPE reset, `run`, exit-code mapping) as `visto`. Keep the unsafe SIGPIPE block in one place; both binaries must be byte-behavior equivalent except `argv[0]`/canonical help text.
- `cargo install --path crates/visto` and `cargo install visto` install both `visto` and `playr` into Cargo's bin dir; test into a temporary `--root`.
- `scripts/install.sh` installs canonical `visto` into `$INSTALL_DIR` and creates/updates legacy `playr` beside it (POSIX symlink `playr -> visto` or atomic copy; choose symlink on Unix, copy only where symlink unavailable). It prints canonical + alias paths, verifies both `visto --version` and `playr --version`, and never leaves a temp file. Windows release/build instructions: ship/rename copy as `playr.exe` if aliases are distributed; document alias behavior.
- Release assets (`release.yml`): canonical `visto-<version>-<target>[.exe]`; update docs to canonical name. To preserve old asset download scripts, optionally publish a duplicate `playr-<version>-<target>[.exe]` asset for one release (decision: optional; if not published, old pinned install scripts still install old releases and new `install.sh` uses `visto-*`). Keep `.sha256` sidecars matching canonical name.
- PATH behavior: canonical command `visto`; `playr` alias resolves on PATH when installed by cargo/installer; no shell profile change. If both exist, they behave identically and share lock/state. Tests must run the alias through `$PATH`, absolute path, and via `assert_cmd`/Cargo bin lookup.
- Rust crate compatibility: VISTORA migrates to `visto::backend`. For downstream Rust users, document Cargo dependency rename (`playr = { package = "visto", ... }`) so `use playr::backend` still compiles without a second library crate. Decision: no extra `crates/playr` shim crate in this workspace (avoids a new crate and duplicated surface); revisit only if owner requires a published `playr` re-export crate. Add a compile/fixture test or documentation check for the dependency-rename pattern.
- CLI output: canonical messages/help say `visto`; the alias invokes the same code and canonical output. Do not fork behavior, parsing, exit codes, or output structure. `doctor --json` includes both `visto_version` and `playr_version` (same value) for scripts.

### 5.2 Env alias semantics and precedence

- Central helper in core (e.g. `env_compat` module, re-exported through `visto::backend` so VISTORA never duplicates logic): resolve a new name first, then legacy:
  - If the canonical env var is **present** (`var_os` returns `Some`, even if empty), use its value; ignore legacy.
  - Else if legacy var is present, use legacy value; log at debug (no noisy warning; existing behavior for empty/trimming preserved by each caller).
  - Else return `None`.
- `PLAYR_*` legacy names remain accepted after the rename for the compatibility window (do not remove in Stage 3.5). No warning on stderr by default; tests cover both names, both set with conflicting values (canonical wins), canonical set empty (canonical wins and existing empty semantics preserved), invalid legacy with valid canonical (canonical), invalid canonical with valid legacy (canonical error, no silent fallback), and unset both.
- Clap env options (`VISTO_YTDLP`, `VISTO_VPN_IFACE`, `VISTO_SUB_LANG`, `VISTO_SUB_PICK`): canonical env attribute remains; legacy fallback must be resolved without mutating global env in parallel tests. Use a small parse wrapper that inspects whether the CLI flag was supplied (e.g. `ArgMatches::value_source` or a pre-parse CLI-args scanner) and applies legacy fallback only when neither flag nor canonical env is set. Tests invoke the binary with `Command::env`.
- VISTORA boot reads (`VISTORA_NATIVE_PLAYER`, `VISTORA_PRESENTATION`, `VISTORA_WAYLAND`, `VISTORA_HWDEC`, `VISTORA_DOWNLOAD_DIR`, `VISTORA_OPENSUBTITLES_KEY/URL`, `VISTO_PROFILE`, `VISTO_LIBRARY`, metadata overrides, `VISTO_LOG`) all route through the helper; update diagnostics/settings help text to canonical names and tests to assert canonical mentions (legacy remains functional).
- `scripts/install.sh`: resolve `VISTO_VERSION` then `PLAYR_VERSION`, `VISTO_INSTALL_BASE_URL` then `PLAYR_INSTALL_BASE_URL`, `VISTO_INSTALL_DIR` then `PLAYR_INSTALL_DIR`; same present-wins/fallback rule; error/help text shows canonical names; tests both.
- VLC: `VISTO_BIN` > `PLAYR_BIN`; both empty -> sibling/PATH fallback (section 5.5); installer `VISTO_LUA_SRC` > `PLAYR_LUA_SRC` > positional? Preserve existing precedence (positional first, then env; within env canonical > legacy). Tests.

### 5.3 State/data/tools/cache migration and dual-read

Canonical new paths: state `<state-root>/visto`; profiles `<state-root>/visto/profiles/<slug>`; lock `<state-root>/visto/visto-state.lock`; tools `<data-root>/visto/tools`; artwork cache `<cache-root>/visto/artwork`. Downloads root remains `~/Downloads/Vistora`. Legacy roots are `<state-root>/playr`, `<data-root>/playr/tools`, `<cache-root>/playr/artwork`.

State migration algorithm (must be implemented in core and used before every state read/write in CLI and VISTORA boot):

1. **Resolve roots**: compute `state_root` by existing `resolve_state_home` rules; legacy = `state_root/playr`, canonical = `state_root/visto`. Keep relative fallback behavior (`playr`/`visto`) and avoid symlinked state/legacy roots; fail closed with existing containment/symlink errors.
2. **Serialize with locks**: acquire the canonical state lock (`visto/visto-state.lock` via existing `StateLockGuard` mechanism, creating canonical dir with owner-only mode). If legacy root exists, also acquire the legacy lock file (`playr/playr-state.lock`) in a way that does not overwrite/create legacy structure unnecessarily; if busy, return `StateInUse` (another old/new process is active) rather than migrating concurrently. Hold both guards for the process/command lifetime where state is used (VISTORA boot keeps state lock; CLI history/record holds for the command). Migration lock / lock ordering must be deterministic and documented; tests cover concurrent old/new locks.
3. **Fresh state** (no legacy): create canonical directory (and marker) and continue; no data moved.
4. **Legacy only** (canonical absent): create staging tree or write per-file into canonical; walk legacy recursively without following symlinks:
   - copy every regular file and directory (including all profile/state files listed in 4.3, unknown files, quarantine files, `profile.json`, `history.json`, settings, watchlist/collections/ratings/recents/library index/downloads metadata/viewing resume, blocked-sources, moderation reports, TVMaze cache, DHT/network state, backups) to a temp file in the target directory with existing safe temp semantics, fsync/close, set permissions (preserve owner-only modes; never broaden permissions), rename into place atomically;
   - preserve bytes exactly: never parse, normalize, rehash, re-quarantine, or rewrite `profile.json`/`pin_phc`, history, downloads metadata, or any JSON during migration; JSON semantics are handled later by the existing services;
   - skip lock files and any leftover migration temp files; reject symlinks/non-regular/special files with a migration error or skip-and-report (no following outside state root);
   - leave legacy tree untouched. Do not delete, rename, or chmod legacy entries.
5. **Both roots exist**: merge missing canonical files only. Existing canonical files always win (no-clobber). For each legacy path absent in canonical, copy as above; for conflicts (different bytes), leave canonical untouched, leave legacy untouched, record a conflict entry (debug/warn once and migration manifest) rather than overwrite; identical bytes skip. Never delete legacy. Do not merge stale lock files. A subsequent run is idempotent: second run makes no byte/file changes.
6. **Marker/status**: write an atomic migration marker in canonical state (e.g., `.migration-from-playr.json` with timestamp/counts/conflicts; hidden name) after successful pass. Marker is informational; idempotence must not depend on deleting data. If migration fails (I/O, permission, containment, corrupt root), abort before initializing defaults or reading partial canonical state; propagate error (VISTORA boot error/CLI error), leave legacy intact and canonical staging safe; a retry resumes missing files. Never silently map failed migration to empty/default state.
7. **Quarantine/corrupt/partial**: raw-copy corrupt files and `.corrupt-*.bak`; existing app quarantine/fail-closed behavior runs after migration unchanged (corrupt `profile.json` must stay corrupt bytes, not become default unprotected metadata). Leftover temp files from an interrupted migration are ignored/cleaned; partial canonical files that were fully renamed are reused; missing files complete on rerun.
8. **Rollback/no-loss**: legacy state remains a complete snapshot; new code writes only canonical. Rolling back the binary to old `playr` reads legacy state (new post-migration writes are not in legacy; document copying canonical back manually or via future export). No legacy data is deleted during migration, so no data loss on crash/failed migration. `profile.json`/`pin_phc`, history, profiles, watchlist, collections, ratings, recents, downloads metadata and settings are byte-preserved; VISTORA PIN unlock with the old PIN and downloads entries/folders still work.
9. **State lock file**: canonical lock is `visto-state.lock`; legacy `playr-state.lock` never copied as active lock. Error messages/path tests update to new path; holding legacy lock while new process runs stops old binary from concurrently writing legacy.

Tools/cache/other migration:

- Tools `<data>/playr/tools`: resolution prefers canonical; if canonical tool absent and legacy tool exists, use legacy path read-only (no copy; avoids duplicating large executables). Provisioning/setup always writes canonical; never delete legacy. Tests canonical only, legacy only, both (canonical wins), provisioning target, `--offline`/`PLAYR_NO_AUTO_DOWNLOAD` alias behavior.
- Artwork cache `<cache>/playr/artwork`: canonical `cache_dir()` writes canonical; lookup checks canonical first, then legacy cache file for read-only cache hit; sweeps/clears touch canonical only (never delete legacy cache). Tests path precedence, read-fallback, write canonical, sweep isolation. Cache remains disposable; no state-like loss.
- TVMaze cache: lives under state and migrates with state; `PLAYR_TVMAZE_CACHE_DIR` override (`VISTO_*` + legacy) keeps pointing at user path.
- Downloads: `~/Downloads/Vistora` and download entries unchanged; no path rewriting in `vistora-downloads.json`; test migrated metadata opens same files, delete/share plans still work, library index still sees downloads root.
- Lock/state paths in VISTORA services updated; profile/PIN/files tests migrated; any unknown files copied.

### 5.4 Backup compatibility

- Envelope currently `{"app": "playr", "version": 2, ...}` and import error messages name `playr`. Future export writes `"app": "visto"` (keep envelope schema/version unless separately versioned), import accepts both `"visto"` and legacy `"playr"` (`PLAYR`), rejects other tags with new canonical message mentioning accepted tags; legacy v1/v2 backups continue to import. Old `pin_phc` stripping/overwrite-preserve rules untouched; `pin_phc` remains absent from export and existing target PIN preserved verbatim on overwrite.
- VISTORA default export filename `playr-backup.json` -> `visto-backup.json`; importing an existing legacy `playr-backup.json` file path still works (import accepts user path; no file rename migration needed). Tests export/import round trip both tags, old backups, PIN stripping/preservation, malformed app/version.

### 5.5 VLC extension, installers, and temp cleanup compatibility

- Source: `packaging/vlc/playr.lua` -> `packaging/vlc/visto.lua`; update `M.resolve_playr` -> `M.resolve_visto` (internal function; optional compatibility alias if external scripts dofile functions, but extension is shipped self-contained), descriptor title/shortdesc/author/description to Visto (`visto search`, "Search Visto library/engines..."), `PLAYR_BIN` -> canonical `VISTO_BIN` with `PLAYR_BIN` legacy fallback, sibling resolution tries `visto` then `playr`, default PATH command `visto`; all status/error strings (`invalid JSON from visto`, etc.) update with tests.
- Installer `packaging/vlc/install.sh`: default source `visto.lua`; `VISTO_LUA_SRC` canonical, `PLAYR_LUA_SRC` legacy (positional arg first as today; env canonical then legacy); target `$dest/visto.lua`; error text `visto.lua not found`; never delete existing `playr.lua` (old extension keeps working through `playr` binary alias); docs update.
- Compatibility for existing VLC installs: existing `~/.local/share/vlc/lua/extensions/playr.lua` continues calling `playr` binary (alias installed by `cargo install`/`install.sh`, or explicit `PLAYR_BIN` path). New `visto.lua` accepts both env names and prefers sibling `visto`/`playr`; users can remove old file manually per README. No automatic deletion.
- Temp cleanup: new core prefixes `visto-*` (`visto-<pid>-...`, `visto-remux*`, `visto-torrent`, `visto-moderation`, `visto-mpv-`, `visto-ipc-`, `visto-range-*`, `visto-link-*`, `visto-torrent-download-*`, `visto-torrent-share-*`); VISTORA-owned `playr-player-temp-*` -> `vistora-player-temp-*`; `playr-report-*` -> `vistora-report-*`; VISTORA `vistora-player-*`/`vistora-subtitle-*` unchanged. Sweep recognizes both new and legacy `playr-remux`, `playr-torrent`, `playr-moderation` (and player HTML/merged-download leftovers) so pre-rename temp files age out cleanly; live sessions never deleted early; tests for both prefixes and UI storage/confirmation text.

## 6. Required tests and acceptance evidence before carrying out

These tests must exist and pass before Stage 3.5 is executed (in addition to existing suites):

1. **Alias CLI/package**
   - `cargo build -p visto` produces `visto` and `playr` binaries; `cargo install --path crates/visto --locked --root <tmp>` installs both; invoke both from PATH/absolute path; compare parsing, exit codes, representative stdout/stderr/JSON (help/version, doctor, history, backup, dry-run, error cases). Alias `playr` works with `PLAYR_*` and `VISTO_*` envs; alias tests run in CI on Linux/macOS/Windows where applicable.
   - Downstream dependency-alias fixture (`playr = { package = "visto", path = ... }`) compiles and uses `playr::backend` if documented.
   - `cargo install --git` / local path install check; docs command audit.
2. **Env alias precedence** (table-driven for every active var)
   - canonical only; legacy only; both (canonical wins); canonical empty vs legacy non-empty; legacy invalid/canonical valid and vice versa; CLI flags vs env; VISTORA boot env vars; `VISTO_PROFILE` vs legacy defaults (invalid canonical must error, not fall back); installer and VLC envs; test-only env vars updated.
3. **State migration**
   - fresh install creates canonical only; legacy-only fixture with all files/profiles/PIN/history/settings/watchlist/collections/ratings/recents/downloads metadata/library index/viewing resume/blocked/moderation reports/TVMaze cache/DHT/network/unknown/quarantine files migrates with byte-identical contents/permissions to canonical; legacy tree untouched.
   - PIN/profile preservation: `profile.json` and `pin_phc` bytes identical; PIN unlock still works; corrupt `pin_phc`/profile JSON stays corrupt (not defaulted); default and named profiles preserved; history entries/resume/PIN/security behavior unchanged.
   - both roots: canonical wins; legacy-only files copied; conflicts left untouched in both; no-clobber; second run idempotent (tree snapshot/hash unchanged).
   - interrupted/partial migration (pre-existing temp/staging files, missing subset) resumes without overwrite/loss; corrupt/truncated files copied raw; migration I/O/permission error aborts with legacy intact, no default-state fallback, no partial destructive state; symlinks/non-regular files refused/skipped safely.
   - concurrency/locks: new lock path, legacy lock busy blocks migration; concurrent old/new processes cannot migrate/write together; crash/stale lock behavior; legacy lock not copied as active.
   - rollback: reverting code/using old binary still reads intact legacy state; migration never deletes legacy.
4. **Tools/cache/downloads preservation**
   - tools canonical/legacy/both/preference/provisioning; cache canonical/legacy/both/sweep isolation; downloads folder/metadata and library index paths preserved after state migration; VISTORA service path tests (settings/profile/download/search recents/backup/diagnostics/discovery/locks) use canonical root; TVMaze cache migration and override env alias.
   - temp cleanup recognizes legacy and new prefixes, sweeps only aged entries, keeps live; UI/help/confirmation strings/tests updated.
5. **Backup**
   - export emits `app: "visto"`; import accepts `"visto"` and legacy `"playr"`; wrong/missing app errors; v1/v2 backups import; PIN stripped on export/target PIN preserved verbatim; VISTORA backup default filename `visto-backup.json`; old path import works.
6. **VLC + installers + packaging/CI**
   - Lua `test_json.lua`/`test_extension.lua` updated for `visto.lua`, `VISTO_BIN`/`PLAYR_BIN` precedence, sibling/default resolution, canonical strings; `sh -n packaging/vlc/install.sh`; installer tests source/target/env aliases/no deletion of `playr.lua`/dry-run.
   - `scripts/install.sh` canonical asset `visto-...`, checksum verification, both binaries installed, legacy env precedence, errors/messages; `sh -n scripts/install.sh`; installer tests.
   - `scripts/test_packaging.py`, notices check, `test_check_architecture.py`, `test_size_budget.py`, `verify-vistora-archive.py`, VISTORA archive tests; frozen `com.playr.vistora`/AppStream ID/`playr.svg` assertions kept intentionally and documented; VISTORA `vistora` binary/archives unchanged.
   - Updated CI/release workflow commands validated by local equivalents; full CI matrix (Linux, macOS, Windows, MSRV, feature matrices, docs, architecture, size budget, selftests, packaging, installers, Lua) green; evidence logs for all local runs and platform notes for runners unavailable here.
7. **Final verification commands** (after rename implementation, update docs `VALIDATION.md` with these)
   - `cargo fmt --all -- --check`
   - `cargo clippy -p visto --all-targets --locked -- -D warnings` (and no-default-features / frontend-api matrices from CI)
   - `INSTA_UPDATE=no cargo test -p visto --locked` plus feature matrices and doc tests
   - `cargo build -p visto --locked`, `cargo doc -p visto --no-deps --locked` with `RUSTDOCFLAGS=-D warnings`
   - `cargo tree --locked --workspace --exclude vistora --edges all ...` GUI isolation check
   - `cargo clippy/test -p vistora ...` default/native/vistora-tests matrices, UI/headless suites
   - `python3 scripts/check_architecture.py`, `python3 scripts/size-budget.py`, their selftests, `python3 scripts/test_packaging.py`, `python3 scripts/generate_third_party_notices.py --check`, `python3 scripts/test_installers.py`, `sh -n scripts/install.sh`, `sh -n packaging/vlc/install.sh`, `lua5.4 packaging/vlc/test_json.lua`, `lua5.4 packaging/vlc/test_extension.lua` (if unavailable: record BLOCKED with environment), `git diff --check`.
   - `cargo package --list -p visto` (include symlinks/README/LICENSE/notices/licenses), `cargo install --path crates/visto --locked --root <tmp>` and alias checks; publish dry-run only with owner auth/approval.
   - Availability recheck recorded in new evidence + owner trademark decision.

## 7. Sequencing and estimated commits (future execution only)

Each unit must end with the listed checks; tests and compatibility code precede or accompany visible changes so `main` stays green. Estimated 5-6 commits after approval.

1. **Compatibility primitives and migration engine (no visible rename yet)**
   - Add central env compat helper (`VISTO_*`/legacy resolver, including clap-safe path), state-root abstraction, migration engine (copy/no-clobber/atomic/lock/marker), tools/artwork legacy read fallback hooks, legacy temp cleanup predicates, backup app-tag acceptance helpers. Keep current defaults/output/paths (`playr`) and all existing behavior; add unit/integration tests for env precedence and migration engine in temp dirs; run existing full tests/fmt/clippy.
   - Rollback: revert commit, no user-visible change.
2. **Rename workspace crate/library/binary and switch VISTORA imports (mechanical identity)**
   - Move `crates/playr` -> `crates/visto`; update workspace/Cargo/lock; add canonical `visto` bin + `playr` alias bin sharing entry point; update `crates/vistora` dependency/imports to `visto::backend`; update architecture guard/selftests, size-budget fixture paths/comment, package metadata/tests, CI package commands/comments (`-p visto`), CLI clap name/help/errors/snapshot + alias tests.
   - Verify workspace build, both bins, `cargo tree` isolation, `cargo install` temp root, clippy/tests/docs/guard/size-budget/packaging tests, alias tests. Rollback: revert unit.
3. **Activate canonical state/tools/cache/env paths and migration**
   - Switch default state subdir/lock/backup app/doctor JSON/tools/cache to `visto`/`VISTO_*`/`VISTORA_*`; call migration before reads/writes in CLI/VISTORA boot; hold legacy lock; tools/cache dual-read; temp prefixes new + legacy sweep; update VISTORA direct path literals/services and tests; add full migration/env/backup/download/PIN/history test matrix; update settings help env names (or keep to unit 5 if string-only).
   - Verify cargo matrices + new tests + architecture/size-budget; rollback code prefers canonical but legacy untouched; if any migration/data-loss test fails, stop and keep `playr`.
4. **VLC extension, installers, release artifacts, packaging metadata**
   - Rename `packaging/vlc/playr.lua` -> `visto.lua`, update resolver/strings/`VISTO_BIN`/aliases/installer `visto.lua`/`VISTO_LUA_SRC`; update `scripts/install.sh` canonical assets/binaries/alias/envs; `release.yml` canonical artifact names/build `-p visto`; packaging/VISTORA prose/description updates while keeping frozen `com.playr.vistora`, AppStream ID, `playr.svg`/`Icon=playr`; update `test_installers.py`, `test_packaging.py`, `verify-vistora-archive.py` only where needed; Lua docs/scripts.
   - Verify Python script tests, `sh -n`, packaging/notices, archive/install tests, Lua tests when available (else mark blocked), release/CI command review.
5. **User-facing text, active docs, notices, final audit**
   - Update VISTORA UI text/settings/diagnostics (`Playr`/`playr` -> `Visto`/`visto`, env examples), CLI snapshot/errors tests, active docs (`README`, `REFERENCE`, `PACKAGING`, `CONTRIBUTING`, `VALIDATION` active matrix, dependencies, architecture, packaging READMEs, CHANGELOG new entry, LICENSE/notices decision), regenerate `THIRD_PARTY_NOTICES.md`, comments (`deny.toml`, `size-budget.toml`, `.gitignore`, `scripts/size-budget.py`), repository/docs.rs URLs only if owner has renamed repo/published crate.
   - Final audit: run `git grep -n -E 'playr|PLAYR_|Playr'` and classify remaining hits as intentional compatibility (alias bin/env/paths/docs history) or accidental; full CI matrix locally + scripts + `git diff --check`; record evidence in `docs/maintainability/evidence/stage3.5/` (future stage evidence file, do not overwrite current plan evidence); update STATUS.
   - Keep `playr` alias/legacy env/legacy read fallback; do not remove compatibility in Stage 3.5. Future removal is a separate approved deprecation after at least one compatibility release.

Estimated diff when executed: ~285 tracked files contain `playr|PLAYR_` (plus 190 moved files in `crates/playr`, 137 VISTORA files with lowercase references/imports, 20 docs, 8 scripts, 8 packaging, 2 workflows); most changes are mechanical path/name updates; migration/alias/env compatibility is concentrated in core plus tests.

## 8. Exhaustive grep inventory (current checkout, 2026-12-28)

Commands and totals (full output: `docs/maintainability/evidence/stage3.5/inventory.txt`):

- `git grep -l -E 'playr|PLAYR_' | wc -l` -> **285** tracked files (note: includes one false positive, `crates/vistora/assets/vendor/hls/hls.min.js`, whose `playready` substring matches lowercase `playr`; actual references are 284 files).
- `git grep -n -E 'playr|PLAYR_' | wc -l` -> **2199** matching lines (1644 lowercase `playr` lines across 252 files + 567 uppercase `PLAYR_` lines across 91 files; 12 lines overlap).
- `git grep -l 'playr::' | wc -l` -> **107** files; `git grep -o 'playr::' | wc -l` -> **439** occurrences.
- `git grep -h -o 'PLAYR_[A-Z0-9_]*' | sort -u | wc -l` -> **56** raw tokens; 54 actual identifiers plus doc placeholders `PLAYR_` and `PLAYR_SUB_` (4 historical removed names appear only in CHANGELOG).
- `git grep -n '\bPlayr\b'` -> **2** capitalized prose hits: `crates/vistora/src/pages/downloads.rs:294`, `docs/dependencies.md:3`.
- `git ls-files crates/playr | wc -l` -> **190** tracked files move with the folder rename even where content has no `playr` string.

Top-level distribution of the 285 matching files: `crates` 237 (78 under `crates/playr`, 159 under `crates/vistora`), `docs` 20, `scripts` 8, `packaging` 8, `.github/workflows` 2, and root files 10 (`Cargo.toml`, `Cargo.lock`, `README.md`, `CONTRIBUTING.md`, `CHANGELOG.md`, `LICENSE`, `THIRD_PARTY_NOTICES.md`, `deny.toml`, `size-budget.toml`, `.gitignore`).

Breakdown inside crates:

- `crates/playr`: **190** tracked paths move (`crates/playr/` -> `crates/visto/`); **78** files have content matches: 61 under `crates/playr/src` (50 lowercase + `PLAYR_`-only files, including 34 production + test files) and 16 under `crates/playr/tests` plus `crates/playr/Cargo.toml`; 4 `crates/playr/src` files contain `playr::` references (10 occurrences: `main.rs` + doc examples in `media.rs`, `player.rs`, `util.rs`).
- `crates/vistora`: **159** grep-matched files including the `assets/vendor/hls/hls.min.js` `playready` false positive (**158** real references): 137 lowercase `playr` files (129 under `src`, 6 under `tests`, `Cargo.toml`, and `hls.min.js`), plus `PLAYR_`-only files; 96 files contain `playr::` = 360 occurrences in 95 `src` files + 2 in 1 `tests` file; 76 production VISTORA files use `playr::backend`; 62 non-`playr::` files carry env/path/UI strings such as `PLAYR_*`, `join("playr")`, and `Playr` prose.
- Key `crates/playr` source locations: `src/backup.rs` (BACKUP_APP/tests/default fallback), `src/cli.rs` (clap name/about/help/env attrs), `src/main.rs` (imports/error prefix/log filter), `src/error.rs` (messages incl. lock message), `src/history/{paths,profile}.rs` + `state_lock.rs` (state/lock paths and `PLAYR_PROFILE`), `src/tools/{paths,spec,provision}.rs` (tools dir/env vars), `src/temp_names.rs` + `disk_space.rs` + `player/capture/path.rs` (temp names), `src/download/{link,torrent,share/handle}.rs` + `embedded/range/server.rs` (thread/proc/temp names), `src/embedded/session/{subtitle_torrent_fixture,start/setup}.rs` (runtime strings/tests), `src/run/{catalog,doctor,find,moderation,record,serve,setup,temp,serve/magnet}.rs` (output/messages/doctor JSON/temp tests), `src/knaben.rs`, `src/torrent.rs`, `src/search/http.rs`, `src/tvmaze*.rs`, `src/moderation*.rs`, `src/tools/*tests*`, `src/download/tests.rs`, `src/embedded/**/tests*`, `src/history/tests_*.rs`, `src/util/tests.rs`, plus `crates/playr/tests/**` and `crates/playr/tests/snapshots/cli__help_output.snap`.
- Key `crates/vistora` non-import locations: `src/app_boot.rs`, `src/lib.rs`, `src/player_backend.rs`, `src/player_backend/native/{mod,render,tests}.rs`, `src/pages/{downloads,history,home_sections,library,settings,settings/general,settings/playback,settings/storage,settings/confirmations,statistics}.rs`, `src/services/downloads_service.rs` + `services/downloads_service/paths.rs` (`PLAYR_VISTORA_DOWNLOAD_DIR`), `services/metadata/{artwork_service,metadata_service}` (`playr` cache dir, `PLAYR_TMDB_API*`, `PLAYR_WIKIPEDIA_API`, artwork paths), `services/playback/{subtitle_search_service,player_temp}.rs`, `services/profile/{settings_service,profile_service,storage_service}` (`paths`, `discovery`, `backup` default filename), `services/system/{diagnostics_service,error,report_service}.rs`, `services/catalog/search_recents.rs`, `services/dto.rs`, `services/store.rs`, `services/string_recents.rs`, all `src/**/tests*`, `crates/vistora/tests/**`, and `crates/vistora/Cargo.toml`.

Complete path lists by area:

- **Root/config (10):** `Cargo.lock`, `Cargo.toml`, `CHANGELOG.md`, `CONTRIBUTING.md`, `LICENSE`, `README.md`, `THIRD_PARTY_NOTICES.md`, `deny.toml`, `size-budget.toml`, `.gitignore`.
- **Workflows (2):** `.github/workflows/ci.yml`, `.github/workflows/release.yml`.
- **Docs (20):** `docs/REFERENCE.md`, `docs/PACKAGING.md`, `docs/VALIDATION.md`, `docs/dependencies.md`, `docs/vistora-architecture.md`, `docs/sync-design.md`, `docs/best-of-two-plan.md`, `docs/libmpv-gpui-spike.md`, `docs/maintainability/STATUS.md`, `docs/maintainability/evidence/stage1/{cli-output.txt,verification.md}`, `docs/maintainability/evidence/stage2a/{help-output.txt,verification.md}`, `docs/maintainability/evidence/stage2b/{manual-cli.txt,verification.md,verification.txt}`, `docs/maintainability/evidence/stage2c/verification.md`, `docs/maintainability/evidence/stage3c/verification.md`, `docs/maintainability/evidence/stage3e/verification.md`, `docs/maintainability/evidence/stage3f/verification.md` (the `evidence/stage*` files are historical records; keep old names in history, add new stage evidence).
- **Scripts (8):** `scripts/check_architecture.py`, `scripts/install.sh`, `scripts/package-vistora.py`, `scripts/size-budget.py`, `scripts/test_check_architecture.py`, `scripts/test_installers.py`, `scripts/test_packaging.py`, `scripts/verify-vistora-archive.py`.
- **Packaging (8):** `packaging/README.md`, `packaging/vistora.desktop`, `packaging/vistora.metainfo.xml`, `packaging/vlc/install.sh`, `packaging/vlc/playr.lua`, `packaging/vlc/README.md`, `packaging/vlc/test_extension.lua`, `packaging/vlc/test_json.lua` (plus asset filename `packaging/playr.svg`, which is not content-matched by grep but is referenced by the packaging files).

Embedded env mapping and full file-by-file occurrence list are in `docs/maintainability/evidence/stage3.5/inventory.txt`; every path above is included in that raw list. No code, Cargo files, `temp/`, `vendor/`, or scripts were changed while producing this plan.

## 9. Acceptance and rollback criteria for future carry-out

Acceptance (all must be true before declaring the rename done):

- Availability recheck shows `visto`/`vistora` free at every publication surface the project uses (or owner records explicit accepted exceptions/ownership); trademark clearance confirmed by owner; repo/publish coordination confirmed.
- All required tests in section 6 pass, including alias CLI/package tests, env precedence, byte-preserving state migration (fresh/legacy/both/idempotent/corrupt/partial/no-loss/no-clobber), PIN/history/profiles/downloads preservation, backup cross-tag compatibility, VLC/installer/package checks, and full CI matrix on supported platforms.
- Canonical command `visto` works; legacy `playr` alias works from all supported install methods and shares state/lock/migration behavior.
- Existing configuration, profiles, history, PIN (`profile.json`/`pin_phc` untouched), watchlist/collections/ratings/recents, downloads metadata and `~/Downloads/Vistora` media, tools, cache, TVMaze cache, backups continue without loss.
- Architecture guard/size budget/notices/docs/telemetry of commands all match new crate/paths; only intentional legacy compatibility/history `playr` references remain; no new dependencies/vendor changes; unrelated changes untouched.

Rollback criteria and mechanism:

- If availability changes/conflicts, any required compatibility test fails, or migration risks data loss: stop before executing/releasing and keep `playr` (current state).
- Migration is copy-based and leaves `<state>/playr` and legacy tools/cache untouched; a failed or interrupted migration aborts without deleting source data and is retryable. Code units are separate commits so each can be reverted; reverting package/CLI changes restores `playr` behavior while legacy data remains readable.
- Post-release rollback: old binary reads legacy snapshot; new writes live only in `<state>/visto`; document manual copy-back/export for data written after migration. Do not delete legacy data automatically in Stage 3.5; keep `playr` alias and legacy env/path compatibility until a separate approved deprecation.

## Appendix A: complete tracked paths matching `playr|PLAYR_` (285 files)

Generated by `git grep -l -E 'playr|PLAYR_' | sort`; the one false positive (`crates/vistora/assets/vendor/hls/hls.min.js`) is included because it matches the raw lowercase pattern. Full commands, per-file env mapping, and line-level command outputs are in `docs/maintainability/evidence/stage3.5/inventory.txt`.

```text
Cargo.lock
Cargo.toml
CHANGELOG.md
CONTRIBUTING.md
crates/playr/Cargo.toml
crates/playr/src/backup.rs
crates/playr/src/backup/tests.rs
crates/playr/src/cli.rs
crates/playr/src/cli/tests.rs
crates/playr/src/disk_space.rs
crates/playr/src/download/link.rs
crates/playr/src/download/share/handle.rs
crates/playr/src/download/tests.rs
crates/playr/src/download/torrent.rs
crates/playr/src/embedded/discovery.rs
crates/playr/src/embedded/range/server.rs
crates/playr/src/embedded/session/start/loopback_tests.rs
crates/playr/src/embedded/session/start/setup.rs
crates/playr/src/embedded/session/start/tests.rs
crates/playr/src/embedded/session/subtitle_torrent_fixture.rs
crates/playr/src/embedded/session/tests.rs
crates/playr/src/error.rs
crates/playr/src/error/tests.rs
crates/playr/src/history/paths.rs
crates/playr/src/history/profile.rs
crates/playr/src/history/tests_persistence.rs
crates/playr/src/history/tests_resolution.rs
crates/playr/src/knaben.rs
crates/playr/src/library/dirs.rs
crates/playr/src/main.rs
crates/playr/src/media.rs
crates/playr/src/moderation_provider.rs
crates/playr/src/moderation_provider/tests.rs
crates/playr/src/moderation.rs
crates/playr/src/player/capture/path.rs
crates/playr/src/player.rs
crates/playr/src/player/tests.rs
crates/playr/src/run/catalog.rs
crates/playr/src/run/doctor.rs
crates/playr/src/run/find.rs
crates/playr/src/run/moderation.rs
crates/playr/src/run/moderation/tests.rs
crates/playr/src/run/playback/tests.rs
crates/playr/src/run/record.rs
crates/playr/src/run/record/tests.rs
crates/playr/src/run.rs
crates/playr/src/run/serve/magnet.rs
crates/playr/src/run/serve.rs
crates/playr/src/run/serve/tests.rs
crates/playr/src/run/setup.rs
crates/playr/src/run/temp.rs
crates/playr/src/search/http.rs
crates/playr/src/state_lock.rs
crates/playr/src/temp_names.rs
crates/playr/src/tools/paths.rs
crates/playr/src/tools/provision.rs
crates/playr/src/tools/spec.rs
crates/playr/src/tools/tests_archive.rs
crates/playr/src/tools/tests_spec.rs
crates/playr/src/torrent.rs
crates/playr/src/tvmaze/cache.rs
crates/playr/src/tvmaze.rs
crates/playr/src/tvmaze/tests/cache.rs
crates/playr/src/util.rs
crates/playr/src/util/tests.rs
crates/playr/src/ytdlp/tests.rs
crates/playr/tests/cli/classify.rs
crates/playr/tests/cli/common.rs
crates/playr/tests/cli/download.rs
crates/playr/tests/cli/find/knaben.rs
crates/playr/tests/cli/find/listing.rs
crates/playr/tests/cli/find/size_filter.rs
crates/playr/tests/cli/find/torrents.rs
crates/playr/tests/cli/history/next.rs
crates/playr/tests/cli/history/output.rs
crates/playr/tests/cli/history/subtitles.rs
crates/playr/tests/cli/library.rs
crates/playr/tests/cli/moderation.rs
crates/playr/tests/cli/play.rs
crates/playr/tests/cli/serve.rs
crates/playr/tests/cli/setup_doctor.rs
crates/playr/tests/snapshots/cli__help_output.snap
crates/vistora/assets/vendor/hls/hls.min.js
crates/vistora/Cargo.toml
crates/vistora/src/app_boot.rs
crates/vistora/src/app_loading/collections/tests.rs
crates/vistora/src/app_persistence/tests.rs
crates/vistora/src/app_playback/embedded_html_test_hook.rs
crates/vistora/src/app_playback/tests/local_subtitles.rs
crates/vistora/src/app_profiles/storage/tests.rs
crates/vistora/src/app_profiles/tests.rs
crates/vistora/src/app_profiles/test_support.rs
crates/vistora/src/app/tests/shell.rs
crates/vistora/src/components/search_panel.rs
crates/vistora/src/lib.rs
crates/vistora/src/pages/details_episodes.rs
crates/vistora/src/pages/history.rs
crates/vistora/src/pages/home_sections.rs
crates/vistora/src/pages/library/highlights.rs
crates/vistora/src/pages/library.rs
crates/vistora/src/pages/settings/confirmations.rs
crates/vistora/src/pages/settings/general.rs
crates/vistora/src/pages/settings/playback.rs
crates/vistora/src/pages/settings.rs
crates/vistora/src/pages/settings/storage.rs
crates/vistora/src/pages/statistics.rs
crates/vistora/src/persistence/tests.rs
crates/vistora/src/player_backend/native/mod.rs
crates/vistora/src/player_backend/native/render.rs
crates/vistora/src/player_backend/native/tests.rs
crates/vistora/src/player_backend.rs
crates/vistora/src/player_shell/autoplay/tests/state.rs
crates/vistora/src/player_shell/tests/embedded.rs
crates/vistora/src/player_shell/tests/lifecycle/reset_inventory.rs
crates/vistora/src/player_shell/tests/session.rs
crates/vistora/src/services/catalog/catalog_service/watched.rs
crates/vistora/src/services/catalog/display_title.rs
crates/vistora/src/services/catalog/episode_label.rs
crates/vistora/src/services/catalog/query_translation/genre_clauses.rs
crates/vistora/src/services/catalog/query_translation/grammar.rs
crates/vistora/src/services/catalog/query_translation/merge.rs
crates/vistora/src/services/catalog/query_translation/structured.rs
crates/vistora/src/services/catalog/search_recents.rs
crates/vistora/src/services/catalog/search_service.rs
crates/vistora/src/services/catalog/search_service/tests.rs
crates/vistora/src/services/downloads_service.rs
crates/vistora/src/services/dto.rs
crates/vistora/src/services/dto/tests.rs
crates/vistora/src/services/library/episode_service.rs
crates/vistora/src/services/library/episode_service/tests/media_ref.rs
crates/vistora/src/services/library/library_service/directories.rs
crates/vistora/src/services/library/library_service/duplicates.rs
crates/vistora/src/services/library/library_service/index.rs
crates/vistora/src/services/library/library_service/index/tests.rs
crates/vistora/src/services/library/library_service/media_ref.rs
crates/vistora/src/services/library/library_service/scan.rs
crates/vistora/src/services/library/library_service/search.rs
crates/vistora/src/services/library/library_service/series.rs
crates/vistora/src/services/metadata/artwork_service/download.rs
crates/vistora/src/services/metadata/artwork_service.rs
crates/vistora/src/services/metadata/artwork_service/tests/cache.rs
crates/vistora/src/services/metadata/metadata_service/cache/api_key.rs
crates/vistora/src/services/metadata/metadata_service/cache/tests/keys.rs
crates/vistora/src/services/metadata/metadata_service/model.rs
crates/vistora/src/services/metadata/metadata_service/poster.rs
crates/vistora/src/services/metadata/metadata_service/search.rs
crates/vistora/src/services/personalization/collections_service/tests/serialization.rs
crates/vistora/src/services/personalization/history_service/progress.rs
crates/vistora/src/services/personalization/history_service.rs
crates/vistora/src/services/personalization/history_service/tests.rs
crates/vistora/src/services/personalization/history_service/viewing_resume.rs
crates/vistora/src/services/personalization/recommender/rank/categorize.rs
crates/vistora/src/services/personalization/recommender/rank/evidence.rs
crates/vistora/src/services/personalization/stats_service.rs
crates/vistora/src/services/personalization/watchlist_service/tests.rs
crates/vistora/src/services/playback/metadata_resolution.rs
crates/vistora/src/services/playback/playback_service/attempts.rs
crates/vistora/src/services/playback/playback_service/download_source.rs
crates/vistora/src/services/playback/playback_service/magnet.rs
crates/vistora/src/services/playback/playback_service/requests.rs
crates/vistora/src/services/playback/playback_service.rs
crates/vistora/src/services/playback/playback_service/serve.rs
crates/vistora/src/services/playback/playback_service/tests/attempts.rs
crates/vistora/src/services/playback/playback_service/tests/requests.rs
crates/vistora/src/services/playback/playback_service/tests.rs
crates/vistora/src/services/playback/playback_service/tests/title_matching.rs
crates/vistora/src/services/playback/playback_service/title_hits.rs
crates/vistora/src/services/playback/player_html.rs
crates/vistora/src/services/playback/player_html/tests.rs
crates/vistora/src/services/playback/player_subtitle.rs
crates/vistora/src/services/playback/player_subtitle/tests.rs
crates/vistora/src/services/playback/player_temp.rs
crates/vistora/src/services/playback/range_proxy.rs
crates/vistora/src/services/playback/range_proxy/shared.rs
crates/vistora/src/services/playback/range_proxy/upstream.rs
crates/vistora/src/services/playback/ratings_service/model.rs
crates/vistora/src/services/playback/ratings_service/tests.rs
crates/vistora/src/services/playback/remux_service/hardware.rs
crates/vistora/src/services/playback/remux_service/paths.rs
crates/vistora/src/services/playback/remux_service/preflight.rs
crates/vistora/src/services/playback/remux_service/preflight/tests.rs
crates/vistora/src/services/playback/remux_service/probe/metadata.rs
crates/vistora/src/services/playback/remux_service/probe.rs
crates/vistora/src/services/playback/remux_service/progressive/crop.rs
crates/vistora/src/services/playback/remux_service/runner.rs
crates/vistora/src/services/playback/remux_service/tests/paths_commands.rs
crates/vistora/src/services/playback/stream_format_service.rs
crates/vistora/src/services/playback/stream_format_service/tests.rs
crates/vistora/src/services/playback/subtitle_search_service.rs
crates/vistora/src/services/playback/subtitle_search_service/tests.rs
crates/vistora/src/services/playback/subtitle_service.rs
crates/vistora/src/services/playback/subtitle_service/tests.rs
crates/vistora/src/services/playback/title_match.rs
crates/vistora/src/services/profile/profile_service/mod.rs
crates/vistora/src/services/profile/profile_service/store/metadata.rs
crates/vistora/src/services/profile/profile_service/store/pin_store.rs
crates/vistora/src/services/profile/settings_service/discovery.rs
crates/vistora/src/services/profile/settings_service/model.rs
crates/vistora/src/services/profile/settings_service/model/tests.rs
crates/vistora/src/services/profile/settings_service/mod.rs
crates/vistora/src/services/profile/settings_service/paths.rs
crates/vistora/src/services/profile/settings_service/sanitize.rs
crates/vistora/src/services/profile/settings_service/store.rs
crates/vistora/src/services/profile/settings_service/store/tests.rs
crates/vistora/src/services/profile/state_lock.rs
crates/vistora/src/services/profile/storage_service/backup.rs
crates/vistora/src/services/profile/storage_service.rs
crates/vistora/src/services/profile/storage_service/tests.rs
crates/vistora/src/services/store.rs
crates/vistora/src/services/string_recents.rs
crates/vistora/src/services/system/command_palette/tests.rs
crates/vistora/src/services/system/diagnostics_service.rs
crates/vistora/src/services/system/diagnostics_service/tests.rs
crates/vistora/src/services/system/error.rs
crates/vistora/src/services/system/report_service.rs
crates/vistora/src/services/system/visibility_service.rs
crates/vistora/src/state/home_state/derive.rs
crates/vistora/src/state/home_state/signals.rs
crates/vistora/src/state/player_ui_state/subtitle_search.rs
crates/vistora/src/state/profiles_state/boot.rs
crates/vistora/src/state/profiles_state/tests/boot.rs
crates/vistora/src/state/search_state/enrichment.rs
crates/vistora/src/state/search_state/enrichment_test_hook.rs
crates/vistora/src/state/watchlist_state.rs
crates/vistora/tests/vistora_embedded_open/proxy_flows.rs
crates/vistora/tests/vistora_embedded_open.rs
crates/vistora/tests/vistora_player_fallback.rs
crates/vistora/tests/vistora_redesign_ui/core_flows/mod.rs
crates/vistora/tests/vistora_redesign_ui/downloads.rs
crates/vistora/tests/vistora_redesign_ui/main.rs
crates/vistora/tests/vistora_redesign_ui/search_latency/enrichment.rs
crates/vistora/tests/vistora_redesign_ui/search_latency/failure.rs
crates/vistora/tests/vistora_redesign_ui/search_latency/mock.rs
crates/vistora/tests/vistora_redesign_ui/search_latency/recovery.rs
crates/vistora/tests/vistora_redesign_ui/search_latency/support.rs
crates/vistora/tests/vistora_redesign_ui/seed.rs
crates/vistora/tests/vistora_redesign_ui/tv_details/mkv.rs
crates/vistora/tests/vistora_redesign_ui/tv_details.rs
crates/vistora/tests/vistora_ui/main.rs
crates/vistora/tests/vistora_ui/pin.rs
crates/vistora/tests/vistora_ui/watchlist.rs
deny.toml
docs/best-of-two-plan.md
docs/dependencies.md
docs/libmpv-gpui-spike.md
docs/maintainability/evidence/stage1/cli-output.txt
docs/maintainability/evidence/stage1/verification.md
docs/maintainability/evidence/stage2a/help-output.txt
docs/maintainability/evidence/stage2a/verification.md
docs/maintainability/evidence/stage2b/manual-cli.txt
docs/maintainability/evidence/stage2b/verification.md
docs/maintainability/evidence/stage2b/verification.txt
docs/maintainability/evidence/stage2c/verification.md
docs/maintainability/evidence/stage3c/verification.md
docs/maintainability/evidence/stage3e/verification.md
docs/maintainability/evidence/stage3f/verification.md
docs/maintainability/STATUS.md
docs/PACKAGING.md
docs/REFERENCE.md
docs/sync-design.md
docs/VALIDATION.md
docs/vistora-architecture.md
.github/workflows/ci.yml
.github/workflows/release.yml
.gitignore
LICENSE
packaging/README.md
packaging/vistora.desktop
packaging/vistora.metainfo.xml
packaging/vlc/install.sh
packaging/vlc/playr.lua
packaging/vlc/README.md
packaging/vlc/test_extension.lua
packaging/vlc/test_json.lua
README.md
scripts/check_architecture.py
scripts/install.sh
scripts/package-vistora.py
scripts/size-budget.py
scripts/test_check_architecture.py
scripts/test_installers.py
scripts/test_packaging.py
scripts/verify-vistora-archive.py
size-budget.toml
THIRD_PARTY_NOTICES.md
```
