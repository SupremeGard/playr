use super::*;

fn map(entries: &[(&str, NodeValue)]) -> NodeValue {
    NodeValue::Map(
        entries
            .iter()
            .map(|(key, value)| ((*key).to_string(), value.clone()))
            .collect(),
    )
}

fn track(kind: &str, id: i64) -> NodeValue {
    map(&[
        ("type", NodeValue::String(kind.to_string())),
        ("id", NodeValue::Int(id)),
    ])
}

#[test]
fn parse_tracks_enriches_metadata_and_selected_state() {
    let node = NodeValue::Array(vec![
        map(&[
            ("type", NodeValue::String("video".to_string())),
            ("id", NodeValue::Int(1)),
            ("codec", NodeValue::String("h264".to_string())),
            ("w", NodeValue::Int(1920)),
            ("h", NodeValue::Int(1080)),
            ("rotate", NodeValue::Int(90)),
            ("demux-rotation", NodeValue::Int(270)),
            ("selected", NodeValue::Flag(true)),
        ]),
        map(&[
            ("type", NodeValue::String("audio".to_string())),
            ("id", NodeValue::Int(2)),
            ("title", NodeValue::String(" Commentary ".to_string())),
            ("lang", NodeValue::String("eng".to_string())),
            ("codec", NodeValue::String("ac3".to_string())),
            (
                "external-filename",
                NodeValue::String("/tmp/commentary.ac3".to_string()),
            ),
            ("albumart", NodeValue::Flag(false)),
        ]),
        map(&[
            ("type", NodeValue::String("sub".to_string())),
            ("id", NodeValue::Int(3)),
            ("title", NodeValue::String("English".to_string())),
            ("lang", NodeValue::String("eng".to_string())),
            ("codec", NodeValue::String("subrip".to_string())),
            ("selected", NodeValue::Flag(true)),
        ]),
        map(&[
            ("type", NodeValue::String("video".to_string())),
            ("id", NodeValue::Int(4)),
            ("albumart", NodeValue::Flag(true)),
            ("w", NodeValue::Int(600)),
            ("h", NodeValue::Int(600)),
        ]),
        track("unknown", 9),
    ]);
    let tracks = parse_tracks(Some(&node), Some(1), Some(2), Some(3));
    assert_eq!(tracks.len(), 4);
    assert_eq!(tracks[0].id, TrackId(1));
    assert_eq!(tracks[0].kind, TrackKind::Video);
    assert_eq!(tracks[0].width, Some(1920));
    assert_eq!(tracks[0].height, Some(1080));
    assert_eq!(
        tracks[0].rotation,
        Some(270),
        "track metadata prefers demux-rotation over the legacy rotate field"
    );
    assert!(tracks[0].selected);
    assert_eq!(tracks[1].language.as_deref(), Some("eng"));
    assert_eq!(tracks[1].title.as_deref(), Some("Commentary"));
    assert_eq!(tracks[1].codec.as_deref(), Some("ac3"));
    assert_eq!(
        tracks[1].external_path.as_deref(),
        Some("/tmp/commentary.ac3")
    );
    assert!(tracks[1].selected, "active audio id selects the track");
    assert!(!tracks[1].albumart);
    assert!(tracks[2].selected);
    assert!(tracks[3].albumart);
    assert!(!tracks[3].selected);
    assert_eq!(
        parse_tracks(None, None, None, None),
        Vec::<PlayerTrack>::new()
    );
}

