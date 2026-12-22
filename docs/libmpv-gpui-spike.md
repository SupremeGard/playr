# libmpv + GPUI dynamic-texture spike (Loop 13)

> Evidence note (2026-12-22): `/tmp/opencode/...` paths in this document are
> ephemeral session artifacts and may no longer exist. Durable summaries of
> the measurements and decisions are kept in this document and
> `docs/maintainability-plan.md`.

- **Date:** 2026-12-20
- **Scope:** timeboxed native-player feasibility spike on Linux only; no app
  code was changed.
- **Prototype and full report:** `/tmp/opencode/gpui-mpv-spike/` (report:
  `REPORT.md`, summary: `artifacts/summary.json`, source: `src/`, fixtures:
  `fixtures/`, scripts: `scripts/`). The prototype crate is intentionally not
  part of the workspace.
- **Recommendation:** **GO** for a native libmpv + GPUI dynamic-texture
  player as a prototype direction on Linux, with follow-up work before
  shipping. Keep the existing WebView player as the default/fallback until
  parity, packaging, and platform proofs land.

## Method

- Hand-written libmpv FFI (`mpv v0.42.0`, libmpv `2.6.0`, client API
  `131078`) using the software render API `MPV_RENDER_API_TYPE_SW` into a
  64-byte-aligned `bgr0` buffer (1920x1080, stride 7680, alpha forced to
  `255`).
- Standalone GPUI app built on cached `gpui-fast 0.1.22` /
  `gpui-fast-platform 0.1.22` (`wayland,x11`) / `gpui-fast-wgpu 0.1.22` /
  `wgpu 30.0.2`; no repository dependency changes. The spike uses
  `Window::create_dynamic_texture`/`update_dynamic_texture` and a custom
  `Element` that calls `paint_dynamic_texture`, composing normal GPUI overlay
  elements above the video.
- Render thread owns the libmpv render context, waits on the update-callback
  condvar with a 10 ms fallback, copies frames into a fixed mailbox, and
  wakes a foreground GPUI task. No busy-spin.
- Fixture: 1920x1080@60 H.264/AAC MP4 generated with `ffmpeg` (testsrc2 +
  440 Hz sine, 24 s), an external SRT sidecar, and an optional local 8 s HLS
  `.m3u8`/TS fixture. Host: Hyprland Wayland 1920x1080 at scale 1.5, Intel
  UHD 630 Vulkan (Mesa 26.3.1), NVIDIA GTX 1650 present; `gpui-fast` picked
  the Intel Vulkan device in this run.

## Gate results

| Gate | Result | Measured evidence |
| --- | --- | --- |
| 1080p60 playback, advancing frames, captures differ and non-black | PASS | `1920x1080`, `container-fps=60.000000`, `estimated-vf-fps=60.000000`; 720 mpv frames and 721 distinct UI paints in the 12 s window; `bench_t1.png` vs `bench_t2.png` video-region diff mean `0.038672`, video mean `0.497925`. |
| Sustained displayed performance >=10 s | PASS | `bench_no` (`hwdec=no`): 60.078 unique paints/s over 12.00 s (span 60.001), paint interval p50 `16.693 ms`, p95 `17.258 ms`, max `17.662 ms`; 720 mpv frames (`59.994 fps`). `bench_auto_safe` (`hwdec-current=vdpau-copy`): 59.996 fps, p95 `17.701 ms`, max `19.280 ms`; 720 mpv frames (`59.996 fps`). Both pass >=58 fps and <=20 ms p95. |
| Overlay composited above video in real screenshot | PASS | 1920x1080 `grim` root captures; top 114 px overlay contains `#0B1220` background 191,003 px, `#F97316` button 16,676 px, white text 1,903 px, cyan text 2,287 px. Video region changes while overlay diff is `0.0` (`bench_t1` vs `bench_t2`). Button pointer click was not automated (`xdotool` absent). |
| Audio through audio-enabled mpv/FFI path | PASS with caveat | `ao=pcm`/`ao-pcm-file=audio.wav`: `time-pos` `0.033 -> 3.000` (delta `2.967`), 180 frames rendered; final WAV 9,216,068 bytes, 24.0 s, 48 kHz stereo 32-bit float, peak `0.066541`, RMS `0.044181`, `99.83%` non-silent. PCM sink logged one A/V desync warning and flushed 24 s on teardown; real hardware audio output/A-V sync is unproven. |
| Subtitles load, cue text, toggle clears pixels | PASS | External SRT `sid=1`; paused at 4.500 s `sub-text` matches the cue. On vs off snapshot diff 37,512 pixels, bbox `214,981`-`1705,1033`, max delta 255; off redraw 5.2 ms, on-again 10.3 ms; on vs on-again diff 0 px. Root screenshot video diff `0.055269`; on vs on-again diff `0.0`. `sub-text` remains populated while hidden, so UI cue-text displays must honor `sub-visibility`. |
| Seek `seek 8 absolute`, playback continues | PASS | Pre-seek `time-pos=4.85`; old in-flight frame (stamped media 4.833 s) rejected; new frame stamped media 8.0 observed at 14.012 ms, UI update 16.598 ms, UI paint 16.695 ms, `PLAYBACK_RESTART` 48.659 ms. After 1 s hold, `time-pos=9.0` and frames advanced. Target <=1 s met; 1 s GOP keyframes mean non-keyframe seek accuracy is unmeasured. |
| Optional local HLS stretch | PASS | Local 8 s `.m3u8` through the same libmpv/render path: 4 s window, 240 frames, displayed 60.042 fps, mpv 59.792 fps, p95 `17.008 ms`, CPU `128.09%`. |

### Benchmark details

| Metric | `bench_no` | `bench_auto_safe` |
| --- | ---: | ---: |
| `hwdec-current` | `no` | `vdpau-copy` |
| Distinct paints / unique fps | 721 / `60.078` | 720 / `59.996` |
| Paint interval p50 / p95 / max (ms) | `16.693` / `17.258` / `17.662` | `16.648` / `17.701` / `19.280` |
| MPV SW frames / fps | 720 / `59.994` | 720 / `59.996` |
| MPV render p50 / p95 (ms) | `14.991` / `15.311` | `15.159` / `15.390` |
| Copy+alpha p50 / p95 (ms) | `1.662` / `1.960` | `1.492` / `2.122` |
| UI update p50 / p95 (ms) | `1.467` / `1.649` | `1.934` / `2.386` |
| Paint callback p95 (ms) | `0.0012` | `0.0016` |
| Process CPU all threads | `134.32%` | `141.66%` |
| Peak RSS | ~350 MiB (`358,676 kB`) | ~422 MiB (`431,764 kB`) |

Run-to-run spread over three full runs: displayed unique fps `59.92-60.08`
(`no`) and `59.996-59.998` (`auto-safe`); p95 `17.26-17.63 ms` (`no`) and
`17.27-17.70 ms` (`auto-safe`); process CPU `134-172%` (`no`) and
`127-144%` (`auto-safe`). CPU spread exceeded the hwdec difference, so
`hwdec=no` is the deterministic SW-render baseline. `auto-safe` first
attempted `h264-nvdec-copy`, hit CUDA OOM, then fell back to `vdpau-copy`,
which still copies frames back to CPU for SW render. Displayed fps is the
custom Element paint-callback cadence, not a KMS/compositor scanout counter.

Reproduction summary:

```bash
cd /tmp/opencode/gpui-mpv-spike
CARGO_TARGET_DIR=/tmp/opencode/gpui-mpv-spike/target cargo fmt --all -- --check
CARGO_TARGET_DIR=/tmp/opencode/gpui-mpv-spike/target cargo clippy --release --offline --all-targets -- -D warnings
CARGO_TARGET_DIR=/tmp/opencode/gpui-mpv-spike/target cargo build --release --offline -j "$(nproc)"
bash /tmp/opencode/gpui-mpv-spike/scripts/run_spike.sh
python3 /tmp/opencode/gpui-mpv-spike/scripts/analyze.py
```

All five spike app runs exited 0; `scripts/run_spike.sh` printed
`ALL_CORE_CHECKS: PASS`. Benchmark screenshots are
`artifacts/bench_no/bench_t1.png`/`bench_t2.png`; gate screenshots are
`artifacts/gates/gates_*.png`; audio is `artifacts/audio/audio.wav`;
per-run logs/CSVs are under `artifacts/{bench_no,bench_auto_safe,gates,audio,hls}/`.
Two spike bugs were found and fixed during the run: `MPV_RENDER_PARAM_SW_POINTER`
must receive the target pointer directly (fixing an initial libmpv/zimg
crash), and seek latency must reject in-flight pre-seek frames by matching
each frame's stamped media time.

## Decision and remaining work

