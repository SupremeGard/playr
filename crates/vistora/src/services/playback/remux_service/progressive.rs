use std::fmt;
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(test)]
use std::sync::mpsc;
use std::time::Duration;

use super::super::loopback_http;
#[cfg(test)]
use super::super::worker_join::GatedJoinProbe;
use super::super::worker_join::WorkerJoin;
use super::commands::H264_SCALE_FILTER;
use super::hardware::{self, BackendSelection, GpuBackend};
use super::{CodecProbe, RemuxCancel, RemuxInput, StreamMetadata};
use crate::services::error::{Result, ServiceError};

mod crop;
mod server;
mod timeline;
pub(crate) use crop::{VideoCropInsets, detect_baked_crop};
#[cfg(test)]
pub(crate) use timeline::HIGH_FPS_OUTPUT_CAP;
#[cfg(test)]
pub(crate) use timeline::VideoCrop;
#[cfg(test)]
pub(crate) use timeline::clamp_progressive_seek;
pub(crate) use timeline::{
    ProgressiveOptions, ProgressiveSeekPlan, ProgressiveTimeline, options_for_metadata,
};

const DAV1D_MAX_FRAME_DELAY: &str = "12";
const HDR_TONEMAP_FILTER: &str = "zscale=t=linear:npl=100,format=gbrpf32le,zscale=p=bt709,tonemap=hable:desat=0,zscale=t=bt709:m=bt709:r=tv,format=yuv420p";
const SDR_FORMAT_FILTER: &str = "format=yuv420p";
const FRAGMENT_DURATION_US: &str = "500000";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProgressivePlan {
    CopyH264,
    TranscodeAv1,
    TranscodeVp9,
    TranscodeHevc,
}

impl ProgressivePlan {
    pub(crate) const fn extension(self) -> &'static str {
        match self {
            Self::CopyH264 | Self::TranscodeAv1 | Self::TranscodeVp9 | Self::TranscodeHevc => "mp4",
        }
    }

    pub(crate) const fn mime(self) -> &'static str {
        match self {
            Self::CopyH264 | Self::TranscodeAv1 | Self::TranscodeVp9 | Self::TranscodeHevc => {
                "video/mp4"
            }
        }
    }

    pub(crate) const fn transcodes_video(self) -> bool {
        !matches!(self, Self::CopyH264)
    }
}

#[must_use]
pub(crate) fn progressive_plan(probe: &CodecProbe) -> Option<ProgressivePlan> {
    let video = probe
        .video
        .as_deref()
        .map(str::trim)
        .filter(|video| !video.is_empty())?;
    if video.eq_ignore_ascii_case("av1") {
        Some(ProgressivePlan::TranscodeAv1)
    } else if video.eq_ignore_ascii_case("vp9") {
        Some(ProgressivePlan::TranscodeVp9)
    } else if video.eq_ignore_ascii_case("hevc") || video.eq_ignore_ascii_case("h265") {
        Some(ProgressivePlan::TranscodeHevc)
    } else if video.eq_ignore_ascii_case("h264") {
        Some(ProgressivePlan::CopyH264)
    } else {
        None
    }
}

const FAST_SCALE_16_9: &str = "scale=1920:1080:flags=fast_bilinear";

#[must_use]
pub(crate) fn options_for_input(
    input: &RemuxInput,
    metadata: &StreamMetadata,
    cancel: Option<&RemuxCancel>,
) -> ProgressiveOptions {
    let mut options = options_for_metadata(metadata, None);
    options.crop = detect_baked_crop(input, metadata, cancel);
    options
}

fn progressive_filter(options: ProgressiveOptions) -> String {
    let mut filter = String::new();
    if let Some(cap) = options.fps_cap.filter(|cap| *cap > 0) {
        let _ = std::fmt::Write::write_fmt(&mut filter, format_args!("fps={cap},"));
    }
    if let Some(crop) = options.crop {
        let _ = std::fmt::Write::write_fmt(
            &mut filter,
            format_args!("crop={}:{}:{}:{},", crop.width, crop.height, crop.x, crop.y),
        );
    }
    if options.source_16_9 && options.crop.is_none() {
        filter.push_str(FAST_SCALE_16_9);
    } else {
        filter.push_str(H264_SCALE_FILTER);
    }
    filter.push(',');
    filter.push_str(if options.hdr {
        HDR_TONEMAP_FILTER
    } else {
        SDR_FORMAT_FILTER
    });
    filter
}

