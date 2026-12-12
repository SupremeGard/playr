# v2-only magnet spike findings (librqbit 8.1.1)

Spike branch: `spike/v2-magnets` (base `5ce9c60`). Research only — nothing
here is proposed for merge as-is. Plan: `docs/v2-magnet-spike-plan.md`.
This findings doc was carried onto `main` docs-only (spike code and
tests in `tests/spike_v2.rs` stayed on the spike branch) with the
1.6.0 release.

## Verdict: **NO-GO**

Lifting playr's v1 parse gate is **not sufficient**: librqbit 8.1.1's own
session layer rejects a v2-only magnet before any peer/DHT/metadata
traffic, and its metainfo type cannot even decode a v2-only `.torrent`.
The blockers are structural (typed `Id20` / SHA-1 / `pieces`-required
throughout), not a missing flag. Empirically (below), a v2-only torrent
dies at the **add** stage on both entry paths; metadata, file listing,
and streamed bytes are never reached. A v1 control through the identical
loopback harness succeeds at every stage, so the failure is the engine.

Upgrading to librqbit 9.1.0 (the newest 9.x resolvable offline) does not
fix this either — 9.1.0 has the same `as_id20()` gate in `add_torrent`
and the same required-`pieces` metainfo field (citations below) — and
9.1.0 breaks playr's compile (5 errors, e.g. `stream()` became async)
while also exceeding MSRV 1.85 (evidence below).

## 1. API survey (vendored sources, locked versions)

Locked tree (`Cargo.lock` on this branch): `librqbit 8.1.1`,
`librqbit-core 5.0.0`, `librqbit-peer-protocol 4.3.0`, `librqbit-dht 5.3.1`.
Paths below are `~/.cargo/registry/src/index.crates.io-*/<crate>-<ver>/`.

### Magnet parsing — v2 parses, that is all

- `librqbit-core-5.0.0/src/magnet.rs:68-71`: `xt=urn:btmh:1220…` →
  `Id32::from_str(ih)`; `as_id32()` accessor at `:21-23`; Display
  round-trips it at `:141-144`. `Id32 = Id<32>`
  (`hash_id.rs:190-191`), hex via `as_string()`.
- `Magnet::from_id20` is the only constructor (`magnet.rs:30`); there is
  no `from_id32`. A `grep -rn "as_id32|Id32"` over all of
  `librqbit-8.1.1/src` + `librqbit-core-5.0.0/src` hits **only**
  `magnet.rs`/`hash_id.rs` (plus `hash_id.rs` tests). Id32 is never
  consumed by the engine.

### Session add path (magnet) — hard v1 gate inside librqbit

- `librqbit-8.1.1/src/session.rs:908-913` (`Session::add_torrent`):
  ```rust
  let info_hash = magnet
      .as_id20()
      .context("magnet link didn't contain a BTv1 infohash")?;
  ```
  This is the exact code path playr reaches via
  `AddTorrent::from_url(magnet)` (`src/embedded.rs:582-598`, which maps
  any error to `Error::TorrentFailed { "could not add torrent: …" }`).
- Everything downstream is `Id20`-typed: `InternalAddResult.info_hash:
  Id20` (`session.rs:475-476`), `resolve_magnet(info_hash: Id20, …)`
  (`session.rs:1420-1426`), `ManagedTorrentShared.info_hash: Id20`
  (`torrent_state/mod.rs:189`), DHT peer discovery
  `dht.get_peers(info_hash, …)` (`session.rs:1349`) with
  `get_peers(info_hash: Id20)` in `librqbit-dht-5.3.1/src/dht.rs:1204-1208`.
  No SHA-256/DHT-v2 (`btmh` in DHT) handling exists in 5.3.1.

### Metadata fetch — BEP-9 `ut_metadata` only, SHA-1-verified, v1-typed

- `librqbit-8.1.1/src/peer_info_reader/mod.rs:218-219`: bails if the peer
  lacks `ut_metadata`; `:232-236` issues `UtMetadata::Request(i)` per
  16 KiB chunk; `:169-193` assembles and deserializes into
  `TorrentMetaV1Info<ByteBuf>` (`:183`).
- `:126-132` (`record_piece`): completeness check is
  `hash.finish() != info_hash.0` with `Sha1` — a v2 (SHA-256) infohash
  can never validate here.