- **Keep WebView as the production default** and treat libmpv + GPUI
  dynamic textures as the GO prototype direction for a native backend.
  This proves the surface/paint/audio/subtitle/seek/HLS path works on Linux
  with `gpui-fast 0.1.22`; it does not prove VISTORA can switch stacks
  without migration work.
- **Zero-copy GPU texture gap:** the spike uses CPU SW render plus
  per-frame copies: libmpv SW `bgr0` -> aligned buffer -> mailbox copy with
  alpha forcing (~1.5-1.7 ms p50) -> GPUI `update_dynamic_texture` CPU
  backing copy (~1.5-1.9 ms p50) -> wgpu staging upload of 8.29 MB/frame.
  libmpv has no Vulkan render API; a true zero-copy path needs GL/EGL/dmabuf
  interop, a GPU-written dynamic-texture path, or a future libmpv Vulkan API,
  all unproven. The CPU path may still limit 4K/high-FPS/battery headroom.
- **`gpui-fast` migration risk:** VISTORA's pinned default `gpui-pre 0.3.16`
  has no Linux dynamic-texture hook; moving to `gpui-fast 0.1.22` changes
  split platform crates, explicit Linux features, bootstrap/window APIs, and
  `wgpu 30` surfaces. The spike did not exercise VISTORA's UI tree, dialogs,
  focus, WebView coexistence, or other platforms.
- **Packaging and licenses:** the spike links system `libmpv` + headers on
  Linux. macOS/Windows need libmpv packaging/signing/notarization or
  MSVC-compatible DLL deployment plus mpv GPL/LGPL and FFmpeg/codec license
  review.
- **Unproven:** real hardware audio output and A/V sync, live resize, X11
  run, multi-monitor scale changes, long soak, non-keyframe seek accuracy,
  pointer-click automation, network/DRM playback, ASS/embedded subtitles,
  and macOS/Windows builds.

## Loop 14 follow-up (2026-12-20)

VISTORA now selects GPUI Fast 0.1.22 through matched `default-features = false`
and `gpui-fast` features on `gpui-kit` and `gpui-webview`. Linux
verification passed both clippy configurations, both library test runs,
all four headless UI suites, `cargo check -p playr-vistora --all-targets --locked`,
and real X11 shell rendering with composed-WebView H.264 MP4 playback
(playback progress advanced and video frames changed).

The migration is no longer an unproven blocker on Linux. macOS and Windows
runner execution, zero-copy GPU texture interop, libmpv packaging and
licenses, real audio A/V sync, and resize and soak on X11 remain open.

## Loop 15 follow-up (2026-12-21)

VISTORA now implements the native backend behind the opt-in Linux
`native-player` Cargo feature. `NativeBackend` owns `PlayerBackend`'s
`DirectMedia` surface source: hand-written libmpv FFI, a worker thread that
loads sources and answers state polls, an SW `bgr0` render thread writing a
64-byte aligned 1920x1080 buffer (stride 7680, 8,294,400 bytes) into a
mailbox with alpha forced to 255, and a foreground `NativeSurface` entity
that updates a GPUI Fast `DynamicTexture` through coalesced frame signals and
paints it with a custom `Element`. `hwdec=no` is the baseline; the worker
uses `vo=libmpv`, `pause=yes` initially, `keep-open=yes`, no forced audio
output, and joins the render thread before terminating the mpv core on
detach. `ProgressiveState` is shared with `WebViewBackend`; snapshot JSON
maps position/duration/paused/buffer/volume/mute/ended/rate/audio tracks/
error codes into the existing `PlayerSnapshot`. Boot parses
`PLAYR_VISTORA_NATIVE_PLAYER` (`1`/`true`/`yes` case-insensitive after trim)
and selects the native backend only when the feature and Linux target are
present; otherwise selection warns and stays on WebView. DirectMedia opens
skip the temp HTML page entirely while the default HtmlPage/WebView path is
unchanged.

Real-window proof on this host (X11/XWayland, `GPUI_X11_SCALE_FACTOR=randr`)
used `cargo build -p playr-vistora --features native-player --locked` and
`PLAYR_VISTORA_NATIVE_PLAYER=1` with the existing 1920x1080 48 fps 10 s
H.264/AAC odyssey clip. The log showed `native libmpv player selected` and
`native libmpv player surface ready` with no WebView startup; the UI
advanced from `0:00` to `0:08` to `0:10 / 0:10`, video region captures at
`0:00` and `0:08` differed (102,537 pixels in the 888x635+0+102 crop), and
the final capture showed the ended/PLAY state. Evidence is under
`/tmp/opencode/vistora-native-smoke/` (`shots/player_t2.png`,
`shots/player_t6.png`, `shots/after.png`, `app.log`, `EVIDENCE.md`).

Linux CI now installs `libmpv-dev` and runs the `native-player` clippy,
rustdoc, and library-test steps; macOS and Windows jobs and release archives
remain on the WebView default without linking libmpv. Zero-copy GPU texture
interop, libmpv packaging/licenses, real hardware audio A/V sync, X11
resize/soak, real-window subtitle/seek/control proof, and macOS/Windows native
builds remain unproven.

## Loop 16 follow-up (2026-12-21)

Local direct library plays now select same-stem subtitle sidecars through
`subtitle_service::select_local_sidecar` using the configured subtitle
language (matching language tag, then untagged sidecar, otherwise none), and
materialize them through `player_subtitle` into managed owner-only
`vistora-subtitle-{pid}-{nanos}-{seq}.vtt` temp files. `PlayerShellState`
tracks the temp path with the existing player HTML asset lifecycle, and
teardown/failure/not-embeddable/surface-open-failure cleanup removes both
off-thread; root temp naming and the startup sweep recognize that file family.
Local `.mkv` remux sidecar wiring remains open.

Real-window proof on the same X11/XWayland host used the native feature build,
`PLAYR_VISTORA_NATIVE_PLAYER=1`, a 10 s 1920x1080 48 fps H.264/AAC clip with
a same-stem `.en.srt`, and a 30 s soak clip with its own `.en.srt`. The log
showed `native libmpv player selected` and two `native libmpv player surface
ready` sessions with no WebView startup. Local sidecar conversion produced
the managed temp VTT, both cue texts rendered in the native surface, CC off
changed 2,961 pixels of the paused frame, CC on restored an identical frame
(`compare AE 0`), and paused captures were byte-identical. Digit key `5`
sought from the paused `0:07` frame to `0:05` with the matching cue; the
subtitle offset-plus and size-cycle buttons updated the UI to `+0.5s` and
`125%`; the 30 s soak advanced to `0:30 / 0:30` ended/PLAY with RSS
`499,532 -> 502,104 -> 502,228 -> 502,224 kB` (stable tail, ~2.7 MB
high-water variance); and Back/close removed the tracked temp subtitle file.
Evidence is under `/tmp/opencode/vistora-native-loop16/` (`shots/seek_paused.png`,
`shots/sub_off.png`, `shots/sub_on_again.png`, `shots/key_seek5.png`,
`shots/soak_sub_adjust.png`, `shots/soak_play_0.png`,
`shots/soak_resized_t21.png`, `app.log`, `EVIDENCE.md`).

Client resize requests (`XResizeWindow`) and the fullscreen key were not
applied by the tiling Hyprland XWayland session (geometry stayed `888x1044`
at root origin `987,18`), so live X11 resize and fullscreen transition
remain unproven. Hardware audio A/V sync, long soak, zero-copy GPU texture
interop, libmpv packaging/licenses, local `.mkv` remux sidecars, and
macOS/Windows native builds also remain open.

## Loop 17 follow-up (2026-12-21)

Local remuxed playback now uses the same same-stem sidecar selection and
managed WebVTT materialization as local direct playback. A typed
`player_subtitle::prepare_local_sidecar` outcome (`None` / `Ready` / `Failed`)
feeds one shell helper used by direct opens, complete local remux
(`apply_remux_success` -> `EmbeddedOpenArgs`), and local progressive remux
(`PreparedProgressive.copied_vtt` plus `local_subtitle_temp` ->
`finish_progressive_stream`). Stale/drop `cleanup_prepared_remux` removes a
managed progressive sidecar temp through `cleanup_player_subtitle_file`;
remote/served progressive paths keep `local_subtitle_temp: None` and retain
their remux-owned `copied_vtt` cleanup. Settings subtitle help now states
that local sidecars cover direct and remuxed videos.

Real-window proofs on the same X11/XWayland host used the native feature
build with `PLAYR_VISTORA_NATIVE_PLAYER=1` and two real Matroska fixtures:
- Complete remux: `Remux Test (2026).mkv` (1920x1080 H.264/AAC) plus
  `Remux Test (2026).en.srt`. One `playr-remux-<pid>-*` dir and one managed
  `vistora-subtitle-<pid>-*.vtt` temp existed during playback; the native
  surface advanced `0:02 / 0:10` with `LOOP17 REMUX SUBTITLE PROOF ONE`
  rendered; Back removed both temp assets (counts 1 -> 0).
