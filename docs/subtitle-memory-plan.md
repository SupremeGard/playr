# Subtitle-choice memory plan (feature, 1.8.0 candidate)

Gap (noted at 1.5.0, `docs/handoff.md` "Known remaining deferrals"):
the subtitle picker / `--sub-pick` / `--sub-lang` re-asks (or
re-ranks) on every torrent. For a series the user re-chooses the
same language every episode.

Goal: remember the user's *explicit* subtitle preference per
title in watch history, and apply it automatically on later
plays of that title (including `--next` / `--continue`, which
already flow through `find_with_episode`).

## Behaviour spec

### What is remembered — a `SubtitlePref`, not a rank

A rank position (`--sub-pick 2`) does not generalise across
torrents (different subtitle sets, different ranking). A
language does, because ranking already prefers the requested
language (`embedded::subtitle::ranked_subtitle_candidates`).

```rust
pub(crate) enum SubtitlePref {
    /// Prefer subtitles in this language (normalized via
    /// `subtitle_lang_tag` output spelling, e.g. "en").
    Lang(String),
    /// Play without subtitles (explicit "none" choice).
    None,
}
```

JSON spelling (history file, additive optional field like
`position_secs` — format stays version 1, older builds ignore
the unknown field on read):

- `Lang("en")` → `"subtitle_pref": "en"`
- `None` (the preference) → `"subtitle_pref": "none"`
- no memory → field omitted (or `null` on read)

Malformed values (non-string, empty string) make the *entry*
malformed, exactly like a bad `season` — skipped, logged, rest
of the history survives. `"none"` is reserved: a language tag
literally equal to `none` is treated as the no-subtitle pref.

### When a choice is recorded (derivation, in embedded)

Only *explicit* user intent is learned. The automatic ranked
winner with no explicit input records nothing (it is a ranking
accident of that one torrent, and must not lock in).

| Input this play | Recorded pref |
|---|---|
| picker choice `0`/`n`/`none`, or `--sub-pick 0` | `None` |
| picker choice `k ≥ 1` | `Lang(tag of chosen file)` if it has a tag, else no memory |
| `--sub-pick k ≥ 1` | `Lang(tag of ranked[k-1])` if tagged, else no memory |
| `--sub-lang xx` (and no pick) | `Lang(xx normalized)` — record the *requested* language even if an untagged file won a lower tier |

"Tag" = `subtitle::subtitle_lang_tag(file_name) -> Option<String>`.

### When memory is applied (in run)

In `find_with_episode`, next to the existing `resume_history`
lookup (run.rs ~880, `last_played(&hit.title)`):

- Effective preference applies only when the user gave neither
  `--sub-lang` nor `--sub-pick` on the command line (explicit
  CLI always wins; `PLAYR_SUB_PICK` env already folds into
  `cli.sub_pick`).
- `Lang(l)` → call `magnet()` with `sub_lang = Some(l)`.
- `SubtitlePref::None` → call `magnet()` with `sub_pick = Some(0)`.
- Dry-run inherits this for free: `magnet()` prints the
  `subtitles: {lang}` / `no subtitles` suffix from the values
  it is handed, so tests can assert application without
  network or a torrent.

### Carry-forward (critical)

`last_played` returns the *latest* entry for the title. If an
episode plays with no explicit choice, the new entry must
carry the applied pref forward, or memory dies after one
episode. So `record_history` stores:

```
explicit pref this play  OR  inherited/applied pref  OR  nothing
```

An explicit choice overwrites; "no subtitles" overwrites a
language and vice versa. Entries for *other* titles/episodes
are untouched; dedup key does not include the pref (same
precedent as `position_secs`).

### Scope / non-goals (phase 1)

- Catalog plays + `--next` + `--continue` only (titles known).
  Direct pasted magnets have no reliable series key — lookup
  and recording there are deferred (possible phase 2 via the
  magnet `dn=` cleaned by `release::parse`).
- Serve modes never resolve subtitles, never apply, never
  record (unchanged).
- Non-magnet plays (direct/merged via yt-dlp) have no embedded
  subtitle choice; they neither apply nor overwrite a pref.
  (Recording the pref on a non-magnet play of the same title
  must not clear it — carry-forward applies there too if the
  entry is written at all; simplest correct rule: a play with
  no explicit choice re-stores the inherited pref.)
- `history` text listing: unchanged in phase 1 (`--json`
  gains the field automatically via `to_json_value`).
- No new CLI flags. `--sub-lang` / `--sub-pick` semantics
  unchanged when given.

## Plumbing

The chosen subtitle currently dies inside
`embedded::start_embedded`; `record_history` only sees
`Result<Option<u64>>` (position). Minimal change:

- `EmbeddedSession` gains `subtitle_pref: Option<SubtitlePref>`
  (derived at resolution time in `start_embedded`, player mode
  only; `None` in serve mode / auto mode / tagless choice).
- `play_embedded` / `play_magnet` return a small outcome
  instead of bare `Option<u64>`:

```rust
pub(crate) struct EmbeddedOutcome {
    pub position_secs: Option<u64>,
    pub subtitle_pref: Option<SubtitlePref>,
}
```

- `run::magnet()` returns `EmbeddedOutcome` (or
  `(Option<u64>, Option<SubtitlePref>)` — pick one shape and
  use it consistently); dry-run returns position `None` +
  pref `None` (dry-run prints the *effective* pref via the
  suffix, records nothing — existing `record_if_played` /
  `cli.dry_run` guards already cover this).
- `find_with_episode` passes the effective pref it applied
  into `record_history(hit, outcome)` so carry-forward works
  even when embedded derived nothing new (tagless auto-play).
- `--no-default-features` stub path (`play_magnet` without the
  feature) returns the same outcome type with `None` pref —
  keep both cfg variants compiling.

## Tasks (subagent distribution, per handoff workflow)

Worktrees `feat/<name>`, disjoint scopes, no push by
subagents; main agent merges sequentially and owns gates/docs/
release. Tasks B-embedded and A are independent; B-run depends
on the agreed outcome type from B-embedded (contract above is
the interface — if it must change, stop and escalate).

### Task A — history core (`src/history.rs` only)
- `SubtitlePref` enum + JSON spelling (parse/format, `"none"`
  sentinel), `HistoryEntry.subtitle_pref: Option<SubtitlePref>`
  with builder `with_subtitle_pref(...)` mirroring
  `with_position`; constructors default `None`; `to_json_value`
  omits when `None`; `from_json_value` accepts missing/`null`.
- Module doc updated with the new field (format stays v1).
- Tests: roundtrip with each variant; old file without the
  field loads; `"none"` roundtrips as the pref, not a language;
  malformed (number/empty/object) entry skipped; dedup-key
  unaffected; extend the proptest `entry_strategy`.

### Task B1 — embedded derivation (`src/embedded.rs`,
`src/embedded/subtitle.rs` only)
- Derivation fn: `(files, ranked, sub_pick, sub_lang, picker
  outcome) -> Option<SubtitlePref>` implementing the table
  above; unit-test every row incl. tagless choice → `None`
  memory (i.e. returns `None`), pick `0` → `Some(None-pref)`,
  `--sub-lang` with untagged winner → requested lang.
- Thread it through `start_embedded` → `EmbeddedSession`;
  `play_embedded`/`play_magnet` return `EmbeddedOutcome`
  (both cfg variants). Serve mode: pref stays `None`.
- Existing loopback subtitle tests keep passing; add one
  asserting the outcome pref after a `--sub-pick 2` loopback
  play (reuse the 460bdf8 fixture).

### Task B2 — run wiring (`src/run.rs` only, after B1)
- Effective-pref resolution in `find_with_episode` beside the
  `resume_history` lookup; explicit CLI wins; pass effective
  `sub_lang`/`sub_pick` into `magnet()` (dry-run suffix then
  shows the applied pref — assert in tests).
- `record_history(hit, outcome, applied_pref)`: store
  `outcome.subtitle_pref.or(applied_pref)`; non-magnet plays
  carry the applied pref forward unchanged.
- `--next`/`--continue`: no code change expected (they flow
  through `find_with_episode`) — verify by test/inspection.
- Unit tests for the resolution fn (pure): explicit lang beats
  memory, explicit pick beats memory, memory none →
  `sub_pick = Some(0)`, no memory → unchanged.

### Task C — e2e (`tests/cli.rs` only, after A+B2)
Using the existing endpoint-env loopback harness and a temp
`PLAYR_HISTORY`?? — check how e2e sets the history path today;
if no env override exists, dry-run-only cases still work for
application asserts, and recording asserts go in embedded
unit tests instead (state which in the report):
1. Seeded history with pref `en` for the title → dry-run find
   prints `subtitles: en`.
2. Seeded pref `none` → dry-run prints `no subtitles`.
3. Explicit `--sub-lang fr` overrides remembered `en`.
4. Explicit `--sub-pick 0` overrides remembered `en`.
5. No history → dry-run output unchanged from today.

### Phase D — integration (main agent)
- Gates: fmt, clippy `--all-targets` (default + 
  `--no-default-features`, `-D warnings`), `INSTA_UPDATE=no
  cargo test`, rustdoc `-D warnings`, `cargo +1.85 test`.
- Docs: README subtitle section (memory semantics + how to
  reset by re-picking), CHANGELOG `1.8.0`, handoff deferral
  removed.
- Bump `1.8.0`, tag `v1.8.0`, watch CI **and** release runs.

## Risks / open questions

- Tagless chosen files (`Movie.srt`) cannot generalise —
  recorded as "no memory" (phase 1). Alternative (store the
  file stem pattern) rejected: stems differ per episode
  release; language is the stable axis. Revisit only if users
  hit this.
- Multi-language packs where the tag is present but wrong
  (mislabeled subs): user re-picks explicitly once and the
  pref overwrites — self-healing by design.
- Two different series with the same normalized title
  (remakes): keyed by title only, same limitation as
  `position_secs` resume today. Accepted.
