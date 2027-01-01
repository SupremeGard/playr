use super::*;

#[test]
fn eligibility_requires_h264_and_aac_or_mp3_or_no_audio() {
    let eligible = [
        CodecProbe {
            video: Some("h264".to_string()),
            audio: vec![],
        },
        CodecProbe {
            video: Some("h264".to_string()),
            audio: vec!["aac".to_string()],
        },
        CodecProbe {
            video: Some("h264".to_string()),
            audio: vec!["mp3".to_string()],
        },
        CodecProbe {
            video: Some("h264".to_string()),
            audio: vec!["aac".to_string(), "mp3".to_string()],
        },
    ];
    for probe in &eligible {
        assert!(is_copy_remux_eligible(probe), "eligible: {probe:?}");
    }
    let ineligible = [
        CodecProbe {
            video: Some("hevc".to_string()),
            audio: vec!["aac".to_string()],
        },
        CodecProbe {
            video: Some("av1".to_string()),
            audio: vec![],
        },
        CodecProbe {
            video: Some("mpeg4".to_string()),
            audio: vec!["aac".to_string()],
        },
        CodecProbe {
            video: Some("h264".to_string()),
            audio: vec!["dts".to_string()],
        },
        CodecProbe {
            video: Some("h264".to_string()),
            audio: vec!["aac".to_string(), "ac3".to_string()],
        },
        CodecProbe {
            video: None,
            audio: vec!["aac".to_string()],
        },
        CodecProbe::default(),
    ];
    for probe in &ineligible {
        assert!(!is_copy_remux_eligible(probe), "ineligible: {probe:?}");
    }
}

#[test]
fn parses_ffprobe_default_output() {
    let output = "\
codec_type=video\ncodec_name=h264\ncodec_type=audio\ncodec_name=aac\n\
codec_type=audio\ncodec_name=dts\ncodec_type=subtitle\ncodec_name=ass\n";
    assert_eq!(
        parse_ffprobe_output(output),
        CodecProbe {
            video: Some("h264".to_string()),
            audio: vec!["aac".to_string(), "dts".to_string()],
        }
    );
    assert_eq!(parse_ffprobe_output(""), CodecProbe::default());
    let two_videos = "codec_type=video\ncodec_name=hevc\ncodec_type=video\ncodec_name=mjpeg\n";
    assert_eq!(
        parse_ffprobe_output(two_videos).video.as_deref(),
        Some("hevc")
    );
}

#[test]
fn parses_ffprobe_name_first_output() {
    let output = "\
codec_name=h264\ncodec_type=video\ncodec_name=aac\ncodec_type=audio\n\
codec_name=subrip\ncodec_type=subtitle\n";
    let probe = parse_ffprobe_output(output);
    assert_eq!(
        probe,
        CodecProbe {
            video: Some("h264".to_string()),
            audio: vec!["aac".to_string()],
        }
    );
    assert!(is_copy_remux_eligible(&probe));
    let truncated = "codec_name=hevc\ncodec_type=video\ncodec_name=aac\n";
    assert_eq!(
        parse_ffprobe_output(truncated),
        CodecProbe {
            video: Some("hevc".to_string()),
            audio: Vec::new(),
        }
    );
}

#[test]
fn parses_ffmpeg_stderr_stream_list() {
    let stderr = "\
  Stream #0:0: Video: h264 (High) (yuv420p(progressive)), 1920x1080, 23.98 fps\n\
  Stream #0:1(eng): Audio: aac (LC), 48000 Hz, 5.1(side), fltp, 384 kb/s (default)\n\
  Stream #0:2(fre): Audio: mp3, 48000 Hz, stereo\n\
  Stream #0:3(eng): Subtitle: subrip (srt)\n";
    assert_eq!(
        parse_ffmpeg_stderr(stderr),
        CodecProbe {
            video: Some("h264".to_string()),
            audio: vec!["aac".to_string(), "mp3".to_string()],
        }
    );
    let hevc = "Stream #0:0: Video: hevc (Main 10), yuv420p10le\n\
                Stream #0:1: Audio: dts (DTS-HD MA), 48000 Hz\n";
    let probe = parse_ffmpeg_stderr(hevc);
    assert_eq!(probe.video.as_deref(), Some("hevc"));
    assert_eq!(probe.audio, vec!["dts".to_string()]);
    assert!(!is_copy_remux_eligible(&probe));
    assert_eq!(
        parse_ffmpeg_stderr("no streams here"),
        CodecProbe::default()
    );
}

#[test]
fn parses_ffprobe_chapters_with_title_fallback_and_sorting() {
    use super::{Chapter, parse_ffprobe_chapters};
    let output = "\
[CHAPTER]\nid=1\ntime_base=1/1000\nstart=600000\nstart_time=600.000000\nend=1200000\nend_time=1200.500000\nTAG:title=Main Feature\n[/CHAPTER]\n\
[CHAPTER]\nid=0\ntime_base=1/1000000000\nstart=0\nstart_time=0.000000\nend=600000000\nend_time=600.000000\nTAG:title=Opening Credits\n[/CHAPTER]\n\
[CHAPTER]\nid=2\nstart_time=1200.500000\nend_time=1800.000000\n[/CHAPTER]\n";
    assert_eq!(
        parse_ffprobe_chapters(output),
        vec![
            Chapter {
                start_secs: 0.0,
                title: "Opening Credits".to_string(),
            },
            Chapter {
                start_secs: 600.0,
                title: "Main Feature".to_string(),
            },
            Chapter {
                start_secs: 1200.5,
                title: "Chapter 3".to_string(),
            },
        ]
    );
}

#[test]
fn parses_ffprobe_chapters_order_independent_and_start_fallback() {
    use super::{Chapter, parse_ffprobe_chapters};
    let shuffled = "\
[CHAPTER]\nTAG:title=Shuffled\nend_time=20.000000\nstart=5000\ntime_base=1/1000\nid=0\n[/CHAPTER]\n";
    assert_eq!(
        parse_ffprobe_chapters(shuffled),
        vec![Chapter {
            start_secs: 5.0,
            title: "Shuffled".to_string(),
        }]
    );
    let equals = "[CHAPTER]\nstart_time=1.500000\nTAG:title=Part = One\n[/CHAPTER]\n";
    assert_eq!(parse_ffprobe_chapters(equals)[0].title, "Part = One");
}

#[test]
fn ffprobe_chapters_absent_or_malformed_yield_no_chapters() {
    use super::{Chapter, parse_ffprobe_chapters};
    assert_eq!(parse_ffprobe_chapters(""), Vec::<Chapter>::new());
    assert_eq!(
        parse_ffprobe_chapters("codec_name=h264\ncodec_type=video\n"),
        Vec::<Chapter>::new()
    );
    let malformed = "\
[CHAPTER]\nstart_time=-5.000000\nTAG:title=Negative\n[/CHAPTER]\n\
[CHAPTER]\nstart_time=abc\nTAG:title=Garbage\n[/CHAPTER]\n\
[CHAPTER]\nTAG:title=No Start\n[/CHAPTER]\n\
[CHAPTER]\nstart_time=30.000000\nTAG:title=Unterminated\n";
    assert_eq!(parse_ffprobe_chapters(malformed), Vec::<Chapter>::new());
    let duplicates = "\
[CHAPTER]\nstart_time=10.000000\nTAG:title=First\n[/CHAPTER]\n\
[CHAPTER]\nstart_time=10.000000\nTAG:title=Second\n[/CHAPTER]\n";
    let chapters = parse_ffprobe_chapters(duplicates);
    assert_eq!(chapters.len(), 1);
    assert_eq!(chapters[0].title, "First");
}
