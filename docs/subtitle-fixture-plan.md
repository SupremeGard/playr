# Multi-subtitle torrent e2e fixture plan (test-only)

Gap (noted at 1.5.0): subtitle selection is unit-tested purely
(`embedded/subtitle.rs`) and dry-run e2e'd, but no test plays a
real (loopback) torrent carrying multiple subtitle files through
`play_embedded`'s subtitle download + `--sub-file` hand-off.

Task (one subagent, test-only scope): build a loopback v1 torrent
fixture — 1 tiny video file + 2 subtitle files (e.g. `Movie.en.srt`
small, `Movie.fr.srt` larger, plus an untagged `Movie.srt` case) —
created with librqbit's `create_torrent_file` (in-test, temp dir),
seeded by one librqbit session on loopback, fetched by a second
session through the embedded play path with a fake player script
capturing argv. Assert which subtitle file content the player was
handed (`--sub-file` path contents) for:
- no preference (--sub-lang None, --sub-pick None): tier winner
- `--sub-lang fr`: fr subtitle chosen
- `--sub-pick 2`: second-ranked candidate chosen
- `--sub-pick 0`: no --sub-file passed at all

Constraints: loopback only (initial_peers to seeder), no network,
temp dirs cleaned, runs in the normal test suite time budget
(seeder/fetch on loopback was demonstrated by the v2 spike
harness on branch spike/v2-magnets — reuse its approach; that
branch is local-only, read it via `git show spike/v2-magnets:...`).
Scope: tests in src/embedded.rs (or a new tests/ file if the
harness fits better there) — NO production code changes expected;
if a production seam is genuinely missing, STOP and report instead
of refactoring. Player stub: follow existing fake-player patterns
in tests/cli.rs (argv logging). Feature-gate: embedded-torrent
feature only (mirror existing embedded tests cfg).

## Update after first fixture attempt (seam required)

The first attempt STOPPED (correctly): no seam exists —
`MagnetPlayOptions` has no `initial_peers` field and the fetcher
session hard-codes `disable_dht=false` (prototype observed real
public-DHT traffic from the production path). Required seam first
(own subagent task, then fixture reruns):

- `MagnetPlayOptions` gains `initial_peers: Option<&'a [SocketAddr]>`
  (slice ref keeps the struct `Copy`) and `disable_dht: bool`;
  thread into `SessionOptions.disable_dht` and
  `AddTorrentOptions.initial_peers` (`.map(to_vec)`) in
  `start_embedded`. Production call sites pass `None`/`false`
  (behaviour unchanged). Scope: src/embedded.rs + the run.rs
  construction site.

Case (b) correction: with `--sub-lang fr`, the documented tier
table picks the **untagged exact-stem** `Movie.srt` (tier 2) over
`Movie.fr.srt` (tier 3) — pinned by existing unit tests. The
fixture must assert that tier outcome with a comment, not the
plan's original fr expectation. Prototype-validated outcomes:
(a) no pref → `Movie.srt`; (b) fr → `Movie.srt` (tier 2);
(c) pick 2 → `Movie.fr.srt`; (d) pick 0 → no `--sub-file`.
