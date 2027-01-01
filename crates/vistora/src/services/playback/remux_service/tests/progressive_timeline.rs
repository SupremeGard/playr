use super::*;
use crate::services::playback::remux_service::hardware::GpuBackend;
use crate::services::playback::remux_service::progressive::{
    HIGH_FPS_OUTPUT_CAP, ProgressivePlan, ProgressiveSeekPlan, ProgressiveTimeline,
    clamp_progressive_seek, options_for_metadata,
};

const SDR_48FPS: &str = "\
width=3840
height=2160
color_transfer=bt709
r_frame_rate=48/1
avg_frame_rate=48/1
duration=10355.722000
";

const HDR_24FPS_WIDESCREEN: &str = "\
width=3840
height=1608
color_transfer=smpte2084
r_frame_rate=24000/1001
avg_frame_rate=24000/1001
duration=8889.888000
";

#[test]
fn options_cap_high_fps_sdr_and_keep_hdr_tonemap_for_pq() {
    let sdr = options_for_metadata(&parse_stream_metadata(SDR_48FPS), None);
    assert!(!sdr.hdr, "bt709 SDR must not use zscale/tonemap");
    assert_eq!(sdr.fps_cap, Some(HIGH_FPS_OUTPUT_CAP));
    assert_eq!(HIGH_FPS_OUTPUT_CAP, 24);
    assert!(
        sdr.source_16_9,
        "3840x2160 is exact 16:9 -> fast 1080p scale path"
    );
    assert_eq!(sdr.seek_start_secs, None);

    let hdr = options_for_metadata(&parse_stream_metadata(HDR_24FPS_WIDESCREEN), Some(42.5));
    assert!(hdr.hdr, "PQ source tone-maps");
    assert_eq!(hdr.fps_cap, None, "24 fps source is not capped");
    assert!(
        !hdr.source_16_9,
        "3840x1608 widescreen uses aspect-preserving scale"
    );
    assert_eq!(hdr.seek_start_secs, Some(42.5));
}

#[test]
fn seek_clamp_target_rejects_invalid_and_clamps_to_source_duration() {
    assert_eq!(clamp_progressive_seek(20.0, 120.0), Some(20.0));
    assert_eq!(clamp_progressive_seek(-5.0, 120.0), Some(0.0));
    assert_eq!(clamp_progressive_seek(500.0, 120.0), Some(120.0));
    assert_eq!(clamp_progressive_seek(10.0, 0.0), None);
    assert_eq!(clamp_progressive_seek(10.0, f64::NAN), None);
    assert_eq!(clamp_progressive_seek(f64::NAN, 120.0), None);
    assert_eq!(clamp_progressive_seek(f64::INFINITY, 120.0), None);
}

#[test]
fn timeline_maps_segment_time_and_restart_bumps_generation() {
    let metadata = parse_stream_metadata(SDR_48FPS);
    let options = options_for_metadata(&metadata, None);
    let input = RemuxInput::Local(PathBuf::from("/films/Odyssey.mkv"));
    let mut timeline = ProgressiveTimeline::new(
        input,
        ProgressivePlan::TranscodeAv1,
        options,
        GpuBackend::Cpu,
        metadata,
    );
    assert_eq!(timeline.duration_secs, 10355.722);
    assert!(timeline.awaiting_media);
    assert_eq!(timeline.map_segment_position(12.5), 12.5);

    timeline.observe_snapshot(0.0, Some(1));
    assert!(
        timeline.awaiting_media,
        "loadedmetadata alone keeps waiting"
    );
    timeline.observe_snapshot(0.0, Some(2));
    assert!(!timeline.awaiting_media, "canplay clears the seek latch");

    let restarted = timeline.restart_at(3600.0).expect("valid restart target");
    assert_eq!(restarted.seek_start_secs, Some(3600.0));
    assert_eq!(restarted.fps_cap, Some(HIGH_FPS_OUTPUT_CAP));
    assert!(!restarted.hdr);
    assert_eq!(timeline.seek_generation, 1);
    assert_eq!(timeline.base_secs, 3600.0);
    assert!(timeline.awaiting_media, "new segment waits for media again");
    assert_eq!(timeline.map_segment_position(1.5), 3601.5);
    assert_eq!(
        timeline.map_segment_position(99_999.0),
        timeline.duration_secs,
        "mapping clamps at the source end"
    );
    assert_eq!(timeline.restart_at(f64::NAN), None);
    assert_eq!(
        timeline.seek_generation, 1,
        "invalid restart changes nothing"
    );
}

#[test]
fn timeline_plan_seek_classifies_ignore_end_and_restart() {
    let metadata = parse_stream_metadata(SDR_48FPS);
    let options = options_for_metadata(&metadata, None);
    let input = RemuxInput::Local(PathBuf::from("/films/Odyssey.mkv"));
    let mut timeline = ProgressiveTimeline::new(
        input.clone(),
        ProgressivePlan::TranscodeAv1,
        options,
        GpuBackend::Cpu,
        metadata,
    );
    let duration = timeline.duration_secs;
    assert_eq!(timeline.plan_seek(f64::NAN), ProgressiveSeekPlan::Ignore);
    assert_eq!(timeline.seek_generation, 0);
    assert_eq!(
        timeline.plan_seek(duration),
        ProgressiveSeekPlan::End {
            duration_secs: duration
        }
    );
    assert_eq!(timeline.seek_generation, 0, "end plan does not restart");
    assert_eq!(timeline.base_secs, 0.0);
    assert!(timeline.awaiting_media);

    let planned = timeline.plan_seek(42.5);
    let ProgressiveSeekPlan::Restart {
        target_secs,
        duration_secs,
        options,
        input: planned_input,
        plan,
        backend,
        seek_generation,
    } = planned
    else {
        panic!("in-range seek must plan a restart");
    };
    assert_eq!(target_secs, 42.5);
    assert_eq!(duration_secs, duration);
    assert_eq!(options.seek_start_secs, Some(42.5));
    assert_eq!(planned_input, input);
    assert_eq!(plan, ProgressivePlan::TranscodeAv1);
    assert_eq!(backend, GpuBackend::Cpu);
    assert_eq!(seek_generation, 1);
    assert_eq!(timeline.seek_generation, 1);
    assert_eq!(timeline.base_secs, 42.5);
    assert!(timeline.awaiting_media);

    assert_eq!(
        timeline.plan_seek(duration + 10.0),
        ProgressiveSeekPlan::End {
            duration_secs: duration
        }
    );
    assert_eq!(timeline.seek_generation, 1, "clamped end does not bump");
}
