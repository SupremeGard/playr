# Best-of-two plan: Flick-class player with playr guardrails

Date: 2026-12-21
Status: Loops 20-30 complete in the working tree (S105-S111 checked; S112-S116 open).
Note (2026-12-22): A Flick re-audit confirmed S114/S115/S116 and identified
low-risk process/guard borrows now recorded in `CONTRIBUTING.md` and
`docs/VALIDATION.md`.

## What changes

Keep playr's fail-closed moderation, VPN gate, 30 GiB remote limit, profile and secret handling, loopback capability servers, and engineering gates. Close the gaps where Flick is ahead: GPU presentation, hardware decode, native-player packaging and license records, macOS and Windows builds, and selected player and transfer behavior.

This plan does not copy Flick wholesale. It does not relax any playr policy.

## Rules for every slice

- One slice is one behavior change. Unit tests, a live proof, and a measured check pass before the next slice starts.
- Keep the working tree uncommitted unless the operator asks for commits.
- Keep WebView as the default on macOS and Windows until native playback is proven on that operating system.
- Keep the software renderer as the fallback for every GPU path.
- Do not vendor or patch pinned `gpui-fast` crates unless a prototype shows the public APIs cannot meet the target and the operator accepts the patch cost.
- Policy checks stay mandatory in new transfer, remote, and playback paths.
- Run the Loop 19 verification matrix, architecture guard, and size budget for every Rust slice.

## Landing order and dependencies

| Slice | Loop | Change | Depends on | Main files |
| --- | --- | --- | --- | --- |
| S105 | 20 | Finish native-player Wayland default launch and prove latency | none | `crates/playr-vistora/src/lib.rs`, `pages/settings/playback.rs`, `services/system/diagnostics_service.rs`, docs |
| S106 | 21 | Cut software-path copies, lock time, and redundant repaint work | S105 | `player_backend/native/{render,surface,mod}.rs` |
| S107 | 21 | Prototype a GPU-written texture path without full-tree refresh | S106 | `player_backend/native/{surface,mod}.rs`, `crates/playr-vistora/Cargo.toml` |
| S108 | 21 | Add hardware decode and a zero-copy Linux presentation path with software fallback | S107 | `player_backend/native/{ffi,session,render,surface}.rs`, new presentation modules |
| S109 | 21 | Add playback benchmark gate and release-profile measurement | S106, S108 | `scripts/`, `.github/workflows/ci.yml`, `docs/libmpv-gpui-spike.md` |
| S110 | 22 | Write native-player packaging and license records | S105 | `docs/PACKAGING.md`, `THIRD_PARTY_NOTICES.md`, `scripts/`, `.github/workflows/release.yml` |
| S111 | 22 | Build and smoke-test Linux native packages without changing WebView archives | S110 | `scripts/`, `.github/workflows/vistora-package.yml`, `release.yml` |
| S112 | 23 | Build the native backend on macOS and Windows | S105 | `crates/playr-vistora/Cargo.toml`, `player_backend/native/ffi.rs`, `mod.rs`, `.github/workflows/ci.yml` |
| S113 | 23 | Prove native playback and add platform presentation paths | S108, S112 | `player_backend/native/`, platform modules, `docs/vistora-architecture.md` |
| S114 | 24 | Add resumable transfers with pause, resume, seeding controls, and playr policy gates | S110 | `src/embedded/`, `src/run/`, `playr-vistora` transfer UI and services |
| S115 | 25 | Add embedded subtitle formats and selected player conveniences | S108 | `player_backend/native/`, `pages/player*`, `state/player_ui_state` |
| S116 | 26 | Add Tailscale-only library sharing prototype with capability tokens and policy checks | S111 | new service and CLI modules, `docs/sync-design.md` |

Dependency graph in plain text:

- S105 unlocks S106, S110, and S112.
- S106 unlocks S107. S107 unlocks S108. S108 unlocks S113 and S115.
- S109 follows S106 and S108.
- S110 unlocks S111 and S114. S111 unlocks S116.
- S112 joins S108 in S113.

