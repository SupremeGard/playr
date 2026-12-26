# Packaging and licenses

This reference describes the VISTORA release channels, archive contents, verification commands, and license records. `packaging/README.md` covers local build and install steps. `THIRD_PARTY_NOTICES.md` at the repository root lists third-party notices.

## Channels and platforms

VISTORA has two channels on Linux, macOS, and Windows. The WebView channel is the unchanged compatibility artifact. The native channel builds with the `native-player` feature and uses libmpv through runtime dynamic loading, with native GPUI controls and menus.

- WebView archives are built with `cargo build --release -p playr-vistora --locked`. They do not compile or link libmpv and keep the WebView player.
- Native archives are built with `cargo build --release -p playr-vistora --features native-player --locked`. In a `native-player` build, native playback is selected by default when a libmpv runtime library is found; set `PLAYR_VISTORA_NATIVE_PLAYER=0` to keep WebView fallback. If the library is missing or cannot be loaded, VISTORA warns once and falls back to WebView.

Native builds use hand-written libmpv FFI loaded through `libloading`, so there is no compile-time libmpv link dependency. Runtime lookup order is:

- Linux: `libmpv.so.2`, `libmpv.so.1`, then `libmpv.so` from the system loader path.
- macOS: `libmpv.dylib` and `libmpv.2.dylib` beside the executable, then `Contents/Frameworks/` inside `vistora.app` (when running from an app bundle), then loader paths, `/opt/homebrew/lib/libmpv.dylib`, and `/usr/local/lib/libmpv.dylib`.
- Windows: `mpv-2.dll`, `libmpv-2.dll`, then `libmpv.dll` beside the executable, then the same names under the `mpv/` subfolder beside the executable.

### Linux archives

The WebView archive is `vistora-<version>-linux-x86_64.tar.gz`. The native archive is `vistora-native-<version>-linux-x86_64.tar.gz`.

Archive members for both Linux channels:

- `vistora`: release binary.
- `LICENSE`: project MIT license.
- `THIRD_PARTY_NOTICES.md`: third-party notices, including the generated transitive crate table.
- `licenses/`: `Apache-2.0.txt`, `Fraunces-OFL.txt`, `Manrope-OFL.txt`, and `hls.js-LICENSE.txt`.
- `vistora.desktop`: desktop entry.
- `vistora.metainfo.xml`: AppStream metadata.
- `playr.svg`: application icon.

The native Linux archive does not bundle libmpv, libavcodec, or libavformat. The target machine must install the system runtime packages, for example `libmpv2` on Debian/Ubuntu or `mpv-libs` on Fedora; package names can differ by distribution release. Both Linux channels load no libmpv at process start, so neither archive has a libmpv line in `ldd` output.

### macOS archives

The WebView archive is `vistora-<version>-macos-aarch64.tar.gz` and contains the flat `vistora` binary plus `LICENSE`, `THIRD_PARTY_NOTICES.md`, and `licenses/`.

The native archive is `vistora-native-<version>-macos-aarch64.tar.gz` and contains:

- `vistora.app/Contents/MacOS/vistora`: release binary.
- `vistora.app/Contents/Info.plist`: application bundle metadata.
- `vistora.app/Contents/Frameworks/*.dylib`: bundled libmpv and staged runtime dylib dependencies.
- `LICENSE`, `THIRD_PARTY_NOTICES.md`, and `licenses/` at the archive root.

The native macOS bundle is unsigned and not notarized. `scripts/stage_macos_libmpv.py` stages libmpv and its non-system dylib dependencies for the release workflow and rewrites their install names to `@loader_path`; the workflow ad-hoc signs the staged dylibs before packaging.

### Windows archives

The WebView archive is `vistora-<version>-windows-x86_64.zip` and contains `vistora.exe`, `LICENSE`, `THIRD_PARTY_NOTICES.md`, `licenses/`, and `WebView2Loader.dll` when `build.rs` emits it beside the binary. MSVC links `WebView2LoaderStatic`.

The native archive is `vistora-native-<version>-windows-x86_64.zip` and contains:

- `vistora.exe`.
- Bundled runtime DLLs at the archive root beside the executable, including a libmpv DLL (`mpv-2.dll`, `libmpv-2.dll`, or `libmpv.dll`).
- `WebView2Loader.dll` when `build.rs` emits it beside the binary.
- `LICENSE`, `THIRD_PARTY_NOTICES.md`, and `licenses/`.

The native Windows archive is unsigned and has no installer or MSIX. The release workflow obtains a Windows mpv development build for the bundled runtime DLLs.

Every archive ships `THIRD_PARTY_NOTICES.md` with the generated transitive crate table. Each uploaded archive has a sibling `.sha256` sidecar.

## Building and packaging

Build a local native binary with:

```bash
cargo build --release -p playr-vistora --features native-player --locked
```

`scripts/package-vistora.py` builds archives and `.sha256` sidecars. Native macOS and Windows archives need repeatable `--runtime-lib PATH` arguments:

```bash
python3 scripts/package-vistora.py archive \
  --platform macos --channel native --version 1.9.0 \
  --binary target/release/vistora \
  --runtime-lib /path/to/libmpv.dylib \
  --runtime-lib /path/to/libavcodec.dylib \
  --out-dir dist
```

Rules enforced by the packager:

- WebView archives never accept runtime libraries.
- Linux native archives never accept runtime libraries; libmpv comes from the system.
- macOS native archives require at least one `libmpv.dylib` or `libmpv.*.dylib` runtime library; every runtime library must be a `.dylib` and is placed under `vistora.app/Contents/Frameworks/`.
- Windows native archives require at least one of `mpv-2.dll`, `libmpv-2.dll`, or `libmpv.dll`; every runtime library must be a `.dll` and is placed at the archive root.
- Duplicate runtime basenames, existing-member collisions, and missing files fail before any archive or sidecar is written.

## Verification

Run the packaging tests and notice generator check:

```bash
python3 scripts/test_packaging.py
python3 scripts/generate_third_party_notices.py --check
```

`scripts/verify-vistora-archive.py` verifies an archive with `--channel webview|native` and `--platform linux|macos|windows` (`--platform` defaults to `linux`).

```bash
python3 scripts/verify-vistora-archive.py \
  dist/vistora-1.9.0-linux-x86_64.tar.gz \
  --channel webview --platform linux

python3 scripts/verify-vistora-archive.py \
  dist/vistora-native-1.9.0-linux-x86_64.tar.gz \
  --channel native --platform linux

python3 scripts/verify-vistora-archive.py \
  dist/vistora-native-1.9.0-macos-aarch64.tar.gz \
  --channel native --platform macos

python3 scripts/verify-vistora-archive.py \
  dist/vistora-native-1.9.0-windows-x86_64.zip \
  --channel native --platform windows
```

The verifier checks:

- The archive is readable and is a `.tar.gz` or `.zip`.
- Every member is under one top-level directory named after the archive stem.
- No member path is absolute or contains `..`.
- No member is a symlink or hard link.
- Required members exist, including the platform-appropriate binary path, `LICENSE`, `THIRD_PARTY_NOTICES.md`, and all four files under `licenses/`. Linux archives also require `vistora.desktop`, `vistora.metainfo.xml`, and `playr.svg`.
- macOS native archives require `vistora.app/Contents/MacOS/vistora`, `vistora.app/Contents/Info.plist`, and a libmpv dylib under `vistora.app/Contents/Frameworks/`.
- Windows native archives require `vistora.exe` and a libmpv DLL at the archive root.
- Bundled library placement: WebView and Linux native archives reject bundled libmpv/libavcodec/libavformat library members; macOS native accepts bundled library dylibs only under `Contents/Frameworks/`; Windows native accepts bundled library DLLs only at the archive root.
- `LICENSE` contains MIT license text.
- `THIRD_PARTY_NOTICES.md` contains the markers `libmpv`, `GPL`, `LGPL`, `hls.js`, and `Apache`.
- License text files contain their expected markers.
- With `--ldd-file PATH`, neither channel may have a libmpv line: libmpv is loaded dynamically at runtime rather than linked at startup.

Linux archive check:

