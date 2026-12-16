# playr

Open a web page, a stream URL, or a media file in VLC — or name a film and let
`playr` find it. Web pages are resolved to a real stream with `yt-dlp`; direct
links and local files go straight to the player; a plain title is looked up in
your local film folders first, then in the torrent engines — the Knaben
meta-search (many trackers, series included), YTS and 1337x Movies (played
as magnets through the embedded torrent engine) — then in the
Internet Archive film collection, and the best match is played. Magnet links are played by the embedded
`librqbit` engine, which refuses to start torrent traffic unless a VPN
interface is present (fail-closed; see `--vpn-iface` / `--allow-no-vpn`).

```console
$ playr "https://www.youtube.com/watch?v=aqz-KE-bpKQ"
$ playr ~/Videos/film.mkv
$ playr "night of the living dead"     # local library, then Knaben / YTS / 1337x, then Archive
$ playr "magnet:?xt=urn:btih:..."      # embedded torrent engine, behind the VPN gate
$ playr -p "mpv --fs" https://youtu.be/aqz-KE-bpKQ
```

`playr` is a small wrapper: it does not bypass DRM, and it only works on sites
`yt-dlp` already supports, direct `.mp4`/`.m3u8` links, local files, titles
your own folders, the Knaben meta-search and the YTS and 1337x Movies
torrent indexes (via the embedded torrent engine), or
the Internet Archive film collection actually hold.

---

## 1. Requirements

| Tool | Needed for | Install (Arch / Omarchy) |
| ---- | ---------- | ------------------------ |
| Rust 1.100+ | building | `omarchy pkg add rustup` then `rustup default stable` |
| `yt-dlp` | any web page | `omarchy pkg add yt-dlp`, or `playr setup` (managed copy) |
| `ffmpeg` | streams that need merging | `omarchy pkg add ffmpeg`, or `playr setup` (managed copy: Linux/Windows/macOS) |
| `vlc` (default player) | playback | `omarchy pkg add vlc` |
| `mpv` (optional) | lighter player, better `--pipe` | `omarchy pkg add mpv` |

Check what you have:

```bash
rustc --version && yt-dlp --version && ffmpeg -version | head -1 && vlc --version | head -1
```

## 2. Install

From this directory:

```bash
cargo install --path .
```

That puts `playr` in `~/.cargo/bin`, which is already on your `PATH`, and makes
future updates a rerun of the same command.

Or install a prebuilt binary (Linux/macOS; checksum-verified) with:

```bash
curl -fsSL https://github.com/SupremeGard/playr/releases/latest/download/install.sh | sh
```

Verify:

```bash
command -v playr
playr --version
```

<details>
<summary>Alternatives</summary>

Copy the binary somewhere you control:

```bash
cargo build --release
install -Dm755 target/release/playr ~/.local/bin/playr
```

On this machine `~/.local/bin` comes **after** `/usr/bin` in `PATH`. That is
harmless here (nothing else is called `playr`), but `command -v playr` is the
honest check. For every user on the machine:

```bash
sudo install -Dm755 target/release/playr /usr/local/bin/playr
```

Uninstall:

```bash
cargo uninstall playr          # for cargo install
rm ~/.local/bin/playr          # for the manual copy
```
</details>

## 3. Quick start

```bash
playr https://www.youtube.com/watch?v=ID   # VLC, best available quality
playr ~/Videos/film.mkv                    # local file
playr https://cdn.example.com/live.m3u8    # direct HLS stream, yt-dlp skipped

playr "night of the living dead"           # local library first, then Knaben / YTS / 1337x
playr "DC League of Super-Pets"            # your own copy, if it is in ~/Videos
playr find "sintel" --list                 # show the matches (Knaben, YTS, 1337x, Archive)
playr find "breaking bad" --season 1 --episode 2 --list   # a specific series episode
playr find "sintel" --pick 2 -q 720        # a specific match, capped at 720p
playr "magnet:?xt=urn:btih:..."            # embedded torrent engine serves it to the player
```

A bare argument that is not a URL, not an existing file, and has no media
extension is treated as a title. Local folders are checked first, so a file you
already own wins over a catalog search. Prefix a path with `./` or pass `--no-search`
when a word really is a file name.

Watch what `playr` would do without doing it:

```bash
playr -n https://www.youtube.com/watch?v=ID
```

## 4. Options