## Loop 20: close the Wayland latency slice

### S105 - Native-player Wayland default launch

- [x] Depends on: none. Code, tests, real-window proof, and docs are complete; final matrix reruns after comment cleanup.
- [x] Files: `crates/playr-vistora/src/lib.rs`, `pages/settings/playback.rs`, `pages/settings.rs`, `services/system/diagnostics_service.rs`, its tests, `docs/vistora-architecture.md`, `docs/libmpv-gpui-spike.md`, `docs/maintainability-plan.md`.
- [x] Change: `launch_windowing` chooses platform-default windowing when the Linux `native-player` build receives a truthy `PLAYR_VISTORA_NATIVE_PLAYER` value. WebView keeps its X11 restriction. Update settings help and diagnostics text.
- [x] Result: a native-player launch on a Wayland session opens a Wayland window without `PLAYR_VISTORA_WAYLAND=1`. A WebView launch still opens XWayland.
- [x] Verification:
  - [x] unit: six `launch_windowing` tests pass in default and `native-player` library runs.
  - [x] live: rebuilt binary opens a native Wayland window, plays the fixture, resizes to 2520x1380 with flat A/V latency, enters and exits fullscreen, closes cleanly with zero sink inputs and processes, and preserves host sink state.
  - [x] perf: Wayland large-window probe stays near the tiled probe and well below the old X11 large baseline of 119.88 ms on the grim path with a 27.51 ms reference bias.
  - [x] matrix: the Loop 20 matrix ends with `LOOP20_FINAL_TREE_MATRIX_OK` on the final tree.

## Loop 21: playback performance and GPU presentation

### S106 - Software path cost

- [x] Depends on: S105.
- [x] Files: `crates/playr-vistora/src/player_backend/native/render.rs`, `surface.rs`, `mod.rs`, `tests.rs`.
- [x] Change: replace the single-lock mailbox handoff with a buffer handoff that does not hold the mailbox lock during GPU upload. Fuse the `bgr0` row copy and alpha fill into one pass. Remove the extra `cx.notify()` after `update_dynamic_texture`. Keep the newest frame and discard stale frames.
- [x] Result: the render thread no longer waits for the foreground upload, and each frame touches fewer bytes.
- [x] Verification:
  - [x] unit: mailbox tests cover sequence ordering, latest-frame selection, frame size rejection, and independent buffer ownership.
  - [x] live: Wayland and X11 windowed playback, resize, and clean close on the rebuilt binary.
  - [x] perf: measured with S107 at tiled and 2520x1380. Render thread stayed at 0.885/0.897 core and did not reach the 0.70 target; main thread fell from 0.478/0.485 to 0.180/0.172 core and process cores fell from 1.744/1.706 to 1.497/1.485. A/V probes were noisy under host load and did not prove a latency win. The lock handoff and buffer reuse stay for correctness and allocation removal; main-thread gain belongs to S107.

### S107 - GPU-written dynamic texture path

- [x] Depends on: S106.
- [x] Files: `crates/playr-vistora/Cargo.toml`, `Cargo.lock`, `player_backend/native/{gpu_texture,surface,mod}.rs`, `docs/dependencies.md`.
- [x] Change: use the public `gpui_wgpu` path using `WgpuDynamicTexture`, `WgpuContext`, and `refresh_dynamic_texture` to avoid `update_dynamic_texture` forcing `window.refresh()`. The public `wgpu_context()` seam required no patch. Upload through a reusable staging texture and full-screen blit pipeline, paint through `WgpuDynamicTexture::paint`, and keep the CPU dynamic texture as creation fallback.
- [x] Result: real Wayland and X11 windows log `gpu-written`; red/green orientation passes without flip or channel swap; main thread drops to 0.180/0.172 core at tiled/large; fullscreen and clean close pass.
- [x] Verification:
  - [x] unit: format entry-point selection, shader entries, frame extent/length validation, opaque initial CPU frame, and mailbox tests pass.
  - [x] live: real Wayland window shows video at tiled and large sizes; UI lays out over the video; X11-only window also uses the GPU path.
  - [x] perf: main-thread ticks per second at tiled/large are 0.180/0.172 core, below the 0.25 target. Render remains the limiter at 0.885/0.897 core; no large-window latency improvement is claimed from the noisy probe run.

