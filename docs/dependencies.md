# Dependencies and supply-chain policy

Playr is a workspace with a committed `Cargo.lock`. Every dependency costs
compile time, binary size, and supply-chain exposure, so the graph is
gated rather than convenient (issue #108). This page summarises the
policy in `deny.toml`, the exact pins and version rationale documented
inline in the workspace `Cargo.toml` (shared dependencies in
`[workspace.dependencies]`, shared package metadata in
`[workspace.package]`) and in `crates/playr/Cargo.toml` and
`crates/vistora/Cargo.toml`, and how to propose a change.

## Gates

Run locally (tools: `cargo install cargo-deny cargo-machete`):

```bash
cargo deny --workspace --all-features check  # advisories, licenses, bans, sources
cargo machete                                # unused direct dependencies (blocking in CI)
cargo tree --duplicates                      # duplicate-version triage
```

CI (`.github/workflows/supply-chain.yml`) runs `cargo deny --workspace
--all-features check` on push to `main` and on pull requests, and weekly on a
schedule so new RustSec advisories surface between code pushes. The
policy in `deny.toml`:

- **Advisories**: vulnerabilities and yanked versions fail. librqbit
  =9.0.1 brings quick-xml >= 0.41 via librqbit-upnp (RUSTSEC-2026-0194 and
  -0195 fixed) and url is 2.5.9 (RUSTSEC-2026-0592 fixed). One narrow,
  dated exception remains: RUSTSEC-2026-0293 (ringbuf 0.4.8 via
  librqbit-utp 0.7.0, which requires ^0.4.7 so fixed >=0.5.2 cannot be
  selected; upstream agerasev/ringbuf#60; expiry 2027-06-16).
  RUSTSEC-2026-0724 (malformed D-Bus header field or unknown flag DoS),
  RUSTSEC-2026-0740 (zbus message memory and handshake DoS plus panic),
  RUSTSEC-2026-0741 (zvariant signature memory use plus panic), and
  RUSTSEC-2026-0752 (zbus service object-tree deadlock) are fixed with
  zbus 5.19.3, zbus 6.12.0, and zvariant 5.15.2. VISTORA pins the direct
  Linux dependency `zbus = "=5.19.3"` (which also satisfies the pinned
  `gpui-kit =0.13.0` transitive crates requiring zbus ^5.5: accesskit_unix,
  ashpd, atspi, oo7), and the `notify-rust` zbus 6.x path is at 6.12.0;
  both resolve the shared zvariant 5.15.2. The
  RUSTSEC-2026-0724 exception was removed; no blanket ignores.
- **Licenses**: allow-list only, everything else denied by default.
  The list is the set actually present in the baseline lockfile
  (MIT, Apache-2.0 incl. the LLVM-exception form, BSD-2/3-Clause,
  ISC, Unicode-3.0, Zlib, MPL-2.0, 0BSD, BSL-1.0, CC0-1.0,
  CDLA-Permissive-2.0). Licenses that only appear on the unchosen
  side of an `OR` (Unlicense, MIT-0, LGPL, GPL) are not allowed.
- **Bans**: wildcard (`*`) versions denied. Duplicate versions warn
  rather than deny, matching the `multiple_crate_versions = "allow"`
  rationale in the workspace `Cargo.toml`: `cargo tree --duplicates` shows duplicates
  from transitive pins, proc-macros, dev-dependencies, and platform
  stacks, not direct dependencies. At root default the families include
  `base64`, `getrandom`/`rand`, `generic-array`/`cpufeatures`,
  `hashbrown`, `syn`, `thiserror`, and `untrusted`; `--workspace
  --all-features` adds GPUI/WebView families such as `bitflags`, `serde`,
  and ICU/font crates; Windows targets add `windows-link`/`windows-sys`.
  Use `cargo tree --duplicates` to triage, and promote a specific crate
  to fail-on-duplicates in `deny.toml` when it becomes fixable.
- **Sources**: crates.io only except the reviewed local `zed-xim` and
  `gpui-fast-linux` path patches in root `[patch.crates-io]`; unknown
  registries and git sources denied.

## Why some versions are pinned exactly

Details live next to each entry in the workspace `Cargo.toml` (shared
dependencies in `[workspace.dependencies]`, shared package metadata in
`[workspace.package]`) and in `crates/playr/Cargo.toml` and
`crates/vistora/Cargo.toml`; in short:

- `librqbit = "=9.0.1"` — upgraded from 8.1.1 for public discovery and
  session lifecycle APIs (persistent DHT config, TCP+uTP listener mode,
  UPnP forwarding, custom trackers, LSD control) and the quick-xml >=
  0.41 fix through librqbit-upnp (RUSTSEC-2026-0194 and -0195 fixed).
  TLS stays on rustls with the `ring` provider and no OpenSSL; with the
  default `embedded-torrent` feature, `librqbit-sha1-wrapper` still links
  `aws-lc-rs`/`aws-lc-sys` for SHA-1, so the binary contains both ring
  (the single TLS provider installed in `main`) and `aws-lc-sys`;
  `--no-default-features` omits librqbit and `aws-lc-sys` while TLS stays
  on ring. `url` remains 2.5.9 (RUSTSEC-2026-0592, issue #118).
- `gpui-kit = "=0.13.0"`, `gpui-webview = "=0.13.0"`, and
  `wry = "=0.57.4"` — pre-release GPUI/WebView stack in the
  `vistora` member manifest; the GPUI pair stays version-aligned
  with matched `default-features = false` and `gpui-fast` feature pins,
  and `wry` is the exact-pinned WebView backend.
- `native-player` (optional `vistora` feature, Linux/macOS/Windows) —
  enables the optional direct dependencies `gpui-fast-wgpu = "=0.1.22"` and
  `libloading = "=0.8.9"`, plus Linux-only `wayland-client = "=0.31.15"`,
  `wayland-backend = "=0.3.17"` (with `client_system` and `dlopen`),
  `wayland-protocols = "=0.32.12"` (with `client`), and
  `raw-window-handle = "=0.6.2"` (all already in the lockfile through the
  GPUI stack and system runtime loading). The shared native core loads libmpv
  at runtime through hand-written FFI and `libloading`; it does not link
  libmpv at build time. Linux adds the Wayland GPU subsurface presentation
  path, while X11/macOS/Windows use the GPUI dynamic-texture baseline. `EGL`
  and `libwayland-egl` are loaded at runtime and are not link-time
  dependencies. A `native-player` build selects native playback by default on
  Linux/macOS/Windows when a libmpv runtime library is available;
  `PLAYR_VISTORA_NATIVE_PLAYER=0` keeps WebView, and a missing library falls
  back to WebView with a warning. CI runs clippy, rustdoc, and library tests
  for the feature on Linux and compiles/tests it on macOS and Windows. Release
  workflows produce separate WebView and native archives on all three
  platforms; see [docs/PACKAGING.md](PACKAGING.md) and
  [THIRD_PARTY_NOTICES.md](../THIRD_PARTY_NOTICES.md) for packaging, runtime
  dependencies, and license notes.
- `zed-xim = "0.4.0-zed"` (transitive through `gpui-fast-linux 0.1.22`)
  is patched locally at `vendor/zed-xim` via root `[patch.crates-io]`. The
  functional source change masks the XCB `send_event` bit when deserializing
  XIM `ForwardEvent` key presses, so GPUI Fast's XIM handler dispatches keys
  that `gpui-webview` forwards to the host with `XSendEvent` while the
  pointer is over the video; two trivial warning fixes in `src/client.rs`
  keep `CARGO_BUILD_WARNINGS=deny` clean. Version and MIT license are
  unchanged; the patch carries a unit test and the public GPUI APIs cannot
  intercept these events. See `vendor/zed-xim/PATCH.md`.
- `gpui-fast-linux = "0.1.22"` (transitive through `gpui-kit`) is patched
  locally at `vendor/gpui-fast-linux` via root `[patch.crates-io]`. The only
  source change is upstream commit `4fa7df6f51` (PR #307), which moves popup
  teardown into `WaylandComposition::destroy` before `drop_window` borrows
  the Wayland client, preventing a `RefCell already borrowed` panic when a
  window closes with an open popup. Version and Apache-2.0 license are
  unchanged. See `vendor/gpui-fast-linux/PATCH.md`.
- `argon2 = "=0.6.0"` — Argon2id profile PIN hashing; verified on MSRV
  1.100 before adoption.
- `signal-hook = "=0.4.6"` — newer releases declare higher
  rust-versions; this pin stays as chosen (see `crates/playr/Cargo.toml`).

Exact pins are revisited deliberately, one at a time, never by a broad
`cargo update`.

## Proposing a dependency upgrade

1. **One dependency per PR.** Read the changelog/migration notes for
   the bump; note the license and the `cargo tree` effect.
2. **Prove MSRV 1.100**: `cargo check -p playr --locked` plus the relevant
   workspace-member build (`cargo check -p vistora --locked` or
   `cargo test -p vistora --features vistora-tests --lib --locked`) that
   pulls the crate in.
3. **Targeted update only**: `cargo update -p <crate>` (add `-p` for
   each transitive pin that must move with it). Review the
   `Cargo.lock` diff as part of the PR; never hand-edit it, never run
   a broad `cargo update`.
4. **Pass every gate**: `cargo fmt --all -- --check`, clippy with
   `-D warnings` for `-p playr` and `-p vistora`, `cargo test -p playr --locked`
   and member feature tests, `cargo deny --workspace --all-features check`,
   `cargo machete`, `python3 scripts/size-budget.py`.
5. **Advisory exception?** If the current baseline cannot reach the
   fix, add a narrow `deny.toml` ignore with the advisory id, a
   reason citing an issue, and an expiry date — see the existing
   entries. Unmaintained/unsound hits on direct dependencies also
   fail CI and need the same treatment or a replacement.
6. **CHANGELOG**: one line under `[Unreleased]` naming the crate,
   old → new version, and why it is safe now.
