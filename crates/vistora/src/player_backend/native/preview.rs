use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use gpui_kit::base::async_util;

use super::ffi::{
    Event, Mpv, RenderBuffer, RenderFrameInfo, SwRenderContext, UpdateWake, error_string,
    render_update_frame_flag,
};
use super::observed::{ObservedProperties, observed_video_rotation};
use super::render::{SW_ALIGNMENT, create_sw_render_context, force_opaque_alpha};
use super::rotation::{Rotation as NativeRotation, RotationPlan};
use super::sizing::{FrameLayout, RenderTargetSize};
use crate::services::player_preview::{DecodedPreview, PreviewFrame};

const PREVIEW_CAPTURE_WIDTH_PX: f32 = 192.0;
const PREVIEW_CAPTURE_HEIGHT_PX: f32 = 108.0;

const LOAD_TIMEOUT: Duration = Duration::from_secs(8);
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);
const STEP_WAIT: Duration = Duration::from_millis(5);

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PreviewDecodeRequest {
    pub(crate) generation: u64,
    pub(crate) time_secs: f64,
    pub(crate) scale_factor: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PreviewWorkerOutput {
    Frame(DecodedPreview),
    Failed { generation: u64, error: String },
}

const PREVIEW_MPV_OPTIONS: &[(&str, &str)] = &[
    ("config", "no"),
    ("terminal", "no"),
    ("load-scripts", "no"),
    ("input-default-bindings", "no"),
    ("input-vo-keyboard", "no"),
    ("vo", "libmpv"),
    ("hwdec", "no"),
    ("video-rotate", "no"),
    ("pause", "yes"),
    ("audio-display", "no"),
    ("sub-auto", "no"),
    ("sid", "no"),
    ("aid", "no"),
    ("ao", "null"),
    ("mute", "yes"),
    ("keep-open", "yes"),
    ("hr-seek", "no"),
];

enum WorkerCommand {
    Decode(PreviewDecodeRequest),
    #[cfg(test)]
    Batch(Vec<PreviewDecodeRequest>),
}

#[derive(Clone, Debug, PartialEq)]
enum Control {
    Continue,
    Newer(PreviewDecodeRequest),
    Stop,
}

enum Step<T> {
    Done(T),
    Newer(PreviewDecodeRequest),
    Stopped,
    Failed(String),
}

enum JobOutcome {
    Frame(PreviewFrame),
    Failed(String),
    Superseded(PreviewDecodeRequest),
    Stopped,
}

pub(crate) struct PreviewWorker {
    commands: Option<mpsc::Sender<WorkerCommand>>,
    stop: Arc<AtomicBool>,
    wake: Arc<UpdateWake>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for PreviewWorker {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PreviewWorker")
            .field("running", &self.is_running())
            .finish()
    }
}

impl PreviewWorker {
    pub(crate) fn spawn(
        path: String,
    ) -> Result<(Self, async_util::Receiver<PreviewWorkerOutput>), String> {
        spawn_preview_worker(path, PreviewEngine::new)
    }

    pub(crate) fn request(&self, request: PreviewDecodeRequest) -> bool {
        let Some(commands) = self.commands.as_ref() else {
            return false;
        };
        let sent = commands.send(WorkerCommand::Decode(request)).is_ok();
        self.wake.signal();
        sent
    }

    #[cfg(test)]
    pub(crate) fn request_batch(&self, requests: &[PreviewDecodeRequest]) -> bool {
        let Some(commands) = self.commands.as_ref() else {
            return false;
        };
        let sent = commands
            .send(WorkerCommand::Batch(requests.to_vec()))
            .is_ok();
        self.wake.signal();
        sent
    }

    pub(crate) fn is_running(&self) -> bool {
        self.thread
            .as_ref()
            .is_some_and(|thread| !thread.is_finished())
    }

    pub(crate) fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.commands.take();
        self.wake.signal();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::warn!("timeline preview worker thread panicked");
        }
    }
}

