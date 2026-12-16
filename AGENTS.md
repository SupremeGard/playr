# Project instructions

## Addy agent-skills by default (`using-agent-skills`)

Use Addy's agent-skills (`addyosmani/agent-skills`) by default on every
task, without waiting for the user to name a skill:

- At the start of each session and each non-trivial task, load
  `using-agent-skills` first (skill tool, `id: using-agent-skills`), then
  load every Addy skill whose description/discovery tree matches the task
  phase. Multiple skills can apply in sequence — follow their workflows
  in order, including verification and the Definition of Done; skills are
  workflows, not suggestions.
- Do not load all 26 indiscriminately: check the list each time and load
  the relevant ones (e.g. broken → `debugging-and-error-recovery`, tests →
  `test-driven-development`, review → `code-review-and-quality`, building →
  `incremental-implementation` (+ `frontend-ui-engineering` /
  `api-and-interface-design` when applicable), new feature →
  `spec-driven-development` → `planning-and-task-breakdown`, docs →
  `documentation-and-adrs`, commit/branch → `git-workflow-and-versioning`,
  launch → `shipping-and-launch`). When in doubt, start with a spec.
  For trivial/informational questions the check is lightweight: if no
  skill matches, proceed without forcing a workflow.
- Installed in this repo at `.agents/skills/<id>/SKILL.md` (source
  `addyosmani/agent-skills`, locked in `skills-lock.json`; also installed
  globally at `~/.agents/skills/<id>/`). If the skill tool cannot load a
  skill, read its `SKILL.md` directly.
- For GPUI work, compose skills in this order: load `using-agent-skills`
  first, then the relevant Addy workflow skill, `rust-best-practices`, and
  finally the applicable GPUI skill. Compose them rather than replacing one
  with another.

## Rust: `rust-best-practices` by default

For **everything Rust by default** in this project, use the
`rust-best-practices` skill: load it with the skill tool (`id: rust-best-practices`)
before writing, reviewing, refactoring, debugging, or explaining Rust code —
`.rs` files, `Cargo.toml` / `Cargo.lock`, `build.rs`, crates, modules, traits,
error types, async or `unsafe`/FFI code, tests, rustdoc, clippy, or rustfmt —
even when the user does not mention Rust or ask for "best practices".

- Canonical source in this repo: `skills/rust-best-practices/SKILL.md`
  (also installed for discovery at `.agents/skills/rust-best-practices`).
  If the skill tool cannot load it, read that file directly and follow it.
- Follow it as the default authority on Rust style and design. Where it
  conflicts with the generic `rust-skills` skill, `rust-best-practices` wins;
  load `rust-skills` only for its deeper rule references when needed.
- Before handing back Rust code, apply its pre-handoff checks (§2 and the
  §13 checklist) — `cargo fmt`, `cargo clippy … -D warnings`, and
  `cargo test` — adapted to the features/targets actually touched.
- The `references/*` digests listed at the end of `SKILL.md` are not present
  in this repo at the time of writing: if they are missing, do not block on
  them; the `SKILL.md` body itself is sufficient and normative.
