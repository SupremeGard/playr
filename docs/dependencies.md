# Dependencies and supply-chain policy

Playr is a binary with a committed `Cargo.lock`. Every dependency costs
compile time, binary size, and supply-chain exposure, so the graph is
gated rather than convenient (issue #108). This page summarises the
policy in `deny.toml`, the exact pins already documented inline in
`Cargo.toml`, and how to propose a change.

## Gates

Run locally (tools: `cargo install cargo-deny cargo-machete`):

```bash
cargo deny check         # advisories, licenses, bans, sources
cargo machete            # unused direct dependencies (blocking in CI)
cargo tree --duplicates  # duplicate-version triage
```

CI (`.github/workflows/supply-chain.yml`) runs `cargo deny check
--all-features` on push to `main` and on pull requests, and weekly on a
schedule so new RustSec advisories surface between code pushes. The
policy in `deny.toml`:

- **Advisories**: vulnerabilities and yanked versions fail. The two
  exceptions still matching the baseline lockfile (quick-xml 0.37.5
  via pinned librqbit =8.1.1, RUSTSEC-2026-0194 and -0195) are listed
  individually with a reason, an issue link, and an expiry date
  (2027-06-16); on expiry they fail again until fixed or
  re-justified. No blanket ignores. RUSTSEC-2026-0592 (url) is fixed
  by updating url to 2.5.9 instead of keeping an ignore.
- **Licenses**: allow-list only, everything else denied by default.
  The list is the set actually present in the baseline lockfile
  (MIT, Apache-2.0 incl. the LLVM-exception form, BSD-2/3-Clause,
  ISC, Unicode-3.0, Zlib, MPL-2.0, 0BSD, BSL-1.0, CC0-1.0,
  CDLA-Permissive-2.0). Licenses that only appear on the unchosen
  side of an `OR` (Unlicense, MIT-0, LGPL, GPL) are not allowed.
- **Bans**: wildcard (`*`) versions denied. Duplicate versions warn
  rather than deny, matching the `multiple_crate_versions = "allow"`
  rationale in `Cargo.toml` (duplicates come from proc-macros and
  platform crates); use `cargo tree --duplicates` to triage, and
  promote a specific crate to fail-on-duplicates in `deny.toml` when
  it becomes fixable.
- **Sources**: crates.io only; unknown registries and git sources
  denied.

## Why some versions are pinned exactly

Details live next to each entry in `Cargo.toml`; in short:

- `librqbit = "=8.1.1"` — the 9.x line and its newest transitive pins
  declare rustc above the floor in force when chosen; 8.1.1 also keeps
  one crypto backend (rust-tls/ring, no OpenSSL). The lock additionally
  pins a few transitive versions to the newest releases compatible
  with that original floor; `url` was raised to 2.5.9 under the
  current MSRV 1.100 for RUSTSEC-2026-0592 (issue #118).
- `gpui-kit = "=0.13.0"` and `gpui-webview = "=0.13.0"` — pre-release
  GPUI stack; the pair must stay feature-aligned.
- `argon2 = "=0.6.0"` — profile PIN hashing; chosen for its declared
  rust-version and verified on the MSRV before adoption.
- `signal-hook = "=0.4.6"` — newer releases declare higher
  rust-versions; this pin stays as chosen (see `Cargo.toml`).

Exact pins are revisited deliberately, one at a time, never by a broad
`cargo update`.

## Proposing a dependency upgrade

1. **One dependency per PR.** Read the changelog/migration notes for
   the bump; note the license and the `cargo tree` effect.
2. **Prove MSRV 1.100**: `cargo check --locked` plus the relevant
   feature build (`--features vistora`) that pulls the crate in.
3. **Targeted update only**: `cargo update -p <crate>` (add `-p` for
   each transitive pin that must move with it). Review the
   `Cargo.lock` diff as part of the PR; never hand-edit it, never run
   a broad `cargo update`.
4. **Pass every gate**: `cargo fmt --check`, clippy with `-D warnings`,
   `cargo test --locked` (and feature tests), `cargo deny check`,
   `cargo machete`, `python3 scripts/size-budget.py`.
5. **Advisory exception?** If the current baseline cannot reach the
   fix, add a narrow `deny.toml` ignore with the advisory id, a
   reason citing an issue, and an expiry date — see the existing
   entries. Unmaintained/unsound hits on direct dependencies also
   fail CI and need the same treatment or a replacement.
6. **CHANGELOG**: one line under `[Unreleased]` naming the crate,
   old → new version, and why it is safe now.