### S108 - Hardware decode and zero-copy Linux presentation

Split during Loop 23 into S108a, which is complete, and S108b, which remains.

#### S108a - Render handoff without per-frame copy

- [x] Depends on: S107.
- [x] Files: `player_backend/native/{ffi,render,surface}.rs`, `tests.rs`.
- [x] Change: make `RenderBuffer` a safe Vec-backed 64-byte-aligned buffer; render libmpv SW directly into mailbox-owned buffers and hand off `RenderBuffer` without copy; delete `fill_bgr0_frame`; force alpha 1.0 in the GPU shader and force alpha 255 in place only on the CPU fallback.
- [x] Result: no per-frame 8.29 MB copy, no alpha pass on the render thread, and no per-frame allocation after warmup. Render-thread CPU fell from 0.885/0.897 to 0.044/0.040 core and process cores from 1.497/1.485 to 0.580/0.513 at tiled/large; orientation, fullscreen, clean close, and sink checks passed. A/V measured about 10-12 ms early under grim timing, inside one 30 fps frame.
- [x] Verification: unit tests for RenderBuffer, zero-copy pointer identity, mailbox recycle/stale, and alpha helper; real-window Wayland proof and Loop 23 matrix.

#### S108b - Hardware decode and true GPU presentation

- [x] Depends on: S108a.
- [x] Files: `player_backend/native/{ffi,session,render,surface,wayland_video,egl_video}.rs`, `Cargo.toml`, `crates/playr-vistora/Cargo.toml`, `player_backend.rs`, `lib.rs`, `app_boot.rs`, `theme.rs`, `pages/player*.rs`, `app.rs`, `app_render/*`.
- [x] Change: Wayland libmpv OpenGL + EGL presentation into a desynchronized sub-surface below GPUI, `hwdec=auto-safe` with `no` fallback, Root underlay transparency fix, SW/failed-X11 fallback, and `PLAYR_VISTORA_PRESENTATION=auto|software|gpu`.
- [x] Result: release Wayland GPU playback measured 0.060/0.064 cores at 1080p60 and 0.046/0.048 cores with 358-386 MB RSS at 4K30, meeting all S108b targets; orientation/layout/fullscreen/overlays/mini-player/forced-software/X11 fallback passed. Missing-EGL setup fallback not simulated live; X11 true shared textures remain open.
- [x] Verification:
  - [x] unit: presentation parsing/plan matrix, decode mode mapping, covering geometry, Root underlay style, and existing native tests/clippy pass.
  - [x] live: Wayland release/debug proof at tiled/large/fullscreen/mini, orientation and overlays, forced software, X11 auto/forced-gpu fallback, clean close/zero leftovers/host sink unchanged.
  - [x] perf: hardware decode (`vaapi`) and GPU presentation active; CPU/RSS/A-V targets met in Loop 29 proof (single samples, host load 0.8-1.3). Full unfiltered palette squeezing video on narrow tiled window is a recorded layout caveat.

### S109 - Playback benchmark gate

- [x] Depends on: S106 and S108.
- [x] Files: `scripts/av_sync_probe.py`, `scripts/thread_sample.py`, `scripts/make_playback_fixture.py`, `scripts/test_playback_tools.py`, `.github/workflows/ci.yml`, `docs/libmpv-gpui-spike.md`.
- [x] Change: keep one reproducible fixture generator, one A/V sync probe, and one thread-CPU sampler in the repository with pure unit tests and CI wiring. Record local real-window debug and release measurements separately; no CI real-window playback job was added because the runner has no real compositor/GPU path.
- [x] Result: every later slice can report baseline, post-change number, run count, range, and limiter with repository scripts. Loop 24 debug/release measurements recorded in `docs/libmpv-gpui-spike.md`; host load 0.67-1.39; single sample per geometry/profile.
- [x] Verification:
  - [x] unit: 16 stdlib tests cover probe parsing, onset/Goertzel math, thread stat/RSS parsing, and fixture argv builders.
  - [x] live: repository scripts ran on the real Wayland window with debug and release binaries, verified geometry, sink/PCM, fullscreen, clean close, and host sink unchanged.
  - [x] perf: release vs debug process/main/render cores and RSS recorded; regression threshold documented (beyond 20 percent cost or one 30 fps frame fails); no regression observed.