- Entry points all take `info_hash: Id20`:
  `peer_info_reader/mod.rs:32`, `dht_utils.rs:31-32`
  (`read_metainfo_from_peer_receiver`).
- Peer handshake itself is v1-shaped: `librqbit-peer-protocol-4.3.0/src/lib.rs:509-513`
  `Handshake { info_hash: [u8; 20], … }`, built from `Id20` at `:523,535`.

### Metainfo model — v1-only, `pieces` required

- `librqbit-core-5.0.0/src/torrent_metainfo.rs:97-102`:
  `TorrentMetaV1Info { name, pieces: BufType /* required */, piece_length, … }`
  — no `file tree`, no `meta version`, no `pieces root` field anywhere
  in the crate (`grep` for `file tree|pieces root` = no hits).
- Piece hashes are 20-byte SHA-1 slots: `get_hash` slices
  `piece*20..piece*20+20` (`torrent_metainfo.rs:252-255`).
  `Lengths`/chunk verification are built on that model.
- `TorrentMetadata::new` (`librqbit-8.1.1/src/torrent_state/mod.rs:147-165`)
  consumes only `TorrentMetaV1Info`; playr's file list comes from
  `meta.file_infos` derived from it (`TorrentMetaV1Info::iter_file_details`,
  single-`length` or v1 `files[]` modes only).

### Torrent creation — v1 only (no fixture can be minted by the API)

- `librqbit-8.1.1/src/create_torrent_file.rs:33-47`
  `compute_info_hash(...) -> Id20` over SHA-1 of the bencoded v1 info;
  `:99` piece checksums are `Sha1`; `:152-165` constructs
  `TorrentMetaV1Info { pieces, piece_length, length|files, … }`;
  `CreateTorrentResult::info_hash() -> Id20` (`:171-173`). There is no
  v2 option/flag in `CreateTorrentOptions` (`:17-21`: only `name`,
  `piece_length`).

### librqbit 9.1.0 (for contrast; cached registry sources)

- Same gate: `librqbit-9.1.0/src/session.rs:1111-1113`
  `.as_id20().context("magnet link didn't contain a BTv1 infohash")?`.
- Same required field: `librqbit-core-9.1.0/src/torrent_metainfo.rs:88`
  `pub pieces: BufType,` in `TorrentMetaV1Info`. (9.1.0-core does add
  BEP-52 *error types* — `error.rs:24-53` `V2MissingFileTree` etc. —
  suggesting hybrid/v2 validation work in progress, but neither the
  session gate nor the metainfo struct accepts a v2-only torrent.)
- `grep as_id32` in 9.1.0 `session.rs`: no hits.

## 2. Empirical loopback test

Spike-only code committed on this branch (labelled as such):
`tests/spike_v2.rs` (loopback harness) + a gate-lift in
`src/embedded.rs::parse_magnet` (feature branch only: fall back to
`as_id32()` for the session-dir name) with unit test
`spike_v2_only_magnet_parses_with_64_hex_id32`. That lift is exactly the
"only playr's gate lifted" condition from the plan; note
`play_embedded` passes the raw magnet string to librqbit
(`embedded.rs:584`), so the lift cannot change what librqbit receives.

Harness stages mirror playr's embedded flow 1:1 (same
`Session::new_with_opts` shape as `embedded.rs:570-581` minus the Player
binary, `AddTorrent::from_url`, `wait_until_initialized` under timeout,
`with_metadata(file_infos)`, `Arc::stream(file_id)` + seek/read — the
callback behind the HTTP range server at `embedded.rs:891-923`).
Loopback only: DHT disabled, client seeded via `initial_peers`
(librqbit e2e pattern, `initial_peers` at `session.rs:267-268`).

Fixture: smallest hand-built BEP-52 v2-only torrent (one 15-byte file
`hello.mkv`, `piece length` 16384, `file tree` with
`length`+`pieces root`, no v1 keys), `btmh` id = SHA-256(info bencode).
`pieces root` = SHA-256 of the single piece zero-padded to piece length
(fixture caveat: no libtorrent/transmission/aria2 binary exists on this
machine to mint a reference fixture — `python3 -c "import libtorrent"`
→ `ModuleNotFoundError`). The caveat is immaterial: both failures below
are structural (explicit BTv1 gate; missing-`pieces` decode) and occur
before any piece-hash verification could involve `pieces root`.

