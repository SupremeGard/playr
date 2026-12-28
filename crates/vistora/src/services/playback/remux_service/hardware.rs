use std::process::Command;
use std::sync::OnceLock;
use std::time::Duration;

use playr::backend::subprocess::{self, Bounds, Capture, tail_chars};

const NVIDIA_DEVICE: u32 = 0;
const NVIDIA_PROBE_TIMEOUT: Duration = Duration::from_secs(3);
const NVENC_PROBE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GpuBackend {
    Cpu,
    NvidiaDedicated { device: u32 },
}

impl GpuBackend {
    #[must_use]
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Cpu => "cpu-libx264",
            Self::NvidiaDedicated { device } => match device {
                0 => "nvidia-dedicated-gpu0-nvenc",
                _ => "nvidia-dedicated-nvenc",
            },
        }
    }

    #[must_use]
    pub(crate) const fn cuda_device(self) -> Option<u32> {
        match self {
            Self::Cpu => None,
            Self::NvidiaDedicated { device } => Some(device),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BackendSelection {
    pub(crate) backend: GpuBackend,
    pub(crate) detail: String,
}

impl BackendSelection {
    pub(crate) fn cpu(detail: impl Into<String>) -> Self {
        Self {
            backend: GpuBackend::Cpu,
            detail: detail.into(),
        }
    }
}

pub(crate) fn select_encode_backend() -> BackendSelection {
    static SELECTED_GPU: OnceLock<BackendSelection> = OnceLock::new();
    if let Some(selected) = SELECTED_GPU.get() {
        return selected.clone();
    }
    let detected = detect_dedicated_nvidia();
    let probed = match &detected {
        Ok(_) => probe_nvenc(NVIDIA_DEVICE),
        Err(_) => Ok(()),
    };
    let selected = select_from_probe(detected, probed);
    if selected.backend != GpuBackend::Cpu {
        let _ = SELECTED_GPU.set(selected.clone());
    }
    selected
}

pub(crate) fn select_from_probe(
    detected: Result<String, String>,
    nvenc_probe: Result<(), String>,
) -> BackendSelection {
    let name = match detected {
        Ok(name) => name,
        Err(reason) => return BackendSelection::cpu(reason),
    };
    match nvenc_probe {
        Ok(()) => BackendSelection {
            backend: GpuBackend::NvidiaDedicated {
                device: NVIDIA_DEVICE,
            },
            detail: format!("{name} GPU {NVIDIA_DEVICE} NVENC verified"),
        },
        Err(reason) => {
            BackendSelection::cpu(format!("{name} present but NVENC unavailable: {reason}"))
        }
    }
}

pub(crate) fn detect_dedicated_nvidia() -> Result<String, String> {
    let mut command = Command::new("nvidia-smi");
    command.args(["--query-gpu=index,name", "--format=csv,noheader"]);
    let bounds = Bounds::deadline(
        NVIDIA_PROBE_TIMEOUT,
        Capture::Head(4096),
        Capture::Tail(2048),
    );
    let output = subprocess::run(&mut command, bounds)
        .map_err(|error| format!("nvidia-smi probe failed: {error}"))?;
    if !output.status.success() {
        let tail = tail_chars(&output.stderr, 200);
        return Err(format!(
            "nvidia-smi exited {}: {}",
            output.status,
            tail.trim()
        ));
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let Some((index, name)) = line.split_once(',') else {
            continue;
        };
        if index.trim().parse::<u32>().ok() != Some(NVIDIA_DEVICE) {
            continue;
        }
        let name = name.trim();
        if name.to_ascii_uppercase().starts_with("NVIDIA") {
            return Ok(name.to_string());
        }
    }
    Err("dedicated NVIDIA GPU 0 not found".to_string())
}

pub(crate) fn probe_nvenc(device: u32) -> Result<(), String> {
    let mut command = Command::new("ffmpeg");
    command
        .args([
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=1920x1080:r=24",
            "-frames:v",
            "2",
            "-c:v",
            "h264_nvenc",
            "-gpu",
            &device.to_string(),
            "-preset",
            "p1",
            "-tune",
            "ll",
            "-surfaces",
            "1",
            "-async_depth",
            "1",
            "-bf",
            "0",
            "-pix_fmt",
            "yuv420p",
            "-f",
            "null",
            "-",
        ])
        .env("CUDA_VISIBLE_DEVICES", device.to_string());
    let bounds = Bounds::deadline(NVENC_PROBE_TIMEOUT, Capture::Discard, Capture::Tail(2048));
    let output = subprocess::run(&mut command, bounds)
        .map_err(|error| format!("h264_nvenc probe failed: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    let tail = tail_chars(&output.stderr, 240);
    Err(format!(
        "h264_nvenc probe exited {}: {}",
        output.status,
        tail.trim()
    ))
}

#[must_use]
pub(crate) fn transcode_video_args(backend: GpuBackend) -> Vec<String> {
    match backend {
        GpuBackend::Cpu => [
            "-c:v",
            "libx264",
            "-preset",
            "ultrafast",
            "-crf",
            "23",
            "-pix_fmt",
            "yuv420p",
            "-g",
            "48",
        ]
        .map(str::to_string)
        .to_vec(),
        GpuBackend::NvidiaDedicated { device } => {
            let device = device.to_string();
            [
                "-c:v",
                "h264_nvenc",
                "-gpu",
                device.as_str(),
                "-preset",
                "p1",
                "-tune",
                "ll",
                "-surfaces",
                "1",
                "-async_depth",
                "1",
                "-rc",
                "constqp",
                "-qp",
                "23",
                "-bf",
                "0",
                "-g",
                "48",
                "-pix_fmt",
                "yuv420p",
            ]
            .map(str::to_string)
            .to_vec()
        }
    }
}

#[must_use]
pub(crate) fn backend_env(backend: GpuBackend) -> Option<(&'static str, String)> {
    backend
        .cuda_device()
        .map(|device| ("CUDA_VISIBLE_DEVICES", device.to_string()))
}