```bash
tmp="$(mktemp -d)"
tar -xzf dist/vistora-native-1.9.0-linux-x86_64.tar.gz -C "$tmp"
ldd "$tmp/vistora-native-1.9.0-linux-x86_64/vistora" > "$tmp/ldd.txt"
if grep -q libmpv "$tmp/ldd.txt"; then
  echo "archive must load libmpv dynamically and not link it" >&2
  exit 1
fi
python3 scripts/verify-vistora-archive.py \
  dist/vistora-native-1.9.0-linux-x86_64.tar.gz \
  --channel native --platform linux --ldd-file "$tmp/ldd.txt"
```

The separate `native-linux-x86_64`, `native-macos-aarch64`, and `native-windows-x86_64` jobs in `.github/workflows/vistora-package.yml` build and verify the native archives; the existing package matrix keeps producing the WebView archives.

## Current limitations

- Linux archives are bare `.tar.gz` files. There is no `.deb`, `.rpm`, AppImage, or other distribution package. The native-player archive is also a bare `.tar.gz` and requires system libmpv at runtime.
- macOS native archives use an app-bundle layout but are unsigned, not notarized, and have no `.dmg` image. WebView macOS archives remain unsigned bare tar.gz files.
- Windows native archives are unsigned zip files with no installer or MSIX.
- No archive or release is signed. The workflow writes SHA-256 sidecar files only.
- `.github/workflows/vistora-package.yml` uploads workflow artifacts. It does not create a GitHub Release.
- macOS and Windows native runtime smoke and hardware playback are not verified by CI yet; CI proves compile, lint, unit tests, packaging layout, and archive verification. Linux has live runtime proof on the validation host.
- `THIRD_PARTY_NOTICES.md` includes a generated table of transitive crate names, versions, and license identifiers. Full license text files for every transitive SPDX family are not bundled yet, and release-specific libmpv and FFmpeg terms still need review before distribution.

## Licenses

This section records what each archive contains and what it links. It is not legal advice. Confirm distribution obligations with qualified counsel before shipping release artifacts.

### Project and direct components

- The playr workspace and VISTORA use the MIT license. See `LICENSE`, Copyright (c) 2026 playr contributors.
- `THIRD_PARTY_NOTICES.md` lists direct Rust dependencies for `playr` 1.9.0 and `playr-vistora` 1.9.0 with resolved versions and SPDX license identifiers from `cargo metadata --locked --all-features --format-version 1`. The table records MIT, Apache-2.0, and combinations such as `MIT OR Apache-2.0`, `Apache-2.0 OR MIT`, and `Apache-2.0 OR ISC OR MIT`. `librqbit` 9.0.1 and `gpui-fast-wgpu` 0.1.22 are Apache-2.0. `gpui-kit` 0.13.0 and `gpui-webview` 0.13.0 are Apache-2.0.
- `THIRD_PARTY_NOTICES.md` also includes a generated table of every non-workspace crate in the resolved `Cargo.lock` graph, with crate name, version, and license identifier from `cargo metadata --locked --all-features --format-version 1`. `scripts/generate_third_party_notices.py` writes the table, and CI runs `python3 scripts/generate_third_party_notices.py --check` to detect drift. The table covers optional and platform-specific packages in the lock graph, so it is not a per-archive inventory.
- Vendored hls.js 1.5.13 is Apache-2.0. The asset is `crates/playr-vistora/assets/vendor/hls/hls.min.js`. Its repository license text is `crates/playr-vistora/assets/vendor/hls/LICENSE`. Release archives ship it as `licenses/hls.js-LICENSE.txt` and ship the full Apache-2.0 text at `licenses/Apache-2.0.txt`. Provenance and checksums are in `crates/playr-vistora/assets/vendor/hls/PROVENANCE.md`. hls.js is embedded in the VISTORA binary as an asset.
- Bundled fonts `crates/playr-vistora/assets/fonts/Fraunces.ttf` and `Manrope.ttf` use the SIL Open Font License 1.1 (`SIL OFL 1.1`). Their license texts are repository `licenses/Fraunces-OFL.txt` and `licenses/Manrope-OFL.txt`. Release archives ship both files under `licenses/`. They are embedded in the binary with `include_bytes!`.
- Rust transitive dependency licenses are governed by the allow-list in `deny.toml`. `cargo deny --workspace --all-features check` permits MIT, Apache-2.0, Apache-2.0 WITH LLVM-exception, BSD-2-Clause, BSD-3-Clause, ISC, Unicode-3.0, Zlib, MPL-2.0, 0BSD, BSL-1.0, CC0-1.0, and CDLA-Permissive-2.0. Licenses outside the allow-list fail the gate.
- Native-player builds load libmpv dynamically at runtime. mpv and libmpv are GPL-2.0-or-later or LGPL-2.1-or-later depending on build flags. libmpv can link FFmpeg under LGPL-2.1-or-later or GPL-2.0-or-later depending on the FFmpeg build. VISTORA does not link FFmpeg directly. Linux uses the system libmpv package; macOS and Windows native archives bundle libmpv and staged runtime libraries.

