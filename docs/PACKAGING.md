# Packaging and licenses

This reference describes the VISTORA release channels, archive contents, verification commands, and license records. `packaging/README.md` covers local build and install steps. `THIRD_PARTY_NOTICES.md` at the repository root lists third-party notices.

## Linux channels

VISTORA has two Linux channels. The default WebView archive is the standard release artifact. The native-player archive is optional and requires system libmpv at runtime.

### Default WebView archive

Build the default binary with:

```bash
cargo build --release -p playr-vistora --locked
```

The binary uses the WebView backend by default and links no libmpv. The release workflow packages `vistora-<version>-linux-x86_64.tar.gz`.

Archive members:

- `vistora`: release binary.
- `LICENSE`: project MIT license.
- `THIRD_PARTY_NOTICES.md`: third-party notices, including the generated transitive crate table.
- `licenses/`: `Apache-2.0.txt`, `Fraunces-OFL.txt`, `Manrope-OFL.txt`, and `hls.js-LICENSE.txt`.
- `vistora.desktop`: desktop entry.
- `vistora.metainfo.xml`: AppStream metadata.
- `playr.svg`: application icon.

### Optional native-player package

Build the native-player binary with:

```bash
cargo build --release -p playr-vistora --features native-player --locked
```

The `native-player` feature is Linux only. It enables the optional direct dependency `gpui-fast-wgpu = "=0.1.22"` for the GPU texture path and links the system libmpv through hand-written FFI. WebView remains the default backend in the binary until `PLAYR_VISTORA_NATIVE_PLAYER` selects native playback. Accepted truthy values are `1`, `true`, and `yes`, case-insensitive after whitespace trimming. Falsy values and unset values keep WebView.

Build and runtime requirements:

- `libmpv-dev` on Debian/Ubuntu provides the linker library for the build.
- `libmpv2` on Debian/Ubuntu provides the runtime library.
- `mpv-libs` on Fedora provides the runtime library.
- Package names can differ by distribution release. Confirm them with distribution metadata.
- The system libmpv package brings its own FFmpeg libraries at runtime.

The release workflow packages the native build as `vistora-native-<version>-linux-x86_64.tar.gz`.

Archive members:

- `vistora`: release binary linked against system libmpv.
- `LICENSE`: project MIT license.
- `THIRD_PARTY_NOTICES.md`: third-party notices, including the generated transitive crate table.
- `licenses/`: `Apache-2.0.txt`, `Fraunces-OFL.txt`, `Manrope-OFL.txt`, and `hls.js-LICENSE.txt`.
- `vistora.desktop`: desktop entry.
- `vistora.metainfo.xml`: AppStream metadata.
- `playr.svg`: application icon.

The native archive does not bundle libmpv, libavcodec, or libavformat. The target machine must install the system runtime packages. `ldd` on the native binary shows a libmpv line. `ldd` on the default WebView binary shows no libmpv line.

## macOS and Windows WebView archives

The release workflow also builds the default WebView channel on native runners.

- macOS arm64: `vistora-<version>-macos-aarch64.tar.gz` contains `vistora`, `LICENSE`, `THIRD_PARTY_NOTICES.md`, and `licenses/` (`Apache-2.0.txt`, `Fraunces-OFL.txt`, `Manrope-OFL.txt`, and `hls.js-LICENSE.txt`).
- Windows x86_64: `vistora-<version>-windows-x86_64.zip` contains `vistora.exe`, `LICENSE`, `THIRD_PARTY_NOTICES.md`, `licenses/` (`Apache-2.0.txt`, `Fraunces-OFL.txt`, `Manrope-OFL.txt`, and `hls.js-LICENSE.txt`), and `WebView2Loader.dll` when `build.rs` emits it beside the binary. MSVC links `WebView2LoaderStatic`.

Every archive ships `THIRD_PARTY_NOTICES.md` with the generated transitive crate table. Each uploaded archive has a sibling `.sha256` sidecar.

## Current limitations

- Linux archives are bare `.tar.gz` files. There is no `.deb`, `.rpm`, AppImage, or other distribution package. The native-player channel is also a bare `.tar.gz`.
- macOS has no `.app` bundle and no `.dmg` image. There is no `codesign` signing or notarization.
- Windows has no installer and no MSIX.
- No archive or release is signed. The workflow writes SHA-256 sidecar files only.
- `.github/workflows/vistora-package.yml` uploads workflow artifacts. It does not create a GitHub Release.
- The native-player archive is Linux only and requires system libmpv at runtime.
- `THIRD_PARTY_NOTICES.md` includes a generated table of transitive crate names, versions, and license identifiers. Full license text files for every transitive SPDX family are not bundled yet, and release-specific libmpv and FFmpeg terms still need review before distribution.

## Verification

Run the packaging tests and notice generator check:

```bash
python3 scripts/test_packaging.py
python3 scripts/generate_third_party_notices.py --check
```

