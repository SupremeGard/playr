use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use gpui_kit::base::async_util;

#[cfg(target_os = "linux")]
use super::egl_video::{EglPresenter, proc_address};
#[cfg(target_os = "linux")]
use super::ffi::GlRenderContext;
use super::ffi::{RenderBuffer, SwRenderContext, UpdateWake, render_update_frame_flag};
use super::rotation::RotationMechanism;
use super::sizing::FrameLayout;
#[cfg(target_os = "linux")]
use super::sizing::RenderTargetSize;
#[cfg(target_os = "linux")]
use super::wayland_video::SharedSurface;

pub(crate) const SW_ALIGNMENT: usize = 64;
pub(crate) const HWDEC_ENV: &str = "PLAYR_VISTORA_HWDEC";
const RENDER_WAIT: Duration = Duration::from_millis(10);
const MAX_SPARE_BUFFERS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DecodeMode {
    Software,
    HardwareCopy,
    HardwareSafe,
}

impl DecodeMode {
    pub(crate) const fn hwdec(self) -> &'static str {
        match self {
            Self::Software => "no",
            Self::HardwareCopy => "auto-copy",
            Self::HardwareSafe => "auto-safe",
        }
    }
}

pub(crate) const fn platform_decode_mode_default() -> DecodeMode {
    if cfg!(target_os = "linux") {
        DecodeMode::HardwareCopy
    } else {
        DecodeMode::HardwareSafe
    }
}

#[cfg(any(target_os = "linux", test))]
pub(crate) const fn gpu_decode_mode_default() -> DecodeMode {
    DecodeMode::HardwareSafe
}

pub(crate) fn decode_mode_from_override(value: Option<&str>) -> Option<DecodeMode> {
    let value = value?.trim();
    if value.is_empty() {
        return None;
    }
    match value.to_ascii_lowercase().as_str() {
        "no" | "software" | "off" => Some(DecodeMode::Software),
        "auto-copy" | "copy" => Some(DecodeMode::HardwareCopy),
        "auto-safe" | "safe" => Some(DecodeMode::HardwareSafe),
        _ => None,
    }
}

#[cfg(test)]
pub(crate) fn decode_mode_with_override(default: DecodeMode, value: Option<&str>) -> DecodeMode {
    let overridden = decode_mode_from_override(value);
    if overridden.is_none()
        && let Some(value) = value.filter(|value| !value.trim().is_empty())
    {
        tracing::warn!(
            env = HWDEC_ENV,
            value = %value,
            "ignoring unknown native hardware decode override"
        );
    }
    overridden.unwrap_or(default)
}

static DECODE_MODE_OVERRIDE: OnceLock<Option<DecodeMode>> = OnceLock::new();

pub(crate) fn init_decode_override(value: Option<&str>) {
    let overridden = decode_mode_from_override(value);
    if overridden.is_none()
        && let Some(value) = value.filter(|value| !value.trim().is_empty())
    {
        tracing::warn!(
            env = HWDEC_ENV,
            value = %value,
            "ignoring unknown native hardware decode override"
        );
    }
    let _ = DECODE_MODE_OVERRIDE.set(overridden);
}

fn decode_mode_from_stored_override(default: DecodeMode) -> DecodeMode {
    DECODE_MODE_OVERRIDE
        .get()
        .copied()
        .flatten()
        .unwrap_or(default)
}

pub(crate) fn platform_decode_mode() -> DecodeMode {
    decode_mode_from_stored_override(platform_decode_mode_default())
}

#[cfg(target_os = "linux")]
pub(crate) fn gpu_decode_mode() -> DecodeMode {
    decode_mode_from_stored_override(gpu_decode_mode_default())
}

#[derive(Debug, Default)]
pub(crate) struct SourceFence {
    generation: AtomicU64,
}

impl SourceFence {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn current(&self) -> u64 {
        self.generation.load(Ordering::Acquire)
    }

