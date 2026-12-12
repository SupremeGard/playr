# Handoff — playr (as of v1.6.0, commit 86588f9)

State: **released, CI + release workflows green, working tree clean.**
Remote: `origin` = https://github.com/SupremeGard/playr.git (branch `main`, tags `v1.0.0`…`v1.6.0`).

## What playr is

A standalone Rust CLI (binary `playr`, lib `playr`) that plays:
local files, direct media URLs, web pages (via yt-dlp), and movies/series
by title — searching local library → Knaben → YTS → 1337x (direct fetch)
→ Internet Archive, and playing torrent hits via an **embedded librqbit
engine** behind a fail-closed VPN-interface gate. No podman, bitplay,
FlareSolverr, or curl anywhere. Series support: `--season`/`--episode`,
`S01E02` query tokens, TVMaze rollover for `--next`, `--continue` resume
positions (mpv IPC Unix/Windows named pipe; VLC `oldrc` RC socket, Unix).

## Layout (src/)

- `main.rs` — entry only: SIGPIPE reset, rustls ring provider install,
  logging init, run, exit code. The *only* unsafe block in the repo
  (expect-suppressed; library hard-forbids unsafe via lib.rs inner attr).
- `run.rs` — orchestration: find/play/pipe/magnet/setup/doctor/--next/--continue,
  auto-heal plumbing, history recording.
- `engine.rs` — `SearchEngine` trait + registry (Knaben → torrent group → archive).
- `knaben.rs`, `torrent.rs` (YTS + 1337x scrape), `search.rs` (Archive; owns
  `get_text` ureq fetch + `env_or` endpoint overrides), `release.rs` (release-name parser).
- `embedded.rs` — librqbit session, VPN gate, localhost Range server, subtitle download.
- `tools.rs` — managed yt-dlp/ffmpeg: pinned releases, SHA-256 verified, arch-aware specs.
- `history.rs` — watch history JSON (`$XDG_STATE_HOME/playr/history.json`, position_secs).
- `tvmaze.rs` — show/episode metadata + 7-day on-disk episode cache.
- `ytdlp.rs`, `player.rs`, `media.rs` (incl. `Height` newtype), `library.rs`,
  `util.rs`, `cli.rs` (clap; subcommands `find`/`setup`/`doctor`), `error.rs`
  (structured variants only; `Engine` enum lives here).

## Gates (must all pass; run before every push)

```bash
cargo fmt --all -- --check
cargo clippy --all-targets --locked -- -D warnings
cargo clippy --all-targets --locked --no-default-features -- -D warnings
INSTA_UPDATE=no cargo test --locked            # 200 unit + 71 e2e + 6 doctests at handoff
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --locked
cargo +1.85 test --locked                      # MSRV; toolchain installed locally
```

E2E tests never touch the network: fake yt-dlp/player shell scripts +
a loopback fixture HTTP server (endpoint envs `PLAYR_KNABEN_URL`,
`PLAYR_YTS_URL`, `PLAYR_ARCHIVE_API`, `PLAYR_ARCHIVE_METADATA`,
`PLAYR_X1337_BASE`, `PLAYR_TVMAZE_API`, `PLAYR_TVMAZE_CACHE_DIR`).

## Workflow conventions established

- **Version bumps:** minor per feature batch (0.x it was breaking-tolerant;
  now follow semver: features = minor, breaking = major). Tag `vX.Y.Z`
  triggers `.github/workflows/release.yml` (4 targets + `install.sh` asset).
  Moving a just-pushed tag: `git tag -f vX.Y.Z <head>` + force push.
- **Pushing:** `git -c credential.helper='!gh auth git-credential' push origin main`
  (gh token has `repo`+`workflow` scopes; plain https push has no credentials).
- **Multi-subagent rounds:** one `git worktree` + branch per task
  (`feat/<name>`), disjoint file scopes per agent, no push by subagents;
  main agent merges sequentially, resolves conflicts, runs gates, docs,
  bump+tag, watches CI **and** the release run.
- **Always plan first, then distribute:** write the plan (with the exact
  behaviour spec / function contracts subagents code against) as a doc
  under `docs/<name>-plan.md`, commit it, then launch subagents per
  phase — parallel only across disjoint scopes; dependent phases run
  after the earlier merge. Main agent owns integration, docs, release.
- **CI:** `check` (fmt/clippy/tests/docs/release build), `msrv` (1.85),
  `windows` (lib test+clippy only; e2e is Unix-only by design).
  `CARGO_BUILD_WARNINGS=deny` is set workflow-wide (not RUSTFLAGS).
- **Pins that must not drift casually:** proptest `1.6` (1.12 needs
  rustc 1.88), librqbit `=8.1.1` (9.x transitive deps exceed MSRV 1.85),
  ureq `3.6.0` with `rustls-no-provider` + ring (aws-lc clashed with
  reqwest’s ring at aarch64-musl link time — see Cargo.toml comments).
- Docs: README is the crate doc (`#![doc = include_str!]` in lib.rs);
  CHANGELOG per release; `docs/standalone-plan.md` tracks phases 0–5.