- Progressive remux: `Progressive Test (2026).mkv` (640x360 HEVC/AAC) plus
  `Progressive Test (2026).en.srt`. The log recorded
  `progressive stream plan=TranscodeHevc ... backend=cpu-libx264` (NVENC probe
  fell back to libx264), then native surface ready; playback advanced
  `0:02 / 0:05` with `LOOP17 PROGRESSIVE SUBTITLE PROOF` rendered over the
  test pattern; Back removed the tracked subtitle temp (1 -> 0) and no remux
  dir remained.

Evidence is under `/tmp/opencode/vistora-native-loop17/` (`shots_complete/`,
`shots_progressive/`, `app_complete.log`, `app_progressive.log`,
`EVIDENCE.md`). Hardware audio A/V sync, X11 live resize/fullscreen
transition, long soak, zero-copy GPU texture interop, libmpv packaging and
licenses, and macOS/Windows native builds remain open.

## Loop 18 follow-up (2026-12-21)

Native hardware audio and A/V sync now have a real-window proof on the same
Linux/XWayland host, and the proof exposed and fixed three native gaps:

- Render timing: `SwRenderContext::render` passes
  `MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME=0` so libmpv returns after drawing
  into the SW buffer instead of waiting until target display time before the
  mailbox/GPUI upload/paint queue. Before the fix, the native window's video
  flash landed 39.4-56.2 ms (mean 54.0 ms) after hardware monitor audio beeps,
  while reference `mpv --vo=x11` measured 0.33-0.56 ms (mean 0.41 ms) on the
  same 60 Hz direct X11 pixel + 48 kHz `parec` monitor capture path. After the
  fix, steady-state offsets were 9.2-9.5 ms on track 1 and 6.1-6.2 ms on track
  2 (startup warmup pulses 59-76 ms; no drift or desync warnings).
- Diagnostics and mixer identity: native `create_mpv()` requests libmpv
  `"info"` logs after initialize, routes fatal/error/warn mpv log levels to
  `tracing::warn` and lower levels to debug, and sets
  `audio-client-name = "VISTORA"`. The real log showed
  `AO: [pipewire] 48000Hz stereo 2ch floatp` and `VO: [libmpv] ...` with no
  AO init/desync warnings, and the PipeWire stream reported
  `node.name = "VISTORA"` / `application.name = "VISTORA"` on the hardware
  sink `alsa_output.pci-0000_00_1f.3.analog-stereo`.
- Volume parity: mpv's cubic volume curve made UI 80% measure 51.2% amplitude
  (CLI confirmed -5.8 dB at 80 and -18.0 dB at 50), while WebView sets
  `el.volume` linearly. `volume_to_mpv` now takes the cube root and
  `mpv_volume_to_fraction` applies the cubic inverse for state polling; UI
  80% measured RMS ratio 0.7985 / peak ratio 0.8002 (delta -1.955 dB versus
  -1.938 dB expected), held at 80% after polling, mute measured RMS/peak 0.0,
  and unmute restored the 80% level.

The 40 s fixture (`Audio Sync (2026).mp4`, 1920x1080 30 fps H.264/AAC, two
48 kHz stereo tracks) drove 1 s white video flashes + beep markers (1200 Hz
track 1, 1800 Hz track 2). ALSA `/proc/asound/card0/pcm0p/sub0/status`
recorded `RUNNING` with `hw_ptr` 64,328 -> 83,680 over 0.403 s (48,000
frames/s); hardware params `MMAP_INTERLEAVED S32_LE 2ch 48000`, period 1024,
buffer 32768. Switching UI `AUDIO 1/2` -> `AUDIO 2/2` selected aid 2 and
changed monitor spectra from 1200 Hz peak 2,074,215 / 1800 Hz 53 to 1200 Hz
0.35 / 1800 Hz 1,218,731. Host sink state was recorded and unchanged after
teardown.

Evidence is under `/tmp/opencode/vistora-native-loop18/` (`EVIDENCE.md`,
`app.log`, `final_*.json/txt`, `volume_*.raw`, `muted.raw`, `unmuted.raw`,
`track*_spectrum.json`, `shots_final/`). X11 live resize/fullscreen
transition (client resize requests are ignored by this tiling Hyprland
window), long soak, zero-copy GPU texture interop, libmpv packaging and
licenses, and macOS/Windows native builds remain open.

## Loop 19 follow-up (2026-12-21)

Native viewport contain-fit, fullscreen overlay layout, fullscreen state
reconciliation, and the final 600 s soak landed on the rebuilt `native-player`
debug binary (`target/debug/vistora`, sha256
`8e813c748973d8f0a41266f21afa32e9cff97dfe7e31ccc6bdbdf4db4bd3efbb`, mtime
`2026-12-21 14:04:51 +0100`). Three code changes closed the Loop 18 viewport
and fullscreen gaps:

- **Contain-fit.** `contain_video_bounds` in
  `player_backend/native/surface.rs` centers a 16:9 (1920x1080) box inside
  arbitrary `Bounds<Pixels>` with zero/negative/non-finite guards.
  `VideoSurfaceElement::prepaint` computes fitted bounds and `paint` draws
  the dynamic texture at those bounds while the element fills its slot, so
  non-16:9 windows letterbox or pillarbox with the theme background instead
  of stretching. Five unit tests cover exact 16:9, wide, tall, fractional
  888x641, and invalid containers.
- **Fullscreen layout.** Typed `PlayerLayout { Windowed, Fullscreen }` in
  `pages/player.rs` keeps the windowed flex flow and adds a stable
  `player-video` test id. Fullscreen keeps the video full-page and positions
  the up-next card and chrome/control bar as an absolute bottom overlay, so
  chrome animation and hide do not resize or rescale the video;
  `app_render/page_shell.rs` passes the layout from cached fullscreen state.
- **Fullscreen reconciliation.** `set_player_fullscreen` in
  `app_events/player.rs` toggles the platform window only when
  `window.is_fullscreen() != value`, then stamps cached
  `apply_fullscreen_toggle`. This prevents cached-flag and window inversion
  when the compositor exits fullscreen within the 750 ms grace or fullscreen
  is entered externally.

Headless coverage added
`crates/playr-vistora/tests/vistora_redesign_ui/player_fullscreen.rs` (wired
in `vistora_redesign_ui/main.rs`) with three sequential flows (fullscreen
layout/resize/exit, compositor-exit inversion, external-entry inversion);
`vistora_redesign_ui` passed in
242.06 s alongside the member `native-player,vistora-tests` library suite
(1,356 passed, 1 ignored), both member clippy feature configurations,
`cargo fmt --all -- --check`, the architecture guard (618 files, 0
violations), and the size budget (0 over-budget, 2 recorded overrides).

Real-window proof on the rebuilt binary used the same X11/XWayland host and
`av_sync_probe.py` capture path:

- **Contain-fit geometry.** Tiled 888x1044 measured content bbox 888x500 at
  y=198..697 (ratio 1.7760; old binary 888x692 at 1.2832), floating
  1920x1080 measured 1528x860 at 1.7767 with 196 px side bars, large
  2520x1380 measured 2062x1160 at 1.7776 with 229 px side bars (old
  2520x1160 at 2.1724), and small 1620x780 measured 996x560 at 1.7786 with
  312 px side bars (old 1620x560 at 2.8929). Samples outside the content
  were the theme background `rgb(8,7,6)`.
- **Fullscreen and live resize.** The player button set
  `_NET_WM_STATE_FULLSCREEN`, X11 geometry `0 0 1920 1080`, Hyprland
  `fullscreen: 2` / `fullscreenClient: 2`, and removed the header/titlebar.
  With chrome visible the video spanned full 1920 width from y=0 with the
  bottom bar overlaying y=962..1079 (118 px); after 4.6 s idle it was
  1920x1080 at ratio 1.7778, and pointer movement returned chrome. The
  in-video brown bar stayed 159x777 at y=122..898 across visible, idle, and
  return captures (the old chrome-visible capture squashed it to 159x693 at
  y=108..800). Escape restored tiled 987 18 888 1044, focused-only state,
  and continuing audio/ALSA. Live windowed resize ran floating 1920x1080 ->
  2520x1380 -> 1620x780 -> tiled restore with contained content, moving bar,
  correct timers, and continuing ALSA. Hyprland refused resize while
  fullscreen (`Window is fullscreen`) and direct `XResizeWindow(1600,900)`
  was ignored; the synthetic 1024x640 fullscreen resize is covered by the
  headless UI test.