    pub(crate) fn bump(&self) -> u64 {
        self.generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn is_current(&self, generation: u64) -> bool {
        self.current() == generation
    }
}

pub(crate) const INITIAL_REQUIRED_GENERATION: u64 = 1;

pub(crate) fn next_required_generation(required: u64, current: u64) -> u64 {
    required.max(current).saturating_add(1)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FrameUploadOutcome {
    BecameVisible,
    AlreadyVisible,
}

#[derive(Debug)]
pub(crate) struct FrameFreshness {
    required_generation: u64,
    has_frame: bool,
}

impl FrameFreshness {
    pub(crate) const fn new() -> Self {
        Self {
            required_generation: INITIAL_REQUIRED_GENERATION,
            has_frame: false,
        }
    }

    pub(crate) const fn has_frame(&self) -> bool {
        self.has_frame
    }

    pub(crate) fn reset_for_source(&mut self, current_generation: u64) {
        self.required_generation =
            next_required_generation(self.required_generation, current_generation);
        self.has_frame = false;
    }

    pub(crate) const fn accepts_generation(&self, generation: u64) -> bool {
        generation >= self.required_generation
    }

    pub(crate) const fn mark_frame_uploaded(&mut self) -> FrameUploadOutcome {
        if self.has_frame {
            FrameUploadOutcome::AlreadyVisible
        } else {
            self.has_frame = true;
            FrameUploadOutcome::BecameVisible
        }
    }
}

#[cfg(target_os = "linux")]
#[derive(Debug)]
struct TargetState {
    size: RenderTargetSize,
    rejected: Option<RenderTargetSize>,
}

#[cfg(target_os = "linux")]
#[derive(Debug)]
pub(crate) struct RenderTarget {
    inner: Mutex<TargetState>,
}

#[cfg(target_os = "linux")]
impl RenderTarget {
    pub(crate) const fn new(size: RenderTargetSize) -> Self {
        Self {
            inner: Mutex::new(TargetState {
                size,
                rejected: None,
            }),
        }
    }

    pub(crate) fn get(&self) -> RenderTargetSize {
        self.lock().size
    }

    pub(crate) fn request(&self, size: RenderTargetSize) -> bool {
        let mut state = self.lock();
        if state.size == size || state.rejected == Some(size) {
            return false;
        }
        state.rejected = None;
        state.size = size;
        true
    }

    pub(crate) fn fallback_to(&self, previous: RenderTargetSize) -> bool {
        let mut state = self.lock();
        let failed = state.size;
        if failed == previous {
            return false;
        }
        state.rejected = Some(failed);
        state.size = previous;
        true
    }

    fn lock(&self) -> MutexGuard<'_, TargetState> {
        self.inner
            .lock()
            .expect("native render target mutex poisoned")
    }
}

#[cfg(target_os = "linux")]
pub(crate) struct GpuFrameGate {
    pub(crate) presented: Arc<AtomicU64>,
    signal: FrameSignalSender,
    fence: Arc<SourceFence>,
}

#[cfg(target_os = "linux")]
impl GpuFrameGate {
    pub(crate) const fn new(
        presented: Arc<AtomicU64>,
        signal: FrameSignalSender,
        fence: Arc<SourceFence>,
    ) -> Self {
        Self {
            presented,
            signal,
            fence,
        }
    }

    pub(crate) fn mark_presented(&self, epoch: u64) {
        if !self.fence.is_current(epoch) {
            return;
        }
        if self.presented.swap(epoch, Ordering::AcqRel) != epoch && self.signal.notify().is_err() {
            tracing::debug!("native GPU first-frame signal receiver closed");
        }
    }
}

pub(crate) enum RenderBackend {
    Software {
        mailbox: Arc<FrameMailbox>,
        signal: FrameSignalSender,
        decode_mode: DecodeMode,
    },
    #[cfg(target_os = "linux")]
    WaylandGpu {
        surface: Arc<SharedSurface>,
        gate: GpuFrameGate,
        target: Arc<RenderTarget>,
        fence: Arc<SourceFence>,
        decode_mode: DecodeMode,
    },
}

impl RenderBackend {
    pub(crate) const fn decode_mode(&self) -> DecodeMode {
        match self {
            Self::Software { decode_mode, .. } => *decode_mode,
            #[cfg(target_os = "linux")]
            Self::WaylandGpu { decode_mode, .. } => *decode_mode,
        }
    }

