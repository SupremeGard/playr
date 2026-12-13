# Master Audit Plan (Phase 0) — playr + Vistora vs Master Development Prompt

Skills: planning-and-task-breakdown, incremental-implementation, frontend-ui-engineering,
performance-optimization, doubt-driven-development, security-and-hardening (loaded earlier),
api-and-interface-design, test-driven-development, ci-cd-and-automation, context-engineering,
documentation-and-adrs. Previous tasks/plan.md is complete; this is a new plan file.

Rule (§22): audit first, no code changes until audit consolidation. First response must contain:
architecture map, complete features, partial features, missing vs spec, arch risks/tech debt,
security/moderation risks, performance bottlenecks, recommended order, exact files/modules,
prioritized Phase 1 task list. Then Phase 1 in small testable slices.

Subagent slices (read-only, Complete/Partial/Missing + file:line evidence):
- A Core architecture (§4): MediaItem, MediaSource, PlaybackSession, BackgroundTaskManager
- B UI/UX (§5, §7 controls, §14 settings): pages, home/explore/search/details/watchlist/history/library/settings, player controls
- C Source selection/playback/subtitles/series (§6–9)
- D Discovery/metadata/cache/personalization/CLI/perf/tests (§2,3,10–13,16–18)
- E Security (§15): moderation coverage matrix, VPN, SSRF, secrets

Current-tree note for auditors: working tree contains UNCOMMITTED prior-round fixes —
moderation resolved-stream gating (merge/pipe/download + heal re-gates), Vistora handoff
fix + remux cleanup, CI gui/vistora jobs, docs corrections. Audit the tree as-is.