impl Drop for PreviewWorker {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct WorkerChannels {
    commands: Receiver<WorkerCommand>,
    stop: Arc<AtomicBool>,
    wake: Arc<UpdateWake>,
}

struct PreviewEngine {
    // The render context must be freed before the mpv core handle drops.
    render_context: SwRenderContext,
    mpv: Mpv,
    loaded_path: Option<String>,
    pending_initial_frame: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FrameUpdateAction {
    Pending,
    DiscardStale,
    Accept,
}

const fn classify_frame_update(update_flags: u64, info: RenderFrameInfo) -> FrameUpdateAction {
    if update_flags & render_update_frame_flag() == 0 || !info.present() {
        return FrameUpdateAction::Pending;
    }
    if info.is_redraw() || info.is_repeat() {
        return FrameUpdateAction::DiscardStale;
    }
    FrameUpdateAction::Accept
}

#[derive(Debug, Default)]
struct SeekCaptureGate {
    saw_restart: bool,
    frame_ready: bool,
}

impl SeekCaptureGate {
    const fn note_restart(&mut self) {
        self.saw_restart = true;
    }

    const fn note_update(&mut self, update_flags: u64, info: RenderFrameInfo) -> FrameUpdateAction {
        let action = classify_frame_update(update_flags, info);
        if matches!(action, FrameUpdateAction::Accept) {
            self.frame_ready = true;
        }
        action
    }

    const fn ready(&self) -> bool {
        self.saw_restart && self.frame_ready
    }
}

impl PreviewEngine {
    fn new(wake: Arc<UpdateWake>) -> Result<Self, String> {
        let mpv = Mpv::new()?;
        for (name, value) in PREVIEW_MPV_OPTIONS {
            mpv.set_option(name, value)
                .map_err(|error| format!("preview option {name}={value} rejected: {error}"))?;
        }
        mpv.initialize()?;
        mpv.request_log_messages("warn")?;
        let render_context = create_sw_render_context(mpv.handle_addr(), wake)?;
        Ok(Self {
            render_context,
            mpv,
            loaded_path: None,
            pending_initial_frame: false,
        })
    }

    fn process(
        &mut self,
        path: &str,
        request: PreviewDecodeRequest,
        channels: &WorkerChannels,
    ) -> JobOutcome {
        match poll_control(channels) {
            Control::Continue => {}
            Control::Newer(newer) => return JobOutcome::Superseded(newer),
            Control::Stop => return JobOutcome::Stopped,
        }
        let layout = match preview_layout(request.scale_factor) {
            Ok(layout) => layout,
            Err(error) => return JobOutcome::Failed(error),
        };
        if self.loaded_path.as_deref() != Some(path) {
            match self.load_file(path, channels) {
                Step::Done(()) => {}
                Step::Newer(newer) => return JobOutcome::Superseded(newer),
                Step::Stopped => return JobOutcome::Stopped,
                Step::Failed(error) => return JobOutcome::Failed(error),
            }
        }
        match self.capture_at(request.time_secs, layout, channels) {
            Step::Done(frame) => match poll_control(channels) {
                Control::Continue => JobOutcome::Frame(frame),
                Control::Newer(newer) => JobOutcome::Superseded(newer),
                Control::Stop => JobOutcome::Stopped,
            },
            Step::Newer(newer) => JobOutcome::Superseded(newer),
            Step::Stopped => JobOutcome::Stopped,
            Step::Failed(error) => JobOutcome::Failed(error),
        }
    }