    pub(crate) const fn rotation_mechanism(&self) -> RotationMechanism {
        match self {
            Self::Software { .. } => RotationMechanism::select(false),
            #[cfg(target_os = "linux")]
            Self::WaylandGpu { .. } => RotationMechanism::select(true),
        }
    }

    pub(crate) fn source_control(&self) -> SourceControl {
        match self {
            Self::Software { mailbox, .. } => SourceControl::Mailbox(Arc::clone(mailbox)),
            #[cfg(target_os = "linux")]
            Self::WaylandGpu { fence, .. } => SourceControl::Fence(Arc::clone(fence)),
        }
    }
}

#[derive(Debug)]
pub(crate) enum SourceControl {
    Mailbox(Arc<FrameMailbox>),
    #[cfg(target_os = "linux")]
    Fence(Arc<SourceFence>),
}

impl SourceControl {
    pub(crate) fn invalidate(&self) {
        match self {
            Self::Mailbox(mailbox) => {
                mailbox.invalidate();
            }
            #[cfg(target_os = "linux")]
            Self::Fence(fence) => {
                fence.bump();
            }
        }
    }
}

#[derive(Debug)]
pub(crate) struct FrameSnapshot {
    pub(crate) seq: u64,
    pub(crate) generation: u64,
    pub(crate) layout: FrameLayout,
    pub(crate) pixels: RenderBuffer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PublishOutcome {
    Accepted,
    StaleGeneration,
    LayoutMismatch,
}

#[derive(Debug)]
pub(crate) struct FrameLease {
    pub(crate) generation: u64,
    pub(crate) layout: FrameLayout,
    pub(crate) buffer: RenderBuffer,
}

#[derive(Debug, Default)]
struct MailboxState {
    layout: FrameLayout,
    pending_layout: Option<FrameLayout>,
    rejected_layout: Option<FrameLayout>,
    latest: Option<FrameSnapshot>,
    spare: Vec<RenderBuffer>,
}

#[derive(Debug)]
pub(crate) struct FrameMailbox {
    inner: Mutex<MailboxState>,
    fence: Arc<SourceFence>,
}

impl FrameMailbox {
    #[cfg(test)]
    pub(crate) fn new() -> Self {
        Self::with_layout(FrameLayout::fallback())
    }

    pub(crate) fn with_layout(layout: FrameLayout) -> Self {
        Self {
            inner: Mutex::new(MailboxState {
                layout,
                ..MailboxState::default()
            }),
            fence: Arc::new(SourceFence::new()),
        }
    }

    pub(crate) fn fence(&self) -> Arc<SourceFence> {
        Arc::clone(&self.fence)
    }

    #[cfg(test)]
    pub(crate) fn layout(&self) -> FrameLayout {
        self.lock_state().layout
    }

    pub(crate) fn request_layout(&self, layout: FrameLayout) {
        let mut state = self.lock_state();
        if layout == state.layout {
            if state.rejected_layout != Some(layout) {
                state.pending_layout = None;
            }
            return;
        }
        if state.pending_layout == Some(layout) || state.rejected_layout == Some(layout) {
            return;
        }
        state.rejected_layout = None;
        state.pending_layout = Some(layout);
    }

    pub(crate) fn generation(&self) -> u64 {
        self.fence.current()
    }

    pub(crate) fn revert_layout(&self, rejected: FrameLayout, restore: FrameLayout) {
        let mut state = self.lock_state();
        state.rejected_layout = Some(rejected);
        if state.layout == rejected && restore != rejected {
            state.pending_layout = Some(restore);
        }
    }