```text
playr [OPTIONS] [URL_OR_FILE|TITLE] [-- <player args>...] [COMMAND]
playr find [OPTIONS] <TITLE>... [-- <player args>...]
playr history [--json]
```

| Option | Meaning |
| ------ | ------- |
| `-p, --player <CMD>` | Player command, default `vlc`. May embed arguments: `-p "mpv --fs"` |
| `-q, --quality <HEIGHT>` | Cap resolution, `144`–`4320` (e.g. `720`, `1080`) |
| `-a, --audio` | Play only the audio track |
| `-d, --download` | Save instead of playing |
| `--to <DIR>` | Destination directory for `--download` (default: `.`) |
| `--print-url` | Print the resolved stream URL and exit |
| `-F, --list-formats` | Show `yt-dlp`'s formats for the target |
| `--pipe` | Stream into the player's stdin instead of a URL or temp file |
| `--no-ytdlp` | Treat the target as direct media; never call `yt-dlp` |
| `--keep` | Keep the temporary merged file after playback |
| `-n, --dry-run` | Print the commands instead of running them |
| `-v, --verbose` | Explain resolution decisions; repeat for more detail |
| `--cookies <BROWSER>` | Shortcut for `--ytdlp-arg=--cookies-from-browser --ytdlp-arg=<BROWSER>` |
| `--ytdlp-arg <ARG>` | Repeatable: one extra argument for every `yt-dlp` call |
| `--ytdlp-bin <PATH>` | Use a different `yt-dlp` binary (default: `yt-dlp`) |
| `find <TITLE>...` | Search Knaben, YTS and 1337x Movies (main engines), then the Internet Archive, and play the best match |
| `--season <N>` | Series season to prefer (`1`–`99`); matching episodes rank first |
| `--episode <N>` | Series episode to prefer (`1`–`999`, requires `--season`); an `S01E02` token in the title works too |
| `--next` | Continue the most recently watched series at its next *verified* episode (last watched from watch history in `$XDG_STATE_HOME/playr/history.json`, successor from the TVMaze episode list; fails with "no verified next episode" instead of guessing when TVMaze is unreachable, unknown, or empty) |
| `--continue` | Resume the most recently played title at its saved position (mpv positions are captured via IPC; VLC/mpv both accept resume args) |
| `--torrent-file <TEXT>` | For magnet playback: only play the torrent file whose path contains TEXT (case-insensitive) |
| `--sub-lang <CODE>` | Preferred subtitle language for torrent playback (e.g. `en`, `pt-BR`; env `PLAYR_SUB_LANG`). An explicit choice is remembered per title (see Limitations) |
| `--sub-pick <N>` | Play the Nth subtitle in a torrent (`1` = best match, `0` = none; env `PLAYR_SUB_PICK`). Without it, a TTY prompt offers the choice when several subtitles exist; an explicit choice is remembered per title |
| `setup` | Ensure working `yt-dlp` and `ffmpeg`: report system/managed copies, or download the pinned managed ones (checksum-verified) |
| `doctor` | Print a capability report: player, yt-dlp, ffmpeg, VPN interface, history path |
| `history [--json]` | List watch history, most recent first (title, `SxxExx` for episodes, resume position, played-at time); `--json` prints one object with an `entries` array instead. Empty history prints an empty result and exits 0 |
| `--no-torrent` | Skip Knaben, YTS and 1337x; search only the Internet Archive film collection |
| `--list` | With `find`: list the matches and exit |
| `--json` | With `find`: print the matches as one JSON object (implies `--list`); used by `playr-gui` |
| `--pick <N>` | With `find`: play the Nth match (`1` is best) |
| `--no-search` | Never treat a bare word as a title; play it as a file or URL |
| `--no-library` | Skip local film folders and search only the catalog engines |
| `--library <DIR>` | Scan this folder for local films; repeat for several (default: `~/Videos`, `~/Movies`, `~/Downloads`, or `$PLAYR_LIBRARY`) |
| `--vpn-iface <NAME>` | VPN interface magnet links require (default: any of `tun0`, `tun1`, `wg0`, `wg1`, `tailscale0` in `/sys/class/net`) |
| `--allow-no-vpn` | Bypass the VPN gate for magnet links (traffic is then not VPN-protected) |

The target must come **before** `--`; everything after `--` is appended to the
player command. `--player` can also carry its arguments directly:

```bash
playr https://youtu.be/ID -- --fs --start=1:30
playr -p "mpv --fs" https://youtu.be/ID
```

