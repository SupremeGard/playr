# Implementation Plan: Close moderation GAP 2 (resolved-stream re-gate)

Source spec: residuals list from the 2026-12-13 subagent fix round (moderation agent report, GAP 2 partial).
Skills applied: planning-and-task-breakdown, security-and-hardening, api-and-interface-design,
test-driven-development, incremental-implementation, ci-cd-and-automation (verification only),
code-review-and-quality + doubt-driven-development (final review slice).

## Overview

The early input gate was strengthened (all URL path segments + query/fragment) and resolved
`Single(url)` streams are re-gated in `decide()`, but three resolution paths still surface no
final URL/title to the gate: **merge** (`Probe::Merge` discards the probe's URLs), **--pipe**
(resolution happens inside the streaming producer), and **--download** (resolution internal to
yt-dlp). This plan closes GAP 2 for all three in thin, individually verified slices.

## Threat model (security-and-hardening, 5-minute STRIDE over the boundary)

| Boundary | Asset / abuse case | Mitigation in this plan |
|---|---|---|
| yt-dlp stdout (external process output = untrusted third-party data) | Benign-looking page URL resolves to adult-titled stream; user plays/downloads/serves it believing the gate ran | Re-gate every resolved URL at the `decide()`/download boundary before player, `--print-url`, serve, pipe producer, or download starts |
| Probe-vs-producer TOCTOU (pipe/download pre-probe vs actual stream) | URLs differ between probe and real resolution (expiring CDN URLs, format pick changes) | Accepted residual: pre-probe URLs are best-effort (same selector family); early input gate still applies; documented, not faked |
| Format-selector injection via target | Resolved URL text reinterpreted as flags | URLs are only classified (text), never re-passed as argv in the new code |

Abuse case → first test: "page URL is clean, resolved stream URL is adult" must yield
`ModerationBlocked` (exit 3) on merge, pipe, and download paths.

## Architecture Decisions

- **Contract first (api-and-interface-design):** `Probe::Merge` carries the probed URLs:
  `Merge(Vec<String>)`. `Probe` is `pub(crate)` + `#[non_exhaustive]` with only two consumers
  (`ytdlp.rs`, `run.rs::decide`), so widening the variant is internal, additive-only, and breaks
  no external contract. Pure parsing (`parse_probe_urls`) separate from subprocess I/O so the
  contract is unit-testable without spawning yt-dlp.
- **Validate at the boundary:** resolved URLs are validated where yt-dlp output enters `run`
  (`decide()` arms, download branch) using the existing `ensure_resolved_allowed`; moderation
  semantics (verdicts, admin override, exit 3) unchanged.
- **Best-effort pre-probe for pipe/download:** probe errors fall through to the existing path
  (heal-once and live-stderr semantics in `fetch_merged`/`run/pipe.rs` preserved); only a
  successful probe's URLs are hard-gated. A failed probe must never swallow the real error path.
- **TDD (test-driven-development):** each slice starts with a failing test (RED observed),
  then minimal GREEN, then full-suite verification at checkpoints.
- **No shortcut for GAP 3:** empty-texts-allow stays (magnet w/o `dn=`, pathless URL);
  failing closed there breaks legitimate plays — embedded chosen-file gate remains backstop.

## Task List

### Phase 1: Merge path (foundation — probe contract)
- [ ] Task 1: `Probe::Merge(Vec<String>)` + pure `parse_probe_urls`; decide() gates all merge URLs
### Phase 2: Pipe + download paths
- [ ] Task 2: pipe pre-probe gate in `decide()` pipe branches (best-effort)
- [ ] Task 3: download pre-probe gate in the `--download` branch (best-effort)
### Phase 3: Review + housekeeping
- [ ] Task 4: adversarial review (doubt-driven) of the diff; fix findings
- [x] Task 5: delete stale untracked `examples/serve_title_probe.rs` probe (verified zero references; deleted 2026-12-13)

### Checkpoint: Phase 1
- [ ] `cargo test --lib` passes; new merge-gate tests pass

### Checkpoint: Phase 2
- [ ] `cargo test` (full default suite incl. e2e pipe/download tests) passes
- [ ] `cargo clippy --all-targets -- -D warnings`, `cargo fmt --check`, rustdoc `-D warnings` clean

### Checkpoint: Complete
- [x] GAP 2 closed best-effort for merge/pipe/download (residual probe-vs-producer
  TOCTOU explicitly documented in code at `gate_best_effort_probe`)

## Review outcome (2026-12-13, doubt-driven pass)

Adversarial review found the first implementation's "GAP 2 closed" claim overstated:
the `fetch()` capped→unconstrained retry and all heal-retries bypassed the gated probe,
and pipe/download probing used the progressive-first selector instead of the merge
selector they actually resolve with. Fixed before sign-off: `fetch_merged` pre-gates the
unconstrained selector (when distinct) and re-gates after heal; download and pipe heal
retries re-gate with the merge selector; empty merge resolutions fail closed; dry-run
skips the probe gate (no network extraction for a printout); dead post-skip pipe arm
removed; call-site tests added (decide-level merge/pipe with fake binaries,
flag-without-admin blocks, empty-merge blocks, dry-run skip).
- [ ] Review findings addressed; ready for user's commit decision

## Risks and Mitigations

| Risk | Impact | Mitigation |
|---|---|---|
| Extra `-g` probe call breaks e2e fake yt-dlp sequencing (pipe/download tests) | Med | Inspect fakes first; minimal fake adjustment only if args-dispatch can't absorb it; report any test edit |
| Pre-probe adds latency / outdated-extractor failure surfaces differently | Med | Probe Err falls through to existing heal/live paths unchanged; only Ok results gate |
| Probe URLs ≠ streamed URLs (TOCTOU) | Low | Same selector family; residual documented in code + plan |
| `Probe::Merge` shape change breaks a missed consumer | Low | grep all `Probe::` uses; compiler enforces exhaustive-ish arms here |

## Open Questions

- None blocking. Assumptions stated to user 2026-12-13: list = residuals; GAP 3 unchanged;
  no commit until user decides; `release.yml` GUI artifacts out of scope.