    pub(crate) fn try_apply_pending_layout(&self) -> Result<bool, String> {
        let pending = {
            let mut state = self.lock_state();
            let Some(pending) = state.pending_layout else {
                return Ok(false);
            };
            if pending == state.layout {
                state.pending_layout = None;
                drop(state);
                return Ok(false);
            }
            drop(state);
            pending
        };
        let buffer = match RenderBuffer::new_zeroed(pending.frame_bytes(), SW_ALIGNMENT) {
            Ok(buffer) => buffer,
            Err(error) => {
                let mut state = self.lock_state();
                if state.pending_layout == Some(pending) {
                    state.pending_layout = None;
                    state.rejected_layout = Some(pending);
                }
                drop(state);
                return Err(format!(
                    "could not allocate native video target {}x{} ({} bytes): {error}",
                    pending.width(),
                    pending.height(),
                    pending.frame_bytes()
                ));
            }
        };
        let mut state = self.lock_state();
        if state.pending_layout != Some(pending) {
            return Ok(false);
        }
        state.layout = pending;
        state.pending_layout = None;
        state.latest = None;
        state
            .spare
            .retain(|buffer| buffer.len() == pending.frame_bytes());
        push_spare(&mut state, buffer);
        drop(state);
        Ok(true)
    }

    pub(crate) fn acquire_frame(&self) -> Result<FrameLease, String> {
        let layout = {
            let mut state = self.lock_state();
            let layout = state.layout;
            while let Some(buffer) = state.spare.pop() {
                if buffer.len() == layout.frame_bytes() {
                    return Ok(FrameLease {
                        generation: self.fence.current(),
                        layout,
                        buffer,
                    });
                }
            }
            layout
        };
        let buffer = RenderBuffer::new_zeroed(layout.frame_bytes(), SW_ALIGNMENT)?;
        Ok(FrameLease {
            generation: self.fence.current(),
            layout,
            buffer,
        })
    }

    pub(crate) fn publish(
        &self,
        generation: u64,
        seq: u64,
        layout: FrameLayout,
        frame: RenderBuffer,
    ) -> Result<PublishOutcome, String> {
        if frame.len() != layout.frame_bytes() {
            return Err(format!(
                "native video frame is {} bytes, expected {}",
                frame.len(),
                layout.frame_bytes()
            ));
        }
        let current = self.fence.current();
        let mut state = self.lock_state();
        if generation != current {
            if layout == state.layout {
                push_spare(&mut state, frame);
            }
            drop(state);
            return Ok(PublishOutcome::StaleGeneration);
        }
        if layout != state.layout {
            drop(state);
            return Ok(PublishOutcome::LayoutMismatch);
        }
        let snapshot = FrameSnapshot {
            seq,
            generation,
            layout,
            pixels: frame,
        };
        if let Some(previous) = state.latest.replace(snapshot) {
            push_spare(&mut state, previous.pixels);
        }
        drop(state);
        Ok(PublishOutcome::Accepted)
    }

    pub(crate) fn take_latest_after(&self, uploaded_seq: u64) -> Option<FrameSnapshot> {
        let current = self.fence.current();
        let mut state = self.lock_state();
        let snapshot = state.latest.take()?;
        if snapshot.seq <= uploaded_seq
            || snapshot.generation != current
            || snapshot.layout != state.layout
            || snapshot.pixels.len() != state.layout.frame_bytes()
        {
            push_spare(&mut state, snapshot.pixels);
            drop(state);
            return None;
        }
        drop(state);
        Some(snapshot)
    }

    pub(crate) fn recycle(&self, buffer: RenderBuffer) {
        let mut state = self.lock_state();
        push_spare(&mut state, buffer);
    }

    pub(crate) fn invalidate(&self) -> u64 {
        let generation = self.fence.bump();
        let mut state = self.lock_state();
        if let Some(snapshot) = state.latest.take() {
            push_spare(&mut state, snapshot.pixels);
        }
        drop(state);
        generation
    }