### Bundled and system-linked components

| Component | Linux WebView archive | Native Linux archive | WebView macOS/Windows archives | Native macOS/Windows archives | Source |
| --- | --- | --- | --- | --- | --- |
| `vistora` binary | bundled | bundled | bundled | bundled | built from this workspace |
| `LICENSE`, `THIRD_PARTY_NOTICES.md`, and `licenses/` | bundled | bundled | bundled | bundled | repository root and `licenses/` |
| desktop entry, metainfo, icon | bundled | bundled | not included | not included | `packaging/` |
| hls.js and fonts | embedded in binary | embedded in binary | embedded in binary | embedded in binary | `crates/playr-vistora/assets/` |
| libmpv | not linked, not bundled | loaded dynamically from system library, not bundled | not compiled, not bundled | bundled runtime library (`Contents/Frameworks` on macOS, root next to `vistora.exe` on Windows) | `libmpv2`/`mpv-libs` package on Linux; staged runtime build on macOS/Windows |
| FFmpeg | not linked, not bundled | loaded through system libmpv, not bundled | not compiled, not bundled | loaded through bundled libmpv; runtime dylibs/DLLs staged when required | package dependency of libmpv; staged runtime closure on macOS/Windows |

### Distribution obligations

- Every archive includes `LICENSE`, `THIRD_PARTY_NOTICES.md`, and the four files in `licenses/`. The MIT license requires the copyright and permission notice to accompany copies.
- hls.js is Apache-2.0. Apache-2.0 requires the license text and notices with redistributed copies. `licenses/hls.js-LICENSE.txt` carries the Dailymotion and Brightcove notices and the Apache-2.0 short form, and `licenses/Apache-2.0.txt` carries the full Apache License 2.0 text.
- The bundled fonts use SIL OFL 1.1. The OFL requires the copyright notice and license text when the fonts are redistributed. `licenses/Fraunces-OFL.txt` and `licenses/Manrope-OFL.txt` ship the full SIL OFL 1.1 text with each font's copyright notice.
- Native builds use libmpv dynamically. When redistributing a Linux native binary against a system-provided libmpv, or a macOS/Windows native archive carrying bundled libmpv and runtime libraries, the mpv/libmpv and FFmpeg license terms (GPL-2.0-or-later or LGPL-2.1-or-later depending on the build) apply. GPL builds require corresponding source for the combined work and license text; LGPL builds require relinking rights and corresponding source for the library. Confirm the license and source-offer obligations of the libmpv and FFmpeg build used for each release before distributing it. This document is not legal advice.

### Remaining license gaps

- Archives do not bundle full license text files for every transitive crate SPDX family yet. `THIRD_PARTY_NOTICES.md` includes the generated crate, version, and license-identifier table, and `deny.toml` gates the allowed license set. Use `cargo metadata` or `cargo deny` for the complete resolved inventory.
- Archives ship `LICENSE`, `THIRD_PARTY_NOTICES.md`, and `licenses/` with the full Apache-2.0, hls.js, Fraunces OFL, and Manrope OFL texts.
- Native-player archives have not had a jurisdiction-specific review of the target distribution's libmpv and FFmpeg build, and bundled macOS/Windows runtime libraries do not yet carry per-library license texts. Release-specific libmpv and FFmpeg license terms and texts remain a gap. Confirm those terms before shipping.
- The archive verifier checks layout, required notices and license text markers, bundled-library placement, and that libraries are not linked at process start. It does not check every transitive dependency license or legal compliance.