#[must_use]
pub(crate) fn progressive_args(
    input: &RemuxInput,
    plan: ProgressivePlan,
    options: ProgressiveOptions,
    backend: GpuBackend,
) -> Vec<String> {
    let mut args = ["-nostdin", "-hide_banner", "-loglevel", "error"]
        .map(str::to_string)
        .to_vec();
    if plan == ProgressivePlan::TranscodeAv1 {
        args.extend(
            [
                "-max_frame_delay",
                DAV1D_MAX_FRAME_DELAY,
                "-c:v",
                "libdav1d",
            ]
            .map(str::to_string),
        );
    }
    if let Some(seek) = options
        .seek_start_secs
        .filter(|seek| seek.is_finite() && *seek >= 0.0)
    {
        args.extend(["-ss".to_string(), format!("{seek:.3}")]);
    }
    args.extend(["-i", &input.argument(), "-map", "0:v:0", "-map", "0:a:0?"].map(str::to_string));
    match plan {
        ProgressivePlan::CopyH264 => {
            args.extend(["-c:v", "copy"].map(str::to_string));
        }
        ProgressivePlan::TranscodeAv1
        | ProgressivePlan::TranscodeVp9
        | ProgressivePlan::TranscodeHevc => {
            args.extend(["-vf".to_string(), progressive_filter(options)]);
            args.extend(hardware::transcode_video_args(backend));
        }
    }
    args.extend(
        [
            "-c:a",
            "aac",
            "-ac",
            "2",
            "-b:a",
            "192k",
            "-movflags",
            "frag_keyframe+empty_moov+default_base_moof",
            "-frag_duration",
            FRAGMENT_DURATION_US,
            "-f",
            "mp4",
            "pipe:1",
        ]
        .map(str::to_string),
    );
    args
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProgressiveEvent {
    Failed(String),
}

pub(crate) struct ProgressiveSession {
    url: String,
    backend: GpuBackend,
    shutdown: Arc<AtomicBool>,
    cancel: RemuxCancel,
    join: Option<WorkerJoin>,
}

impl ProgressiveSession {
    #[must_use]
    pub(crate) fn url(&self) -> &str {
        &self.url
    }

    #[must_use]
    pub(crate) const fn backend(&self) -> GpuBackend {
        self.backend
    }

    pub(crate) fn shutdown(&mut self) {
        self.signal_shutdown();
    }

    fn signal_shutdown(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        self.cancel.cancel();
    }

    #[cfg(test)]
    pub(crate) fn shutdown_and_join(mut self) {
        self.signal_shutdown();
        if let Some(join) = self.join.take() {
            let _ = join.join_blocking();
        }
    }

    #[cfg(test)]
    pub(crate) fn test_attach_join_probe(&mut self, probe: Arc<GatedJoinProbe>) {
        self.join
            .as_mut()
            .expect("progressive stream thread active")
            .attach_probe(probe);
    }
}

impl Drop for ProgressiveSession {
    fn drop(&mut self) {
        self.signal_shutdown();
        if let Some(join) = self.join.take() {
            join.retire("vistora-progressive-reaper", log_progressive_panic);
        }
    }
}

fn log_progressive_panic(panicked: bool) {
    if panicked {
        tracing::debug!("progressive stream thread panicked");
    }
}

impl fmt::Debug for ProgressiveSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProgressiveSession")
            .field("url", &"<loopback capability redacted>")
            .field("backend", &self.backend.label())
            .field("shutdown", &self.shutdown.load(Ordering::Relaxed))
            .field("cancel", &self.cancel)
            .field("join", &self.join.as_ref().map(|_| "<thread>"))
            .finish()
    }
}

#[cfg(test)]
pub(crate) struct ProgressiveStart {
    pub(crate) session: ProgressiveSession,
    pub(crate) events: mpsc::Receiver<ProgressiveEvent>,
}

pub(crate) struct ProgressiveStartRequest {
    pub(crate) input: RemuxInput,
    pub(crate) plan: ProgressivePlan,
    pub(crate) options: ProgressiveOptions,
    pub(crate) cancel: RemuxCancel,
}

pub(super) type ProgressiveEventSink = Box<dyn Fn(ProgressiveEvent) + Send + 'static>;

#[cfg(all(test, feature = "vistora-tests"))]
std::thread_local! {
    static LAST_START_INPUT: std::cell::RefCell<Option<RemuxInput>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(all(test, feature = "vistora-tests"))]
pub(crate) fn take_last_start_input() -> Option<RemuxInput> {
    LAST_START_INPUT.with(|slot| slot.borrow_mut().take())
}

#[cfg(feature = "vistora-tests")]
pub(crate) struct ScriptedProgressive {
    pub(crate) session: ProgressiveSession,
    pub(crate) input: RemuxInput,
    pub(crate) plan: ProgressivePlan,
    pub(crate) options: ProgressiveOptions,
    pub(crate) metadata: StreamMetadata,
}

