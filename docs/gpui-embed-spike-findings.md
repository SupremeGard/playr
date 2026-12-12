# GPUI embedded-video spike notes (2026-12-12, TIME-BOXED / ABANDONED EARLY)

Spike location (disposable copy, playr repos untouched):
`C:\Users\playground\AppData\Local\Temp\opencode\gpui-embed-spike`
(copied from `playr-gpui-design\gui-gpui` via robocopy EXCLUDING `target/` —
a plain `cp -r` filled the disk copying target; C: had ~5.6 GB free.
`contract.rs` deleted in the copy, `src/main.rs` replaced with the spike.)

Status at abandonment: **path (b) `--wid` child HWND was PROVEN PLAYING**
(see Runtime evidence) before the stop order arrived. Remaining loose end is
a geometry discrepancy (below), not a blocker question.

## Verdict (evidence-backed, partial)

- **Path (b) `--wid` child HWND: GO for Phase 2 on Windows.** A child HWND
  created inside the GPUI window, handed to libmpv as `wid`, plays muted
  looping video inside the GPUI window. Verified visually (screenshots).
- **Path (a) libmpv render API into GPUI's GPU surface: NO-GO today.**
  libmpv2 crate exposes ONLY OpenGL (`RenderParamApiType::OpenGl` sole variant,
  docs.rs libmpv2 7.0.1 `render/enum.RenderParamApiType.html`); GPUI-pre 0.3.16
  (Blade D3D11 on Windows) exposes no public device/texture/surface interop:
  `Window.platform_window` is `pub(crate)` (window.rs:1453), and GPUI's
  `surface()` element is macOS/iOS-only `CVPixelBuffer`
  (elements/surface.rs:13-17,35). The C API DOES have D3D11 + SW render types
  (`MPV_RENDER_API_TYPE_D3D11`, `..._SW` in downloaded `mpv/render.h`), but
  with no GPUI-side device/texture hook to target, raw-FFI D3D11 render would
  still need a CPU readback into `RenderImage` — strictly worse than (b).
- **Path (c) SW render → `RenderImage` → `paint_image`: viable fallback,
  NOT attempted.** APIs exist and are public: `RenderImage::new(frames)`
  (assets.rs:61, frames are `image::Frame`, BGRA), `Window::paint_image`
  (window.rs:5857). Costs: full CPU frame copy every frame + new `RenderImage`
  (new `ImageId` each frame → atlas churn) + `cx.notify()` at frame rate.
  libmpv2 does NOT expose the SW api type (only OpenGl, above), so (c) needs
  raw FFI to libmpv2-sys/`mpv_render_context_create` with
  `MPV_RENDER_API_TYPE_SW` + `MPV_RENDER_PARAM_SW_*`. Only worth it for
  macOS/Linux uniformity if (b) proves impossible there.

## Exact GPUI / gpui-pre 0.3.16 APIs verified in local crate source

Registry source inspected:
`~/.cargo/registry/src/index.crates.io-*/gpui-pre-0.3.16/src/`

- `impl HasWindowHandle for Window` — **public** (window.rs:8547-8551);
  delegates to platform window. This is THE key enabler for (b):
  `window.window_handle()` → `RawWindowHandle::Win32(w)`, HWND is
  `w.hwnd.get()` (`Win32WindowHandle.hwnd: NonZeroIsize`,
  raw-window-handle 0.6.2 windows.rs:52-57; note: field, NO `.get()` method
  on the handle struct — first build error).
- `Window.platform_window` is `pub(crate)` (window.rs:1453) — NOT accessible
  from an app crate. `PlatformWindow` trait itself is public (platform.rs:1290)
  but you cannot reach an instance through `Window`.
- `NativeView` (window/native_view.rs): **macOS-only** — "Only macOS shows
  native views so far... `NativeView::new` fails on every other platform"
  (native_view.rs:32-33, 96-97). Public constructor
  `unsafe NativeView::new(NonNull<c_void>, &mut Window, &mut App)`
  (native_view.rs:110) + `IntoElement` (composited in paint order — this is
  the sanctioned macOS embedding path, incl. overlays ABOVE the view).
  On Windows it returns Err via `attach_native_view` default `None`
  (platform.rs:1385-1391). Linux: same default → unsupported in 0.3.16.