## Loop 22: packaging and licenses

### S110 - Packaging and license records

- [x] Depends on: S105.
- [x] Files: `docs/PACKAGING.md`, `THIRD_PARTY_NOTICES.md`, `packaging/README.md`, `scripts/verify-vistora-archive.py`, `scripts/test_packaging.py`, `docs/vistora-architecture.md`, `docs/dependencies.md`.
- [x] Change: document two Linux channels. The default WebView archive keeps no libmpv link. The optional native-player package depends on system libmpv and does not bundle it. Record direct dependencies, versions, licenses, vendored hls.js, fonts, and GPL/LGPL obligations in `THIRD_PARTY_NOTICES.md` and `docs/PACKAGING.md`. Add an archive verifier that checks layout, notices, forbidden bundled libraries, and linkage.
- [x] Result: a release manager can see what ships in each archive and why. Archives ship `licenses/` with the Apache-2.0, hls.js, Fraunces OFL, and Manrope OFL texts. Full transitive crate notice aggregation remains open; no new slice is needed.
- [x] Verification:
  - [x] unit: 26 packaging tests cover archive layout, missing LICENSE/notices/binary/desktop/license files, symlinks and traversal, bundled libmpv files, notice and license markers, and webview/native ldd expectations.
  - [x] live: built release WebView and native archives, extracted them, inspected members and `ldd` (WebView 145 resolved lines and 0 libmpv; native 264 resolved lines and one `libmpv.so.2`), and ran the verifier on each channel.
  - [x] matrix: workflow YAML parse, packaging tests, and installer checks pass; full matrix tracked under Loop 22 final summary.

### S111 - Package build and verification tests

- [x] Depends on: S110.
- [x] Files: `.github/workflows/vistora-package.yml`, `.github/workflows/ci.yml`, `scripts/verify-vistora-archive.py`, `scripts/test_packaging.py`.
- [x] Change: include `THIRD_PARTY_NOTICES.md` in WebView archives, verify each archive in the package workflow, capture Linux `ldd`, and add a separate native-player Linux package job that builds, stages, verifies libmpv linkage, and writes SHA-256. WebView archives stay free of libmpv.
- [x] Result: a package that omits license or notice files, bundles libmpv, or has wrong linkage fails the verifier before upload. The workflow job YAML parses; no remote Actions run is claimed.
- [ ] Verification:
  - [x] unit: packaging verifier tests and workflow YAML parse pass.
  - [ ] live: clean-machine install and playback smoke of the native archive, and zero leftover processes after it, are not run yet.
  - [ ] perf: startup time and soak memory baseline of the packaged binary are not recorded yet.

## Loop 23: macOS and Windows native builds

### S112 - Cross-platform native backend build

- [ ] Depends on: S105.
- [ ] Files: `crates/playr-vistora/Cargo.toml`, `player_backend/native/{ffi,mod,session}.rs`, `.github/workflows/ci.yml`, `docs/vistora-architecture.md`.
- [ ] Change: replace compile-time libmpv linking where needed with runtime loading and a clear missing-library error. Gate platform-specific code with typed modules. Build the native backend on macOS and Windows with software fallback first. Keep WebView as the default until S113 proves playback.
- [ ] Result: CI compiles clippy-clean native-player targets on all three operating systems.
- [ ] Verification:
  - unit: shared command, state, and path tests run on each target.
  - live: a missing libmpv file produces a readable error and falls back to WebView or external player as configured.
  - matrix: Linux matrix remains green.

### S113 - Platform proof and presentation

