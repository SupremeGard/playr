use std::time::{Duration, Instant};

use super::super::hardware::{
    GpuBackend, backend_env, select_encode_backend, select_from_probe, transcode_video_args,
};

#[test]
fn dedicated_nvidia_selected_only_when_detected_and_nvenc_probe_succeeds() {
    let selected = select_from_probe(Ok("NVIDIA GeForce GTX 1650".to_string()), Ok(()));
    assert_eq!(
        selected.backend,
        GpuBackend::NvidiaDedicated { device: 0 },
        "dedicated NVIDIA GPU 0 is selected when its probe works"
    );
    assert!(selected.detail.contains("NVIDIA GeForce GTX 1650"));
    assert!(selected.detail.contains("NVENC verified"));
}

#[test]
fn cpu_fallback_reports_exact_blockers_for_missing_gpu_or_failed_probe() {
    let no_gpu = select_from_probe(Err("dedicated NVIDIA GPU 0 not found".to_string()), Ok(()));
    assert_eq!(no_gpu.backend, GpuBackend::Cpu);
    assert!(no_gpu.detail.contains("dedicated NVIDIA GPU 0 not found"));

    let oom = select_from_probe(
        Ok("NVIDIA GeForce GTX 1650".to_string()),
        Err("h264_nvenc probe exited 244: out of memory".to_string()),
    );
    assert_eq!(oom.backend, GpuBackend::Cpu);
    assert!(oom.detail.contains("NVIDIA GeForce GTX 1650"));
    assert!(oom.detail.contains("out of memory"));
    assert!(oom.detail.contains("NVENC unavailable"));
}

#[test]
fn encoder_args_force_dedicated_gpu0_nvenc_and_cpu_fallback() {
    let gpu = GpuBackend::NvidiaDedicated { device: 0 };
    let nvenc = transcode_video_args(gpu);
    let gpu_at = nvenc
        .iter()
        .position(|arg| arg == "-gpu")
        .expect("NVENC must pass -gpu");
    assert_eq!(nvenc.get(gpu_at + 1).map(String::as_str), Some("0"));
    for flag in [
        "h264_nvenc",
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
    ] {
        assert!(
            nvenc.iter().any(|arg| arg == flag),
            "missing {flag:?}: {nvenc:?}"
        );
    }
    assert!(!nvenc.iter().any(|arg| arg == "libx264"));
    assert_eq!(
        backend_env(gpu),
        Some(("CUDA_VISIBLE_DEVICES", "0".to_string()))
    );

    let cpu = transcode_video_args(GpuBackend::Cpu);
    assert!(cpu.iter().any(|arg| arg == "libx264"));
    assert!(cpu.iter().any(|arg| arg == "ultrafast"));
    assert!(!cpu.iter().any(|arg| arg == "h264_nvenc"));
    assert_eq!(backend_env(GpuBackend::Cpu), None);
}

#[test]
fn runtime_probe_is_bounded_and_reports_selected_backend() {
    let started = Instant::now();
    let selected = select_encode_backend();
    assert!(
        started.elapsed() < Duration::from_secs(8),
        "hardware probe must be bounded"
    );
    assert_ne!(selected.detail, "");
    eprintln!(
        "selected encode backend={} detail={}",
        selected.backend.label(),
        selected.detail
    );
    match selected.backend {
        GpuBackend::NvidiaDedicated { device } => assert_eq!(device, 0),
        GpuBackend::Cpu => assert!(selected.detail.len() > 4),
    }
}