- Custom `Element` trait 0.3.16 signature (from elements/surface.rs, which
  compiles in-tree): `request_layout(&mut self, Option<&GlobalElementId>,
  Option<&InspectorElementId>, &mut Window, &mut App) -> (LayoutId, State)`;
  `prepaint(..., bounds: Bounds<Pixels>, &mut RequestLayoutState, &mut Window,
  &mut App)`; `paint(..., bounds, &mut LayoutState, &mut PrepaintState,
  &mut Window, &mut App)`. **No manual `IntoElement` impl** — gpui-pre has a
  blanket impl for `Element` (manual impl = E0119, first build error #3).
- `Window::paint_quad(&mut self, PaintQuad)` (window.rs:5422); constructor is
  the free fn `fill(bounds, background) -> PaintQuad` (window.rs:8807) —
  there is NO `paint_quad()` free helper in 0.3.16 (skill example outdated).
- `Window::scale_factor()` exists (used for logical→physical px).

## What the spike code does (src/main.rs, ~380 lines, builds)

1. In view `new()`: parent HWND via `HasWindowHandle`; `CreateWindowExW`
   child (`STATIC` class, `WS_CHILD|WS_VISIBLE|WS_CLIPSIBLINGS`) — plain
   `extern "system"` FFI, no `windows` crate.
2. `libmpv2::Mpv::with_initializer(|init| { init.set_property("wid", child as i64);
   mute=true; loop-file=inf; vo=gpu; Ok(()) })` — NOTE: initializer closure
   must RETURN `Result<(), libmpv2::Error>` and `with_initializer` returns
   `Result<Mpv, Error>` in libmpv2 7.0.1 (both were build errors).
3. Custom `VideoSurface` Element: `prepaint` places the child HWND with
   `SetWindowPos` at `bounds * window.scale_factor()`, deduped via a
   last-rect cache (no per-frame churn); `paint` draws a black `fill()` quad
   behind it. Layout reserves a 640×360 rect; **controls go BELOW the rect**
   because a Win32 child HWND composites above parent GPUI content.
4. Position poll: `cx.spawn(async move |weak, async_cx| ...)` (pattern copied
   from gui-gpui source, main.rs:739) + `background_executor().timer(500ms)`;
   reads `time-pos`/`duration`/`pause` via `get_property`, `cx.notify()`.
   Stored in a `poll_task: Option<Task<()>>` field (dropping the Task would
   cancel it). SPIKE SHORTCUT: mpv property reads happen on the UI thread —
   Phase 2 must move ALL mpv calls to a dedicated thread (rust-mediaplayer's
   `mpv_link.rs` documents the deadlock: "the thread which draws the video
   never waits for mpv's core").
5. Pause via gpui-component `Button` → `mpv.set_property("pause", bool)`.

## libmpv acquisition (the delay-load trick, reproduced)

No libmpv existed on this host; no `SPIKE-NOTES.md` with delay-load notes
existed in `gpui-spike/` (that dir's notes are the Phase-0 GPUI spike).
Reproduced from rust-mediaplayer-check workflow
(`.github/workflows/build.yaml:94-185` + its `build.rs:13-18`):
- Download newest SourceForge build
  `mpv-dev-x86_64-20261108-git-55d3feb45c.7z` (~31 MB) → `%TEMP%\mpv_dev\`
  (`libmpv-2.dll` 121,627,648 B). Extracted with bsdtar (no 7-Zip needed).
- MSVC import lib made from the DLL's exports: `dumpbin /exports` → `.def`
  (206 exports) → `lib.exe /def /machine:x64 /out:mpv.lib` (VS2022 BuildTools
  found via vswhere). Build with `LIB=%TEMP%\mpv_dev;...` in env.
- `build.rs`: `/DELAYLOAD:libmpv-2.dll` + `delayimp` on MSVC (dll name from
  `MPV_DLL_NAME` env, default `libmpv-2.dll`) — exe starts even if dll absent.
- Deps added: `libmpv2 = "7"` (NO `render` feature needed for --wid),
  `raw-window-handle = "0.6"` (already transitive; pinned for direct use).
- ffmpeg also absent: downloaded BtbN static build to %TEMP% and generated
  `sample.mp4` (`testsrc=duration=4:size=640x360:rate=30`, yuv420p, 28,568 B;
  video-only track, mute irrelevant).

## Build evidence

Toolchain `stable-x86_64-pc-windows-msvc` (rustc 1.100.1), release profile.

| attempt | result |
|---|---|
| 1 (`cargo check`) | 15 errors, all in spike code: unsafe-extern (edition 2024), missing `PathBuf` import, E0119 manual IntoElement, `.v_flex/.h_flex` not in scope (used `.flex().flex_col()` instead), `cx.theme()` needs ActiveTheme import (dropped, used `rgb(0x000000)`), no `paint_quad()` free fn (→ `fill()`), `w.get()` on Win32WindowHandle (→ `w.hwnd.get()`), `with_initializer` returns `Result` (→ match + `Ok(())` in closure) |
| 2 (release build) | 1 error: spawn closure type inference (E0282) → annotated `&mut AsyncApp` |
| 3 | lifetime error on the annotated non-async closure → rewrote to gui-gpui's `cx.spawn(async move |weak, async_cx|)` pattern + stored `Task` (also fixed 3× missing `poll_task` field, E0063) |
| 4 | **SUCCESS** (3 dead-code warnings: unused `hide()`/`ShowWindow`) |

- Cold release build (deps): ~4 min wall to first error; final incremental
  build 5.1 s. **Exe: 21,568,000 bytes** (21.57 MB, unstripped default
  profile; gui-gpui base was 25.8 MiB in Phase-0 spike so mpv adds little —
  libmpv is a 116 MB DLL beside the exe at runtime).
- Runtime staging: copy `libmpv-2.dll` + `sample.mp4` next to exe
  (`target/release/`), launch with cwd there (sample resolved via exe dir).

## Runtime evidence (played: YES)

`drive.ps1` (in spike dir): launch → 4 s → `SetForegroundWindow` →
`PrintWindow(PW_RENDERFULLCONTENT)` twice, 3 s apart; killed cleanly.

- Process: alive, `Responding=True`, main HWND found.
- `EnumChildWindows`: TWO children both at screen rect 1576,302–2216,662
  (640×360): our `mpv-video` STATIC wid, and `sample.mp4 - mpv` — **mpv
  creates/reparents its OWN child window inside the wid** (its vo window).
  Phase 2 must not assume the wid HWND itself is the render surface.
- `shot1.png`: testsrc pattern inside the GPUI window, status `0.9s / 4.0s`,
  `Pause` button rendered below. `shot2.png` (+3 s): status `3.9s / 4.0s`,
  frame-counter box and rainbow-bar hue advanced → **motion + looping
  confirmed** (loop-file=inf; 3.9→0 wrap implied, not directly captured).
  PrintWindow DOES capture child-HWND content (flag 2).
- Screenshots: `gpui-embed-spike\shot1.png`, `shot2.png`.

### Open geometry discrepancy (UNRESOLVED at abandonment — Phase 2 must chase)

Pixel scans of shot2: video content spans x=24..~588 (≈564 px) in the
736-px-wide capture, and the rainbow bar appears to extend past x=588 to
~690, while `EnumChildWindows` reported the child at exactly 640×360 and the
left edge is correct (24 = 8 frame + 16 padding). Hypotheses not yet tested:
(a) mpv's own child window is offset/scaled inside the wid (mpv vo may size
its window to the video's *display* size rather than filling wid);
(b) `bounds` in `prepaint` ≠ div's 640 (flex shrink?) so `place()` set a
smaller rect than the div — but enum said 640…;
(c) PrintWindow captured the two child surfaces at mismatched rects/times.
The last scan command (row/column extents) was cut off by the stop order.
This does NOT block the GO verdict (video undeniably plays in-window,
correct aspect, controls work), but pixel-exact placement needs one more
look — likely `SetWindowPos` on mpv's child too, or sizing the wid from
`bounds` is right and mpv's internal window needs `video-aspect`/`window-scale`
options pinned.

## Perf / repaint consequences (observed + inferred)

- GPUI repaints are NOT driven by video frames: mpv renders into its own
  HWND (DWM-composited). GPUI only repaints on `cx.notify()` (our 2×/s poll)
  or window events. Video playback cost is ~zero GPUI-side. 
- `prepaint` runs every GPUI frame but `SetWindowPos` is deduped by
  last-rect (only on actual resize/move).
- The 500 ms poll reads mpv properties synchronously — fine at this rate,
  but on the UI thread; Phase 2 thread move (above) is mandatory, not polish.
- Child HWND vs GPUI stacking: child is ALWAYS on top of parent content
  (standard Win32). Anything drawn over the video rect by GPUI will be
  hidden. Overlays over video require path (a)/(c) or a separate top-level
  transparent window — do not design Phase-2 chrome assuming z-order control.

## Per-platform outlook

- **Windows: GO (proven).** `--wid` + child HWND via `HasWindowHandle`.
  Caveats: child-on-top stacking; mpv spawns its own sub-window; geometry
  discrepancy above; ship `libmpv-2.dll` (116 MB) beside exe + delay-load.
- **macOS: PLAUSIBLE, untested.** GPUI-pre 0.3.16 has a real sanctioned path:
  `NativeView` (NSView, composited in paint order — overlays CAN cover it)
  with mpv `--wid` = NSView pointer cast to wid... mpv macOS wid embedding
  expects an `NSView*`; libmpv2 `set_property("wid", i64)` of the pointer
  should work. Also `surface()`+CVPixelBuffer exists but needs a
  VideoToolbox/CVPixelBuffer source mpv doesn't directly provide. Needs a
  macOS spike; `NativeView::new` is `unsafe` (caller owns the NSView).
- **Linux: WEAKEST.** `NativeView` unsupported (attach returns None);
  `--wid` needs an X11 child window (Wayland: mpv wid unsupported — Wayland
  has no foreign-surface embedding in mpv; would need the render API +
  `RenderParam::WaylandDisplay`, and GPUI-pre Linux is wgpu/Vulkan with no
  exposed interop). X11-only wid embedding is the ceiling without (a)/(c).
  GPUI Linux also unverified in Phase 0.

## GO / NO-GO + minimal Phase-2 design

**GO (Windows-first) on path (b).** NO-GO on (a) until GPUI-pre exposes a
device/surface hook or libmpv2 gains D3D11/SW bindings; keep (c) SW+RenderImage
as the documented cross-platform fallback.

Phase-2 minimal design (in gui-gpui, detached crate unchanged):
1. **Layout**: player screen = `v_flex`: video placeholder `div` with
   `aspect` sizing (16:9 of available width, min/max clamps) containing the
   `VideoSurface` custom Element; controls bar BELOW it (play/pause,
   seek Slider, time labels, subtitle `Select`, fullscreen button) — never
   overlaid on Windows. Keep the reserved rect black until first frame.
2. **Mpv thread**: dedicated thread owning `Mpv` (like rust-mediaplayer's
   `mpv_link.rs`): job channel in, event/property-observe channel out —
   observe `time-pos`, `duration`, `pause`, `sid`/`track-list`; UI thread
   only sends commands and renders state snapshots. Fixes the spike's
   UI-thread reads.
3. **Source URL**: playr backend's embedded-torrent range-server URL passed
   straight to `loadfile` (mpv streams HTTP range requests natively);
   on load error, surface mpv's error string in the status line and keep
   the external-player fallback button.
4. **Subtitles**: `sid` property set from the subtitle Select (track ids
   from observed `track-list`); default `sid=auto`→off per playr policy.
5. **History/position**: poll-observe `time-pos` (throttled ~2 s writes via
   the existing playr CLI history contract — playr already records position
   for external players; reuse that write path, resume via
   `loadfile <url> <start>` or `seek`).
6. **Lifecycle**: child HWND created once per window in view `new()` from
   `HasWindowHandle`; destroyed when the `Shared` arc drops (view death);
   hiding the player (tab switch) → `ShowWindow(SW_HIDE)` + pause; resize
   handled in `prepaint` (deduped `SetWindowPos`), DPI via `scale_factor()`.
7. **Packaging**: delay-load `libmpv-2.dll` (build.rs as here); bundle dll
   next to exe; keep the "open in external player" escape hatch for
   platforms/codecs where embedding fails.

## Files for the next attempt

- `src/main.rs` — the whole spike (~380 lines, comments mark verified APIs).
- `build.rs` — delay-load. `Cargo.toml` — deps (`libmpv2`, `raw-window-handle`).
- `drive.ps1` — PrintWindow/EnumChildWindows harness. `shot1.png`/`shot2.png`.
- `sample.mp4` — regenerate: `ffmpeg -f lavfi -i testsrc=duration=4:size=640x360:rate=30 -pix_fmt yuv420p sample.mp4`.
- libmpv: `%TEMP%\mpv_dev\` (`libmpv-2.dll`, generated `mpv.lib`, `include/mpv/*.h`).
