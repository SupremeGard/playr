use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use gpui_kit::base::async_util;

#[cfg(target_os = "linux")]
use super::egl_video::{EglPresenter, proc_address};
#[cfg(target_os = "linux")]
use super::ffi::GlRenderContext;
use super::ffi::{RenderBuffer, SwRenderContext, UpdateWake, render_update_frame_flag};
#[cfg(target_os = "linux")]
use super::wayland_video::SharedSurface;

pub(crate) const VIDEO_WIDTH_PX: i32 = 1920;
pub(crate) const VIDEO_HEIGHT_PX: i32 = 1080;
pub(crate) const VIDEO_STRIDE: usize = 7680;
pub(crate) const VIDEO_STRIDE_U32: u32 = 7680;
pub(crate) const FRAME_BYTES: usize = 8_294_400;
const SW_ALIGNMENT: usize = 64;
const RENDER_WAIT: Duration = Duration::from_millis(10);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DecodeMode {
    Software,
    HardwareSafe,
}

impl DecodeMode {
    pub(crate) const fn hwdec(self) -> &'static str {
        match self {
            Self::Software => "no",
            Self::HardwareSafe => "auto-safe",
        }
    }
}

pub(crate) const fn platform_decode_mode() -> DecodeMode {
    if cfg!(target_os = "linux") {
        DecodeMode::Software
    } else {
        DecodeMode::HardwareSafe
    }
}

#[cfg(target_os = "linux")]
pub(crate) struct GpuFrameGate {
    pub(crate) presented: Arc<AtomicBool>,
    signal: FrameSignalSender,
}

#[cfg(target_os = "linux")]
impl GpuFrameGate {
    pub(crate) const fn new(presented: Arc<AtomicBool>, signal: FrameSignalSender) -> Self {
        Self { presented, signal }
    }

    fn mark_presented(&self) {
        if !self.presented.swap(true, Ordering::AcqRel) && self.signal.notify().is_err() {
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
    },
}

impl RenderBackend {
    pub(crate) const fn decode_mode(&self) -> DecodeMode {
        match self {
            Self::Software { decode_mode, .. } => *decode_mode,
            #[cfg(target_os = "linux")]
            Self::WaylandGpu { .. } => DecodeMode::HardwareSafe,
        }
    }
}

#[derive(Debug)]
pub(crate) struct FrameSnapshot {
    pub(crate) seq: u64,
    pub(crate) pixels: RenderBuffer,
}

#[derive(Debug, Default)]
struct MailboxState {
    latest: Option<FrameSnapshot>,
    spare: Vec<RenderBuffer>,
}

#[derive(Debug)]
pub(crate) struct FrameMailbox {
    inner: Mutex<MailboxState>,
}

impl FrameMailbox {
    pub(crate) fn new() -> Self {
        Self {
            inner: Mutex::new(MailboxState::default()),
        }
    }

    pub(crate) fn acquire_buffer(&self) -> Result<RenderBuffer, String> {
        let spare = {
            let mut state = self.lock_state();
            state.spare.pop()
        };
        spare.map_or_else(|| RenderBuffer::new_zeroed(FRAME_BYTES, SW_ALIGNMENT), Ok)
    }

    pub(crate) fn publish(&self, seq: u64, frame: RenderBuffer) -> Result<(), String> {
        if frame.len() != FRAME_BYTES {
            return Err(format!(
                "native video frame is {} bytes, expected {FRAME_BYTES}",
                frame.len()
            ));
        }
        let mut state = self.lock_state();
        if let Some(previous) = state.latest.replace(FrameSnapshot { seq, pixels: frame }) {
            state.spare.push(previous.pixels);
        }
        drop(state);
        Ok(())
    }

    pub(crate) fn take_latest_after(&self, uploaded_seq: u64) -> Option<FrameSnapshot> {
        let mut state = self.lock_state();
        let snapshot = state.latest.take()?;
        if snapshot.seq <= uploaded_seq || snapshot.pixels.len() != FRAME_BYTES {
            recycle_buffer(&mut state, snapshot.pixels);
            drop(state);
            return None;
        }
        drop(state);
        Some(snapshot)
    }