## 5. Common tasks

```bash
# Name a film instead of pasting a link
playr "night of the living dead"
playr "sintel" -q 720                       # same, capped
playr find "sintel" --list                  # see the candidates first
playr find "sintel" --pick 3                # play the third candidate
playr find "breaking bad" --season 1 --episode 2 --list   # specific episode first
playr "breaking bad s01e02"                   # same, token in the title

# Cap quality, or take just the audio
playr -q 720 https://www.youtube.com/watch?v=ID
playr -a https://www.youtube.com/watch?v=ID

# Save into a folder (filename comes from yt-dlp's template)
playr -d --to ~/Videos https://www.youtube.com/watch?v=ID

# Play in mpv instead of VLC
playr -p mpv https://www.youtube.com/watch?v=ID

# Private, age-restricted, or members-only content: use your browser cookies
playr --cookies chrome URL

# A stream served by a local app (a torrent streamer, Jellyfin, `python3 -m http.server`):
# no yt-dlp round trip, detected automatically
playr http://127.0.0.1:3347/api/v1/torrent/<id>/stream/<index>

# A proxy, or a cookie file
playr --ytdlp-arg=--proxy --ytdlp-arg=socks5://127.0.0.1:1080 URL
playr --ytdlp-arg=--cookies --ytdlp-arg=/path/cookies.txt URL

# No temp file, playback starts immediately (mpv recommended)
playr --pipe -p mpv URL
```

Environment variables:

| Variable | Meaning |
| -------- | ------- |
| `PLAYR_YTDLP` | Default for `--ytdlp-bin` |
| `PLAYR_VPN_IFACE` | Default for `--vpn-iface` |
| `PLAYR_LIBRARY` | Colon-separated folders to scan instead of the defaults |
| `PLAYR_SUB_LANG` | Default for `--sub-lang` |
| `PLAYR_SUB_PICK` | Default for `--sub-pick` |
| `PLAYR_LOG` | Log filter, e.g. `playr=debug`; overrides `-v` |
| `PLAYR_NO_AUTO_DOWNLOAD` | Set to disable automatic managed `yt-dlp`/`ffmpeg` downloads |
| `PLAYR_BLOCKED_SOURCES` | Colon-separated extra blocked sources for the adult-content filter |
| `PLAYR_MODERATION_ADMIN` | `1` lets `--allow-adult` take effect (admin override; adult blocking otherwise stays on) |
| `PLAYR_NSFW_ENDPOINT`, `PLAYR_NSFW_API_KEY`, `PLAYR_NSFW_THRESHOLD` | Optional NSFW image-moderation endpoint, API-key header, and score threshold (default `0.5`) |
| `PLAYR_VISTORA_WAYLAND` | `1` forces Vistora's native Wayland window (integrated player then unavailable) |
| `TMDB_API_KEY`, `PLAYR_TMDB_API_KEY` | Vistora TMDB key from the environment (a saved Settings value wins) |

Further internal/test-only `PLAYR_*` overrides (engine endpoints, managed-tool
download URLs/checksums) are documented at their use sites in the source.

## 6. How it works

1. A local path, a URL on this machine (`localhost`, `127.0.0.1`, `[::1]`), or
   a URL ending in a known media extension (`.mp4`, `.m3u8`, `.mp3`, …) goes
   straight to the player.
2. Otherwise `yt-dlp -g` is asked for the best **progressive** stream — one file
   with both video and audio — which the player can open and seek in.
3. If only separate streams exist (normal on YouTube above 360p), `playr`
   downloads and muxes them with ffmpeg into a temporary directory, plays the
   result, then deletes it. If a capped selection is refused by the site, it
   retries once at best available quality.
4. `--pipe` streams the muxed output into the player's stdin instead, which
   needs no temp file but cannot seek.
