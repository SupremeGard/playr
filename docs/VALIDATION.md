# Validation

This page records validation prerequisites, automated checks, reproducible
media and probe helpers, and dated entries for checks that were actually
run. Do not record a check you did not run.

## Prerequisites

- Rust 1.100 or newer (workspace `rust-version = "1.100"`, edition 2024)
  with the `rustfmt` and `clippy` components.
- Python 3 for the repository scripts.
- `ffmpeg` and `ffprobe` for remux and playback fixture tests.
- `yt-dlp` for live web resolution, and `vlc` (VLC 3 oldrc) or `mpv` for
  external playback.
- Lua 5.4 for the VLC extension tests in CI.
- Linux GUI build libraries: `libfontconfig-dev`, `libwayland-dev`,
  `libwebkit2gtk-4.1-dev`, `libxkbcommon-x11-dev`, `libx11-xcb-dev`, and
  `libvulkan1`; add `xvfb` for headless UI suites and `libmpv-dev` for the
  opt-in `native-player` feature (`libmpv2` on Debian/Ubuntu or
  `mpv-libs` on Fedora at runtime).
- Optional dependency gates: `cargo install cargo-deny cargo-machete`.
- A real Linux X11/XWayland or Wayland session, audio sink, and GPU when
  collecting real-window evidence. Headless CI does not replace those runs.

## Automated checks

Standard checks from `README.md` (Development and verification):

```bash
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo clippy --locked --no-default-features --lib -- -D warnings
cargo clippy --locked --no-default-features --features frontend-api --all-targets -- -D warnings
cargo clippy --locked --features frontend-api --all-targets -- -D warnings
cargo clippy -p playr-vistora --locked --all-targets -- -D warnings
cargo clippy -p playr-vistora --features vistora-tests --all-targets --locked -- -D warnings
cargo clippy -p playr-vistora --features native-player --all-targets --locked -- -D warnings
cargo clippy -p playr-vistora --features native-player,vistora-tests --all-targets --locked -- -D warnings

cargo test --locked --quiet
cargo test --locked --no-default-features --lib --quiet
cargo test --locked --features frontend-api --lib --quiet
cargo test --no-default-features --features frontend-api --locked --lib --quiet
cargo test -p playr-vistora --locked --lib --quiet
cargo test -p playr-vistora --features vistora-tests --lib --locked --quiet
cargo test -p playr-vistora --features native-player --locked --lib --quiet
cargo test -p playr-vistora --features native-player,vistora-tests --lib --locked --quiet
DISPLAY=:0 cargo test -p playr-vistora --features vistora-tests --test vistora_ui --locked --quiet
DISPLAY=:0 cargo test -p playr-vistora --features vistora-tests --test vistora_redesign_ui --locked --quiet
DISPLAY=:0 cargo test -p playr-vistora --features vistora-tests --test vistora_player_fallback --locked --quiet
DISPLAY=:0 cargo test -p playr-vistora --features vistora-tests --test vistora_embedded_open --locked --quiet
DISPLAY=:0 cargo test -p playr-vistora --features native-player,vistora-tests --test vistora_embedded_open --locked --quiet

RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked
RUSTDOCFLAGS="-D warnings" cargo doc -p playr-vistora --no-deps --locked

python3 scripts/check_architecture.py
python3 scripts/test_check_architecture.py
python3 scripts/size-budget.py
python3 scripts/test_size_budget.py
python3 scripts/test_packaging.py
python3 scripts/test_playback_tools.py
```

Packaging, supply-chain, and installer checks from `docs/PACKAGING.md`,
`docs/dependencies.md`, and the workflows:

```bash
python3 scripts/generate_third_party_notices.py --check
cargo deny --workspace --all-features check
cargo machete
cargo tree --duplicates
cargo tree --locked --workspace --exclude playr-vistora --edges normal --prefix none --format '{p}'
sh -n scripts/install.sh
sh -n packaging/vlc/install.sh
lua5.4 packaging/vlc/test_json.lua
lua5.4 packaging/vlc/test_extension.lua
```

CI fails the root-package `cargo tree` check if a GUI, window, or webview
crate appears outside `playr-vistora`.

## Reproducible media and probe helpers

Playback benchmark helpers from `README.md` are local evidence tools, not
CI gates:

```bash
python3 scripts/make_playback_fixture.py --out-dir /tmp/vistora-fixtures
python3 scripts/av_sync_probe.py --x 296 --y 300 --duration 8 --out probe.json
python3 scripts/thread_sample.py --pid <app-pid> --duration 5 --out threads.json
```

`python3 scripts/test_playback_tools.py` unit-tests these helpers. See
`docs/libmpv-gpui-spike.md` for methodology and historical measurements;
its `/tmp/opencode/...` paths are ephemeral session artifacts, while
durable summaries live in that document and `docs/maintainability-plan.md`.
Automated tests generate local fixtures in temporary directories and use
loopback peers only; they never use public trackers or DHT.

## Validation log

### 2026-12-22 - maintainability pass slice 2 (documentation and cleanup)

Working tree on branch `chore/maintainability-pass`, after commit
`5ba656a` plus the slice-2 documentation and dead-material cleanup:

- `cargo fmt --all -- --check` - pass.
- `python3 scripts/check_architecture.py` - pass, 621 files, 0 violations.
- `python3 scripts/size-budget.py` - pass, baseline 0 files / 3 functions; measured 715 files / 3,812 functions.
- `cargo machete` - pass, no unused dependencies (after the slice-1 fix).
- `python3 scripts/generate_third_party_notices.py --check` - pass (`THIRD_PARTY_NOTICES.md`).
- `python3 scripts/test_packaging.py` - 33 tests pass.

Pending/not yet recorded in this pass: the full cargo clippy/test/rustdoc
matrix and the headless UI suites. No real-window, compositor, audio, GPU,
or hardware proof was captured for this entry.
