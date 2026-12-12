# v2-only magnet spike plan

Question: can playr's embedded engine (librqbit 8.1.1, pinned for
MSRV 1.85) actually **stream a BitTorrent v2-only (BEP-52) torrent**
end-to-end today, with only playr's own v1 restriction lifted — or
does v2 support require the librqbit 9.x line (whose transitive deps
exceed MSRV 1.85)?

This is a research spike, not an implementation task. Deliverable is
a verdict with evidence; any code written lives on the spike branch
(`spike/v2-magnets`) only and is **not** merged. If the verdict is GO,
implementation becomes a follow-up planned task (parse gate lift +
tests) sequenced after the `--pipe` live-stderr work.

## Known starting points (verify, don't trust)

- `src/embedded.rs::parse_magnet` rejects any magnet without a v1
  infohash (`parsed.as_id20()` → "magnet link has no BitTorrent v1
  infohash"). This gate exists in both feature builds (feature build
  uses `librqbit::Magnet::parse`; no-engine fallback hand-validates
  `xt=urn:btih:` shape).
- librqbit-core 5.0 (dep of librqbit 8.1.1) *parses* `urn:btmh:1220…`
  into `Magnet::as_id32()` and round-trips it in Display — parsing is
  not the same as metadata/file streaming working.
- Handoff pin constraint: librqbit `=8.1.1` because 9.x transitive
  deps exceed MSRV 1.85. Verify what actually blocks 9.x on 1.85
  (list the offending crates/MSRVs from `cargo tree`/registry
  metadata) — the NO-GO report needs this evidence, not the folklore.
- Magnet *construction* in playr (Knaben/YTS `magnet_from_hash`,
  1337x detail-page magnets) is v1 by construction and out of scope:
  the spike only concerns magnets a user pastes / receives.

## Spike tasks

1. **API survey (librqbit 8.1.1 as vendored):** session add-magnet
   path with an Id32 magnet; how metadata is fetched for v2 (peer
   protocol extensions? BEP-9 `ut_metadata` covers v1 info dicts —
   what does 8.1.1 do for v2's file tree?); DHT behaviour for v2
   (BEP-52 optionally uses SHA-256 infohash in DHT); `create_torrent_file`
   v2 support (needed to build the fixture). Cite file/line in the
   vendored sources.
2. **Empirical loopback test:** build the smallest possible v2-only
   torrent (one tiny file) using librqbit's own create API in a
   throwaway test/example on the spike branch; seed it with one
   librqbit session on loopback; fetch it with a second session
   through playr's embedded code path with *only* the parse gate
   lifted (accept `as_id32()` as the session-dir name) plus the
   minimal glue the compiler demands. Look for existing loopback
   torrent test harnesses in `src/embedded.rs` tests first and reuse
   their patterns. Record precisely where it works/fails: add →
   metadata → file list → first range serve (the callback playr's
   HTTP server depends on).
3. **Timebox:** this is a spike. If step 2 is not conclusive after
   genuine attempts (not one try — debug the first few failures),
   stop and report partial evidence + the specific blocker. Do not
   rabbit-hole into patching librqbit.
4. **MSRV evidence (only if NO-GO):** name the exact crates in
   librqbit 9.x's tree requiring >1.85 (rust-version fields), i.e.
   what an MSRV bump to ≥ that version would unlock. If GO on 8.1.1,
   skip this beyond a sentence.

## Deliverable

`docs/v2-spike-findings.md` committed on the spike branch:
verdict (GO / NO-GO / INCONCLUSIVE-with-blocker), evidence per spike
task (commands run, key errors verbatim, vendored-source citations),
minimal change surface if GO (exact playr files/functions to change,
incl. the no-engine fallback parser and session-dir naming for
64-hex Id32, plus which existing tests to extend), and a proposed
implementation task breakdown for the follow-up plan. Throwaway
fixture/test code may remain on the spike branch; main decides what
(if anything) is carried over.

## Out of scope

- Hybrid v1+v2 magnets beyond "does the v2 side break the v1 path"
  (a hybrid magnet should keep working via its v1 side — note if
  observed, don't chase it).
- DHT tracker behaviour on the real internet (loopback only; no
  external network in tests, per repo rules).
- Changing the librqbit pin or MSRV in this spike.