`scripts/package-vistora.py` builds the release archives and `.sha256`
sidecars; `scripts/test_packaging.py` tests the packager and archive
verifier.

The notice check exits non-zero when the generated table in `THIRD_PARTY_NOTICES.md` differs from `cargo metadata --locked --all-features --format-version 1`.

Verify an archive with `--channel webview|native` and `--platform linux|macos|windows`. `--platform` defaults to `linux`.

```bash
python3 scripts/verify-vistora-archive.py \
  dist/vistora-1.9.0-linux-x86_64.tar.gz \
  --channel webview --platform linux

python3 scripts/verify-vistora-archive.py \
  dist/vistora-native-1.9.0-linux-x86_64.tar.gz \
  --channel native --platform linux
```

The verifier checks these conditions:

- The archive is readable and is a `.tar.gz` or `.zip`.
- Every member is under one top-level directory named after the archive stem, such as `vistora-1.9.0-linux-x86_64/`.
- No member path is absolute or contains `..`.
- No member is a symlink or hard link.
- Required members exist: `vistora` or `vistora.exe`, `LICENSE`, `THIRD_PARTY_NOTICES.md`, `licenses/Apache-2.0.txt`, `licenses/Fraunces-OFL.txt`, `licenses/Manrope-OFL.txt`, and `licenses/hls.js-LICENSE.txt`. Linux archives also require `vistora.desktop`, `vistora.metainfo.xml`, and `playr.svg`.
- `LICENSE` contains MIT license text.
- `THIRD_PARTY_NOTICES.md` contains the markers `libmpv`, `GPL`, `LGPL`, `hls.js`, and `Apache`.
- `licenses/Apache-2.0.txt` contains `Apache License` and `Version 2.0, January 2004`.
- `licenses/Fraunces-OFL.txt` contains `SIL Open Font License` and `Fraunces`.
- `licenses/Manrope-OFL.txt` contains `SIL Open Font License` and `Manrope`.
- `licenses/hls.js-LICENSE.txt` contains `Dailymotion` and `Apache`.
- No member is a bundled `libmpv*`, `libavcodec*`, or `libavformat*` library file.

Pass `--ldd-file PATH` to check linkage. WebView archives must have no `libmpv` line in the ldd file. Native archives must have a `libmpv` line.

Linux WebView check:

```bash
tmp="$(mktemp -d)"
tar -xzf dist/vistora-1.9.0-linux-x86_64.tar.gz -C "$tmp"
ldd "$tmp/vistora-1.9.0-linux-x86_64/vistora" > "$tmp/ldd.txt"
if grep -q libmpv "$tmp/ldd.txt"; then
  echo "WebView archive must not link libmpv" >&2
  exit 1
fi
python3 scripts/verify-vistora-archive.py \
  dist/vistora-1.9.0-linux-x86_64.tar.gz \
  --channel webview --platform linux --ldd-file "$tmp/ldd.txt"
```

Linux native check:

```bash
tmp="$(mktemp -d)"
tar -xzf dist/vistora-native-1.9.0-linux-x86_64.tar.gz -C "$tmp"
ldd "$tmp/vistora-native-1.9.0-linux-x86_64/vistora" > "$tmp/ldd.txt"
grep libmpv "$tmp/ldd.txt"
python3 scripts/verify-vistora-archive.py \
  dist/vistora-native-1.9.0-linux-x86_64.tar.gz \
  --channel native --platform linux --ldd-file "$tmp/ldd.txt"
```

List archive members with `tar -tzf <archive>` or `unzip -l <archive>`. On Debian/Ubuntu, `dpkg -S` can identify the package that owns the resolved libmpv path reported by `ldd`.

## Licenses

This section records what each archive contains and what it links. It is not legal advice. Confirm distribution obligations with qualified counsel before shipping release artifacts.

### Project and direct components