5. A bare title is first matched against filenames in the local library
   (`~/Videos`, `~/Movies`, `~/Downloads`, or `--library`). Matching is on the
   filename and its folder, so a file inside `Film Name (2022)/video.mkv` still
   matches. If nothing local matches, the title goes to the main search
   engines. Knaben (`api.knaben.org/v2/search`) aggregates many trackers —
   series included — and returns a magnet (or an infohash to build one from);
   its hits come first in fetch order, then YTS (`yts.pw/api/v2/list_movies.json`) returns one hit per
   torrent variant; the magnet is built from the infohash with YTS's public
   trackers. 1337x Movies (`1337x.to/sort-category-search/<title>/Movies/seeders/desc/1/`,
   the search behind `1337x.to/cat/Movies/`) returns listing rows sorted by
   seeders; the magnet is read from the chosen row's detail page. Matches are
   ranked by title relevance (a trailer never beats the film), then height,
   then seed count, honouring `--quality` (seed count alone would surface
   heavily seeded DVDRips over HD copies of older films). A torrent match is handed to
   the embedded torrent engine as a magnet link, exactly like a magnet typed on the command
   line, so the VPN gate still applies. A copy nobody serves any more (stale
   seed counts are common) makes the engine wait (up to 120s) for metadata that never
   arrives; `playr` then moves on to the next match, and finally to the
   Archive copy, instead of failing. `--list` shows hits as
   `Title (year) [1080p · YTS · 120 seeds]`; `--pick N` counts across engines.
   For series, `--season`/`--episode` (or an `S01E02` token in the title)
   move hits for that episode ahead of the rest, and `--list` shows the
   parsed `SxxExx` when the release name does not already spell it out.
   Only when neither torrent engine has the title — or with `--no-torrent` —
   does the search fall back to `archive.org/advancedsearch.php`: matches are
   ranked by title relevance, then popularity; `playr` fetches the entry's
   metadata and picks the tallest video file (largest file at that height),
   honouring `--quality`, and hands that direct URL to the player. Archive
   searches are limited to curated collections (`feature_films`, `prelinger`,
   `open-film-trust`, and similar). User-upload buckets are skipped because a
   self-declared public-domain mark there cannot be verified. A torrent
   engine that is down or refuses the request is skipped, never fatal: the
   next engine is tried. 1337x commonly answers HTTP clients with a Cloudflare
   challenge (`403`, `cf-mitigated: challenge`); fetches are direct-only, so a
   challenged 1337x is skipped for that search and Knaben (covering many of
   the same trackers), YTS and the Archive still run.
6. A `magnet:` target is added to the embedded `librqbit` session, which
   waits for the torrent metadata (120s), picks the requested episode's
   file or else the largest video file, and serves it to the player over a
   localhost HTTP range server (`FileStream` seeks backing `Range:`
   requests). The session directory under `$TMPDIR/playr-torrent/` is
   deleted when the player exits (keep it with `--keep`). Before any
   torrent is added, a VPN interface must be present in `/sys/class/net`
   (`--vpn-iface <NAME>` to require a specific one, `--allow-no-vpn` to
   bypass); without one, `playr` refuses to start torrent traffic.

## 7. GUI (`playr-gui`)

**In-VLC search (primary):** `packaging/vlc/playr.lua` is a VLC
3.0.x Lua extension that adds a native search dialog inside VLC
itself (View menu → “playr search”): query, quality/season/episode
fields, results list, Play, Next episode, Continue, and a history
panel, with playback inside the same VLC. Install it with
`packaging/vlc/install.sh` (see `packaging/vlc/README.md`); it
talks to the `playr` binary on PATH (or `$PLAYR_BIN`). The egui
window described below is frozen/experimental.

`playr-gui` is an optional graphical front-end: a search window on top of
the `playr` binary. Searching is graphical, but playback stays in the
`vlc` binary via `playr` (Shape B — no embedded player): the GUI shells
out to `playr find <query> --list --json` to search and to
`playr find <query> --pick <N>` to play, so the search engines, the
embedded torrent engine and its VPN gate, watch history, and VLC
position capture all behave exactly as they do from the terminal.

Build it (the `gui` feature is opt-in and non-default; `eframe` 0.32 is
pinned — see the rationale in `Cargo.toml`):

```bash
cargo build --features gui
# or, installing both binaries:
cargo install --path . --features gui
```

That produces `playr-gui` next to `playr` (in the same target profile
directory for a build, or `~/.cargo/bin/` for an install). It needs a display server
(Wayland or X11) to open its window, and it finds the `playr` binary as
a sibling of `playr-gui` when one is there, otherwise as `playr` on
`PATH`.

Use it by typing a query in the search field — `SxxExx` tokens work, as
on the terminal, because `playr` parses them — and pressing Enter (or
the Search button) to search. Up/Down arrows move the selection, `/`
focuses the search field, and clicking a row, or pressing Enter on the
selected row, plays it. Optional controls narrow a search: a quality
preset (Auto or a height such as `720` or `1080`) and season/episode
fields (0 or empty means unset; an episode without a season is an error
shown in the status line, and nothing is spawned). "Next episode" and
"Continue" buttons spawn `playr --next` and `playr --continue`. A
history panel lists your watch history (loaded with
`playr history --json`, with a Refresh button): each row shows the
title, `SxxExx` for episodes, and the saved position; clicking a row
plays it - a movie by title, an episode with its season and episode.

