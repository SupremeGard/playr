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