- **External fullscreen reconciliation.** External Hyprland fullscreen entry
  while the app cached windowed kept the windowed layout (1528x860 bbox).
  Pressing `f` stayed `_NET_WM_STATE_FULLSCREEN` and adopted the fullscreen
  layout (1920x1080 bbox, header gone); Escape then exited to tiled
  987 18 888 1044. This matches the headless inversion flows.
- **A/V sync probes and latency caveat.** 10 s probes measured tiled
  888x1044 mean 33.44/median 8.52 ms (8.38-108.44) and mean 34.04/median
  14.56 ms (12.18-81.25), with a quiet-host tiled probe at 13.08-13.33 ms
  spread 0.25. Fullscreen 1920x1080 measured mean 7.08/median 8.97 ms (-7.80
  to 9.10; 9/10 pairs 8.9-9.1). Large 2520x1380 measured mean 105.94/median
  103.58 ms (85.65-138.01), matching the earlier 88-147 ms pre-fix range and
  other live probes at 106-117 ms; small 1620x780 measured mean 56.87 ms on
  the first 10 s after large and mean 40.63/median 34.18 ms (17.44-84.18) on
  the settled second 10 s. Another session's recursive grep
  used about 90% CPU during part of the probes and inflated tiled/small
  bursts, while large stayed about 106-117 ms; reference `mpv --vo=x11` on
  the same path measured stable -0.73/-9.82 ms means with 2.3-2.6 ms spread.
  Source audit points to `update_dynamic_texture` calling `window.refresh()`
  (a full retained-tree/GPU redraw every video frame), roughly three 8.29 MB
  CPU copies per frame, and X11 Vulkan FIFO
  (`desired_maximum_frame_latency: 2`) / XWayland compositor queuing.
  Fullscreen is fast and reference mpv `--vo=x11` is flat, but the exact
  split is not proven. Large-windowed debug-build latency remains an open
  caveat, not a solved claim.
- **Final 600 s soak.** On a fresh state dir with `Viewport Soak (2026).mp4`
  (720.07 s fixture), playback ran from 14:30:51.866 to close at 14:41:18
  (~626 s continuous; final sample at 600.031 s). RSS moved 450,868 ->
  456,248 kB (+5,380 kB, +1.19%): +928 kB in the first 40 s, one +3,156 kB
  step at 270.5-316.1 s around the mid probe/screenshot, then +408 kB over
  the remaining 284 s (1.44 kB/s), a plateau-like shape rather than linear
  growth. ALSA reported `RUNNING` at all 15 samples; `hw_ptr` advanced
  423,096 -> 28,904,432 over 593.36 s (48,000.09 fps), and the full span was
  28,910,376 frames / 602.3005 s (47,999.92 fps). PipeWire sink-input `#5427`
  on sink 2492 was present at every sample, the only stream, `float32le 2ch
  48000Hz` with stream volume 100%, unmuted, and VISTORA identity. Threads
  stayed at 70; the render thread averaged 0.881 core and the process 1.737
  cores. Mid 3 s markers measured 29.44/27.16/29.57 ms (mean 28.72, spread
  2.41) and late markers 33.61/31.34/50.43 ms (median 33.61). Logs contained
  only 3 font warnings and info lines, with zero mpv warn, error, fatal,
  desync, or panic lines. Host sink mute/volume were identical before, at all
  15 samples, and after (`Mute: no`, 5% / -78.06 dB);
  `wireplumber/default-routes` mtime was unchanged. An earlier pre-fix 600 s
  soak also passed audio and RSS cleanly, but another actor changed host sink
  volume 30% -> 5% at 13:50:40; the final rebuilt run started at 5% and
  recorded no app sink mutation. Clean `WM_DELETE_WINDOW` close took about
  0.2 s, left 0 sink-inputs, no `vistora`/`mpv`/`vlc` processes, only library
  index and lock in state, empty temp scan, PCM `closed` after drain, and
  sink `SUSPENDED`.

Evidence is under `/tmp/opencode/vistora-native-loop19/` (`EVIDENCE.md`,
`final2/`; earlier proof is in `final/`). Large-windowed debug-build A/V
latency, zero-copy GPU texture interop, libmpv packaging and licenses, and
macOS/Windows native builds remain open.

## Loop 20 follow-up (2026-12-21)

Loop 20 closed the large-windowed debug-build A/V latency gap by changing
native-player window selection instead of patching GPUI. Read-only
investigation first reproduced the X11 baseline on the Loop 19 binary: at
2520x1380, grim-path A/V probes measured mean 119.88 ms (7 pairs,
82.32-156.58, median 126.74) against a reference `mpv --vo=x11` calibration
of 24.65 ms tiled and 27.51 ms large on the same capture path (about 25-28 ms
of grim timestamp and subprocess bias). X11 windowed probes with
`av_sync_probe.py` measured 12.62 ms tiled, 98.07 ms mean large, and -1.13 ms
fullscreen. Per-thread CPU at X11 large was 0.606 core main, 0.947 core
render, and 2.129 cores total; fullscreen chrome-hidden dropped main to
0.158 core and latency to -1.13 ms.

A Wayland A/B (`PLAYR_VISTORA_WAYLAND=1`) on the same binary measured large
grim 53.23 ms mean (7 pairs, 44.05-63.03, median 54.02) and tiled combined
57.34 ms mean (15 pairs), while main-thread CPU stayed similar at 0.508
core. The limiter was therefore the X11 FIFO present queue accumulating
2-3 frames when full-tree refresh and upload cost approached the 33 ms
cadence. Wayland uses `PresentMode::Mailbox` and keeps intermediate frames
from queuing behind the compositor.

The fix is a pure `launch_windowing` helper in
`crates/playr-vistora/src/lib.rs`:
- non-empty `PLAYR_VISTORA_WAYLAND` -> platform default;
- otherwise, in a Linux `native-player` build, truthy
  `PLAYR_VISTORA_NATIVE_PLAYER` (`1`, `true`, `yes`, trimmed and
  case-insensitive) -> platform default (Wayland when available, X11
  fallback);
- otherwise non-empty `DISPLAY` -> X11, preserving WebView on XWayland;
- otherwise platform default.

Six unit tests cover WebView X11, explicit Wayland opt-in, empty opt-in
ignored, truthy native values with feature-conditional expectations, falsey
native values, and missing display. Settings help, diagnostics text, and
their tests now state the WebView X11 requirement and the native-player
Wayland default instead of claiming Wayland always lacks the integrated
player. The full test and clippy matrix is recorded in the Loop 20 final
measured-state summary.

Real-window proof ran on the rebuilt `native-player` debug binary, sha256
`1a6791dff772519a47a615dd50add8810e36abe1e126ddcbde27e3f0248d7ece`
(mtime `2026-12-21 16:14:53 +0100`, size `1,154,551,312` bytes), on Hyprland
Wayland 1920x1080 scale 1.5 with no `PLAYR_VISTORA_WAYLAND` set:
- Window: `xwayland: false`, class `vistora`, title VISTORA, tiled logical
  592x696 (physical 888x1044). Log had `native libmpv player selected` and
  `native libmpv player surface ready`, no WebView startup, and no
  error/panic/desync lines. Playback started by keyboard search (`/`, fixture
  path, Return); PipeWire sink-input had `node.name` and `application.name`
  VISTORA with `media.name "Viewport Test (2026).mp4 - mpv"`, and ALSA PCM
  was `RUNNING`.
- A/V probes (8 pairs each, grim path, video onset minus audio onset):
  tiled mean 39.508 ms, median 36.136 ms, range 28.009-70.057 ms, spread
  42.048 ms; large logical 1680x920 (physical 2520x1380) mean 48.448 ms,
  median 41.255 ms, range 29.062-86.668 ms, spread 57.606 ms. Large minus
  tiled was +8.940 ms mean and +5.119 ms median, smaller than probe spread
  and consistent with the earlier Wayland investigation. A tiled
  confirmation captured two pairs at 36.867 and 37.593 ms before the 120 s
  fixture ended.
- Thread CPU over 5 s: tiled process 1.744 cores, main 0.478, render 0.881,
  RSS 462,696 kB; large process 1.706 cores, main 0.485, render 0.867, RSS
  462,716 kB. CPU stayed flat across sizes; the software copies and
  full-tree refresh remain open for Loop 21.
- Fullscreen: `f` set Hyprland fullscreen 2 at logical 1280x720 (physical
  1920x1080) with full-viewport video; Escape restored fullscreen 0 and tiled
  592x696.
- Cleanup: close dispatch exited in 0.121 s, leaving 0 sink-inputs, PCM
  closed, 0 vistora/mpv/vlc processes, 0 temp matches, and only the expected
  state files. Host sink stayed mute `no`, 5% / -78.06 dB both channels.
- WebView proof on a fresh state without native or Wayland flags opened an
  XWayland window (`xwayland: true`, X11 WID `0x600001`), logged X11/RandR
  startup without native-player lines, and closed cleanly in 0.122 s with 0
  sink-inputs.