### VISTORA (`vistora`, GPUI)

`vistora` is a native GPUI desktop media center over the same backend:
sidebar navigation (Home, Explore, Search, Watchlist, Continue Watching,
History, Local Library, Settings), cinematic Home rows fed by your real
watch history and local library, TMDB trending/popular rows and artwork
when a TMDB API key is configured (Settings or `TMDB_API_KEY` env),
TVMaze episode lists with watched status, and settings (player,
quality, subtitle language, library folders, yt-dlp binary, TMDB API
key) persisted next to the history file as
`vistora-settings.json`. Playback goes through the `playr` pipeline
above (yt-dlp resolution, embedded torrent engine behind its VPN
gate) — there is no built-in video decoder, but browser-playable
streams (direct/local MP4/WebM/MOV/HLS, and magnet streams the torrent
engine serves as those containers) play in Vistora's embedded WebView
player; the Playback setting (Settings) chooses between integrated
only, integrated with an external-player fallback offered only when
the integrated player genuinely cannot play the media, and always
external. Local H.264/AAC `.mkv` files are copy-remuxed to MP4 for
integrated playback; other `.mkv` files and web-page targets use the
external player.

Build and run it (Rust 1.100+, GPUI platform libraries; see
<https://gpui-kit.com/docs/installation.md>):

```bash
cargo run --features vistora --bin vistora
# or, installing the binary:
cargo install --path . --features vistora
```

On Linux the embedded WebView player requires an X11 window, so when
`DISPLAY` is available (XWayland on Wayland sessions) Vistora starts
its window through X11 automatically. Set `PLAYR_VISTORA_WAYLAND=1`
to force the native Wayland window instead — the integrated player
is then unavailable and playback offers the external player.

The `vistora` feature is opt-in and non-default, so the `playr` binary,
its MSRV (1.100) build, and release artifacts are unchanged.
`cargo test --features vistora-tests --test vistora_ui` runs the UI
integration test (headless window: navigation, search submit, sidebar
toggle). See `docs/vistora-architecture.md` for the layered design
(GPUI shell → services → backend) and known platform caveats.

## 8. Troubleshooting

| Symptom | Cause and fix |
| ------- | ------------- |
| `yt-dlp is not installed` on a web page | Run `playr setup` once (or let playr auto-provision on that play; opt out with `PLAYR_NO_AUTO_DOWNLOAD=1`). |
| `could not resolve a stream` (exit 3) | `yt-dlp` has no extractor for that site, or the page has no media. Only supported sites, direct media URLs, and local files work. |
| `HTTP Error 403` mid-download | The site refused a specific rendition. `playr` retries without the quality cap automatically; if it persists, update: `omarchy update`. |
| `The web client only works when logged-in` | Pass cookies: `playr --cookies chrome URL`. |
| Nothing plays, no error | Rerun with `-n` to see the commands, then `-v` for the reason. |
| `player not found: vlc` | `omarchy pkg add vlc`, or use `-p mpv`. |
| `--pipe` + VLC says `no moov before mdat` | Piped MP4 is not seekable for VLC. Use `-p mpv` with `--pipe`, or drop `--pipe`. |
| Video plays without sound | Install `ffmpeg`; some sites serve audio and video separately and merging needs it. |
| Wrong player opens | `--player` wins over everything; check `command -v vlc` resolves to the binary you expect. |
| VLC decodes on the iGPU (`Using Intel iHD driver`) | On NVIDIA hybrid laptops VLC prefers VA-API. Force the dGPU: add `[avcodec]` / `avcodec-hw=vdpau_avcodec` to `~/.config/vlc/vlcrc` (VLC 3.0 also accepts `--avcodec-hw=vdpau`). Confirm with `nvidia-smi pmon`. |
| `--print-url` exits 2 | That stream needs video+audio merging, so it has no single URL. Use playback or `-d` instead. |
| `no playable match for "…"` (exit 3) | Neither your library, Knaben, YTS, 1337x Movies, nor the curated Archive catalog has a film under those words. Try fewer words, check spelling, or pass a file/URL. |
| Magnet plays the wrong language or quality | The embedded engine picks the requested episode's file, else the largest video file; there is no per-file picker yet. |
| `VPN is not connected: no … interface found` (exit 2) | Connect your VPN first (the name must match `--vpn-iface`, or be one of `tun0`/`tun1`/`wg0`/`wg1`/`tailscale0`); or pass `--allow-no-vpn` to proceed unprotected. |
| `invalid magnet link: …` | The magnet could not be parsed offline (e.g. a truncated infohash); copy the full link. |
| `--sub-pick N: only X subtitle(s) found` (exit 2) | The torrent has fewer than N subtitle files. Omit `--sub-pick` (a TTY will prompt) or pick a number in range; `0` plays without subtitles. |
| `torrent failed: timed out waiting for torrent metadata` | That copy is dead (nobody serves its metadata); `find` moves to the next match automatically. |
| Local film not found | Check it is under a scanned folder or pass `--library /path`; only video extensions are indexed. |
| `search failed: …` with a network error | archive.org is unreachable (torrent engines are tried first and skipped silently on failure; rerun with `-vv` to see which). Playing URLs and files still works offline. |
| Wrong film was picked | `playr find "title" --list`, then `--pick <N>`. |
| A bare word is searched when it is a file | Put `./` in front of the path or add `--no-search`. |

## 9. Exit codes

| Code | Meaning |
| ---- | ------- |
| `0` | Success |
| `1` | Player, download, or I/O failure |
| `2` | Usage error (also what `clap` returns) |
| `3` | No `yt-dlp` extractor for the target, no media, or no local/catalog match |

## 10. Development

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
python3 scripts/size-budget.py
cargo deny check        # advisories, licenses, bans, sources (deny.toml)
cargo machete           # unused direct dependencies
cargo tree --duplicates # duplicate-version triage
```

`python3 scripts/size-budget.py` enforces the checked-in size-budget ratchet
in `size-budget.toml`: production files ≤ 1,000 lines, production functions
≤ 100 lines and ≤ 5 arguments. It has no third-party dependencies and runs in
under 2 seconds without building Rust. Run
`python3 scripts/size-budget.py --update` to regenerate the baseline after a
split lands (existing issue numbers are preserved); entries that shrink below
budget are reported as stale so they can be deleted. The tiny stdlib parser
self-tests run with `python3 scripts/test_size_budget.py`.

The supply-chain gates (`cargo install cargo-deny cargo-machete` to get the
tools) check the committed `Cargo.lock` against `deny.toml`: RustSec
advisories denied, licenses allow-listed as enumerated from the
lockfile when the policy was introduced (everything else denied by
default), wildcard
versions and non-crates.io sources denied, and duplicate crate versions
warned (they come from proc-macros and platform crates — see the
`multiple_crate_versions` rationale in `Cargo.toml`). CI runs both tools in
`.github/workflows/supply-chain.yml` on push and pull requests, plus a
weekly scheduled `cargo deny` run so new advisories surface without a code
push. `cargo machete` is blocking: it reported no unused dependencies when
introduced. The exact version pins in `Cargo.toml`, the dated advisory
exceptions in `deny.toml`, and how to propose a dependency upgrade are
documented in [docs/dependencies.md](docs/dependencies.md).

The test suite (run counts at time of writing, @`c0fe946`) is about 414
default library tests in `src/` (excluding `src/vistora/` and `src/bin/`;
including proptest properties for the parsers and normalisation), 94
end-to-end tests in `tests/cli.rs` that run the real binary against fake
`yt-dlp` and player shell scripts plus a loopback fixture HTTP server, and
6 doctests — about 514 tests in the default (no extra features) harness, so
nothing touches the network. Feature-gated tests are not in that count:
1,233 Vistora library tests (1 ignored) compile only under
`--features vistora`, and 28 `playr-gui` binary tests only under
`--features gui`. CI
(`.github/workflows/ci.yml`) runs the same commands, the rustdoc build,
an MSRV (Rust 1.100) check, and a release build.

Project layout:

```text
src/
├── main.rs      process entry: parse, init logging, map errors to exit codes
├── lib.rs       crate docs, module tree, exit-code constants
├── cli.rs       clap derive definitions only
├── error.rs     one thiserror enum + documented exit codes
├── media.rs     target classification, format selectors
├── ytdlp.rs     yt-dlp subprocess: probe, fetch, download, formats
├── player.rs    player subprocess: build, run, stdin piping
├── engine.rs    search-engine trait + ordered registry (Knaben, torrent group, archive)
├── torrent.rs   title search: YTS API + 1337x Movies listing, magnet building
├── knaben.rs    Knaben meta-search API client (many trackers, series included)
├── release.rs   release-name parser: clean title, year, season/episode, quality
├── search.rs    title search fallback: archive.org query, ranking, best file / magnet resolution
├── embedded.rs  magnet playback: librqbit session, VPN gate, localhost range server, subtitles
│                (split into embedded/{magnet,vpn,pick,range,session,subtitle_pick,subtitle}.rs)
├── tools.rs     managed yt-dlp copies: pinned releases, checksum-verified provisioning
├── history.rs   watch history: JSON state, dedup, next-episode derivation
├── tvmaze.rs    TVMaze episode metadata: season rollover for --next
├── library.rs   local film folders: walk, filename matching
├── util.rs      quoting, normalization, command rendering, error lines
├── run.rs       orchestration dispatch: decide the source, then play it
│                (setup/doctor/history/find/serve/record/moderation/playback/pipe/temp live in run/ submodules)
├── vistora/     VISTORA GPUI front-end (--features vistora): app shell,
│                components, pages, and the service layer over the modules above
└── bin/
    ├── playr-gui.rs  optional egui GUI binary (--features gui, frozen): search window over the CLI
    └── vistora.rs    VISTORA binary shim (--features vistora)
tests/
├── cli.rs       end-to-end tests with fake subprocesses
└── vistora_ui.rs  VISTORA UI integration tests (--features vistora-tests)
```

Rules the code follows: the library never calls `process::exit` and never
installs a `tracing` subscriber (that is `main.rs`'s job); errors are
typed so callers can match on them; diagnostics go to stderr via `tracing` while
user output stays on stdout; subprocess access is confined to the wrappers
(`ytdlp`, `player`; search HTTP is in-process via `ureq` in
`search`/`torrent`/`knaben`,
and the `sh -c command -v` probe in `util`); torrent traffic runs
in-process through `embedded` (`librqbit`).

## 11. Limitations

- No DRM support, by design, and no extractors for unlicensed hosts.
- Only sites `yt-dlp` supports. A page whose player is plain JavaScript has
  nothing to hand to a player.
- Local library matching is filename-based only. It does not read metadata,
  subtitles or hashes, so a badly named file will not be found.
- Magnet links are played by the embedded torrent engine behind a fail-closed
  VPN gate (`--vpn-iface` / `--allow-no-vpn`); a subtitle file from the
  torrent is downloaded and passed to the player when one is present
  (chosen interactively on a TTY, or with `--sub-pick`), and
  v2-only (BEP-52) magnets are not supported. An explicit subtitle
  choice (a `--sub-lang`, a `--sub-pick`, or the TTY picker's answer)
  is remembered per title in watch history and re-applied on later
  plays of that title — including `--next` — unless you pass
  `--sub-lang`/`--sub-pick` again; choosing `0`/none once makes
  future plays of that title subtitle-free until you choose again.
  Plays that make no explicit choice never overwrite the memory.
- Title search covers your local library, the Knaben meta-search and the
  YTS and 1337x Movies torrent indexes (main engines, via magnet links
  through the embedded engine and its VPN
  gate), and — as a fallback, or with `--no-torrent` — the Internet Archive's
  curated film collection (public domain, Creative Commons, openly licensed;
  user-upload buckets are skipped because their licensing cannot be
  verified). It is not a search over Netflix, Prime, or Disney+. If a title
  is missing everywhere, `playr` says so rather than guessing.
- 1337x puts its pages behind a Cloudflare challenge that often refuses
  HTTP requests outright (HTTP 403); fetches are direct-only, so a
  challenged 1337x is skipped for that search and Knaben, YTS (then the
  Archive) still run. YTS mirrors also move domains; the client uses
  `yts.pw`.
- "Best quality" is engine-specific: the tallest video file an Archive
  entry advertises, or the highest `--quality`-capped torrent variant (seed
  count breaks ties between variants of the same height) — never a re-encode.
- `--pipe` cannot seek.
- The player command is split on whitespace, so arguments containing spaces
  cannot be passed through `--player`; use a wrapper script instead.

## License

MIT — see [LICENSE](https://github.com/SupremeGard/playr/blob/main/LICENSE).