#[test]
fn parse_chapters_sorts_dedupes_and_falls_back_titles() {
    let node = NodeValue::Array(vec![
        map(&[
            ("title", NodeValue::String("Part Two".to_string())),
            ("time", NodeValue::Float(300.0)),
        ]),
        map(&[
            ("title", NodeValue::String("Opening".to_string())),
            ("time", NodeValue::Float(0.0)),
        ]),
        map(&[
            ("title", NodeValue::String("Duplicate".to_string())),
            ("time", NodeValue::Float(300.0)),
        ]),
        map(&[("time", NodeValue::Float(12.5))]),
        map(&[("title", NodeValue::String("Bad".to_string()))]),
        map(&[("time", NodeValue::Float(-1.0))]),
    ]);
    let chapters = parse_chapters(Some(&node));
    assert_eq!(
        chapters,
        vec![
            ChapterUi {
                start_secs: 0.0,
                title: "Opening".to_string(),
            },
            ChapterUi {
                start_secs: 12.5,
                title: "Chapter 2".to_string(),
            },
            ChapterUi {
                start_secs: 300.0,
                title: "Part Two".to_string(),
            },
        ]
    );
    assert_eq!(parse_chapters(None), Vec::new());
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one fixture exercises every observed property in the cached snapshot"
)]
fn observed_property_cache_extracts_tracks_chapters_and_media_info() {
    let mut properties = ObservedProperties::default();
    properties.apply("time-pos", NodeValue::Float(12.5));
    properties.apply("duration", NodeValue::Float(100.0));
    properties.apply("pause", NodeValue::Flag(false));
    properties.apply("paused-for-cache", NodeValue::Flag(true));
    properties.apply("volume", NodeValue::Float(80.0));
    properties.apply("mute", NodeValue::Flag(true));
    properties.apply("speed", NodeValue::Float(1.5));
    properties.apply("width", NodeValue::Int(1920));
    properties.apply("height", NodeValue::Int(1080));
    properties.apply("aid", NodeValue::Int(2));
    properties.apply("sid", NodeValue::Int(3));
    properties.apply("vid", NodeValue::Int(1));
    properties.apply("file-format", NodeValue::String("matroska".to_string()));
    properties.apply("file-size", NodeValue::Int(12_345_678));
    properties.apply("container-fps", NodeValue::Float(23.976));
    properties.apply("estimated-vf-fps", NodeValue::Float(59.94));
    properties.apply("video-codec", NodeValue::String("h264".to_string()));
    properties.apply("audio-codec", NodeValue::String("aac".to_string()));
    properties.apply("video-format", NodeValue::String("h264".to_string()));
    properties.apply(
        "video-params",
        map(&[("pixelformat", NodeValue::String("yuv420p".to_string()))]),
    );
    properties.apply("video-bitrate", NodeValue::Int(8_000_000));
    properties.apply("audio-bitrate", NodeValue::Int(384_000));
    properties.apply("hwdec-current", NodeValue::String("vaapi".to_string()));
    properties.apply("avsync", NodeValue::Float(-0.012));
    properties.apply("frame-drop-count", NodeValue::Int(3));
    properties.apply("decoder-frame-drop-count", NodeValue::Int(1));
    properties.apply("demuxer-cache-duration", NodeValue::Float(9.5));
    properties.apply("colormatrix", NodeValue::String("bt709".to_string()));
    properties.apply(
        "colormatrix-primaries",
        NodeValue::String("bt709".to_string()),
    );
    properties.apply("colormatrix-gamma", NodeValue::String("pq".to_string()));
    properties.apply(
        "colormatrix-input-range",
        NodeValue::String("limited".to_string()),
    );
    properties.apply(
        "audio-params",
        map(&[
            ("channels", NodeValue::Int(6)),
            ("channel-layout", NodeValue::String("5.1".to_string())),
            ("samplerate", NodeValue::Int(48_000)),
        ]),
    );
    properties.apply(
        "current-tracks/video/decoder",
        NodeValue::String("h264".to_string()),
    );
    properties.apply(
        "track-list",
        NodeValue::Array(vec![
            map(&[
                ("type", NodeValue::String("video".to_string())),
                ("id", NodeValue::Int(1)),
                ("codec", NodeValue::String("h264".to_string())),
                ("w", NodeValue::Int(1920)),
                ("h", NodeValue::Int(1080)),
            ]),
            map(&[
                ("type", NodeValue::String("audio".to_string())),
                ("id", NodeValue::Int(2)),
                ("codec", NodeValue::String("aac".to_string())),
            ]),
        ]),
    );
    properties.apply(
        "chapter-list",
        NodeValue::Array(vec![map(&[
            ("title", NodeValue::String("Opening".to_string())),
            ("time", NodeValue::Float(0.0)),
        ])]),
    );

    let tracks = parse_tracks(
        properties.track_list.as_ref(),
        properties.vid,
        properties.aid,
        properties.sid,
    );
    let chapters = parse_chapters(properties.chapter_list.as_ref());
    let info = properties.media_info(&tracks);
    assert_eq!(properties.time_pos, Some(12.5));
    assert_eq!(properties.duration, Some(100.0));
    assert_eq!(properties.pause, Some(false));
    assert_eq!(properties.volume, Some(80.0));
    assert_eq!(properties.mute, Some(true));
    assert_eq!(properties.speed, Some(1.5));
    assert_eq!(tracks.len(), 2);
    assert_eq!(chapters.len(), 1);
    assert_eq!(chapters[0].title, "Opening");
    assert_eq!(info.container.as_deref(), Some("matroska"));
    assert_eq!(info.video_codec.as_deref(), Some("h264"));
    assert_eq!(info.video_width, Some(1920));
    assert_eq!(info.video_height, Some(1080));
    assert_eq!(info.file_size_bytes, Some(12_345_678));
    assert_eq!(info.video_fps, Some(23.976));
    assert_eq!(info.video_fps_estimated, Some(59.94));
    assert_eq!(info.video_bitrate_bps, Some(8_000_000));
    assert_eq!(
        info.video_pixel_format.as_deref(),
        Some("yuv420p"),
        "color format comes from video-params pixelformat, not video-format codec"
    );
    assert_ne!(info.video_pixel_format.as_deref(), Some("h264"));
    assert_eq!(info.video_color_matrix.as_deref(), Some("bt709"));
    assert_eq!(info.video_color_transfer.as_deref(), Some("pq"));
    assert_eq!(info.video_color_primaries.as_deref(), Some("bt709"));
    assert_eq!(info.video_color_range.as_deref(), Some("limited"));
    assert_eq!(info.video_decoder.as_deref(), Some("h264"));
    assert_eq!(info.video_hwdec.as_deref(), Some("vaapi"));
    assert_eq!(info.audio_codec.as_deref(), Some("aac"));
    assert_eq!(info.audio_channels, Some(6));
    assert_eq!(info.audio_channel_layout.as_deref(), Some("5.1"));
    assert_eq!(info.audio_sample_rate, Some(48_000));
    assert_eq!(info.audio_bitrate_bps, Some(384_000));
    assert_eq!(info.dropped_frames, Some(3));
    assert_eq!(info.decoder_dropped_frames, Some(1));
    assert_eq!(info.buffered_secs, Some(9.5));
    assert_eq!(info.cache_paused, Some(true));
    assert_eq!(info.av_sync_secs, Some(-0.012));

    properties.apply("file-format", NodeValue::None);
    properties.apply("track-list", NodeValue::None);
    assert_eq!(properties.file_format, None);
    assert_eq!(properties.track_list, None);
}