Caveats: grim timestamp and subprocess bias is about 25-28 ms and monitor
latency is included; occasional 32-40 ms sampling gaps caused the high
outlier pairs; the large floating window was clipped by the output; host load
rose from 0.62 to 1.49 after the main probes. X11-only desktops still use the
X11 FIFO path, so they keep the old large-window behavior until Loop 21
work on the software path and GPU presentation.

Evidence is under `/tmp/opencode/vistora-native-loop20/` (`EVIDENCE.md`,
`final/summary.json`, `final/logs/`, `final/raw/`, `final/shots/`, `tools/`).
Zero-copy GPU texture interop, libmpv packaging and licenses, and
macOS/Windows native builds remain open.

## Loop 21 follow-up (2026-12-21)

Loop 21 landed two slices in `player_backend/native/`.

S106 changed the software frame handoff. `FrameMailbox` now keeps a latest
snapshot and a spare buffer pool behind a short mutex: the render thread
takes a reusable buffer, fuses the `bgr0` copy and alpha=255 fill into one
`u32` pass with `fill_bgr0_frame`, publishes by swapping under the lock, and
reclaims replaced buffers. The foreground takes the latest snapshot under a
short lock, uploads outside it, and recycles the buffer on success or
failure. The redundant `cx.notify()` after upload is gone. New mailbox tests
cover latest-frame selection, buffer reuse, stale sequence recycling, and
wrong-size rejection.

S107 added an optional direct `gpui-fast-wgpu = "=0.1.22"` dependency
(enabled by `native-player`; only the member dependency list changed in
`Cargo.lock`) and a new `gpu_texture.rs`. `NativeTexture` now has one upload
and paint contract with two variants:
- `Gpu`: `gpui_wgpu::wgpu_context()` supplies the live shared context.
  `WgpuContext::create_dynamic_texture` makes a 1920x1080
  `WgpuDynamicTexture`; a reusable staging texture in the context color
  format receives raw BGRA bytes through `queue.write_texture`; a full-screen
  triangle pipeline blits it into the target and forces alpha 1.0.
  `fs_bgra` passes RGB through and `fs_rgba` swaps BGR for the Rgba8Unorm
  fallback format. `WgpuDynamicTexture::render` calls
  `refresh_dynamic_texture`, so a directly painted video sprite presents
  without rebuilding the GPUI tree. `paint` calls the texture's paint method.
- `Cpu`: the previous `window.create_dynamic_texture` /
  `update_dynamic_texture` path remains as the creation fallback when the
  wgpu context is unavailable, the device is lost, the format is unsupported,
  or GPU setup fails. The log line becomes
  `native video texture path: cpu-fallback (...)` in that case; the normal
  path logs `native video texture path: gpu-written`.

The real-window proof ran on the rebuilt debug binary, sha256
`41b9c9a6d80a7b7f4a35a1747f502e5789fe3dd2ceebb12f05d306d607f1c0c1`
(mtime `2026-12-21 17:29:34 +0100`, size `1,157,500,824` bytes):
- Wayland native window (`xwayland: false`) logged `native libmpv player
  selected`, `native video texture path: gpu-written`, and `native libmpv
  player surface ready`, with no WebView, wgpu validation, error, or panic
  lines. Playback created the VISTORA PipeWire sink-input and ALSA PCM was
  `RUNNING`.
- Orientation: a 10 s red-top/green-bottom fixture painted in the real window
  sampled top `(1434,340)` RGB `(255,24,0)`, bottom `(1430,590)` RGB
  `(0,216,0)`, split y=466, with zero blue pixels in the video area. The GPU
  blit did not flip vertically or swap red and blue.
- Thread CPU over 5 s:

  | State | Process cores | Main core | Render core | Loop 20 baseline (process/main/render) |
  | --- | ---: | ---: | ---: | --- |
  | Wayland tiled 888x1044 | 1.497 | 0.180 | 0.885 | 1.744 / 0.478 / 0.881 |
  | Wayland large 2520x1380 | 1.485 | 0.172 | 0.897 | 1.706 / 0.485 / 0.867 |
  | X11 tiled 888x1044 | 1.560 | 0.162 | 0.925 | - |
  | X11 large 2520x1380 | 1.728 | 0.212 | 0.979 | - |

  Main-thread cost dropped below the 0.25 core S107 target at large size
  (0.172 core) and process cost fell about 0.22 core. The render thread
  remains the limiter near 0.9 core because libmpv's SW 1080p render still
  runs in full.
- Wayland A/V probes (grim path, video onset minus audio onset): tiled mean
  36.560 ms, median 27.413 ms (8 pairs, 26.076-74.284); a late tiled probe
  measured mean 75.644 ms, median 83.891 (35.232-94.171). Large probes
  measured mean 54.474 (8 pairs, 17.002-83.590) and mean 65.061 (8 pairs,
  23.428-108.592), combined 16 pairs mean 59.768, median 61.718. Host load
  rose from 0.44 to about 2.7 during the run and grim has roughly 24-27 ms
  sampling quantization, so the A/V numbers are noisier than Loop 20 and do
  not show a latency win at large size.
- X11-only proof (`WAYLAND_DISPLAY` unset) opened an XWayland window and
  logged `gpu-written` with no wgpu errors. Tiled A/V mean 84.742 ms, median
  89.631 (36.639-120.960); large 2520x1380 mean 126.068 ms, median 126.720
  (91.378-142.623), so removing full-tree refresh did not fix the X11 FIFO
  large-window residual.
- Fullscreen `f` reached fullscreen 2 at logical 1280x720 and Escape restored
  tiled 592x696 with sink/PCM continuing. Clean close exited in 0.066 s
  (Wayland) and 0.068 s (X11), leaving 0 vistora/mpv/vlc processes, 0
  sink-inputs after drain, and no Loop 21 temp files.
- Host sink stayed mute `no`; volume was 5% / -78.06 dB before and after the
  Wayland proof, then changed to 20% / -41.94 dB during the X11 phase with no
  app code or run command writing sink volume. This is recorded as external
  interference, like the Loop 19 external sink change, not as an app action.

Residual work: S108 true zero-copy GPU decode and hardware decode (OpenGL/
EGL/dma-buf on Wayland or shared textures on X11), render-thread cost, X11
large-window latency, libmpv packaging and licenses, and macOS/Windows
native builds remain open under `docs/best-of-two-plan.md`.

Evidence is under `/tmp/opencode/vistora-native-loop21/` (`EVIDENCE.md`,
`final/summary.json`, `final/logs/`, `final/raw/`, `final/shots/`, `tools/`).

## Loop 22 follow-up (2026-12-21)

Loop 22 added packaging and license records without changing runtime source.
New `docs/PACKAGING.md` defines two Linux channels: the default WebView
archive builds with `cargo build --release -p playr-vistora --locked` and
links no libmpv; the optional native-player archive builds with
`--features native-player --locked`, selects native playback with
`PLAYR_VISTORA_NATIVE_PLAYER`, links system libmpv, and does not bundle
libmpv or FFmpeg libraries. Runtime package names are recorded (`libmpv2` on
Debian/Ubuntu, `mpv-libs` on Fedora; `libmpv-dev` to build). New root
`THIRD_PARTY_NOTICES.md` lists direct Rust dependencies with resolved
versions and SPDX identifiers from `cargo metadata`, vendored hls.js 1.5.13
(Apache-2.0), bundled Fraunces and Manrope fonts (SIL OFL 1.1), optional
libmpv/FFmpeg GPL or LGPL obligations, and the gap that full transitive crate
notice aggregation and complete third-party license text bundles are not
generated yet.

New `scripts/verify-vistora-archive.py` validates `.tar.gz` and `.zip`
archives for safe paths, required files, MIT license text, third-party notice
markers, forbidden bundled libmpv/FFmpeg library files, and optional `ldd`
linkage (`webview` must have no libmpv line; `native` must have one).
`scripts/test_packaging.py` adds 23 stdlib tests. Both workflows updated:
`vistora-package.yml` includes `THIRD_PARTY_NOTICES.md` in all three
platform archives, verifies each archive, and adds a separate
`native-linux-x86_64` job that installs `libmpv-dev`, builds the native
release, stages and verifies `vistora-native-<version>-linux-x86_64.tar.gz`,
and checks that `ldd` shows libmpv; `ci.yml` runs the packaging tests.

Local release verification under
`/tmp/opencode/vistora-native-loop22/package-test/`:
- WebView release build finished in 3m 56s; archive
  `vistora-1.9.0-linux-x86_64.tar.gz`, 12,823,396 bytes, SHA-256
  `6e438df890736966fa07b5a6aa84f4f953561860a0b08be8ce5107023f21e91c`,
  six members including `LICENSE` and `THIRD_PARTY_NOTICES.md`; `ldd` had
  145 resolved lines and 0 libmpv lines; verifier passed webview channel.