Attempts (genuine, in order — first two compile errors in the harness
itself were fixed: `AddTorrentResponse: Debug` missing; `stream()` takes
`Arc` by value):

1. `librqbit::create_torrent` → produces v1 only (control, below).
2. Seed a session from the v2 `.torrent` bytes → decode failure.
3. Fetch via playr's embedded magnet flow (gate lifted, `initial_peers`
   pointed at a live seeder) → librqbit BTv1 gate failure.
4. v1 control through identical stages → full success (metadata → file
   list → streamed bytes → seek+range read).

Verbatim output (`cargo test --test spike_v2 -- --nocapture`, rustc
1.100.1, 1 passed):

```
SPIKE v2 info sha256 = f68d7754f4e9878bb1d714dddd853858f1feeef6bedd4007804125fce16f766f
SPIKE v2 magnet = magnet:?xt=urn:btmh:1220f68d7754f4e9878bb1d714dddd853858f1feeef6bedd4007804125fce16f766f&dn=hello.mkv
SPIKE parse: as_id20=None as_id32=Some("f68d7754f4e9878bb1d714dddd853858f1feeef6bedd4007804125fce16f766f") name=Some("hello.mkv")
SPIKE create_torrent: info_hash=46d370f5fc05f3ffedf458393feb22a6753a727b has_file_tree=false has_pieces_key=true
SPIKE v1 CONTROL: seeded at 127.0.0.1:29100
SPIKE v1 CONTROL: metadata ok, files=[("hello.mkv", 15)]
SPIKE v1 CONTROL: streamed 15 bytes, match=true
SPIKE v1 CONTROL: seek+read slice="v2"
SPIKE v2 SEED BYTES: FAILED: error decoding torrent: "info": missing field `pieces`
SPIKE v2 MAGNET ADD: FAILED: magnet link didn't contain a BTv1 infohash
SPIKE v2 MAGNET ADD error verbatim: magnet link didn't contain a BTv1 infohash
test spike_v2_only_loopback ... ok
```

Stage-by-stage for v2-only: **add ✗** (both paths) → metadata — → file
list — → streamed bytes/range serve —. For v1 control: all ✓ including
`seek(6)` + read of `"v2"` (the range-serve callback shape).

Gate-lift unit tests:
`cargo test --lib magnet` → 7 passed, incl.
`spike_v2_only_magnet_parses_with_64_hex_id32 … ok` (64-hex Id32 as
session-dir name) and the pre-existing v1 tests unchanged.

Repo gates on this branch (spike code committed): `cargo test --offline`
all green (incl. `spike_v2_only_loopback`); `cargo test --offline
--no-default-features --lib` 200 passed (spike unit test is
`cfg(feature = "embedded-torrent")`-gated). `cargo clippy --all-targets`:
warnings only inside the spike-only test file (10, e.g. doc-backtick /
cast lints); no lib warnings.

Hybrid note (out of scope, not chased): a hybrid magnet parses both ids
(`magnet.rs:64-71` sets both), and `add_torrent` would use the v1 side
(`session.rs:911-913`) — by code inspection only; not exercised.

## 3. MSRV evidence for librqbit 9.x (scratch only, reverted)

Method: copied the worktree to `/tmp/opencode/playr-9x-scratch`
(excluded `target`/`.git`), changed only the pin `=8.1.1` → `=9.1.0`,
`cargo update -p librqbit --offline` (resolved; 9.1.0 line). The spike
branch pin was never touched. `cargo metadata` over the resolved tree
(397 packages, all targets/features) shows exactly six packages with
`rust_version > 1.85`:

| crate | version | rust-version | reached via |
|---|---|---|---|
| `atoi` | 3.1.1 | 1.86.0 | `librqbit-bencode 9.1.0` |
| `encoding_rs` | 0.8.44 | 1.88 | `librqbit-core 9.1.0` (via `chardetng`) |
| `time` | 0.3.55 | 1.88.0 | `serde_with 3.11.0` (pre-existing playr transitive) |
| `time-core` | 0.1.9 | 1.88.0 | `time` |
| `time-macros` | 0.2.32 | 1.88.0 | `time` |
| `wasip2` | 1.0.4+wasi-0.2.12 | 1.87.0 | `getrandom` (wasi target only) |

Direct toolchain proof (`cargo +1.85 check --offline` in scratch,
exit 101) — note this build-graph check names only the two crates
actually compiled for the default target:

```
error: rustc 1.85.1 is not supported by the following packages:
  atoi@3.1.1 requires rustc 1.86.0
  encoding_rs@0.8.44 requires rustc 1.88
  encoding_rs@0.8.44 requires rustc 1.88
  encoding_rs@0.8.44 requires rustc 1.88
Either upgrade rustc or select compatible dependency versions with
`cargo update <name>@<current-ver> --precise <compatible-ver>`
```

So MSRV ≥1.88 would be needed to adopt the resolved 9.1.0 tree as-is
(or pinning back `atoi`/`encoding_rs` — but see next point: 9.1.0 does
not unlock v2 anyway, and playr does not compile against it unchanged:
scratch `cargo test --test spike_v2` failed in `src/embedded.rs` with 5
errors, e.g. `torrent.stream(file_id)` returning
`impl Future<…>` in 9.1.0 vs `Result<…>` in 8.1.1). 9.1.0 itself declares
edition 2024 (`librqbit-core-9.1.0/Cargo.toml`), i.e. ≥1.85.

## 4. What a GO would have required (change surface, for the record)

Engine prerequisite (upstream librqbit, not playr): Id32 through
`add_torrent`/`resolve_magnet`/DHT/trackers/handshake; a v2 metainfo
type (`file tree`, `meta version`, SHA-256 piece/merkle verification
replacing SHA-1 `pieces`); `ut_metadata` info validation by SHA-256;
`create_torrent` v2 option. None of this is a playr-side patch
(forking/vendoring librqbit was out of scope and is not recommended).

Playr-side surface *once the engine supports it* (exact sites):

- `src/embedded.rs::parse_magnet`, feature branch (`:84-89` at base):
  accept `as_id32()` (64-hex) when `as_id20()` is `None` — the spike
  diff on this branch is that change; `session_dir(infohash)`
  (`:399-401`) needs no change (string-keyed).
- `src/embedded.rs::parse_magnet`, no-engine fallback (`:101-114`):
  also accept `xt=urn:btmh:1220` + 64 hex chars (librqbit's
  `Id32::from_str` also accepts base32 form — decide whether to match).
- `src/run.rs:402,433`: no change (already flows through
  `ParsedMagnet.infohash`).
- Hybrid magnets: prefer the v1 id for session-dir naming when both
  present (keeps today's behaviour/dirs stable).
- Out of scope / unchanged by design: `src/torrent.rs::magnet_from_hash`
  (`:88-99`, YTS/Knaben build v1 `btih` from 40-hex hashes) and the
  1337x detail-page magnet path — v1 by construction.
- Tests to extend: `embedded::tests::magnet_parsing_extracts_infohash_and_name`
  (+ btmh accept / malformed-btmh reject cases), no-default-features
  fallback test, and promote `tests/spike_v2.rs`'s loopback stages into
  a gated v2 e2e once a v2-capable seeder exists.

## 5. Proposed follow-up breakdown (NO-GO path)

1. **Engine decision** (own plan, after `--pipe` work): track upstream
   librqbit v2 support (signalled by 9.1.0-core's BEP-52 error types);
   re-run this spike against the first release whose `add_torrent`
   accepts Id32. Do not fork.
2. **MSRV decision** (separate from v2): adopting 9.1.0 needs MSRV
   1.88 (table above) *and* an API port (`stream()` async etc.) — only
   worth doing bundled with (1), never for v2 alone.
3. If/when (1) lands: playr gate lift per §4 + tests, as a normal
   feature task with its own loopback e2e (reference v2 fixture minted
   by a v2-capable tool/CI step).

## 6. Unknowns / limitations

- Fixture `pieces root` derivation is hand-rolled (no reference v2
  tool on this machine); immaterial to the verdict (failures precede
  piece verification and are structural), but a libtorrent-minted
  fixture re-check would be the belt-and-braces confirmation.
- Real-internet DHT/tracker behaviour for v2 (BEP-52 DHT) — loopback
  only per repo rules; also moot until the engine has an Id32 path.
- Hybrid v1+v2 *torrent-file* handling in 9.1.0-core (possible partial
  support suggested by its error types) — not exercised; magnet path
  is gated regardless.
- Unreleased librqbit mainline may already contain v2 work beyond
  9.1.0; this spike only covers released 8.1.1 (locked) + 9.1.0 (latest
  resolvable here).