    fn load_file(&mut self, path: &str, channels: &WorkerChannels) -> Step<()> {
        self.loaded_path = None;
        if let Err(error) = self.mpv.command(&["loadfile", path, "replace"]) {
            return Step::Failed(format!("preview loadfile failed: {error}"));
        }
        if let Err(error) = self.mpv.set_property_flag("pause", true) {
            return Step::Failed(format!("preview pause failed: {error}"));
        }
        let deadline = Instant::now() + LOAD_TIMEOUT;
        loop {
            match poll_control(channels) {
                Control::Continue => {}
                Control::Newer(newer) => return Step::Newer(newer),
                Control::Stop => return Step::Stopped,
            }
            while let Some(event) = self.mpv.next_event(0.0) {
                match event {
                    Event::FileLoaded => {
                        if let Err(error) = self.configure_rotation() {
                            return Step::Failed(error);
                        }
                        self.loaded_path = Some(path.to_string());
                        self.pending_initial_frame = true;
                        return Step::Done(());
                    }
                    Event::EndFile { error, .. } => {
                        let message = if error == 0 {
                            "preview source ended before loading".to_string()
                        } else {
                            format!("preview load failed: {}", error_string(error))
                        };
                        return Step::Failed(message);
                    }
                    Event::Log {
                        level,
                        prefix,
                        text,
                    } => log_mpv(&level, &prefix, &text),
                    Event::PlaybackRestart | Event::PropertyChange { .. } | Event::Other { .. } => {
                    }
                    Event::Shutdown => {
                        return Step::Failed("preview playback core shut down".to_string());
                    }
                }
            }
            if Instant::now() >= deadline {
                return Step::Failed("timed out loading preview source".to_string());
            }
            channels.wake.wait_timeout(STEP_WAIT);
        }
    }

    fn configure_rotation(&self) -> Result<(), String> {
        let mut properties = ObservedProperties::default();
        if let Some(node) = self.mpv.get_property_node("track-list") {
            properties.apply("track-list", node);
        }
        if let Some(node) = self.mpv.get_property_node("vid") {
            properties.apply("vid", node);
        }
        if let Some(node) = self.mpv.get_property_node("video-params") {
            properties.apply("video-params", node);
        }
        let filter = RotationPlan::new(observed_video_rotation(&properties), NativeRotation::None)
            .filter_string()
            .unwrap_or("");
        self.mpv
            .set_property_string("vf", filter)
            .map_err(|error| format!("preview rotation filter failed: {error}"))
    }

    fn render_into(&self, layout: FrameLayout, buffer: &mut RenderBuffer) -> Result<(), String> {
        self.render_context
            .render(
                layout.width_i32(),
                layout.height_i32(),
                buffer,
                layout.stride_usize(),
            )
            .map_err(|error| format!("preview frame render failed: {error}"))
    }

    fn consume_initial_frame(
        &mut self,
        layout: FrameLayout,
        buffer: &mut RenderBuffer,
        channels: &WorkerChannels,
    ) -> Step<()> {
        let deadline = Instant::now() + FRAME_TIMEOUT;
        loop {
            match poll_control(channels) {
                Control::Continue => {}
                Control::Newer(newer) => return Step::Newer(newer),
                Control::Stop => return Step::Stopped,
            }
            while let Some(event) = self.mpv.next_event(0.0) {
                match event {
                    Event::EndFile { error, .. } if error != 0 => {
                        return Step::Failed(format!(
                            "preview load failed: {}",
                            error_string(error)
                        ));
                    }
                    Event::Log {
                        level,
                        prefix,
                        text,
                    } => log_mpv(&level, &prefix, &text),
                    Event::Shutdown => {
                        return Step::Failed("preview playback core shut down".to_string());
                    }
                    _ => {}
                }
            }
            if self.render_context.update() & render_update_frame_flag() != 0 {
                if let Err(error) = self.render_into(layout, buffer) {
                    return Step::Failed(error);
                }
                return Step::Done(());
            }
            if Instant::now() >= deadline {
                return Step::Failed("timed out decoding preview frame".to_string());
            }
            channels.wake.wait_timeout(STEP_WAIT);
        }
    }

    fn drain_pre_seek_updates(
        &mut self,
        layout: FrameLayout,
        buffer: &mut RenderBuffer,
        channels: &WorkerChannels,
    ) -> Step<()> {
        loop {
            match poll_control(channels) {
                Control::Continue => {}
                Control::Newer(newer) => return Step::Newer(newer),
                Control::Stop => return Step::Stopped,
            }
            while let Some(event) = self.mpv.next_event(0.0) {
                match event {
                    Event::EndFile { error, .. } if error != 0 => {
                        return Step::Failed(format!(
                            "preview seek failed: {}",
                            error_string(error)
                        ));
                    }
                    Event::Log {
                        level,
                        prefix,
                        text,
                    } => log_mpv(&level, &prefix, &text),
                    Event::Shutdown => {
                        return Step::Failed("preview playback core shut down".to_string());
                    }
                    _ => {}
                }
            }
            if self.render_context.update() & render_update_frame_flag() == 0 {
                return Step::Done(());
            }
            if let Err(error) = self.render_into(layout, buffer) {
                return Step::Failed(error);
            }
        }
    }