    fn lock_state(&self) -> MutexGuard<'_, MailboxState> {
        self.inner
            .lock()
            .expect("native frame mailbox mutex poisoned")
    }
}

fn push_spare(state: &mut MailboxState, buffer: RenderBuffer) {
    if buffer.len() != state.layout.frame_bytes() {
        return;
    }
    if state.spare.len() >= MAX_SPARE_BUFFERS {
        state.spare.remove(0);
    }
    state.spare.push(buffer);
}

pub(crate) fn force_opaque_alpha(pixels: &mut [u8]) {
    for alpha in pixels.iter_mut().skip(3).step_by(4) {
        *alpha = 255;
    }
}

pub(crate) struct FrameSignalSender {
    tx: async_util::Sender<()>,
    pending: Arc<AtomicBool>,
}

pub(crate) struct FrameSignalReceiver {
    rx: async_util::Receiver<()>,
    pending: Arc<AtomicBool>,
}

pub(crate) fn frame_signal_channel() -> (FrameSignalSender, FrameSignalReceiver) {
    let (tx, rx) = async_util::unbounded::<()>();
    let pending = Arc::new(AtomicBool::new(false));
    (
        FrameSignalSender {
            tx,
            pending: Arc::clone(&pending),
        },
        FrameSignalReceiver { rx, pending },
    )
}

impl FrameSignalSender {
    pub(crate) fn notify(&self) -> Result<(), String> {
        if !self.pending.swap(true, Ordering::AcqRel) {
            self.tx
                .try_send(())
                .map_err(|_| "native frame signal receiver closed".to_string())?;
        }
        Ok(())
    }
}

impl FrameSignalReceiver {
    pub(crate) async fn recv(&self) -> bool {
        if self.rx.recv().await.is_err() {
            return false;
        }
        self.pending.store(false, Ordering::Release);
        true
    }
}

struct RenderJob {
    mpv_addr: usize,
    backend: RenderBackend,
    stop: Arc<AtomicBool>,
    wake: Arc<UpdateWake>,
    ready_tx: std::sync::mpsc::Sender<Result<(), String>>,
}

struct ThreadContext {
    mpv_addr: usize,
    stop: Arc<AtomicBool>,
    wake: Arc<UpdateWake>,
    ready_tx: std::sync::mpsc::Sender<Result<(), String>>,
}

pub(crate) struct RenderThread {
    stop: Arc<AtomicBool>,
    wake: Arc<UpdateWake>,
    ready: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    handle: Option<JoinHandle<Result<(), String>>>,
}

impl RenderThread {
    pub(crate) fn spawn(mpv_addr: usize, backend: RenderBackend) -> Result<Self, String> {
        let stop = Arc::new(AtomicBool::new(false));
        let wake = Arc::new(UpdateWake::new());
        let (ready_tx, ready) = std::sync::mpsc::channel();
        let job = RenderJob {
            mpv_addr,
            backend,
            stop: Arc::clone(&stop),
            wake: Arc::clone(&wake),
            ready_tx,
        };
        let handle = thread::Builder::new()
            .name("vistora-native-render".to_string())
            .spawn(move || run_render_thread(job))
            .map_err(|error| format!("could not start native render thread: {error}"))?;
        Ok(Self {
            stop,
            wake,
            ready: Some(ready),
            handle: Some(handle),
        })
    }

    pub(crate) fn wait_ready(&mut self, timeout: Duration) -> Result<(), String> {
        let ready = self
            .ready
            .take()
            .ok_or_else(|| "native renderer was not started".to_string())?;
        match ready.recv_timeout(timeout) {
            Ok(result) => result,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                Err("timed out waiting for native renderer".to_string())
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                Err("native renderer exited before reporting readiness".to_string())
            }
        }
    }

