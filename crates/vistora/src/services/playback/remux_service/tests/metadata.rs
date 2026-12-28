use super::*;

#[test]
fn parse_stream_metadata_extracts_sdr_48fps_duration_and_geometry() {
    let output = "\
width=3840
height=2160
color_space=bt709
color_transfer=bt709
color_primaries=bt709
r_frame_rate=48/1
avg_frame_rate=48/1
duration=10355.722000
";
    let metadata = parse_stream_metadata(output);
    assert_eq!(metadata.width, Some(3840));
    assert_eq!(metadata.height, Some(2160));
    assert_eq!(metadata.fps, Some(48.0));
    assert_eq!(metadata.duration_secs, Some(10355.722));
    assert!(
        !metadata.is_hdr(),
        "bt709 SDR must not request HDR tone-map"
    );
    assert_eq!(metadata.color_transfer.as_deref(), Some("bt709"));
}

#[test]
fn parse_stream_metadata_detects_hdr_transfers_and_falls_back_to_r_frame_rate() {
    let pq = "\
width=3840
height=1608
color_transfer=smpte2084
r_frame_rate=24000/1001
avg_frame_rate=0/0
duration=8889.888000
";
    let metadata = parse_stream_metadata(pq);
    assert!(metadata.is_hdr(), "PQ is HDR");
    assert_eq!(metadata.color_transfer.as_deref(), Some("smpte2084"));
    let fps = metadata.fps.expect("fps fallback");
    assert!((fps - 23.976).abs() < 0.01, "fps={fps}");
    assert_eq!(metadata.duration_secs, Some(8889.888));

    let hlg = "color_transfer=arib-std-b67\n";
    assert!(parse_stream_metadata(hlg).is_hdr(), "HLG is HDR");
    let unknown =
        "color_transfer=unknown\nwidth=abc\nheight=720\nduration=-1\navg_frame_rate=0/0\n";
    let metadata = parse_stream_metadata(unknown);
    assert!(!metadata.is_hdr());
    assert_eq!(metadata.width, None);
    assert_eq!(metadata.height, Some(720));
    assert_eq!(metadata.duration_secs, None);
    assert_eq!(metadata.fps, None);
    assert_eq!(parse_stream_metadata(""), StreamMetadata::default());
}
