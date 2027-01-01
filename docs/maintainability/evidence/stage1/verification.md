# Stage 1 verification (2026-12-28)

Environment: Linux x86_64, branch `chore/maintainability-pass`. Commands ran from the
repository root unless noted.

| Check | Result | Evidence |
| --- | --- | --- |
| `cargo metadata --no-deps --locked` | PASS | packages: `playr` (`crates/playr/Cargo.toml`), `vistora` (`crates/vistora/Cargo.toml`); local warning recommends explicit `--format-version` |
| `cargo fmt --all -- --check` | PASS | `cargo fmt --all` reordered imports in `crates/vistora/tests` after the crate rename; no logic changes |
| `cargo clippy -p playr --all-targets --locked -- -D warnings` | PASS | |
| `cargo clippy --locked --no-default-features -p playr --lib -- -D warnings` | PASS | |
| `cargo clippy -p playr --locked --all-targets --features frontend-api -- -D warnings` | PASS | |
| `cargo test -p playr --locked --lib` | PASS | 661 passed |
| `INSTA_UPDATE=no cargo test -p playr --locked` | PASS | 661 lib, 0 bin, 110 CLI, 7 doc tests passed |
| `cargo clippy -p vistora --all-targets --locked -- -D warnings` | PASS | |
| `cargo clippy -p vistora --features vistora-tests --all-targets --locked -- -D warnings` | PASS | |
| `cargo build -p playr --locked` | PASS | binary `target/debug/playr` |
| `cargo build -p vistora --locked` | PASS | binary `target/debug/vistora` |
| `cargo tree -p playr --locked -e normal,build,dev` | PASS | grep for GPUI/VISTORA/Wayland/wgpu/wry/etc. matched nothing |
| `cargo tree --locked --workspace --exclude vistora --edges all` | PASS | CI GUI-crate leak grep matched nothing |
| `RUSTDOCFLAGS="-D warnings" cargo doc -p playr --no-deps --locked` | PASS | |
| `RUSTDOCFLAGS="-D warnings" cargo doc -p vistora --no-deps --locked` | PASS | |
| `cargo package --list -p playr --locked --allow-dirty` | PASS | 195 entries; includes Cargo.toml/Cargo.lock, src/, tests/, README.md, LICENSE, THIRD_PARTY_NOTICES.md, licenses/; excludes docs/tasks/reference/scripts/packaging/skills/crates/.github/.agents |
| `cargo package -p playr --locked --allow-dirty --no-verify` | PASS | packaged 195 files (1.7 MiB, 368.1 KiB compressed); tarball contains dereferenced README/LICENSE/licenses files and no symlink entries |
| `python3 scripts/check_architecture.py` | PASS | 736 files, 0 violations |
| `python3 scripts/test_check_architecture.py` | PASS | 40 tests |
| `python3 scripts/size-budget.py` | PASS | baseline 0 files / 3 functions; measured 836 files / 5974 functions |
| `python3 scripts/test_size_budget.py` | PASS | 27 tests |
| `python3 scripts/test_packaging.py` | PASS | 56 tests |
| `python3 scripts/test_installers.py` | PASS | 19 tests |
| `python3 scripts/generate_third_party_notices.py --check` | PASS | `THIRD_PARTY_NOTICES.md` |
| `python3 scripts/test_playback_tools.py` | PASS | 16 tests |
| `sh -n scripts/install.sh` | PASS | |
| `cargo install --path crates/playr --locked --root /tmp/opencode/playr-install-check` | PASS | installed `playr v1.9.0` (release build 56.62 s); `/tmp/opencode/playr-install-check/bin/playr --version` printed `playr 1.9.0`. Cargo updated the crates.io index and warned that the GUI-only vendor patches are unused for this package graph. |
| `git diff --check` | PASS | |
| `cargo clippy -p vistora --features native-player --all-targets --locked -- -D warnings` | PASS | controller re-verification |
| `cargo clippy -p vistora --features native-player,vistora-tests --all-targets --locked -- -D warnings` | PASS | controller re-verification |
| `cargo clippy -p playr --features frontend-api --all-targets --locked -- -D warnings` and no-default-features variants | PASS | controller re-verification |
| `cargo test -p playr` no-default-features / frontend-api library variants | PASS | 620 / 661 / 620 passed |
| `cargo test -p vistora` default / `vistora-tests` / `native-player` / `native-player,vistora-tests` lib suites | PASS | 1627 / 1848 / 1756 / 1978 passed, 1 ignored each |
| `RUSTDOCFLAGS="-D warnings" cargo doc -p playr --features frontend-api` and `-p vistora --features native-player` | PASS | |
| `cargo build --release -p playr --locked` | PASS | |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_ui --locked` | PASS | 1 passed (115.10 s) |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_redesign_ui --locked` | PASS | 1 passed (435.74 s) |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_player_fallback --locked` | PASS | 1 passed (20.48 s) |
| `xvfb-run -a cargo test -p vistora --features vistora-tests --test vistora_embedded_open --locked` | PASS | 1 passed (16.52 s) |
| `xvfb-run -a cargo test -p vistora --features native-player,vistora-tests --test vistora_embedded_open --locked` | PASS | 1 passed (17.69 s) after freeing stale build artifacts when `/home` hit 100%; first link attempt failed with `ld` signal 7 (Bus error), environment disk exhaustion, not a code failure |
| Real-window launch `target/debug/vistora` with isolated XDG dirs | PASS | `vistora-launch.png` (Home screen); CLI evidence in `cli-output.txt` |

Not run in this stage: macOS/Windows CI jobs, GitHub Actions, Lua VLC tests (`lua5.4`
absent), and a remote `cargo install --git` fetch (the hint now selects `--package playr`
for the two-member virtual workspace; local `cargo install --path crates/playr --locked`
was verified).
