# Stage 2a verification (2026-12-28)

Environment: Linux x86_64, branch `chore/maintainability-pass`;
rustc/cargo 1.100.1, Python 3.14.10, cargo-machete 0.10.1. Commands ran from repository root
unless noted.

| Check | Result | Evidence |
| --- | --- | --- |
| `cargo fmt --all -- --check` | PASS | no output |
| `cargo clippy -p playr --all-targets --locked -- -D warnings` | PASS | |
| `cargo clippy -p playr --no-default-features --lib --locked -- -D warnings` | PASS | |
| `cargo clippy -p playr --locked --all-targets --features frontend-api -- -D warnings` | PASS | |
| `INSTA_UPDATE=no cargo test -p playr --locked` | PASS | 661 lib + 0 bin + 110 CLI + 7 doc tests passed |
| `cargo test -p playr --locked --features frontend-api --lib` | PASS | 661 passed |
| `cargo build -p playr --locked` | PASS | built `target/debug/playr` |
| `target/debug/playr --help` | PASS | output saved in `docs/maintainability/evidence/stage2a/help-output.txt`; shows updated `--allow-adult` text with `PLAYR_MODERATION_ADMIN=1` gate |
| `target/debug/playr find --help` | PASS | exit 0; same `--allow-adult` help text present (global flag) |
| `cargo machete crates/playr` | PASS | no unused dependencies found; no `Cargo.toml` dependency changes |
| `python3 scripts/check_architecture.py` | PASS | checked 736 file(s), 0 violation(s) |
| `python3 scripts/size-budget.py` | PASS | baseline 0 file(s), 3 function(s); measured 836 file(s), 5974 function(s) |
| `python3 scripts/generate_third_party_notices.py --check` | PASS | `THIRD_PARTY_NOTICES.md` |
| `git diff --check` | PASS | no output |

Snapshot note: `crates/playr/tests/snapshots/cli__help_output.snap` was updated only in the
`--allow-adult` help paragraph (the snapshot `source:` metadata line was left unchanged); the
snapshot passes under `INSTA_UPDATE=no`.

Dead-code inspection: temporarily removing the `download.rs` `cfg_attr` and running
`cargo clippy -p playr --all-targets --locked` produced 12 warnings, all for
`playr::backend::download` frontend-API items (2 unused re-export groups + 10 dead-code items)
in the no-frontend test build; the attribute was restored unchanged. `ShareWorkerParams`
`vpn_iface`/`vpn_policy` removal kept the initial `ensure_vpn` check in `start_share_worker`
and was covered by the existing `playr` library tests.

Not run: VISTORA suites/UI (scope `crates/playr` only; no VISTORA files touched),
macOS/Windows runners, GitHub Actions.