- The playr workspace and VISTORA use the MIT license. See `LICENSE`, Copyright (c) 2026 playr contributors.
- `THIRD_PARTY_NOTICES.md` lists direct Rust dependencies for `playr` 1.9.0 and `playr-vistora` 1.9.0 with resolved versions and SPDX license identifiers from `cargo metadata --locked --all-features --format-version 1`. The table records MIT, Apache-2.0, and combinations such as `MIT OR Apache-2.0`, `Apache-2.0 OR MIT`, and `Apache-2.0 OR ISC OR MIT`. `librqbit` 8.1.1 and `gpui-fast-wgpu` 0.1.22 are Apache-2.0. `gpui-kit` 0.13.0 and `gpui-webview` 0.13.0 are Apache-2.0.
- `THIRD_PARTY_NOTICES.md` also includes a generated table of every non-workspace crate in the resolved `Cargo.lock` graph, with crate name, version, and license identifier from `cargo metadata --locked --all-features --format-version 1`. `scripts/generate_third_party_notices.py` writes the table, and CI runs `python3 scripts/generate_third_party_notices.py --check` to detect drift. The table covers optional and platform-specific packages in the lock graph, so it is not a per-archive inventory.
- Vendored hls.js 1.5.13 is Apache-2.0. The asset is `crates/playr-vistora/assets/vendor/hls/hls.min.js`. Its repository license text is `crates/playr-vistora/assets/vendor/hls/LICENSE`. Release archives ship it as `licenses/hls.js-LICENSE.txt` and ship the full Apache-2.0 text at `licenses/Apache-2.0.txt`. Provenance and checksums are in `crates/playr-vistora/assets/vendor/hls/PROVENANCE.md`. hls.js is embedded in the VISTORA binary as an asset.
- Bundled fonts `crates/playr-vistora/assets/fonts/Fraunces.ttf` and `crates/playr-vistora/assets/fonts/Manrope.ttf` use the SIL Open Font License 1.1 (`SIL OFL 1.1`). Their license texts are repository `licenses/Fraunces-OFL.txt` and `licenses/Manrope-OFL.txt`. Release archives ship both files under `licenses/`. They are embedded in the binary with `include_bytes!`.
- Rust transitive dependency licenses are governed by the allow-list in `deny.toml`. `cargo deny --workspace --all-features check` permits MIT, Apache-2.0, Apache-2.0 WITH LLVM-exception, BSD-2-Clause, BSD-3-Clause, ISC, Unicode-3.0, Zlib, MPL-2.0, 0BSD, BSL-1.0, CC0-1.0, and CDLA-Permissive-2.0. Licenses outside the allow-list fail the gate.
- The optional native-player feature links the system libmpv library. mpv and libmpv are GPL-2.0-or-later or LGPL-2.1-or-later depending on build flags. libmpv can link FFmpeg under LGPL-2.1-or-later or GPL-2.0-or-later depending on the FFmpeg build. The VISTORA build links no FFmpeg library directly. The system libmpv package supplies libmpv and its FFmpeg dependencies at runtime.

### Bundled and system-linked components

| Component | Linux WebView archive | Native-player Linux archive | macOS and Windows archives | Source |
| --- | --- | --- | --- | --- |
| `vistora` binary | bundled | bundled | bundled | built from this workspace |
| `LICENSE`, `THIRD_PARTY_NOTICES.md`, and `licenses/` | bundled | bundled | bundled | repository root and `licenses/` |
| desktop entry, metainfo, icon | bundled | bundled | not included | `packaging/` |
| hls.js and fonts | embedded in binary | embedded in binary | embedded in binary | `crates/playr-vistora/assets/` |
| libmpv | not linked, not bundled | dynamically linked system library, not bundled | not linked, not bundled | `libmpv2` or `mpv-libs` package |
| FFmpeg | not linked, not bundled | loaded through system libmpv, not bundled | not linked, not bundled | package dependency of libmpv |

### Distribution obligations

- Every archive includes `LICENSE`, `THIRD_PARTY_NOTICES.md`, and the four files in `licenses/`. The MIT license requires the copyright and permission notice to accompany copies.
- hls.js is Apache-2.0. Apache-2.0 requires the license text and notices with redistributed copies. `licenses/hls.js-LICENSE.txt` carries the Dailymotion and Brightcove notices and the Apache-2.0 short form, and `licenses/Apache-2.0.txt` carries the full Apache License 2.0 text.
- The bundled fonts use SIL OFL 1.1. The OFL requires the copyright notice and license text when the fonts are redistributed. `licenses/Fraunces-OFL.txt` and `licenses/Manrope-OFL.txt` ship the full SIL OFL 1.1 text with each font's copyright notice.
- Native-player archives link system libmpv and do not bundle it. If you distribute a binary linked against GPL-licensed libmpv, GPL terms require the corresponding source for the combined work and the license text. If you distribute a binary linked against LGPL-licensed libmpv, LGPL terms require relinking rights and corresponding source for the library. FFmpeg under LGPL or GPL adds its own terms through the libmpv package. Confirm the license and source-offer obligations of the system libmpv and FFmpeg build used for a release before distributing that binary. This document is not legal advice.

### Remaining license gaps

- Archives do not bundle full license text files for every transitive crate SPDX family yet. `THIRD_PARTY_NOTICES.md` includes the generated crate, version, and license-identifier table, and `deny.toml` gates the allowed license set. Use `cargo metadata` or `cargo deny` for the complete resolved inventory.
- Archives ship `LICENSE`, `THIRD_PARTY_NOTICES.md`, and `licenses/` with the full Apache-2.0, hls.js, Fraunces OFL, and Manrope OFL texts.
- Native-player archives have not had a jurisdiction-specific review of the target distribution's libmpv and FFmpeg build. Release-specific libmpv and FFmpeg license terms and texts remain a gap. Confirm those terms before shipping.
- The archive verifier checks layout, required notices and license text markers, forbidden bundled libraries, and libmpv linkage. It does not check every transitive dependency license or legal compliance.