- [ ] Depends on: S108 and S112.
- [ ] Files: new macOS and Windows presentation modules modeled on Flick's `gpu_present.rs` and `windows_video.rs`, native backend modules, `docs/vistora-architecture.md`, `docs/VALIDATION.md`.
- [ ] Change: on macOS, use AVFoundation or a Core Animation layer with GPU decode and a libmpv fallback. On Windows, use a child window with Direct3D 11 output beneath GPUI's composition, or the software dynamic texture when composition is unavailable. Keep the software fallback and the presentation override on both.
- [ ] Result: native playback works on each operating system with an explicit check on real hardware.
- [ ] Verification:
  - unit: platform selection, fallback, and device-loss tests.
  - live: playback, resize, fullscreen, seek, subtitle, and clean close on a real macOS machine and a real Windows machine. Without access to either machine, mark the platform unproven and do not claim support.
  - perf: main-thread and render-thread CPU, A/V offset, and memory soak recorded per platform. A missing real-hardware proof stops release claims, not code merge.

## Later waves: product parity that compounds the policy moat

### S114 - Persistent transfers

- [ ] Depends on: S110.
- [ ] Files: `src/embedded/`, `src/run/`, new transfer modules, `crates/playr-vistora/src/services/`, UI pages and tests.
- [ ] Change: add resumable watch-while-download, pause and resume, seeding preferences, torrent export, and disk-space preflight. Reuse Flick's safe placement rules: `O_NOFOLLOW`, atomic placement, refused symlinks and special files, verified resumed pieces, and bounded reads. Keep the VPN active-route gate, 30 GiB cap, and moderation checks on every session and every recheck.
- [ ] Result: downloads survive restarts and remain under the same safety rules as live torrent playback.
- [ ] Verification:
  - unit: resume after restart, corrupt metadata quarantine, partial piece rejection, VPN drop mid-transfer, cap enforcement, symlink refusal, and deletion boundaries.
  - live: local loopback peer transfers with pause, resume, restart, and clean delete.
  - perf: resume overhead and memory remain bounded over a 1 GiB local transfer.

### S115 - Subtitle formats and player conveniences

- [ ] Depends on: S108.
- [ ] Files: `player_backend/native/`, `pages/player*`, `state/player_ui_state/`, `services/player_subtitle`.
- [ ] Change: support embedded ASS and bitmap subtitles through libmpv with style and offset controls, plus the highest-value conveniences from Flick: cumulative seeks, hold-to-2x return to prior speed, media keys, and a sleep timer. Keep native and WebView behavior consistent where both support a feature.
- [ ] Result: the native player matches the WebView player on transport behavior and adds embedded subtitle support.
- [ ] Verification:
  - unit: state reductions for cumulative seek, temporary speed, timer expiry, and subtitle style limits.
  - live: fixture with ASS and PGS cues at tiled, large, and fullscreen sizes; pause, seek bursts, release hold, and timer expiry.
  - perf: no idle redraw loop and no CPU increase above 5 percent while paused.

### S116 - Library sharing prototype

- [ ] Depends on: S111.
- [ ] Files: new server and client service modules, CLI commands, `docs/sync-design.md`, `docs/vistora-architecture.md`.
- [ ] Change: prototype library sharing over Tailscale or loopback only. Use capability tokens with constant-time compares, HMAC read-only watch tickets, token rotation, origins pinned by default, rate limits, bounded workers, and content-policy checks on the server. Resolve symlinks before share-root checks and never delete or expose files outside the allowed root.
- [ ] Result: a second machine can watch a selected library without a public listener and without bypassing playr policy.
- [ ] Verification:
  - unit: token compare, ticket expiry, token rotation revocation, CORS, path containment, and rate limit behavior.
  - live: two local peers over loopback and one Tailscale pair when available.
  - perf: streaming keeps audio and video sync under the same probe tolerances as local playback.

## Next loops (26 onward, compact)

Loops 20-29 are complete in the working tree. The next loops run one at a time with the same rule: one slice, behavior tests, live evidence where applicable, docs, full matrix, no commits until explicit approval.

