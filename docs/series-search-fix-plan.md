# Series search fix plan (episode hits buried under season packs)

Reported live 2026-12-12: `find "breaking bad" --season 1 --episode 2
--list` (and the bare-token/panel equivalents) returns only season
packs — wrong-season (S05) pack ranked #1, zero S01E02 hits in the
10-result list. Playing pick 1 would queue a wrong-season file.
Verified against live Knaben: the same query *with* the token
(`breaking bad s01e02`) returns S01E02 episode files first.

## Root causes (verified in code)

1. **Token stripped for every engine.** `find()` strips the-lossless
   SxxExx token (`release::query_episode`) and `find_with_episode`
   sends the stripped text to the whole torrent group. Knaben is a
   meta-search whose index contains per-episode releases; without
   the token its seed-sorted top hits are complete packs.
2. **`prefer_episode` ignores packs.** Its `matches` predicate
   requires `hit.episode == wanted` (or an episode range), so
   season packs (episode = None) fall into the unordered rest and
   2160p wrong-season packs outrank the correct S01 pack.

## Fix (one backend subagent; scopes interlock in the search flow)

### A. Knaben gets the token (engine.rs, knaben.rs, run.rs)

- Add `season: Option<u32>` and `episode: Option<u32>` fields to
  `SearchContext` (default None everywhere except the find flow).
- `find_with_episode` populates them from its effective
  season/episode params (both construction sites in run.rs;
  the other site is the `--next` path, which also goes through
  find_with_episode — verify).
- `knaben::search`: when both are `Some(s), Some(e)`, query text
  becomes `"{query} s{s:02}e{e:02}"` (single spaces, trimmed).
  Token-from-title and flag-from-CLI both land here. YTS/1337x and
  Archive keep receiving the stripped query (unchanged).
- Unit test: `search_url` (or the query builder) with context
  season/episode produces `q=breaking%20bad%20s01e02...`; without,
  unchanged (existing test at knaben.rs stays).

### B. Tiered `prefer_episode` (run.rs)

Stable partition into tiers (existing within-tier order preserved):

- episode requested `Some(e)` with season `Some(s)`:
  0. exact: season==s && episode==e
  1. episode range: season==s && start<=e<=end (existing range arm)
  2. season pack: is_pack && season==s && episode.is_none()
  3. covering pack: is_pack && season<s && episode_end>=s
     (S01-S05-style ranges; parser stores range end in
     episode_end — ambiguity accepted/documented, tier 3 is
     best-effort ordering only)
  4. rest
- season only (`episode=None`): tier0 = season==s (any episode,
  today's behaviour), then covering packs, then rest.

Unit tests in run.rs: fixture hits [S05 pack 2160p, S01 pack,
S01E02 exact, S01E02-E03 range, S01-S05 pack, movie] requested
(s=1,e=2) → order [exact, range, S01 pack, S01-S05, S05 pack/movie
in original relative order]; season-only case keeps today's
season-matching-first behaviour.

### C. E2E (tests/cli.rs)

Extend the knaben fixture pattern: episode-pack-dominated fixture
response for the token query asserting `--list` output puts the
S01E02 hit first and the S01 pack above the S05 pack. If the
existing knaben e2e fixture URL-matching makes query-dependent
responses awkward, fall back to unit tests + a live-verified
note (main agent re-runs the live commands below at integration).

## Acceptance (main verifies live after merge)

```
playr find "breaking bad" --season 1 --episode 2 --list   # S01E02 hits in top slots
playr find "breaking bad s01e02" --list                    # same
playr "breaking bad s01e02" -n                             # matched line is S01E02/S01, not S05
playr find "sintel" --list                                 # movie path unchanged
```
Plus full gates (fmt, clippy both modes, tests, rustdoc, MSRV).

## Out of scope

- SEARCH_LIMIT (10) tuning, Knaben pagination changes.
- SEARCH_LIMIT=10 could still hide episode hits if Knaben ranks
  packs above them even for token queries — live acceptance above
  is the arbiter; if packs still dominate, follow-up task raises
  the Knaben fetch size for episode queries (noted, not now).
- Panel/extension UX changes (they inherit the fix via backend).