#[cfg(feature = "vistora-tests")]
#[must_use]
pub(crate) fn scripted_progressive() -> ScriptedProgressive {
    ScriptedProgressive {
        session: ProgressiveSession {
            url: "http://127.0.0.1:1/s/scripted/stream.mp4".to_string(),
            backend: GpuBackend::Cpu,
            shutdown: Arc::new(AtomicBool::new(false)),
            cancel: RemuxCancel::new(),
            join: None,
        },
        input: RemuxInput::Url("http://127.0.0.1:1/never.mkv".to_string()),
        plan: ProgressivePlan::CopyH264,
        options: ProgressiveOptions::default(),
        metadata: StreamMetadata {
            duration_secs: Some(120.0),
            fps: Some(24.0),
            width: Some(1280),
            height: Some(720),
            color_transfer: Some("bt709".to_string()),
        },
    }
}

#[cfg(test)]
pub(crate) fn start_progressive(
    input: RemuxInput,
    plan: ProgressivePlan,
    options: ProgressiveOptions,
    cancel: RemuxCancel,
) -> Result<ProgressiveStart> {
    let (tx, events) = mpsc::channel();
    let session = start_progressive_with_sink(
        ProgressiveStartRequest {
            input,
            plan,
            options,
            cancel,
        },
        move |event| {
            let _ = tx.send(event);
        },
    )?;
    Ok(ProgressiveStart { session, events })
}

#[cfg(test)]
pub(crate) fn start_progressive_with_backend(
    input: RemuxInput,
    plan: ProgressivePlan,
    options: ProgressiveOptions,
    backend: GpuBackend,
    cancel: RemuxCancel,
) -> Result<ProgressiveStart> {
    let (tx, events) = mpsc::channel();
    let session = start_progressive_with_backend_sink(
        ProgressiveStartRequest {
            input,
            plan,
            options,
            cancel,
        },
        backend,
        move |event| {
            let _ = tx.send(event);
        },
    )?;
    Ok(ProgressiveStart { session, events })
}

pub(crate) fn start_progressive_with_sink(
    request: ProgressiveStartRequest,
    sink: impl Fn(ProgressiveEvent) + Send + 'static,
) -> Result<ProgressiveSession> {
    let selection = if request.plan.transcodes_video() {
        hardware::select_encode_backend()
    } else {
        BackendSelection::cpu("H.264 copy (no encoder)")
    };
    start_progressive_with_selection(request, selection, sink)
}

pub(crate) fn start_progressive_with_backend_sink(
    request: ProgressiveStartRequest,
    backend: GpuBackend,
    sink: impl Fn(ProgressiveEvent) + Send + 'static,
) -> Result<ProgressiveSession> {
    let selection = BackendSelection {
        backend,
        detail: format!("forced {}", backend.label()),
    };
    start_progressive_with_selection(request, selection, sink)
}

fn start_progressive_with_selection(
    request: ProgressiveStartRequest,
    selection: BackendSelection,
    sink: impl Fn(ProgressiveEvent) + Send + 'static,
) -> Result<ProgressiveSession> {
    let ProgressiveStartRequest {
        input,
        plan,
        options,
        cancel,
    } = request;
    #[cfg(all(test, feature = "vistora-tests"))]
    LAST_START_INPUT.with(|slot| {
        *slot.borrow_mut() = Some(input.clone());
    });
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|error| {
        ServiceError::io_with_context(
            format!("could not bind progressive stream server: {error}"),
            &error,
        )
    })?;
    let port = listener
        .local_addr()
        .map_err(|error| {
            ServiceError::io_with_context(
                format!("could not read progressive stream address: {error}"),
                &error,
            )
        })?
        .port();
    let token = loopback_http::random_token()?;
    let host = format!("127.0.0.1:{port}");
    let url = format!("http://{host}/s/{token}/stream.{}", plan.extension());
    let shutdown = Arc::new(AtomicBool::new(false));
    let backend = selection.backend;
    tracing::info!(
        "progressive stream plan={plan:?} hdr={} seek={:?} fps_cap={:?} crop={:?} backend={} detail={}",
        options.hdr,
        options.seek_start_secs,
        options.fps_cap,
        options.crop,
        backend.label(),
        selection.detail
    );
    let config = server::Config {
        listener,
        host,
        token,
        input,
        plan,
        options,
        backend,
        cancel: cancel.clone(),
        shutdown: Arc::clone(&shutdown),
        events: Box::new(sink),
    };
    let join = std::thread::Builder::new()
        .name("vistora-progressive-stream".to_string())
        .spawn(move || server::run(config))
        .map_err(|error| {
            ServiceError::io_with_context(
                format!("could not start progressive stream thread: {error}"),
                &error,
            )
        })?;
    Ok(ProgressiveSession {
        url,
        backend,
        shutdown,
        cancel,
        join: Some(WorkerJoin::new(join)),
    })
}

pub(super) const fn first_output_timeout() -> Duration {
    Duration::from_secs(30)
}

pub(super) const fn stream_inactivity() -> Duration {
    Duration::from_secs(300)
}

pub(super) const fn queue_chunks() -> usize {
    8
}

pub(super) const fn read_chunk_bytes() -> usize {
    16 * 1024
}
