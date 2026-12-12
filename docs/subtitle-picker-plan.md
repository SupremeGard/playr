# Subtitle picker plan

Goal: when a torrent carries several subtitle files, let the user choose
which one plays — interactively on a TTY, or non-interactively with
`--sub-pick <N>` — instead of only ever getting the automatic tier
winner from `--sub-lang` ranking.

Workflow (standing convention): plan first (this doc), then distribute
implementation to subagents in worktrees with disjoint file scopes;
main agent merges sequentially, runs gates, docs, bump+tag, watches CI.
Rust skill applies throughout: `proj-mod-by-feature`,
`proj-pub-crate-internal`, `test-cfg-test-module`, `doc-*`, `err-*`
(typed errors, no panic), `anti-over-abstraction` (no new traits;
concrete functions only).

## Behaviour spec (the contract all tasks code against)

Candidates are always presented in **ranked order**: the existing
`choose_subtitle` preference tiers, largest-first within a tier
(ties: smallest index). Index 1 in every user-facing list is the
current automatic winner, so `--sub-lang` still sets the default:
it changes the ranking, and the picker default is position 1.

Resolution order in embedded playback:

1. No subtitle candidates → no subtitle (unchanged).
2. `--sub-pick 0` → explicitly no subtitle; never prompts.
3. `--sub-pick N` (1-based into the ranked list):
   - `N <= len` → that subtitle.
   - `N > len` → `Error::SubtitlePickOutOfRange { pick: N as u32, available: len as u32 }` (exit 2, usage).
4. Otherwise, if stdin is a TTY **and** there is more than one
   candidate → interactive prompt on stderr:
   `Subtitles:\n<list>\nChoice [1-<len>, 0=none, Enter=1]: `
   (list lines from `format_subtitle_candidates`, default marker on 1).
   Read one line from stdin; parse with `parse_subtitle_pick`:
   - Enter/empty → default (ranked[0]).
   - `n`/`none`/`0` (case-insensitive) → no subtitle.
   - `1..=len` → that subtitle.
   - anything else → print the parse error to stderr and re-prompt;
     after 3 invalid attempts, fall back to the default.
   - EOF on stdin → default.
5. Otherwise (non-TTY, or exactly one candidate) → ranked[0], i.e.
   exactly today's automatic choice. Non-interactive runs (pipes,
   scripts, tests) never block and never change behaviour.

Dry-run never prompts (it returns before `play_magnet`); its summary
line gains ` subtitle #N` for `--sub-pick N>0` and ` no subtitles`
for `--sub-pick 0`, appended after the existing ` subtitles: <lang>`
suffix (both may appear).

Known simplification (accepted): the prompt read is synchronous
inside the `block_on` in `play_embedded`. The runtime is
multi-thread and this is a one-shot CLI interaction before playback;
no `spawn_blocking` complexity.

## Phase 1 — parallel subagents (disjoint scopes)

### Task A — subtitle core (`src/embedded/subtitle.rs` only)

1. Add `pub(crate) fn ranked_subtitle_candidates(files: &[TorrentFile], chosen_video_name: &str, preferred_lang: Option<&str>) -> Vec<usize>`:
   every subtitle candidate exactly once, ordered by the existing
   tiers, within a tier largest-first (ties: smallest index).
   Refactor `choose_subtitle` to `ranked_subtitle_candidates(...).first().copied()`
   so the invariant `ranked[0] == choose_subtitle(...)` holds by
   construction. All existing `choose_subtitle` tests must pass
   unchanged; add tests: ranked contains all candidates exactly once,
   tier order respected, `ranked[0]` equals old winner on the
   existing fixture shapes.
2. Add `pub(crate) fn parse_subtitle_pick(input: &str, candidate_count: usize, default_index: usize) -> Result<Option<usize>, String>`
   per the parsing rules above (trim; empty → `Ok(Some(default_index))`;
   `n`/`none`/`0` → `Ok(None)`; `1..=candidate_count` → `Ok(Some(n-1))`;
   else `Err(format!("enter a number 1-{candidate_count}, 0 for none, or just Enter"))`).
   `debug_assert!(default_index < candidate_count)`.
