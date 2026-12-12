# --pipe live stderr plan

Goal: stream the yt-dlp producer's stderr live during `--pipe`
playback instead of capturing it (capped at the first 64 KiB) and
replaying it only after the attempt ends — the last path with the
buffered-progress problem fixed for `--download`/merged fetch in
1.4.0. This closes the "`--pipe` grandchild-stderr edge" deferral.

Workflow: plan first (this doc), subagents in worktrees with disjoint
scopes, main merges/gates/docs/releases. Rust skill: `conc-*`
(the pump thread), `err-*`, `own-slice-over-vec`, `test-*`,
`anti-over-abstraction` (reuse `StderrPump`; no new streaming
abstraction).

## Current behaviour (src/run/pipe.rs)

`pipe_attempt` spawns the producer with stderr piped; a reader thread
keeps the first ~64 KiB and discards (but drains) the rest.
`pipe()` then either suppresses the replay (heal-and-retry path:
consumer ok + producer failed outdated) or replays it verbatim via
`replay_pipe_stderr`. Consequences: no live progress; the outdated
marker survives only because the *first* 64 KiB is kept.

## Behaviour spec (contract for both phases)

Reuse `ytdlp::StderrPump` (segment-wise `\n`/`\r` forwarding to our
stderr, outdated segments held back, bounded capture). Two changes
to the pump are required first:

1. **Retained outdated segment.** The pump's capture drops from the
   front past 256 KiB — an early outdated warning would be lost
   before the post-attempt heal check on a long download. The pump
   must separately retain the *first* held-back outdated segment.
   API: `finish(self, sink) -> (Vec<u8>, Option<String>)` where the
   `String` is that segment's text with trailing `\r`/`\n` trimmed
   (`None` if no segment was held back). `run_streaming` adapts
   (its outdated detection still scans the capture; the retained
   segment additionally guarantees `outdated_line` finds it — the
   Phase 1 agent may switch `run_streaming` classification to the
   retained segment if cleaner, but behaviour must not change).
2. **Visibility:** `StderrPump`, `feed`, `finish` become
   `pub(crate)` (module stays crate-private in practice: it is used
   by `crate::run::pipe`).

`pipe_attempt` then uses the pump for its stderr thread instead of
the hand-rolled drain. `PipeAttempt` gains
`outdated_segment: Option<String>`; the `stderr: Vec<u8>` field goes
away (progress is already on the terminal; nothing left to replay).
`replay_pipe_stderr` is deleted.

`pipe()` heal logic becomes:

- Consumer ok + producer failed + `outdated_segment.is_some()` →
  `heal_outdated(cli, ytdlp, &segment)`; on heal, retry once (its
  stderr streams live; the failed attempt's outdated segment was
  held back, so the `pipe_heals_outdated_and_retries_once` e2e
  assertion "stderr does not contain 'outdated version'" still
  holds). On no-heal, print the retained segment once (see below)
  and return the attempt result.
- Consumer failed + outdated segment → debug-log (unchanged), then
  print the retained segment once to stderr so the producer error
  stays visible (today it arrives via replay), then the player
  error.
- All other paths: nothing replayed, nothing printed after the
  attempt. Consumer-success/producer-failed (early quit) semantics
  unchanged.

Capture-cap semantics change (accepted, note in changelog): the
pump retains the *tail* of stderr for classification instead of the
first 64 KiB. The only classification consumers are outdated
detection (now segment-retained) and `heal_outdated`'s detail
(the retained segment) — both preserved. No other code reads
`PipeAttempt.stderr`.

## Phase 1 — Task A (src/ytdlp.rs only)

1. `pub(crate)` on `StderrPump` + `feed`/`finish`; retained-first-
   outdated-segment field; `finish` returns `(Vec<u8>, Option<String>)`;
   `run_streaming` updated accordingly (ignore or use the segment —
   behaviour identical for download/fetch paths).
2. Unit tests: retained segment survives a >256 KiB capture drain
   (feed an outdated segment, then >256 KiB of progress segments,
   assert `finish` still returns it); only the *first* outdated
   segment is retained; no outdated segment → `None`; returned
   segment has no trailing `\r`/`\n`.
3. Existing ytdlp tests + download/heal e2e all pass unchanged.

## Phase 2 — Task B (src/run/pipe.rs + tests/cli.rs only)

1. `pipe_attempt`: stderr thread driven by `StderrPump` writing to
   our stderr; thread returns `(Vec<u8>, Option<String>)` via the
   existing join pattern (join on every path, as today).
   `PipeAttempt { result, producer_failed, outdated_segment }`.
2. `pipe()`: heal/print logic per spec; delete
   `replay_pipe_stderr`; update the big doc comment on `pipe()` and
   `pipe_attempt` to describe live streaming.
3. E2E `pipe_stderr_progress_streams_live_before_exit` in
   tests/cli.rs, modelled on `download_stderr_progress_streams_live_before_exit`:
   fake yt-dlp prints an early progress line to stderr, sleeps 2,
   prints media to stdout; fake player consumes stdin lines to a
   log (existing pattern from `pipe_heals_outdated_and_retries_once`);
   spawn playr with piped stderr, assert the early line arrives via
   channel within 1 s while the process is still running, then
   assert the log received the media and exit is success.
4. Existing pipe tests (heal, positions, dry-run) pass unchanged.

## Phase 3 — main agent

Merge sequentially, full gates (fmt, clippy both feature sets,
tests, rustdoc, MSRV), CHANGELOG (Fixed/internal note; this is a
behaviour-visible improvement — minor bump if bundled with the next
feature, patch-level otherwise; main decides with user), README
troubleshooting `--pipe` row tweak if needed, handoff deferral
removal, push, watch CI (and release if tagged).

## Out of scope

- Live progress for `--list-formats` (captured-replay by design).
- The pump's segment/flush mechanics themselves.
- Producer stdout handling (media stream to player stdin) — untouched.