    fn capture_at(
        &mut self,
        target_secs: f64,
        layout: FrameLayout,
        channels: &WorkerChannels,
    ) -> Step<PreviewFrame> {
        let mut buffer = match RenderBuffer::new_zeroed(layout.frame_bytes(), SW_ALIGNMENT) {
            Ok(buffer) => buffer,
            Err(error) => {
                return Step::Failed(format!("preview frame buffer allocation failed: {error}"));
            }
        };
        if self.pending_initial_frame {
            match self.consume_initial_frame(layout, &mut buffer, channels) {
                Step::Done(()) => {
                    self.pending_initial_frame = false;
                }
                Step::Newer(newer) => return Step::Newer(newer),
                Step::Stopped => return Step::Stopped,
                Step::Failed(error) => return Step::Failed(error),
            }
        }
        match self.drain_pre_seek_updates(layout, &mut buffer, channels) {
            Step::Done(()) => {}
            Step::Newer(newer) => return Step::Newer(newer),
            Step::Stopped => return Step::Stopped,
            Step::Failed(error) => return Step::Failed(error),
        }
        let target = format!("{target_secs:.3}");
        if let Err(error) = self.mpv.command(&["seek", &target, "absolute+keyframes"]) {
            return Step::Failed(format!("preview seek failed: {error}"));
        }
        let deadline = Instant::now() + FRAME_TIMEOUT;
        let mut gate = SeekCaptureGate::default();
        loop {
            match poll_control(channels) {
                Control::Continue => {}
                Control::Newer(newer) => return Step::Newer(newer),
                Control::Stop => return Step::Stopped,
            }
            while let Some(event) = self.mpv.next_event(0.0) {
                match event {
                    Event::PlaybackRestart => gate.note_restart(),
                    Event::EndFile { error, .. } if error != 0 => {
                        return Step::Failed(format!(
                            "preview seek failed: {}",
                            error_string(error)
                        ));
                    }
                    Event::Log {
                        level,
                        prefix,
                        text,
                    } => log_mpv(&level, &prefix, &text),
                    Event::Shutdown => {
                        return Step::Failed("preview playback core shut down".to_string());
                    }
                    _ => {}
                }
            }
            let update_flags = self.render_context.update();
            if update_flags & render_update_frame_flag() != 0 {
                let info = match self.render_context.next_frame_info() {
                    Ok(info) => info,
                    Err(error) => return Step::Failed(error),
                };
                match gate.note_update(update_flags, info) {
                    FrameUpdateAction::DiscardStale => {
                        if let Err(error) = self.render_into(layout, &mut buffer) {
                            return Step::Failed(error);
                        }
                    }
                    FrameUpdateAction::Pending | FrameUpdateAction::Accept => {}
                }
            }
            if gate.ready() {
                break;
            }
            if Instant::now() >= deadline {
                if gate.frame_ready {
                    break;
                }
                return Step::Failed("timed out decoding preview frame".to_string());
            }
            channels.wake.wait_timeout(STEP_WAIT);
        }
        if let Err(error) = self.render_into(layout, &mut buffer) {
            return Step::Failed(error);
        }
        force_opaque_alpha(buffer.as_mut_slice());
        match compact_preview_frame(layout, buffer.as_slice()) {
            Ok(frame) => Step::Done(frame),
            Err(error) => Step::Failed(error),
        }
    }
}

fn poll_control(channels: &WorkerChannels) -> Control {
    if channels.stop.load(Ordering::Acquire) {
        return Control::Stop;
    }
    let mut newest = None;
    loop {
        match channels.commands.try_recv() {
            Ok(WorkerCommand::Decode(request)) => newest = Some(request),
            #[cfg(test)]
            Ok(WorkerCommand::Batch(requests)) => {
                if let Some(request) = requests.into_iter().last() {
                    newest = Some(request);
                }
            }
            Err(TryRecvError::Disconnected) => return Control::Stop,
            Err(TryRecvError::Empty) => break,
        }
    }
    newest.map_or(Control::Continue, Control::Newer)
}

fn log_mpv(level: &str, prefix: &str, text: &str) {
    if matches!(level, "fatal" | "error" | "warn") {
        tracing::warn!("preview mpv [{level}] {prefix}: {}", text.trim_end());
    } else {
        tracing::debug!("preview mpv [{level}] {prefix}: {}", text.trim_end());
    }
}

pub(crate) fn preview_layout(scale_factor: f32) -> Result<FrameLayout, String> {
    if !scale_factor.is_finite() || scale_factor <= 0.0 {
        return Err("preview scale factor must be finite and positive".to_string());
    }
    let size = RenderTargetSize::from_logical_area(
        PREVIEW_CAPTURE_WIDTH_PX,
        PREVIEW_CAPTURE_HEIGHT_PX,
        scale_factor,
    )
    .map_err(|error| format!("invalid preview target size: {error}"))?;
    FrameLayout::new(size).map_err(|error| format!("invalid preview frame layout: {error}"))
}

fn compact_preview_frame(layout: FrameLayout, buffer: &[u8]) -> Result<PreviewFrame, String> {
    let width = layout.width();
    let height = layout.height();
    let row_bytes = usize::try_from(width)
        .ok()
        .and_then(|width| width.checked_mul(4))
        .ok_or_else(|| "preview frame row size overflow".to_string())?;
    let height_usize =
        usize::try_from(height).map_err(|_| "preview frame height overflow".to_string())?;
    let stride = layout.stride_usize();
    let needed = stride
        .checked_mul(height_usize)
        .ok_or_else(|| "preview frame buffer size overflow".to_string())?;
    if buffer.len() < needed {
        return Err(format!(
            "preview frame buffer is {} bytes, needs {needed}",
            buffer.len()
        ));
    }
    let expected = PreviewFrame::pixel_len(width, height)
        .ok_or_else(|| "preview frame pixel size overflow".to_string())?;
    let mut pixels = Vec::new();
    pixels
        .try_reserve_exact(expected)
        .map_err(|error| format!("preview frame pixel buffer allocation failed: {error}"))?;
    for row in 0..height_usize {
        let start = row
            .checked_mul(stride)
            .ok_or_else(|| "preview frame row offset overflow".to_string())?;
        let end = start
            .checked_add(row_bytes)
            .ok_or_else(|| "preview frame row end overflow".to_string())?;
        let row_slice = buffer
            .get(start..end)
            .ok_or_else(|| "preview frame row out of bounds".to_string())?;
        pixels.extend_from_slice(row_slice);
    }
    if pixels.len() != expected {
        return Err(format!(
            "preview frame pixel length {} does not match {expected}",
            pixels.len()
        ));
    }
    Ok(PreviewFrame {
        width,
        height,
        pixels_bgra: pixels,
    })
}

fn spawn_preview_worker<F>(
    path: String,
    create_engine: F,
) -> Result<(PreviewWorker, async_util::Receiver<PreviewWorkerOutput>), String>
where
    F: FnOnce(Arc<UpdateWake>) -> Result<PreviewEngine, String> + Send + 'static,
{
    let (output_tx, output_rx) = async_util::unbounded::<PreviewWorkerOutput>();
    let (commands_tx, commands_rx) = mpsc::channel::<WorkerCommand>();
    let stop = Arc::new(AtomicBool::new(false));
    let wake = Arc::new(UpdateWake::new());
    let channels = WorkerChannels {
        commands: commands_rx,
        stop: Arc::clone(&stop),
        wake: Arc::clone(&wake),
    };
    let thread = thread::Builder::new()
        .name("vistora-preview-decode".to_string())
        .spawn(move || run_worker_with(path, channels, output_tx, create_engine))
        .map_err(|error| format!("could not start preview worker: {error}"))?;
    Ok((
        PreviewWorker {
            commands: Some(commands_tx),
            stop,
            wake,
            thread: Some(thread),
        },
        output_rx,
    ))
}

fn run_worker_with<F>(
    path: String,
    channels: WorkerChannels,
    output: async_util::Sender<PreviewWorkerOutput>,
    create_engine: F,
) where
    F: FnOnce(Arc<UpdateWake>) -> Result<PreviewEngine, String>,
{
    let mut engine = match create_engine(Arc::clone(&channels.wake)) {
        Ok(engine) => engine,
        Err(error) => {
            tracing::warn!(%error, "native timeline preview engine unavailable");
            return;
        }
    };
    'worker: loop {
        if channels.stop.load(Ordering::Acquire) {
            break;
        }
        let mut next = None;
        loop {
            match channels.commands.try_recv() {
                Ok(WorkerCommand::Decode(request)) => next = Some(request),
                #[cfg(test)]
                Ok(WorkerCommand::Batch(requests)) => {
                    if let Some(request) = requests.into_iter().last() {
                        next = Some(request);
                    }
                }
                Err(TryRecvError::Disconnected) => break 'worker,
                Err(TryRecvError::Empty) => break,
            }
        }
        let mut job = match next {
            Some(job) => job,
            None => match channels.commands.recv() {
                Ok(WorkerCommand::Decode(request)) => request,
                #[cfg(test)]
                Ok(WorkerCommand::Batch(requests)) => {
                    let Some(request) = requests.into_iter().last() else {
                        continue;
                    };
                    request
                }
                Err(_) => break 'worker,
            },
        };
        'jobs: loop {
            let generation = job.generation;
            let time_secs = job.time_secs;
            match engine.process(&path, job, &channels) {
                JobOutcome::Frame(frame) => {
                    let decoded = DecodedPreview {
                        generation,
                        time_secs,
                        frame,
                    };
                    if output
                        .try_send(PreviewWorkerOutput::Frame(decoded))
                        .is_err()
                    {
                        break 'worker;
                    }
                    break 'jobs;
                }
                JobOutcome::Failed(error) => {
                    if output
                        .try_send(PreviewWorkerOutput::Failed { generation, error })
                        .is_err()
                    {
                        break 'worker;
                    }
                    break 'jobs;
                }
                JobOutcome::Superseded(newer) => {
                    job = newer;
                }
                JobOutcome::Stopped => break 'worker,
            }
        }
    }
    drop(engine);
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    use super::*;