3. Add `pub(crate) fn format_subtitle_candidates(files: &[TorrentFile], ranked: &[usize], default_index: usize) -> String`:
   one line per candidate, joined by `\n`, no trailing newline:
   `  {n}. {name}` + (` [{tag}]` when `subtitle_lang_tag` is `Some`)
   + ` ({size})` + (` (default)` when `n-1 == default_index`).
   Size via a private `human_bytes(u64) -> String`: `<1024` → `{len} B`;
   `<1024*1024` → `{:.1} KiB`; else `{:.1} MiB`.
4. Unit tests for 2 and 3 (parse: empty/whitespace, `0`, `n`, `NONE`,
   `1`, `len`, `len+1` err, garbage err, negative err; format: tag
   shown/hidden, default marker only on the default line, size
   formatting boundaries 1023 B / 1024 → `1.0 KiB`).

### Task B — CLI flag (`src/cli.rs` only)

Add after `sub_lang`:

```rust
/// Play the Nth subtitle in a torrent (1 = best match, 0 = none);
/// also the default choice in the interactive subtitle picker
#[arg(
    long = "sub-pick",
    env = "PLAYR_SUB_PICK",
    value_name = "N",
    hide_env_values = true,
    global = true
)]
pub sub_pick: Option<usize>,
```

Add a parse test beside `sub_lang_flag_parses_globally`:
`--sub-pick 2` parses on the main command and on `find`.

## Phase 2 — sequential subagent (after Phase 1 merges)

Scope: `src/embedded.rs`, `src/run.rs`, `src/error.rs`, `tests/cli.rs`.

1. `error.rs`: add
   `#[error("--sub-pick {pick}: only {available} subtitle(s) found")] SubtitlePickOutOfRange { pick: u32, available: u32 }`
   with docs; EXIT_USAGE in `exit_code()` and the usage-match list;
   add a row to the existing exit-code test table.
2. `embedded.rs`: add `pub sub_pick: Option<usize>` to
   `MagnetPlayOptions` (with doc); destructure it in `play_embedded`.
   Replace the `choose_subtitle` call with ranked resolution:
   a pure helper
   `fn pick_from_ranked(ranked: &[usize], sub_pick: Option<usize>) -> Result<Option<usize>>`
   (`Some(0)`→`None`, `Some(n<=len)`→`Some(ranked[n-1])`,
   `Some(n>len)`→`Err(SubtitlePickOutOfRange)`, `None`→`ranked.first()`)
   with unit tests; and the TTY prompt loop around it exactly per
   the behaviour spec (stderr prompt, stdin read, ≤3 attempts, EOF →
   default). The helper must compile under `--no-default-features`
   like the rest of the module (follow the existing cfg pattern).
3. `run.rs`: thread `cli.sub_pick` through `magnet()` (new param
   after `sub_lang`, both call sites updated), set it on
   `MagnetPlayOptions`, extend the dry-run suffix per spec.
4. Tests: `pick_from_ranked` unit tests (in embedded.rs tests);
   e2e if the existing magnet fixture supports it — otherwise unit
   coverage plus a dry-run assertion on the new suffix. No network
   in tests (existing rules).

## Phase 3 — main agent integration

Merge sequentially, full gates (fmt, clippy both feature sets, tests,
rustdoc, MSRV), README options table + troubleshooting row if a new
failure mode is user-visible, CHANGELOG entry, minor version bump
(feature) + tag, push, watch CI and release runs.

## Out of scope

- Picking subtitles for non-torrent playback (yt-dlp `--sub-lang`
  pass-through already exists via `--ytdlp-arg`).
- Remembering the choice in history.
- Any change to the tier ranking itself.