    pub(crate) fn poll_finished(&mut self) -> Option<Result<(), String>> {
        let finished = self.handle.as_ref().is_some_and(JoinHandle::is_finished);
        if !finished {
            return None;
        }
        self.handle.take().map(join_render_handle)
    }

    pub(crate) fn stop_and_join(&mut self) -> Result<(), String> {
        self.stop.store(true, Ordering::Release);
        self.wake.signal();
        let Some(handle) = self.handle.take() else {
            return Ok(());
        };
        join_render_handle(handle)
    }
}

fn join_render_handle(handle: JoinHandle<Result<(), String>>) -> Result<(), String> {
    handle
        .join()
        .unwrap_or_else(|_| Err("native render thread panicked".to_string()))
}

#[expect(
    unsafe_code,
    reason = "libmpv SW render context creation requires the live core address; the owning render thread or preview worker keeps its Mpv alive and drops the context first"
)]
pub(super) fn create_sw_render_context(
    mpv_addr: usize,
    wake: Arc<UpdateWake>,
) -> Result<SwRenderContext, String> {
    // SAFETY: the caller passes the exposed address of an initialized Mpv it owns, no other
    // render context is attached, and the caller drops the returned context before Mpv.
    unsafe { SwRenderContext::new(mpv_addr, wake) }
}

#[cfg(target_os = "linux")]
#[expect(
    unsafe_code,
    reason = "libmpv OpenGL render context creation requires the live core and Wayland display addresses on the render thread with EGL current"
)]
fn create_gl_render_context(
    context: &ThreadContext,
    surface: &SharedSurface,
) -> Result<GlRenderContext, String> {
    // SAFETY: the worker keeps its Mpv alive until this thread joins, the EGL presenter made
    // its context current on this thread, and GPUI's Wayland display outlives the app.
    unsafe {
        GlRenderContext::new(
            context.mpv_addr,
            Arc::clone(&context.wake),
            surface.display_ptr(),
            proc_address,
        )
    }
}

fn report_ready(
    ready: &std::sync::mpsc::Sender<Result<(), String>>,
    result: Result<(), String>,
) -> Result<(), String> {
    ready
        .send(result.clone())
        .map_err(|_| "native renderer readiness receiver closed".to_string())?;
    result
}

fn run_render_thread(job: RenderJob) -> Result<(), String> {
    let RenderJob {
        mpv_addr,
        backend,
        stop,
        wake,
        ready_tx,
    } = job;
    let context = ThreadContext {
        mpv_addr,
        stop,
        wake,
        ready_tx,
    };
    match backend {
        RenderBackend::Software {
            mailbox,
            signal,
            decode_mode: _,
        } => run_software_thread(context, mailbox, signal),
        #[cfg(target_os = "linux")]
        RenderBackend::WaylandGpu {
            surface,
            gate,
            target,
            fence,
            decode_mode: _,
        } => run_wayland_gpu_thread(context, surface, gate, target, fence),
    }
}