- Native release build finished in 3m 18s; archive
  `vistora-native-1.9.0-linux-x86_64.tar.gz`, 12,880,119 bytes, SHA-256
  `37699f10a436102ae4dfa703446f5ad46f51642285de6fad3cccb80b57caa5df`,
  same six members; `ldd` had 264 resolved lines and one
  `libmpv.so.2 => /usr/lib/libmpv.so.2`; verifier passed native channel.
- Workflow YAML parses for `ci.yml`, `vistora-package.yml`, `release.yml`,
  and `supply-chain.yml`; `scripts/test_packaging.py` passed 23 tests;
  `git diff --check` clean.

Caveats: no GitHub Actions run was executed here, so the new native job and
macOS/Windows verify steps are syntax-checked only. Full transitive crate
notice aggregation, complete third-party license text bundles (including
OFL font texts and Apache-2.0 text), and a clean-machine install/playback
smoke of the native archive remain open. No legal compliance review was
performed. Evidence is under `/tmp/opencode/vistora-native-loop22/`.

## Loop 23 follow-up (2026-12-21)

Loop 23 removed the remaining per-frame copy from the native SW renderer
handoff. `RenderBuffer` in `player_backend/native/ffi.rs` now holds a
`Vec<u8>`, an aligned offset, and a length instead of a raw allocation and
custom `Drop`; `new_zeroed` validates length and power-of-two alignment,
allocates `len + align - 1` zeroed bytes, and exposes safe slice and pointer
accessors while `SwRenderContext::render` keeps its 64-byte alignment check.

`FrameMailbox` now stores `RenderBuffer` snapshots directly. The render
thread acquires a buffer, libmpv renders straight into it, and `publish`
swaps it into `latest` under a short lock, moving the replaced buffer to
`spare`. The foreground takes `latest`, uploads, and recycles the buffer.
There is no render-thread copy, no `fill_bgr0_frame`, and no per-frame
allocation after the two-buffer warmup. The GPU texture shader already forces
alpha 1.0, so the GPU path consumes raw bgr0 bytes. The CPU fallback calls
`force_opaque_alpha` in place before uploading, and initial CPU frames reuse
the same helper. `acquire_buffer` now returns `Result`, and all callers and
tests were migrated in the same change.

Real-window Wayland proof on the rebuilt debug binary, sha256
`436afa907c147ea092034e977e695b73cdeda4545d3754d8ba8b76b11ef0401b`
(mtime `2026-12-21 18:41:17 +0100`, size `1,157,377,416` bytes):
- Window `xwayland: false`, tiled logical 592x696 (physical 888x1044), large
  exact logical 1680x920 (physical 2520x1380). Logs had
  `native video texture path: gpu-written`, no wgpu validation/error/panic/
  desync lines. Keyboard playback created VISTORA PipeWire sink-input and
  ALSA PCM `RUNNING`.
- Thread CPU over 5 s compared with Loop 21:

  | Geometry | State | Process cores | Main core | Render core | RSS kB |
  | --- | --- | ---: | ---: | ---: | ---: |
  | Tiled | Loop 21 | 1.497 | 0.180 | 0.885 | 448,740 |
  | Tiled | Loop 23 | 0.580 | 0.148 | 0.044 | 441,120 |
  | Large | Loop 21 | 1.485 | 0.172 | 0.897 | 449,124 |
  | Large | Loop 23 | 0.513 | 0.138 | 0.040 | 456,368 |

  Render thread fell 95 percent at both sizes and process cores fell 61
  percent tiled and 65 percent large; tick resolution is 0.02 core, so the
  drop is far above noise. Remaining process cost is about 0.30 core across
  worker threads plus main.
- A/V probes (8 pairs each, grim path, video onset minus audio onset): tiled
  mean -12.181 ms, median -12.464 ms (min -29.920, max 3.969, spread
  33.889); large mean -10.687 ms, median -9.599 ms (min -19.122, max -8.631,
  spread 10.491). Positive means video late; the removed copy shifts video
  about 10-12 ms early under grim timing, within one 30 fps frame. Loop 21
  baselines were tiled 36.560 mean and large combined 59.768 mean under a
  noisier run.
- Fullscreen `f` set fullscreen 2 at logical 1280x720 and Escape restored
  tiled 592x696 with sink/PCM continuing. Orientation red/green fixture
  sampled split y=465.5 (ratio 0.499), top red and bottom green, no blue
  pixels, no flip or channel swap. Clean close exited in 0.071 s, leaving
  0 vistora/mpv/vlc processes, 0 sink-inputs, PCM closed, and no new temp
  files. Host sink stayed unchanged at 20% / 13107 both channels, mute
  false (baseline carried from the external Loop 21 change).
- Caveats: one 8 s probe per geometry; the first playback reached EOF before
  large setup, so playback restarted at 0:00 with a leftover search recent
  entry from a failed attempt; host load was 1.4-2.4; grim/30 fps timing
  bounds A/V accuracy.

Residual work: true GPU decode and hardware decode (S108b: libmpv OpenGL/
EGL/dma-buf Wayland sub-surface or shared textures on X11), X11 large-window
latency, packaging license gaps, and macOS/Windows native builds remain open.
Evidence is under `/tmp/opencode/vistora-native-loop23/` (`EVIDENCE.md`,
`final/summary.json`, `final/logs/`, `final/raw/`, `final/shots/`).

## Loop 24 follow-up (2026-12-21)

Loop 24 moved the playback measurement tooling into the repository:
- `scripts/av_sync_probe.py`: grim 1x1 logical screen sampling plus parec
  monitor audio, Goertzel beep detection, bright-onset interpolation, audio
  timestamp model, pairing and stats; pure functions are importable.
- `scripts/thread_sample.py`: Linux `/proc` thread CPU and RSS sampler with
  synthetic-input parsing functions and process/main/render/top-thread JSON.
- `scripts/make_playback_fixture.py`: ffmpeg command builders and CLI for
  the 120 s Viewport Test fixture (frame-exact white flashes and audio
  beeps) and red/green Orientation Test fixture.
- `scripts/test_playback_tools.py`: 16 stdlib unit tests; `ci.yml` runs
  them in the static checks. Comment-sicko found no comment issues.

Real-window proof used the repository scripts on the rebuilt debug binary
(`sha256 436afa907c147ea092034e977e695b73cdeda4545d3754d8ba8b76b11ef0401b`,
unchanged from Loop 23) and a fresh release build (`target/release/vistora`,
31,174,096 bytes, sha256
`d013beb2ad27225e8ee7e8e66de762c4da8b09136bee1ebe5bc2dc681ab27294`,
cargo build 3m 16s):
- Both windows were native Wayland (`xwayland: false`, tiled logical 592x696
  at [658,12]), logged `native video texture path: gpu-written`, no
  cpu-fallback/wgpu/error/panic/desync lines, and created VISTORA PipeWire
  sink-inputs with ALSA PCM `RUNNING`.
- Thread CPU over 5 s (cores):

  | Profile/state | Process | Main | Render | RSS kB |
  | --- | ---: | ---: | ---: | ---: |
  | Loop 23 debug tiled | 0.580 | 0.148 | 0.044 | 441,120 |
  | Loop 24 debug tiled | 0.591 | 0.158 | 0.046 | 437,900 |
  | Loop 24 release tiled | 0.542 | 0.106 | 0.038 | 361,164 |
  | Loop 23 debug large | 0.513 | 0.138 | 0.040 | 456,368 |
  | Loop 24 debug large | 0.570 | 0.154 | 0.044 | 438,316 |
  | Loop 24 release large | 0.504 | 0.104 | 0.040 | 361,844 |

  Release vs debug: process -8.3% tiled and -11.6% large, main -32.9% and
  -32.5%, render -17.4% and -9.1%, RSS -17.5% and -17.4%. Debug deltas from
  Loop 23 are run-to-run variation because the debug binary is byte-identical;
  tick resolution is 0.02 core and each sample is 5 s.
- A/V sync probes (8 pairs each, video minus audio): debug tiled mean
  -23.259 ms, median -25.160 (spread 26.426); debug large mean -12.917,
  median -14.541 (spread 33.436); release tiled mean -14.274, median -12.450
  (spread 10.795); release large mean -17.649, median -20.689 (spread
  9.519). Values stay within one 30 fps frame of zero under grim timing;
  single probe per geometry/profile.
- Exact large geometry was logical [1680,920] at [114,-100] (physical
  2520x1380). `f` entered fullscreen 2 at logical 1280x720 and Escape
  restored tiled 592x696. Debug and release close exited in 0.061 s and
  0.056 s, leaving 0 processes, 0 sink-inputs, PCM closed, no new temp
  files, and fresh state dirs with the three app-owned files. Host sink was
  unchanged before and after: index 57, mute false, volume 20% / 13107
  / -41.94 dB (baseline carried from earlier external change).
