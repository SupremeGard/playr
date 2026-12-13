# Tasks: Close moderation GAP 2 (resolved-stream re-gate)

Plan: tasks/plan.md · Skills: planning-and-task-breakdown, security-and-hardening,
api-and-interface-design, test-driven-development, incremental-implementation

## Task 1: Probe::Merge carries URLs; decide() gates merge URLs

**Description:** Widen `Probe::Merge` to `Merge(Vec<String>)` with a pure `parse_probe_urls`
helper in `ytdlp.rs`; in `run.rs::decide()` gate every merge URL via `ensure_resolved_allowed`
before returning `Source::Merge`. Contract-first, TDD.

**Acceptance criteria:**
- [x] Failing test first (RED observed): two-URL probe output → both URLs carried; adult second URL blocks in decide-gate helper test
- [x] `decide()` Merge arm gates all URLs (exit 3 `ModerationBlocked` on block, admin override respected)
- [x] Existing Single/skip arms unchanged in behavior

**Verification:**
- [x] Tests pass: `cargo test --lib ytdlp run`
- [x] Build: `cargo clippy --lib --tests -- -D warnings` clean for touched files

**Dependencies:** None
**Files likely touched:** `src/ytdlp.rs`, `src/run.rs`
**Estimated scope:** Small (2 files)

## Task 2: Pipe pre-probe gate

**Description:** In `decide()` pipe branches (early `--pipe` win and post-skip pipe arm),
best-effort probe the target; on Ok gate all returned URLs; on Err fall through to current
`Source::Merge` behavior untouched (heal/live-stderr semantics in `run/pipe.rs` preserved).

**Acceptance criteria:**
- [x] Adult resolved URL on pipe path → `ModerationBlocked` before producer spawns
- [x] Probe failure → behavior identical to today (e2e pipe tests pass unmodified, or fake adjusted minimally with report)
- [x] `run/pipe.rs` streaming unchanged; heal-retry re-gate added in review-fix pass (Task 4)

**Verification:**
- [x] Tests pass: `cargo test --lib run` + e2e pipe tests (`cargo test --test cli pipe`)
- [x] Manual reasoning recorded: probe-vs-producer TOCTOU residual noted in code comment

**Dependencies:** Task 1 (probe URL contract)
**Files likely touched:** `src/run.rs` (+ possibly `tests/cli.rs` fake, report if so)
**Estimated scope:** Small (1-2 files)

## Task 3: Download pre-probe gate

**Description:** In the `--download` branch of `run()` (around `ytdlp.download(...)` call),
best-effort probe first; gate Ok URLs identically; Err falls through to existing download
path incl. outdated-heal retry. `--list-formats` prints no stream and launches nothing —
leave ungated except noting why (formats listing exposes no playable URL).

**Acceptance criteria:**
- [x] Adult resolved URL on download path → blocked before download starts
- [x] Benign download e2e (incl. live-stderr progress test) passes
- [x] `dry_run` download behavior unchanged (no probe side effects beyond gating)

**Verification:**
- [x] Tests pass: `cargo test --lib run` + `cargo test --test cli download`
- [x] Checkpoint: full `cargo test` green after Tasks 1-3

**Dependencies:** Task 1
**Files likely touched:** `src/run.rs`
**Estimated scope:** Small (1 file)

## Task 4: Adversarial review of combined diff

**Description:** Fresh-context review (doubt-driven-development + code-review-and-quality +
security-and-hardening checklist) over the whole working-tree diff (previous round + this round):
assumption-hunting, fail-open edge scan, error-semantics consistency, test-quality check
(tests must prove behavior, not mirror implementation).

**Acceptance criteria:**
- [x] Findings list with severity; security-relevant findings fixed or explicitly accepted with rationale — 2026-12-13: 3 Med (fetch retry, heal retries, selector mismatch) + 3 Low + 1 Low(test) all fixed; TOCTOU accepted residual documented in code
- [x] No new fail-open path introduced; no weakened existing gate

**Verification:**
- [x] Fixes applied; `cargo test`, clippy `-D warnings`, fmt, rustdoc all clean

**Dependencies:** Tasks 1-3
**Files likely touched:** any (fixes only)
**Estimated scope:** Small-medium

## Task 5: Remove stale examples probe

**Description:** `examples/serve_title_probe.rs` is untracked and self-described "Temporary
probe … Delete after use". Verify zero references (grep src/tests/docs/Cargo), then delete
file (and `examples/` dir if empty).

**Acceptance criteria:**
- [x] No references remain; `cargo check --all-targets` still clean (examples are compiled by --all-targets) — verified 2026-12-13: grep found only plan/todo mentions; file + empty dir deleted

**Verification:**
- [x] `cargo clippy --all-targets -- -D warnings` clean after deletion

**Dependencies:** None
**Files likely touched:** `examples/serve_title_probe.rs` (delete)
**Estimated scope:** XS (1 file)

## Checkpoint: Complete
- [x] Full default suite + feature clippy (gui, vistora-tests) clean — 318 lib + 91 e2e + 6 doctests, all clippy/fmt/rustdoc clean 2026-12-13
- [x] Residuals documented; ready for user's commit decision (git-workflow-and-versioning)
