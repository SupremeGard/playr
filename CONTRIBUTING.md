# Contributing

playr and VISTORA keep the CLI, library, and GPUI desktop app under the
same policy bar. Read `README.md` for build and usage details, and
`docs/vistora-architecture.md` for module boundaries and invariants.

## Ground rules

- Keep moderation fail-closed: block and uncertain verdicts refuse, and
  every search, serve, download, and playback gate stays enforced.
- Keep the active-route VPN gate mandatory for torrent traffic and keep
  the 30 GiB per-file remote limit fixed. Loopback and local files stay
  exempt exactly as the existing policy defines.
- Keep WebView as the default player on every platform. The Linux
  `native-player` feature links system libmpv only and never bundles
  libmpv or FFmpeg; do not add another GUI stack.
- Keep loopback capability tokens, SSRF checks, profile containment, and
  backup secret stripping intact. Never put PINs, API keys, tokens, or
  private history in logs or test fixtures.
- Automated transfer and network tests use locally generated fixtures and
  loopback peers only (`127.0.0.1:0`). Do not use public trackers, DHT, or
  real network services in automated tests.
- New persisted fields are additive and optional. Existing JSON and
  backup files must keep loading; never silently rewrite or delete user
  state or media files.

## Checks before opening a PR

Run the checks from the repository root. The complete command list is in
`docs/REFERENCE.md` and `docs/VALIDATION.md`; the common core is:

```bash
cargo fmt --all -- --check
cargo clippy -p playr --locked --all-targets -- -D warnings
cargo clippy -p vistora --locked --all-targets -- -D warnings
cargo test -p playr --locked --quiet
cargo test -p vistora --locked --lib --quiet

python3 scripts/check_architecture.py
python3 scripts/size-budget.py
python3 scripts/test_packaging.py
```

When `Cargo.toml` or `Cargo.lock` changes, also run the dependency gates
from `docs/dependencies.md`: `cargo deny --workspace --all-features check`,
`cargo machete`, and `cargo tree --duplicates`.

Report only checks you actually ran, with their results. Record
validation evidence in `docs/VALIDATION.md`. Real compositor, GPU, audio,
or hardware claims need a real-window run and are not replaced by
headless tests or compile checks.

See `docs/VALIDATION.md` for prerequisites, the full check matrix,
reproducible media and probe helpers, and the dated validation log. See
`docs/PACKAGING.md` for release archives and license records.