- Caveats: single sample per geometry/profile; host load 0.67-1.39; host
  sink state during playback was covered by sink-input and PCM checks only;
  the release build ran between measurements, never during probes. No CI
  real-window playback job was added; CI runs the probe tool tests only.

Evidence is under `/tmp/opencode/vistora-native-loop24/` (`EVIDENCE.md`,
`final/summary.json`, `final/logs/`, `final/raw/debug_*`, `final/raw/release_*`,
`final/shots/`, `library/`).

## Loop 25 follow-up (2026-12-21)

Loop 25 closed the third-party license-text bundle gap recorded in Loop 22.
Canonical texts are now in the repository:
- `licenses/Apache-2.0.txt` (full Apache License 2.0 text, from the host SPDX
  copy, sha256 `074e6e32c86a4c0ef8b3ed25b721ca23aca83df277cd88106ef7177c354615ff`).
- `licenses/Fraunces-OFL.txt` (SIL OFL 1.1 with Fraunces copyright from Google
  Fonts, sha256 `6732d6cc72c5d09292ff754dc1f39d9ea14918f74e87a17afa3f00a5120c3d48`).
- `licenses/Manrope-OFL.txt` (SIL OFL 1.1 with Manrope copyright from Google
  Fonts, sha256 `d6a309fcfb963d329a93baf9df66fa5f3c23a4be2b5f67edf24d6cafecde12ac`).
- The existing `crates/playr-vistora/assets/vendor/hls/LICENSE` is copied into
  archives as `licenses/hls.js-LICENSE.txt` instead of duplicating its text in
  the repository.

`scripts/verify-vistora-archive.py` now requires all four license members for
every channel and platform and checks marker content (Apache License Version
2.0, SIL OFL with Fraunces/Manrope, Dailymotion/Apache for hls.js). The four
platform/channel packaging steps in `vistora-package.yml` stage `licenses/`
into Linux WebView, macOS, Windows, and native Linux archives.
`scripts/test_packaging.py` grew to 26 tests covering missing and wrong
license members plus repository canonical paths. `THIRD_PARTY_NOTICES.md`,
`docs/PACKAGING.md`, and `packaging/README.md` point to the shipped texts and
keep the remaining gap that full transitive crate notice aggregation and
transitive crate license-text bundling are not generated yet. Native libmpv
and FFmpeg terms still need a release-specific review.

Local re-stage verification under
`/tmp/opencode/vistora-native-loop25/` reused the Loop 22 release binaries
with the current notices and licenses:
- WebView archive 12,829,061 bytes, SHA-256
  `77fa5dcfa491ee1ed1c2505541784c5dac2449bf2ee628c6077422ab42fdd887`,
  10 members including the four license files, 145 ldd resolved lines and 0
  libmpv lines; verifier passed webview channel.
- Native archive 12,885,761 bytes, SHA-256
  `329cd460571919b5623414027db503ee557acaa879d192c47d0c3d3b995a5416`,
  10 members including the four license files, 264 ldd resolved lines and one
  `libmpv.so.2` line; verifier passed native channel.

Caveats: archives were re-staged locally from existing release binaries, not
rebuilt; no remote GitHub Actions run was executed. Remaining gaps are full
transitive crate notices and license texts, release-specific libmpv/FFmpeg
license review, true GPU/hardware decode (S108b), X11 large-window latency,
and macOS/Windows native builds. Evidence is under
`/tmp/opencode/vistora-native-loop25/` (`summary.txt`, re-staged archives).

## Loop 27 follow-up (2026-12-21)

Loop 27 added `scripts/generate_third_party_notices.py`, which renders a
deterministic transitive crate table from `cargo metadata --locked
--format-version 1` into `THIRD_PARTY_NOTICES.md` between explicit markers.
It excludes workspace members, sorts by crate name/version/license, keeps
duplicate versions distinct, escapes table pipes, and fails when any
non-workspace package has no license metadata. The CLI supports `--check`,
`--output`, and `--metadata`; no timestamp or environment paths enter the
output.

The generated table has 1,033 rows (file 1,103 lines). Existing third-party
notice markers remain for `scripts/verify-vistora-archive.py`.
`scripts/test_packaging.py` now has 31 tests, including pure generator cases
and a real `--check` invocation; CI runs the drift check. Re-staged Loop 25
archives under `/tmp/opencode/vistora-native-loop27/` verified on both
channels with existing ldd outputs. Remaining gaps: full license text files
for every transitive SPDX family and release-specific libmpv/FFmpeg review.
S108b hardware/true GPU decode and macOS/Windows native builds remain open.

## Loop 28 follow-up (2026-12-21)

Loop 28 measured the native-player release binary on realistic high-bitrate
fixtures to decide whether S108b hardware decode and true GPU presentation
earn their complexity. Current release binary:
`target/release/vistora`, 31,174,480 bytes, sha256
`f4550ab14b3b11650b40bebe94953f66c366de495ed403c7c9e1db4bbd8ae8c6`.

Fixtures generated with ffmpeg under `/tmp/opencode/vistora-native-loop28/library/`:
- `Stress 1080p60 (2026).mp4`: 1920x1080 60 fps H.264 yuv420p, 20.353 Mbps,
  50,883,385 bytes, AAC 48 kHz stereo, white flashes and 1200 Hz beeps.
- `Stress 4K30 (2026).mp4`: 3840x2160 30 fps H.264 yuv420p, 40.737 Mbps,
  76,382,339 bytes, same markers.

Release Wayland proof (native window `xwayland:false`, `gpu-written` path,
VISTORA sink-input and PCM RUNNING, clean close, host sink unchanged at 20%
/ mute false):
- Thread CPU (5 s, 0.02 core tick): Loop 24 low-bitrate release baseline was
  0.542/0.504 cores process, 0.106/0.104 main, 0.038/0.040 render at
  tiled/large.

  | Fixture / geometry | Process | Main | Render | RSS kB |
  | --- | ---: | ---: | ---: | ---: |
  | 1080p60 tiled | 0.985 | 0.226 | 0.070 | 360,968 |
  | 1080p60 large | 1.245 | 0.218 | 0.102 | 375,424 |
  | 4K30 tiled | 1.163 | 0.104 | 0.080 | 640,396 |
  | 4K30 large | 1.181 | 0.106 | 0.078 | 696,940 |

  Limiter is libmpv SW worker decode/scale (about 0.50-0.73 core across 8
  workers); 4K adds about 0.69 core and 640-697 MB RSS.
- A/V probes (8 pairs each): 1080p60 tiled mean +5.342 ms, median +5.387
  (spread 37.797); large mean +36.596, median +43.688 (spread 33.605), with
  one large outlier not reproduced by diagnostics (+2.987 ms large direct,
  +1.578 ms pause/seek tiled, +5.449 ms pause/seek/resize large). 4K30 tiled
  mean -5.002 ms (spread 0.891), large mean +3.288 ms (spread 1.171).
- Timers advanced, no wgpu/desync/panic/error log lines, 0 leftovers, 0 new
  temp files, expected state tree.

Decision: proceed with S108b hardware decode and true GPU zero-copy
presentation (Wayland libmpv OpenGL + EGL dma-buf sub-surface, `hwdec=auto-safe`
with `no` fallback, SW fallback, `PLAYR_VISTORA_PRESENTATION=auto|software|gpu`).
Targets: 4K30 process <=0.60 core and RSS <=450,000 kB; 1080p60 process
<=0.80 core; A/V mean/median within one source frame; hardware/GPU counters
and forced-software proof. Evidence is under
`/tmp/opencode/vistora-native-loop28/` (`EVIDENCE.md`, `final/summary.json`,
`final/logs/`, `final/raw/`, `library/`).

## Loop 29 follow-up (2026-12-21)

Loop 29 implemented S108b hardware decode and true GPU zero-copy presentation
on Wayland with opt-in presentation control and SW fallback.

- `PLAYR_VISTORA_PRESENTATION=auto|software|gpu` is parsed at boot in
  `app_boot.rs` (trimmed, case-insensitive, default auto). `auto` attempts
  Wayland GPU presentation only on a Wayland window; `gpu` requests it and
  warns/falls back on X11 or setup failure; `software` forces the existing
  libmpv SW render + `WgpuDynamicTexture` path. Window background is
  transparent only when Linux `native-player` is built, native playback is
  requested, mode is not software, and `WAYLAND_DISPLAY` is set.