## Known remaining deferrals (documented in code/plan)

- VLC position capture: Windows (Unix-socket only here) and VLC 4 (oldrc removed).
- ffmpeg: windows/aarch64 has no pinned BtbN asset (manual-install message);
  windows zip extraction relies on bsdtar being the system `tar`.
- Intel-Mac ffmpeg asset is compile-verified only (no Intel Mac available).
- Outdated-extractor retry covers download/pipe/list-formats/merged.
  Download/merged/`--pipe` progress stderr streams live
  (`ytdlp::run_streaming`/`StderrPump`, outdated segments held back and
  the first retained separately for heal detection);
  `--list-formats` output remains captured-and-replayed by design.
- Subtitle-choice memory shipped in 1.8.0 (`docs/subtitle-memory-plan.md`):
  explicit `--sub-lang`/`--sub-pick`/picker choices (incl. "none")
  are stored per title as history `subtitle_pref` and re-applied
  unless overridden; automatic winners are never recorded, and
  no-choice plays carry the pref forward. Direct pasted magnets
  still do not read/write the memory (no reliable series key).
- v2-only (BEP-52) magnets unsupported — spike verdict NO-GO
  (`docs/v2-spike-findings.md`): librqbit 8.1.1 *and* 9.1.0 reject v2
  at the add stage (Id20/SHA-1/`pieces`-required metainfo throughout);
  9.x also needs MSRV 1.88 and breaks compile. Revisit only when
  upstream librqbit ships actual v2 streaming.
- `PlayerBackend` trait still deferred (single backend; speculative).

## Next candidates (post-1.6.0, plan-first then subagents)

- **--pipe live stderr: done (1.6.0).** Remaining slate, unordered:
  - Subtitle-choice memory: **done (1.8.0).**
  - Multi-subtitle torrent e2e fixture (loopback): closes the picker
    playback-path coverage gap (currently unit + dry-run e2e only).
  - ffmpeg windows/aarch64 pinned asset (specs unit-testable; no
    runtime verification on Linux).
  - `run.rs` refactor round 2 (setup/doctor, find flows) — internal.
- **Own minimal VLC fork (user direction, long-term track; plan in
  `docs/minimal-vlc-plan.md`):** fork upstream `3.0.x` (Qt Widgets,
  autotools), prune modules to a minimal profile, add a playr
  search panel in `modules/gui/qt` over the same subprocess
  contracts. Phase-0 spike verdict **BUILD-FEASIBLE**
  (`docs/minimal-vlc-spike-findings.md`): bootstrap+configure+full
  `make -j12` in ~4 min on this box, Qt6 works on 3.0.x, playback
  verified; first-pass profile is NOT yet smaller than stock
  (real pruning is Phase 1). **Phase 1 prototype done** (local fork
  `~/Projects/playr-vlc` @ `3756a70`, branch `playr/search-panel`):
  playr Search dialog in Qt (Tools/Ctrl+K) click-verified — live
  search, history, magnet playback in-VLC via `playr --serve`.
  Known: fork build segfaulted on exit — **fixed** (fork `744ba15`
  → merge `27b61c5`): double-delete of the panel singleton
  (MainInterface-parented but provider-killed); NULL parent now,
  clean-quit matrix all exit 0. **Phase 2 pruning done**
  (`docs/minimal-vlc-pruning-findings.md`, fork @ `25fcb1f`):
  −36% stripped plugins vs stock (262 vs 331 plugins, 9.2M vs
  14.4M), panel+playback verified on pruned build; known losses
  incl. no hw decode (VA-API/VDPAU), no DVD/BD/capture/UPnP,
  no lua. **Phase 3 packaging done:** fork pushed to
  `SupremeGard/vlc` (`playr/minimal-profile` @ `94517e6` incl.
  `playr-package.sh`); relocatable 3.6M tarball bundle smoke-passed
  from extraction. Next: fork GitHub release and/or main 1.7.0.
- **VLC search UI — direction changed to VLC-native Lua extension**
  (user correction; plan in `docs/vlc-lua-plan.md`): search inside
  VLC using VLC's own Lua dialog widgets (`add_text_input`,
  `add_list`, buttons) in a single-file extension, playback in the
  same VLC. The egui companion (`docs/vlc-companion-plan.md`,
  Shape B) shipped but is now frozen — no further features, removal
  is a separate later decision. Backend contracts are reused
  (`find --list --json`, `history --json`). Spike verdict GO:
  `io.popen` subprocess works in VLC's Lua sandbox (Phase B
  extension + `--serve` backend implemented and merged); HTTP via
  `vlc.stream` was the validated-but-unneeded fallback.

## Quick smoke checks

```bash
playr doctor                       # player/yt-dlp/ffmpeg/VPN/history lines
playr setup                        # provisions managed yt-dlp/ffmpeg if missing
playr find "sintel" --list         # live Knaben/YTS via ureq
playr "some series s01e02" --list  # episode preference + TVMaze titles
playr --next                       # from watch history
```