#[test]
fn observed_property_cache_tracks_secondary_sid() {
    assert!(OBSERVED_PROPERTIES.contains(&"secondary-sid"));
    let mut properties = ObservedProperties::default();
    properties.apply("secondary-sid", NodeValue::Int(8));
    assert_eq!(properties.secondary_sid, Some(8));
    properties.apply("secondary-sid", NodeValue::String("no".to_string()));
    assert_eq!(properties.secondary_sid, None);
    properties.apply("secondary-sid", NodeValue::None);
    assert_eq!(properties.secondary_sid, None);
}

#[test]
fn observed_property_cache_tracks_audio_properties() {
    for property in [
        "audio-device-list",
        "audio-device",
        "volume-max",
        "replaygain",
        "audio-channels",
        "audio-spdif",
        "audio-delay",
    ] {
        assert!(
            OBSERVED_PROPERTIES.contains(&property),
            "missing observed property {property}"
        );
    }
    let mut properties = ObservedProperties::default();
    properties.apply(
        "audio-device-list",
        NodeValue::Array(vec![map(&[
            ("name", NodeValue::String("auto".to_string())),
            ("description", NodeValue::String("Autoselect".to_string())),
        ])]),
    );
    properties.apply("audio-device", NodeValue::String("pulse".to_string()));
    properties.apply("volume-max", NodeValue::Float(150.0));
    properties.apply("replaygain", NodeValue::String("track".to_string()));
    properties.apply("audio-channels", NodeValue::String("stereo".to_string()));
    properties.apply("audio-spdif", NodeValue::String("ac3,dts".to_string()));
    properties.apply("audio-delay", NodeValue::Float(-0.05));
    assert!(properties.audio_device_list.is_some());
    assert_eq!(
        properties.audio_device,
        Some(AudioOutputDeviceSelection::Named("pulse".to_string()))
    );
    properties.apply("audio-device", NodeValue::String("auto".to_string()));
    assert_eq!(
        properties.audio_device,
        Some(AudioOutputDeviceSelection::Auto)
    );
    properties.apply("audio-device", NodeValue::String("pulse".to_string()));
    assert_eq!(properties.volume_max, Some(150.0));
    assert_eq!(properties.replaygain.as_deref(), Some("track"));
    assert_eq!(properties.audio_channels.as_deref(), Some("stereo"));
    assert_eq!(properties.audio_spdif.as_deref(), Some("ac3,dts"));
    assert_eq!(properties.audio_delay, Some(-0.05));
    properties.apply("audio-device-list", NodeValue::None);
    properties.apply("audio-device", NodeValue::None);
    assert_eq!(properties.audio_device_list, None);
    assert_eq!(properties.audio_device, None);
}