    pub(crate) fn recycle(&self, buffer: RenderBuffer) {
        let mut state = self.lock_state();
        recycle_buffer(&mut state, buffer);
    }

    fn lock_state(&self) -> MutexGuard<'_, MailboxState> {
        self.inner
            .lock()
            .expect("native frame mailbox mutex poisoned")
    }
}

fn recycle_buffer(state: &mut MailboxState, buffer: RenderBuffer) {
    if buffer.len() == FRAME_BYTES {
        state.spare.push(buffer);
    }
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
    reason = "libmpv SW render context creation requires the live core address; the worker owns the Mpv and joins this thread before teardown"
)]
fn create_sw_render_context(
    mpv_addr: usize,
    wake: Arc<UpdateWake>,
) -> Result<SwRenderContext, String> {
    // SAFETY: the worker thread starts this render thread while its Mpv handle is alive and
    // joins it before dropping the handle; no second render context exists for that core.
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
        RenderBackend::WaylandGpu { surface, gate } => {
            run_wayland_gpu_thread(context, surface, gate)
        }
    }
}

fn setup_software_render(
    context: &ThreadContext,
    mailbox: &FrameMailbox,
) -> Result<(RenderBuffer, SwRenderContext), String> {
    let frame = mailbox.acquire_buffer()?;
    let render_context = create_sw_render_context(context.mpv_addr, Arc::clone(&context.wake))?;
    Ok((frame, render_context))
}

fn run_software_thread(
    context: ThreadContext,
    mailbox: Arc<FrameMailbox>,
    signal: FrameSignalSender,
) -> Result<(), String> {
    let (mut frame, render_context) = match setup_software_render(&context, &mailbox) {
        Ok(pair) => {
            report_ready(&context.ready_tx, Ok(()))?;
            pair
        }
        Err(error) => return report_ready(&context.ready_tx, Err(error)),
    };
    let mut sequence = 0_u64;
    while !context.stop.load(Ordering::Acquire) {
        context.wake.wait_timeout(RENDER_WAIT);
        if context.stop.load(Ordering::Acquire) {
            break;
        }
        let flags = render_context.update();
        if flags & render_update_frame_flag() == 0 {
            continue;
        }
        render_context.render(VIDEO_WIDTH_PX, VIDEO_HEIGHT_PX, &mut frame, VIDEO_STRIDE)?;
        sequence = sequence.saturating_add(1);
        mailbox.publish(sequence, frame)?;
        frame = mailbox.acquire_buffer()?;
        signal.notify()?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn run_wayland_gpu_thread(
    context: ThreadContext,
    surface: Arc<SharedSurface>,
    gate: GpuFrameGate,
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
    let result = run_wayland_gpu_loop(&context, &mut presenter, &render_context, &surface, &gate);
    drop(render_context);
    drop(presenter);
    result
}

#[cfg(target_os = "linux")]
fn run_wayland_gpu_loop(
    context: &ThreadContext,
    presenter: &mut EglPresenter,
    render_context: &GlRenderContext,
    surface: &SharedSurface,
    gate: &GpuFrameGate,
) -> Result<(), String> {
    let width =
        u32::try_from(VIDEO_WIDTH_PX).map_err(|_| "native video width is negative".to_string())?;
    let height = u32::try_from(VIDEO_HEIGHT_PX)
        .map_err(|_| "native video height is negative".to_string())?;
    while !context.stop.load(Ordering::Acquire) {
        context.wake.wait_timeout(RENDER_WAIT);
        if context.stop.load(Ordering::Acquire) {
            break;
        }
        let flags = render_context.update();
        if flags & render_update_frame_flag() == 0 {
            continue;
        }
        presenter.begin(width, height)?;
        render_context.render_to_default_framebuffer(VIDEO_WIDTH_PX, VIDEO_HEIGHT_PX)?;
        if presenter.present(surface) {
            gate.mark_presented();
        }
    }
    Ok(())
}
