# Packaging

## VISTORA (GPUI desktop app)

`VISTORA` is the GPUI desktop front-end (`crates/playr-vistora`, binary
`vistora`) built on the same `playr` engine: browse and play direct media,
local library files, and VPN-gated titles in the integrated VISTORA player,
with VLC or mpv available for external playback and fallback.

See [docs/PACKAGING.md](../docs/PACKAGING.md) for release channels,
archive contents, verification, and license records. See
[THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md) for third-party
notices.

Requires Rust 1.100+ and the GPUI platform dependencies for your OS;
see <https://gpui-kit.com/docs/installation.md>. From the repository
root:

```bash
cargo build --release -p playr-vistora --locked
```

This produces a single binary named `vistora`
(`target/release/vistora`, or `target/release/vistora.exe` on Windows).
To install the binary with Cargo:

```bash
cargo install --path crates/playr-vistora
```

Linux install (per-user); the desktop entry reuses the existing
`playr` icon (`packaging/playr.svg`), and AppStream metadata installs
to the per-user metainfo directory:

```bash
mkdir -p ~/.local/bin ~/.local/share/applications \
         ~/.local/share/metainfo \
         ~/.local/share/icons/hicolor/scalable/apps

cp target/release/vistora ~/.local/bin/
cp packaging/vistora.desktop ~/.local/share/applications/
cp packaging/vistora.metainfo.xml ~/.local/share/metainfo/
cp packaging/playr.svg ~/.local/share/icons/hicolor/scalable/apps/playr.svg
```

A TMDB API key is optional: set it in VISTORA's Settings (stored in
`vistora-settings.json`; the `TMDB_API_KEY` / `PLAYR_TMDB_API_KEY`
environment variables also work, with the Settings value winning). It
enables TMDB trending, popular, search, and details metadata; without a
key those sections are simply absent and the app otherwise works as
normal. Local sidecar artwork (`poster.jpg`/`cover.jpg` next to a movie
file, or a `.nfo` poster) always takes precedence, Jellyfin-style.

Settings and history live next to each other under the state home
(`$XDG_STATE_HOME`, or `~/.local/state` when unset):

- Settings: `<state-home>/playr/vistora-settings.json`
  (VISTORA-only; never read by the CLI)
- Watch history: `<state-home>/playr/history.json`
  (shared with the `playr` CLI)

On Windows and macOS there is no desktop entry to install: run the
`vistora` binary directly.

### Optional native-player Linux build

The default build uses the WebView backend and links no libmpv. An
optional Linux build uses the system libmpv player:

```bash
cargo build --release -p playr-vistora --features native-player --locked
```

Install `libmpv-dev` to build. Install `libmpv2` on Debian/Ubuntu or
`mpv-libs` on Fedora to run. Set `PLAYR_VISTORA_NATIVE_PLAYER=1` to select
native playback. The binary falls back to the WebView backend without
that variable. See [docs/PACKAGING.md](../docs/PACKAGING.md) for channel
details and libmpv license notes.

### Release artifact workflow

`.github/workflows/vistora-package.yml` runs on a `v*` tag push or manual
`workflow_dispatch` (an optional `version` input overrides the tag; manual
runs otherwise fall back to the `Cargo.toml` version). It builds the
default WebView archives with `cargo build --release -p playr-vistora --locked`
on each native runner and uploads one workflow artifact per platform
containing a versioned archive plus a `.sha256` sidecar. It does not create
a GitHub Release. A separate `native-linux-x86_64` job builds the optional
native-player Linux archive.

- `vistora-<version>-linux-x86_64.tar.gz`: `vistora`, `LICENSE`,
  `THIRD_PARTY_NOTICES.md`, `licenses/` (`Apache-2.0.txt`,
  `Fraunces-OFL.txt`, `Manrope-OFL.txt`, `hls.js-LICENSE.txt`),
  `vistora.desktop`, `vistora.metainfo.xml`, `playr.svg`. The binary uses
  WebView and links no libmpv.
- `vistora-native-<version>-linux-x86_64.tar.gz`: `vistora`, `LICENSE`,
  `THIRD_PARTY_NOTICES.md`, `licenses/` (`Apache-2.0.txt`,
  `Fraunces-OFL.txt`, `Manrope-OFL.txt`, `hls.js-LICENSE.txt`),
  `vistora.desktop`, `vistora.metainfo.xml`, `playr.svg`. Built with
  `cargo build --release -p playr-vistora --features native-player
  --locked`. It links system libmpv and selects native playback with
  `PLAYR_VISTORA_NATIVE_PLAYER`. The archive does not bundle libmpv or
  FFmpeg libraries.
- `vistora-<version>-macos-aarch64.tar.gz`: `vistora`, `LICENSE`,
  `THIRD_PARTY_NOTICES.md`, and `licenses/` (`Apache-2.0.txt`,
  `Fraunces-OFL.txt`, `Manrope-OFL.txt`, `hls.js-LICENSE.txt`).
- `vistora-<version>-windows-x86_64.zip`: `vistora.exe`, `LICENSE`,
  `THIRD_PARTY_NOTICES.md`, `licenses/` (`Apache-2.0.txt`,
  `Fraunces-OFL.txt`, `Manrope-OFL.txt`, `hls.js-LICENSE.txt`), and
  `WebView2Loader.dll` when `build.rs` emits it beside the binary (MSVC
  links `WebView2LoaderStatic`).

Each archive is verified with `scripts/verify-vistora-archive.py` before
upload. The Linux WebView job captures `ldd` output and fails if it shows
libmpv. The native Linux job captures `ldd` output and requires a libmpv
line. `scripts/package-vistora.py` builds the archives and `.sha256`
sidecars; `python3 scripts/test_packaging.py` tests the packager and archive
verifier. Every archive ships `THIRD_PARTY_NOTICES.md` with the generated
transitive crate table. Run
`python3 scripts/generate_third_party_notices.py --check` to check that
table for drift.

The workflow produces these archives when it runs; no prebuilt artifacts
are checked into the repository.

### Current limitations

- Linux ships bare `.tar.gz` archives with a binary, license and notice
  files, and the desktop entry, metainfo, and icon only. There is no
  `.deb`/`.rpm`/AppImage or other distribution package. The per-user
  desktop entry install above remains the supported Linux setup. The
  native-player archive is also a bare `.tar.gz` and requires system
  libmpv at runtime.
- macOS has no `.app` bundle, `.dmg` image, `codesign` signing, or
  notarization yet. The archive is an unsigned bare binary.
- Windows has no installer or MSIX. gpui-kit 0.13's headless renderer is
  macOS/Linux-only, so Windows CI proves compile, clippy, test
  compilation, and the release package; GUI verification remains a manual
  capture.
- No signed releases or signed artifacts; the workflow provides SHA-256
  checksum files only.
- `THIRD_PARTY_NOTICES.md` records direct dependencies, a generated table
  of transitive crate names, versions, and license identifiers, vendored
  hls.js, bundled fonts, and the optional native-player library note.
  Release archives ship `licenses/` with the Apache-2.0, hls.js, Fraunces,
  and Manrope license texts. Full license text files for every transitive
  crate SPDX family are not bundled yet, and release-specific libmpv and
  FFmpeg terms still need review. See
  [docs/PACKAGING.md](../docs/PACKAGING.md) and
  [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md).