    fn wait_for_output(
        receiver: &async_util::Receiver<PreviewWorkerOutput>,
        timeout: Duration,
    ) -> Option<PreviewWorkerOutput> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Ok(output) = receiver.try_recv() {
                return Some(output);
            }
            if Instant::now() >= deadline {
                return None;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn decode_fixture(dir: &std::path::Path) -> Option<std::path::PathBuf> {
        let fixture = dir.join("preview-colors.mp4");
        let status = Command::new("ffmpeg")
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "color=c=black:s=160x90:r=5:d=4",
                "-vf",
                "drawbox=x=0:y=0:w=iw:h=ih:color=red:t=fill:enable='between(t,0.4,1.2)',\
                 drawbox=x=0:y=0:w=iw:h=ih:color=green:t=fill:enable='between(t,2.0,3.2)'",
                "-c:v",
                "mpeg4",
                "-q:v",
                "2",
                "-g",
                "1",
            ])
            .arg(&fixture)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .ok()?;
        status.success().then_some(fixture)
    }

    fn center_pixel(frame: &PreviewFrame) -> (u8, u8, u8, u8) {
        let x = usize::try_from(frame.width / 2).expect("center x");
        let y = usize::try_from(frame.height / 2).expect("center y");
        let index = (y * usize::try_from(frame.width).expect("width") + x) * 4;
        (
            frame.pixels_bgra[index],
            frame.pixels_bgra[index + 1],
            frame.pixels_bgra[index + 2],
            frame.pixels_bgra[index + 3],
        )
    }

    #[test]
    fn seek_capture_gate_rejects_stale_redraw_and_repeat_frames() {
        use super::super::ffi::{
            render_frame_info_present, render_frame_info_redraw, render_frame_info_repeat,
        };
        let redraw = RenderFrameInfo {
            flags: render_frame_info_present() | render_frame_info_redraw(),
        };
        let repeat = RenderFrameInfo {
            flags: render_frame_info_present() | render_frame_info_repeat(),
        };
        let target = RenderFrameInfo {
            flags: render_frame_info_present(),
        };
        let mut gate = SeekCaptureGate::default();
        gate.note_restart();
        assert_eq!(
            gate.note_update(render_update_frame_flag(), redraw),
            FrameUpdateAction::DiscardStale
        );
        assert!(
            !gate.ready(),
            "a stale redraw must not complete seek capture"
        );
        assert_eq!(
            gate.note_update(render_update_frame_flag(), repeat),
            FrameUpdateAction::DiscardStale
        );
        assert!(
            !gate.ready(),
            "a repeated frame must not complete seek capture"
        );
        assert_eq!(classify_frame_update(0, target), FrameUpdateAction::Pending);
        assert_eq!(
            gate.note_update(render_update_frame_flag(), target),
            FrameUpdateAction::Accept
        );
        assert!(
            gate.ready(),
            "a new frame after the restart completes capture"
        );
    }

    #[test]
    fn preview_layout_uses_dynamic_sw_target_and_rejects_bad_scales() {
        let single = preview_layout(1.0).expect("1x layout");
        assert_eq!((single.width(), single.height()), (192, 108));
        assert_eq!(single.stride_u32(), 768);
        assert_eq!(single.frame_bytes(), 192 * 108 * 4);

        let retina = preview_layout(2.0).expect("2x layout");
        assert_eq!((retina.width(), retina.height()), (384, 216));
        assert_eq!(retina.stride_u32(), 1536);
        assert_eq!(retina.frame_bytes(), 384 * 216 * 4);

        assert!(preview_layout(0.0).is_err());
        assert!(preview_layout(-1.0).is_err());
        assert!(preview_layout(f32::NAN).is_err());
        assert!(preview_layout(f32::INFINITY).is_err());
        assert!(preview_layout(f32::MAX).is_err());
    }

    #[test]
    fn preview_mpv_options_keep_output_silent_and_headless() {
        let options: std::collections::HashMap<_, _> =
            PREVIEW_MPV_OPTIONS.iter().copied().collect();
        assert_eq!(options.get("vo"), Some(&"libmpv"));
        assert_eq!(options.get("ao"), Some(&"null"));
        assert_eq!(options.get("mute"), Some(&"yes"));
        assert_eq!(options.get("aid"), Some(&"no"));
        assert_eq!(options.get("sid"), Some(&"no"));
        assert_eq!(options.get("pause"), Some(&"yes"));
        assert_eq!(options.get("hwdec"), Some(&"no"));
        assert_eq!(options.get("video-rotate"), Some(&"no"));
    }

    fn expect_invalid_scale_failure(
        worker: &PreviewWorker,
        receiver: &async_util::Receiver<PreviewWorkerOutput>,
    ) {
        assert!(worker.request(PreviewDecodeRequest {
            generation: 5,
            time_secs: 1.0,
            scale_factor: 0.0,
        }));
        let invalid_scale = wait_for_output(receiver, Duration::from_secs(2))
            .expect("invalid preview scale reports failure");
        match invalid_scale {
            PreviewWorkerOutput::Failed { generation, error } => {
                assert_eq!(generation, 5);
                assert!(
                    error.contains("scale factor"),
                    "invalid scale uses the preview_layout error: {error}"
                );
            }
            PreviewWorkerOutput::Frame(_) => panic!("expected scale failure, got a frame"),
        }
        assert!(
            worker.is_running(),
            "a single invalid-scale request keeps the worker available"
        );
    }

    fn expect_pending_worker_disposes(fixture_path: String) {
        let (mut pending_worker, _pending_receiver) =
            PreviewWorker::spawn(fixture_path).expect("spawn pending preview worker");
        assert!(pending_worker.request(PreviewDecodeRequest {
            generation: 9,
            time_secs: 1.0,
            scale_factor: 1.0,
        }));
        pending_worker.shutdown();
        assert!(!pending_worker.is_running());
    }

    #[test]
    fn preview_worker_decodes_requested_time_and_disposes_cleanly() {
        if super::super::library::MpvLibrary::availability().is_err() {
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let Some(fixture) = decode_fixture(dir.path()) else {
            return;
        };
        let fixture_text = fixture.to_string_lossy().into_owned();
        let (mut worker, receiver) =
            PreviewWorker::spawn(fixture_text).expect("spawn preview worker");
        assert!(worker.is_running(), "worker thread starts alive");

        assert!(worker.request(PreviewDecodeRequest {
            generation: 1,
            time_secs: 2.5,
            scale_factor: 1.0,
        }));
        let green = wait_for_output(&receiver, Duration::from_secs(10))
            .expect("preview worker decodes green frame");
        let PreviewWorkerOutput::Frame(green) = green else {
            panic!("expected decoded frame, got {green:?}");
        };
        assert_eq!(green.generation, 1);
        assert_eq!(green.time_secs, 2.5);
        assert_eq!((green.frame.width, green.frame.height), (192, 108));
        assert_eq!(green.frame.pixels_bgra.len(), 192 * 108 * 4);
        assert!(green.frame.is_valid());
        assert!(green.frame.pixels_bgra.iter().any(|byte| *byte != 0));
        let (b, g, r, a) = center_pixel(&green.frame);
        assert_eq!(a, 255, "decoded preview pixels are opaque");
        assert!(
            g > r.saturating_add(30) && g > b.saturating_add(30),
            "2.5s frame should be green, got BGRA=({b},{g},{r},{a})"
        );

        assert!(worker.request(PreviewDecodeRequest {
            generation: 2,
            time_secs: 0.5,
            scale_factor: 1.0,
        }));
        let red = wait_for_output(&receiver, Duration::from_secs(10))
            .expect("preview worker decodes red frame");
        let PreviewWorkerOutput::Frame(red) = red else {
            panic!("expected decoded frame, got {red:?}");
        };
        assert_eq!(red.generation, 2);
        assert_eq!(red.time_secs, 0.5);
        let (b, g, r, a) = center_pixel(&red.frame);
        assert_eq!(a, 255);
        assert!(
            r > g.saturating_add(30) && r > b.saturating_add(30),
            "0.5s frame should be red, got BGRA=({b},{g},{r},{a})"
        );

        assert!(worker.request_batch(&[
            PreviewDecodeRequest {
                generation: 3,
                time_secs: 2.5,
                scale_factor: 2.0,
            },
            PreviewDecodeRequest {
                generation: 4,
                time_secs: 0.5,
                scale_factor: 2.0,
            },
        ]));
        let newest = wait_for_output(&receiver, Duration::from_secs(10))
            .expect("preview worker decodes newest request");
        let PreviewWorkerOutput::Frame(newest) = newest else {
            panic!("expected newest decoded frame, got {newest:?}");
        };
        assert_eq!(
            newest.generation, 4,
            "newest request replaces the older one"
        );
        assert_eq!(
            (newest.frame.width, newest.frame.height),
            (384, 216),
            "2x capture uses the dynamic layout"
        );
        assert!(
            receiver.try_recv().is_err(),
            "the superseded generation must not also publish a frame"
        );

        expect_invalid_scale_failure(&worker, &receiver);

        worker.shutdown();
        assert!(!worker.is_running(), "shutdown joins the worker thread");
        assert!(receiver.try_recv().is_err());

        expect_pending_worker_disposes(
            dir.path()
                .join("preview-colors.mp4")
                .to_string_lossy()
                .into_owned(),
        );
    }

    #[test]
    fn preview_worker_stops_immediately_when_engine_initialization_fails() {
        let (mut worker, receiver) =
            spawn_preview_worker(String::new(), |_wake| Err("libmpv missing".to_string()))
                .expect("spawn preview worker thread");
        let deadline = Instant::now() + Duration::from_secs(2);
        while worker.is_running() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(
            !worker.is_running(),
            "engine initialization failure exits the worker thread immediately"
        );
        assert!(
            receiver.try_recv().is_err(),
            "no Failed responses are emitted after engine initialization failure"
        );
        worker.shutdown();
    }
}