#[test]
fn parse_audio_device_list_handles_auto_empty_duplicates_and_invalid_nodes() {
    assert_eq!(parse_audio_device_list(None), None);
    assert_eq!(
        parse_audio_device_list(Some(&NodeValue::String("bad".to_string()))),
        None
    );
    assert_eq!(
        parse_audio_device_list(Some(&NodeValue::Array(Vec::new()))),
        Some(Vec::new())
    );
    let node = NodeValue::Array(vec![
        map(&[
            ("name", NodeValue::String("auto".to_string())),
            ("description", NodeValue::String("Autoselect".to_string())),
        ]),
        map(&[
            ("name", NodeValue::String("pulse".to_string())),
            ("description", NodeValue::String("Speakers".to_string())),
            ("driver", NodeValue::String("pulse".to_string())),
        ]),
        map(&[("name", NodeValue::String("pulse".to_string()))]),
        map(&[("description", NodeValue::String("missing name".to_string()))]),
        NodeValue::String("garbage".to_string()),
        map(&[
            ("name", NodeValue::String("  hdmi\n ".to_string())),
            ("description", NodeValue::String(String::new())),
        ]),
    ]);
    let devices = parse_audio_device_list(Some(&node)).expect("device list parsed");
    assert_eq!(
        devices,
        vec![
            AudioOutputDevice {
                name: "auto".to_string(),
                description: "Autoselect".to_string(),
                driver: None,
            },
            AudioOutputDevice {
                name: "pulse".to_string(),
                description: "Speakers".to_string(),
                driver: Some("pulse".to_string()),
            },
            AudioOutputDevice {
                name: "hdmi".to_string(),
                description: String::new(),
                driver: None,
            },
        ]
    );
}