| Loop | Focus | Slices | Exit condition |
| --- | --- | --- | --- |
| 26 | Test reliability and README cleanup (done) | S117/S118 flake fixes, README rewrite | Root-caused both flakes, fixed without weakened tests, docs current, matrix green |
| 27 | Complete notice coverage (done) | S119 transitive crate notice generator | 1,033-row generated table, CI drift check, archives verify |
| 28 | Real-content performance gate (done) | S120 high-bitrate 1080p60 and 4K release benchmark | Stress CPU/RSS measured, S108b selected |
| 29 | Wayland GPU zero-copy and hardware decode (done) | S108b EGL/OpenGL subsurface, `hwdec=auto-safe`, SW/X11 fallback | 1080p60/4K30 CPU, RSS, A/V, orientation, overlays, mini-player, fallback proofs pass |
| 30 | Finish native-player polish (done) | S122 narrow-window full palette layout, missing-EGL/fallback proof, runtime swap-failure decision | Palette does not collapse video; fallback paths covered or documented |
| 31 | Persistent transfers | S121/S123 download placement/resume plus pause/seed/export | Resumable transfers pass unit, loopback live, and soak checks under VPN, cap, and moderation gates |
| 32 | Player parity | S115 embedded ASS/bitmap subtitles and selected conveniences | Native and WebView transport behavior aligned, subtitle fixtures proven |
| 33 | Packaging license completion | S124 full transitive SPDX license text bundle and release checklist | Archives include license text bundle, verifier and CI drift checks pass |
| 34 | X11 native GPU and cross-platform readiness | S108c/S112 only with explicit vendor-patch and hardware availability | X11 shared-texture decision documented; native macOS/Windows starts only with real proof hosts |

Loop 26 completed both flake fixes and the README cleanup; see `docs/maintainability-plan.md` Loop 26 for root causes and evidence. Loop 27 completed the generated transitive crate notice table and CI drift check; see Loop 27 in the same file. Loop 28's real-content release benchmark selected S108b: 1080p60 reached 0.985/1.245 cores and 4K30 reached 1.163/1.181 cores with 640-697 MB RSS. Loop 29 completed S108b Wayland GPU presentation and hardware decode (`hwdec=auto-safe`, EGL/OpenGL zero-copy subsurface, SW/X11 fallback, `PLAYR_VISTORA_PRESENTATION`): release targets passed at 0.060/0.064 cores for 1080p60 and 0.046/0.048 cores with 358-386 MB RSS for 4K30. Loop 30 completed native-player polish: the full Ctrl+K palette caps to one third of viewport height and scrolls its list so narrow tiled video stays visible, and missing-EGL/EGL-init/swap-failure paths have deterministic tests plus live preload proof with the no-hot-swap decision documented; release stress targets still pass at 0.054/0.088 cores for 1080p60 and 0.040/0.042 cores with 358-386 MB RSS for 4K30.

## Deliberately deferred

These Flick features are real product choices, not missing plumbing. Revisit them after S116 with a separate plan:

- iOS, Android, and Apple TV apps.
- Music library, playlists, and gapless audio.
- Blu-ray and DVD menus, including libdvdcss and Java menu support.
- Chromecast, DLNA, and general media server browsing.
- Full localization to dozens of languages.
- Remote download control and shared-folder magnet creation until the transfer and sharing policy model is proven.

## Open decisions

- **X11 shared-texture patch:** S107 proved the public `gpui_wgpu` path avoids full-tree refresh and the GPUI CPU backing copy through a staging texture. Loop 29 completed true zero-copy Wayland GPU presentation through EGL sub-surfaces without a GPUI patch. X11 still uses the software texture path and needs shared textures or another interop seam; if only a vendored `gpui-fast` or Blade patch reaches that target, the operator decides whether to pay that maintenance cost.
- **Linux release shape:** S110 recommends a separate native-player package while the default WebView archive stays free of libmpv.
- **Hardware proof hosts:** S113 needs a macOS machine and a Windows machine for live claims. CI compile and unit results do not replace that proof.