fn run_software_thread(
    context: ThreadContext,
    mailbox: Arc<FrameMailbox>,
    signal: FrameSignalSender,
) -> Result<(), String> {
    let render_context = match create_sw_render_context(context.mpv_addr, Arc::clone(&context.wake))
    {
        Ok(render_context) => {
            report_ready(&context.ready_tx, Ok(()))?;
            render_context
        }
        Err(error) => return report_ready(&context.ready_tx, Err(error)),
    };
    let mut sequence = 0_u64;
    let mut last_rendered_generation = None;
    while !context.stop.load(Ordering::Acquire) {
        context.wake.wait_timeout(RENDER_WAIT);
        if context.stop.load(Ordering::Acquire) {
            break;
        }
        let generation = mailbox.generation();
        let layout_changed = match mailbox.try_apply_pending_layout() {
            Ok(changed) => changed,
            Err(error) => {
                tracing::warn!(%error, "native software render target resize rejected");
                false
            }
        };
        let flags = render_context.update();
        let can_redraw_current = layout_changed && last_rendered_generation == Some(generation);
        if flags & render_update_frame_flag() == 0 && !can_redraw_current {
            continue;
        }
        let mut lease = mailbox.acquire_frame()?;
        render_context.render(
            lease.layout.width_i32(),
            lease.layout.height_i32(),
            &mut lease.buffer,
            lease.layout.stride_usize(),
        )?;
        sequence = sequence.saturating_add(1);
        let generation = lease.generation;
        let layout = lease.layout;
        let outcome = mailbox.publish(generation, sequence, layout, lease.buffer)?;
        match outcome {
            PublishOutcome::Accepted => {
                last_rendered_generation = Some(generation);
                signal.notify()?;
            }
            PublishOutcome::StaleGeneration | PublishOutcome::LayoutMismatch => {
                tracing::debug!(?outcome, "native software frame dropped before publish");
            }
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn run_wayland_gpu_thread(
    context: ThreadContext,
    surface: Arc<SharedSurface>,
    gate: GpuFrameGate,
    target: Arc<RenderTarget>,
    fence: Arc<SourceFence>,
) -> Result<(), String> {
    let mut presenter = match EglPresenter::new(&surface) {
        Ok(presenter) => presenter,
        Err(error) => return report_ready(&context.ready_tx, Err(error)),
    };
    let render_context = match create_gl_render_context(&context, &surface) {
        Ok(render_context) => render_context,
        Err(error) => return report_ready(&context.ready_tx, Err(error)),
    };
    report_ready(&context.ready_tx, Ok(()))?;
    let gpu = WaylandGpuLoop {
        thread: &context,
        presenter: &mut presenter,
        render_context: &render_context,
        surface: &surface,
        gate: &gate,
        target: &target,
        fence: &fence,
    };
    let result = gpu.run();
    drop(render_context);
    drop(presenter);
    result
}

#[cfg(target_os = "linux")]
struct WaylandGpuLoop<'a> {
    thread: &'a ThreadContext,
    presenter: &'a mut EglPresenter,
    render_context: &'a GlRenderContext,
    surface: &'a SharedSurface,
    gate: &'a GpuFrameGate,
    target: &'a RenderTarget,
    fence: &'a SourceFence,
}

#[cfg(target_os = "linux")]
impl WaylandGpuLoop<'_> {
    fn run(self) -> Result<(), String> {
        let mut active = None;
        let mut force_render = false;
        let mut rendered_epoch = None;
        while !self.thread.stop.load(Ordering::Acquire) {
            self.thread.wake.wait_timeout(RENDER_WAIT);
            if self.thread.stop.load(Ordering::Acquire) {
                break;
            }
            let desired = self.target.get();
            let size = if active == Some(desired) {
                desired
            } else {
                let had_current_frame =
                    rendered_epoch.is_some_and(|epoch| self.fence.is_current(epoch));
                match self.presenter.begin(desired.width(), desired.height()) {
                    Ok(()) => {
                        active = Some(desired);
                        force_render = had_current_frame;
                        desired
                    }
                    Err(error) => {
                        tracing::warn!(
                            %error,
                            width = desired.width(),
                            height = desired.height(),
                            "native GPU render target resize rejected"
                        );
                        let previous = active.unwrap_or(RenderTargetSize::FALLBACK);
                        if desired == previous || !self.target.fallback_to(previous) {
                            return Err(error);
                        }
                        continue;
                    }
                }
            };
            let epoch = self.fence.current();
            let flags = self.render_context.update();
            if flags & render_update_frame_flag() == 0 && !force_render {
                continue;
            }
            self.render_context
                .render_to_default_framebuffer(size.width_i32(), size.height_i32())?;
            force_render = false;
            if !self.fence.is_current(epoch) {
                continue;
            }
            if self.presenter.present(self.surface) {
                rendered_epoch = Some(epoch);
                self.gate.mark_presented(epoch);
            }
        }
        Ok(())
    }
}