#[test]
fn media_info_prefers_hw_pixel_format_for_vaapi_and_falls_back_to_software_format() {
    let mut properties = ObservedProperties::default();
    properties.apply("video-format", NodeValue::String("h264".to_string()));
    properties.apply("hwdec-current", NodeValue::String("vaapi".to_string()));
    properties.apply(
        "video-params",
        map(&[
            ("pixelformat", NodeValue::String("vaapi".to_string())),
            ("hw-pixelformat", NodeValue::String("nv12".to_string())),
        ]),
    );
    let info = properties.media_info(&[]);
    assert_eq!(
        info.video_pixel_format.as_deref(),
        Some("nv12"),
        "VAAPI surfaces display the rendered hw-pixelformat, never vaapi or h264"
    );
    assert_eq!(
        info.video_hwdec.as_deref(),
        Some("vaapi"),
        "hardware decode row still reports hwdec-current"
    );

    properties.apply(
        "video-params",
        map(&[("pixelformat", NodeValue::String("yuv420p".to_string()))]),
    );
    assert_eq!(
        properties.media_info(&[]).video_pixel_format.as_deref(),
        Some("yuv420p"),
        "software decode reports pixelformat directly"
    );

    properties.apply(
        "video-params",
        map(&[("hw-pixelformat", NodeValue::String("p010".to_string()))]),
    );
    assert_eq!(
        properties.media_info(&[]).video_pixel_format.as_deref(),
        Some("p010"),
        "hw-pixelformat alone still supplies color format"
    );

    properties.apply("video-params", NodeValue::None);
    let info = properties.media_info(&[]);
    assert_eq!(
        info.video_pixel_format, None,
        "absent video-params omits color format instead of reporting the video-format codec"
    );
    assert_eq!(
        info.video_codec.as_deref(),
        Some("h264"),
        "video-format remains a codec fallback when no codec property or track codec exists"
    );
}

#[test]
fn observed_property_cache_reads_direct_video_decoder_path_and_clears_it() {
    assert!(OBSERVED_PROPERTIES.contains(&"current-tracks/video/decoder"));
    assert!(!OBSERVED_PROPERTIES.contains(&"current-tracks"));
    let mut properties = ObservedProperties::default();
    properties.apply(
        "current-tracks/video/decoder",
        NodeValue::String("h264".to_string()),
    );
    let info = properties.media_info(&[]);
    assert_eq!(
        info.video_decoder.as_deref(),
        Some("h264"),
        "direct current-tracks/video/decoder path populates the decoder row"
    );
    assert!(
        info.sanitized().video_decoder.is_some(),
        "decoder survives sanitization into the snapshot model"
    );

    properties.clear_media_metadata();
    assert_eq!(
        properties.media_info(&[]).video_decoder,
        None,
        "decoder clears on source media metadata reset"
    );
    properties.apply("current-tracks/video/decoder", NodeValue::None);
    assert_eq!(properties.media_info(&[]).video_decoder, None);
    properties.apply(
        "current-tracks/video/decoder",
        NodeValue::String("hevc".to_string()),
    );
    assert_eq!(
        properties.media_info(&[]).video_decoder.as_deref(),
        Some("hevc")
    );
}

#[test]
fn observed_property_cache_reports_separate_decoder_and_missing_fields_cleanly() {
    let mut properties = ObservedProperties::default();
    properties.apply("video-codec", NodeValue::String("hevc".to_string()));
    properties.apply("audio-codec", NodeValue::String("opus".to_string()));
    properties.apply("hwdec-current", NodeValue::String("no".to_string()));
    properties.apply("estimated-vf-fps", NodeValue::Float(59.94));
    properties.apply("container-fps", NodeValue::Float(0.0));
    let tracks = vec![
        PlayerTrack {
            id: TrackId(1),
            kind: TrackKind::Video,
            codec: Some("hevc".to_string()),
            width: Some(1920),
            height: Some(1080),
            ..PlayerTrack::default()
        },
        PlayerTrack {
            id: TrackId(2),
            kind: TrackKind::Audio,
            codec: Some("opus".to_string()),
            ..PlayerTrack::default()
        },
    ];
    let info = properties.media_info(&tracks);
    assert_eq!(info.container, None);
    assert_eq!(info.file_size_bytes, None);
    assert_eq!(info.video_codec.as_deref(), Some("hevc"));
    assert_eq!(info.video_width, Some(1920));
    assert_eq!(info.video_height, Some(1080));
    assert_eq!(info.video_fps, None);
    assert_eq!(info.video_fps_estimated, Some(59.94));
    assert_eq!(info.video_decoder, None);
    assert_eq!(info.video_hwdec, None);
    assert_eq!(info.audio_codec.as_deref(), Some("opus"));
    assert_eq!(info.audio_channels, None);
    assert_eq!(info.audio_channel_layout, None);
    assert_eq!(info.cache_paused, None);
}