- New `player_backend/native/wayland_video.rs` wraps GPUI's raw `wl_display`
  in a foreign connection, binds `wl_compositor`, `wl_subcompositor`, and
  `wp_viewporter`, creates a child `wl_surface` + viewport with empty input
  region, and places a desynchronized `wl_subsurface` below GPUI's surface.
  `covering()` rounds fractional logical bounds outward. The main thread
  positions, sizes, commits viewport/opaque region, and maps/unmaps the role.
- New `player_backend/native/egl_video.rs` runtime-loads `libEGL.so.1` and
  `libwayland-egl.so.1`, creates EGL display/OpenGL context on the render
  thread, wraps the child surface in a `wl_egl_window`, uses swap interval 0,
  and serializes EGL swaps with main-thread commits.
- `ffi.rs` adds `GlRenderContext` (`MPV_RENDER_API_TYPE_OPENGL`,
  `OPENGL_INIT_PARAMS`, `WL_DISPLAY`, `OPENGL_FBO`, `FLIP_Y=1`,
  `BLOCK_FOR_TARGET_TIME=0`). GPU path uses `hwdec=auto-safe` plus
  `opengl-pbo=yes`; software uses `hwdec=no`. Render thread drops libmpv GL
  context before EGL teardown, and session shutdown joins the thread before
  `Mpv` drop. Logs include `native video presentation: wayland-gpu
  (hwdec=auto-safe)` or `software`, plus `native video hardware decode:
  <hwdec-current>`.
- UI integration: `NativeBackend::uses_native_underlay` drives
  `VideoBackdrop::Paint | NativeUnderlay` on Player and mini-player; ancestor
  backgrounds stop painting only while the underlay is visible; the video
  element paints theme background outside fitted bounds and leaves the fitted
  rect transparent. A shared atomic hides the hole until the first presented
  frame. Proof found the component `Root` wrapper painted
  `tokens.background` over the hole; `theme::set_root_underlay(window, cx,
  active)` now updates `gpui_base::Root` style background to transparent only
  while the underlay is visible and restores plugin default otherwise, with a
  tracked transition and one-frame refresh. New optional direct deps:
  `wayland-client = "=0.31.15"`, `wayland-backend = "=0.3.17"`,
  `wayland-protocols = "=0.32.12"`, `raw-window-handle = "=0.6.2"`,
  `libloading = "=0.8.9"`, all already resolved in Cargo.lock.

Real-window proof on the rebuilt release binary, sha256
`3a6e70adf402fa029a78b444e07c281e838d0ff3a4bccc9fc974de66cc87837a`
(31,246,584 bytes) and debug binary sha256
`c89cf1fc7eca226715b327d4405fb61cc63486dd036b2f4f153379c89755f6b9`:
- GPU logs: `native video EGL ready egl=1.5 api="OpenGL 3.2 core"`,
  `native video presentation: wayland-gpu (hwdec=auto-safe)`, and
  `native video hardware decode: vaapi`; no ERROR/wgpu/panic/desync lines;
  window `xwayland: false`.
- Visual/layout: Orientation Test red top/green bottom split 0.501 at
  physical 888x500 (ratio 1.776), no flip/channel swap; bands/header
  `(8,7,6)`. Tiled 592x696, large 2520x1380 centered 2062x1160 physical video,
  fullscreen 1280x720 full-viewport video with bottom bar overlay, Escape
  restores tiled. Filtered Ctrl+K palette and `/` search panel render above
  video. Mini-player video measured 480x270 exactly with controls beside it.
- Stress performance (release GPU, hardware decode `vaapi`, 5 s samples):

  | Fixture / geometry | Process cores | Main | Render sum | RSS kB | Loop 28 | Target |
  | --- | ---: | ---: | ---: | ---: | ---: | --- |
  | 1080p60 tiled | 0.060 | 0.006 | 0.030 | 316,116 | 0.985 | <=0.80 |
  | 1080p60 large | 0.064 | 0.008 | 0.028 | 321,920 | 1.245 | <=0.80 |
  | 4K30 tiled | 0.046 | 0.004 | 0.016 | 357,696 | 1.163 | <=0.60, <=450 MB |
  | 4K30 large | 0.048 | 0.006 | 0.022 | 385,632 | 1.181 | <=0.60, <=450 MB |

- A/V probes (8 pairs, video minus audio): 1080p60 tiled mean -7.100 ms,
  median -7.212; large mean -8.759, median -12.699. 4K30 tiled mean
  +3.019, median +2.705; large mean +5.382, median -6.505 (pair spread
  35.397 ms slightly exceeds one 33.3 ms frame between extremes). Viewport
  tiled mean -23.995, large mean -16.579. All means/medians within one
  source frame.
- Forced software (release, `PLAYR_VISTORA_PRESENTATION=software`): logs
  `native video presentation: software`, `gpu-written`, `hwdec=no`, no
  EGL/wayland-gpu lines; orientation split 0.500 and clean close pass.
- X11/XWayland (release, `WAYLAND_DISPLAY` unset): auto logs software path
  with no warning; forced `gpu` logs warning and falls back to software;
  both play Viewport/Orientation, sink/PCM RUNNING, clean close.
- Cleanup: all 9 sessions exited 0 in 0.07-0.20 s, 0 processes, 0
  sink-inputs, PCM closed, 0 new temp files, expected state files, host sink
  unchanged (20% / mute false).

Caveats: full unfiltered Ctrl+K palette fills the narrow tiled window and
squeezes video to zero height; filtered palette/search/fullscreen chrome work
above video. Missing-EGL creation fallback is implemented/logged but not
simulated live. Single 5 s sample/8 s probe per geometry; one transient
white-on-white buffering overlay right after large resize; host load 0.8-1.3.
Runtime EGL swap failure logs once without hot-swapping to SW; fallback covers
creation/setup failure and mpv handles decoder fallback. Evidence is under
`/tmp/opencode/vistora-native-loop29/` (`EVIDENCE.md`, `final/`,
`final2/summary.json`, `final2/logs/`, `final2/raw/`, `final2/shots/`).

## Loop 30 follow-up (2026-12-22)

Loop 30 closed the palette squeeze and added deterministic fallback coverage
for the native player.

- Palette layout: `theme::layout_row_panel_max_height_rems` caps layout-row
  panels to one third of viewport height. `components/command_palette.rs`
  keeps the input fixed and puts command rows in a tracked vertical scroll
  list; `PaletteShellState::palette_scroll` scrolls the selection into view on
  open, filter, and arrow navigation. The palette remains a layout row above
  video. The new `narrow_tiled_palette_keeps_player_video_height` test failed
  before the fix with palette `557.5px` and video `0px` at 592x696, and passes
  with usable video height afterward. Live release proof (release binary
  sha256 `d0c667bead9ed2dfa0e440b7f248f469ae61a80af996f096af71821cb2ecfb88`,
  31,247,352 bytes) at the 592x696 tiled Wayland window showed the full
  unfiltered palette capped to a surface area of 210,674 px while the
  Orientation Test video stayed visible at physical x 1125..1736, y 468..811
  (red 172 rows, green 171 rows); closing the palette restored the 888x500
  video rect. Evidence: `/tmp/opencode/vistora-native-loop30/final/`.
- EGL fallback and swap decision: `Libraries::load_using` tests missing
  `libEGL.so.1` and `libwayland-egl.so.1` errors; `SwapFailure` pins the
  one-time warning latch; `EglPresenter::present` returns swap success and the
  first-frame gate opens only after a successful swap, so a failed first swap
  does not expose a transparent underlay hole. No hot-swap to software is
  attempted because the libmpv render API and GPUI surface content are fixed
  at session creation; the renderer logs once and stays on the GPU path.
  Live preload proof on the release binary covered normal GPU, missing
  libEGL, missing libwayland-egl, EGL initialization failure, and runtime
  swap failure. Fallback scenarios logged `native video presentation:
  software` with red/green video pixels; swap failure logged `native video
  EGL swap failed` once over 2.5 s and left the video rect at theme background
  with zero red/green pixels; all five sessions exited 0 with zero residual
  VISTORA sink inputs. Evidence:
  `/tmp/opencode/vistora-native-loop30/results.json` and `logs/`.
- Stress evidence: single 5 s samples on the rebuilt release binary (host load
  0.95-1.18): 1080p60 tiled 0.054 cores, RSS 309,876 kB, large 0.088 cores,
  RSS 315,660 kB; 4K30 tiled 0.040 cores, RSS 357,992 kB, large 0.042 cores,
  RSS 386,012 kB. All targets pass (4K30 <= 0.60 core and <= 450,000 kB,
  1080p60 <= 0.80 core). A/V probe means/medians stayed inside one source
  frame. Clean close left zero VISTORA sink inputs and new temp entries, and
  the host sink stayed unchanged. Loop 28/29 evidence tables remain unchanged.
  Evidence: `/tmp/opencode/vistora-native-loop30/final/`.