#[test]
fn observed_property_cache_tracks_file_size_property_and_clears_it() {
    assert!(OBSERVED_PROPERTIES.contains(&"file-size"));
    let mut properties = ObservedProperties::default();
    properties.apply("file-size", NodeValue::Int(4_096));
    assert_eq!(properties.media_info(&[]).file_size_bytes, Some(4_096));
    properties.apply("file-size", NodeValue::None);
    assert_eq!(properties.media_info(&[]).file_size_bytes, None);
    properties.apply("file-size", NodeValue::String("unknown".to_string()));
    assert_eq!(properties.media_info(&[]).file_size_bytes, None);
}

#[test]
fn clear_media_metadata_drops_previous_source_values_before_new_observations() {
    let mut properties = ObservedProperties::default();
    properties.apply("file-format", NodeValue::String("matroska".to_string()));
    properties.apply("file-size", NodeValue::Int(4_096));
    properties.apply("estimated-vf-fps", NodeValue::Float(24.0));
    properties.apply("video-codec", NodeValue::String("h264".to_string()));
    properties.apply("audio-codec", NodeValue::String("aac".to_string()));
    properties.apply("video-format", NodeValue::String("h264".to_string()));
    properties.apply(
        "current-tracks/video/decoder",
        NodeValue::String("h264".to_string()),
    );
    properties.apply("video-bitrate", NodeValue::Int(8_000_000));
    properties.apply("audio-bitrate", NodeValue::Int(384_000));
    properties.apply("hwdec-current", NodeValue::String("vaapi".to_string()));
    properties.apply("paused-for-cache", NodeValue::Flag(true));
    properties.apply("avsync", NodeValue::Float(0.02));
    properties.apply("frame-drop-count", NodeValue::Int(4));
    properties.apply("decoder-frame-drop-count", NodeValue::Int(2));
    properties.apply("demuxer-cache-duration", NodeValue::Float(12.0));
    properties.apply("colormatrix", NodeValue::String("bt709".to_string()));

    properties.clear_media_metadata();
    let info = properties.media_info(&[]);
    assert_eq!(info.container, None);
    assert_eq!(info.file_size_bytes, None);
    assert_eq!(info.video_codec, None);
    assert_eq!(info.video_decoder, None);
    assert_eq!(info.audio_codec, None);
    assert_eq!(info.video_fps_estimated, None);
    assert_eq!(info.video_bitrate_bps, None);
    assert_eq!(info.audio_bitrate_bps, None);
    assert_eq!(
        info.video_hwdec, None,
        "hwdec-current is per-decoder state and clears across source switches"
    );
    assert_eq!(info.cache_paused, None);
    assert_eq!(info.av_sync_secs, None);
    assert_eq!(info.dropped_frames, None);
    assert_eq!(info.decoder_dropped_frames, None);
    assert_eq!(info.buffered_secs, None);
    assert_eq!(info.video_color_matrix, None);

    properties.apply("file-format", NodeValue::String("mp4".to_string()));
    properties.apply("file-size", NodeValue::Int(2_048));
    properties.apply("video-codec", NodeValue::String("av1".to_string()));
    properties.apply("container-fps", NodeValue::Float(30.0));
    properties.apply("hwdec-current", NodeValue::String("cuda".to_string()));
    properties.apply(
        "current-tracks/video/decoder",
        NodeValue::String("dav1d".to_string()),
    );
    let info = properties.media_info(&[]);
    assert_eq!(info.container.as_deref(), Some("mp4"));
    assert_eq!(info.file_size_bytes, Some(2_048));
    assert_eq!(info.video_codec.as_deref(), Some("av1"));
    assert_eq!(info.video_fps, Some(30.0));
    assert_eq!(info.video_decoder.as_deref(), Some("dav1d"));
    assert_eq!(info.video_hwdec.as_deref(), Some("cuda"));
    assert_eq!(info.audio_codec, None);
}
