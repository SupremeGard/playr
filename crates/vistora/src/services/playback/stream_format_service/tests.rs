use super::{
    CONTAINER_DESCRIPTORS, EmbedCapability, EmbedPlan, IPC_BACK, IPC_FULLSCREEN, IPC_NEXT_EPISODE,
    IPC_PREV_EPISODE, IPC_SPEED_CYCLE, build_embed_html, classify_embeddable, embed_plan,
    escape_html_attr, escape_html_text, escape_js_string, is_browser_playable_container,
    known_container_token, mime_for,
};

#[test]
fn file_url_paths_decode_roundtrip_and_leave_remote_urls_alone() {
    use super::{file_url_for_path, local_path_from_file_url, mpv_source_path};

    let encoded = file_url_for_path("/films/A B/Episode #1 100%.srt");
    assert_eq!(encoded, "file:///films/A%20B/Episode%20%231%20100%25.srt");
    assert_eq!(
        local_path_from_file_url(&encoded).as_deref(),
        Some("/films/A B/Episode #1 100%.srt")
    );
    assert_eq!(mpv_source_path(&encoded), "/films/A B/Episode #1 100%.srt");
    assert_eq!(
        local_path_from_file_url("file://localhost/tmp/a%20b.srt").as_deref(),
        Some("/tmp/a b.srt")
    );
    assert_eq!(
        local_path_from_file_url("FILE:///tmp/Upper%2fsrt").as_deref(),
        Some("/tmp/Upper/srt")
    );
    for not_local in [
        "http://127.0.0.1:3347/stream.mp4",
        "https://example.com/a.m3u8",
        "file://remote-host/share/a.srt",
        "file:///tmp/bad%2",
        "file:///tmp/bad%ZZ.srt",
        "ordinary.mkv",
    ] {
        assert_eq!(
            local_path_from_file_url(not_local),
            None,
            "not a decodable local file URL: {not_local}"
        );
        assert_eq!(
            mpv_source_path(not_local),
            not_local,
            "mpv receives non-local URLs unchanged: {not_local}"
        );
    }
}

mod bridge;
mod classification;
mod html;
mod integrity;

#[test]
fn embed_html_with_subtitles_injects_track_and_cue_style() {
    use super::{SubtitleTrack, build_embed_html_with_subtitles};
    let track = SubtitleTrack {
        src: "file:///tmp/playr-torrent/x/subtitle.vtt".to_string(),
        lang: Some("en".to_string()),
        label: Some("English".to_string()),
        size_percent: 125,
    };
    let html = build_embed_html_with_subtitles(
        "Sintel",
        "https://cdn.example.com/sintel.mp4",
        Some("video/mp4"),
        Some(&track),
    );
    assert!(
        html.contains(
            "<track kind=\"subtitles\" src=\"file:///tmp/playr-torrent/x/subtitle.vtt\" \
                 srclang=\"en\" label=\"English\" default>"
        ),
        "track element: {html}"
    );
    assert!(html.contains("id=\"wx-sub-style\""), "cue style: {html}");
    assert!(html.contains("font-size:125%"), "cue size: {html}");
    assert!(html.contains("video::cue"), "cue rule: {html}");
    for member in [
        "setSubtitles(enabled)",
        "setSubOffset(sec)",
        "setSubSize(pct)",
        "setControlsInset(px)",
    ] {
        assert!(html.contains(member), "bridge member {member}: {html}");
    }
    assert!(
        html.contains("--wx-controls-inset"),
        "controls inset variable: {html}"
    );
    assert!(html.contains("textTracks"), "textTracks use: {html}");
    assert!(html.contains("subOffset"), "offset state: {html}");
}

#[test]
fn embed_html_subtitle_track_escapes_attributes_and_clamps_size() {
    use super::{SubtitleTrack, build_embed_html_with_subtitles};
    let track = SubtitleTrack {
        src: "file:///tmp/a b\" injected=\"x.vtt".to_string(),
        lang: Some("en\" bad".to_string()),
        label: Some("Bad \"label\"".to_string()),
        size_percent: 0,
    };
    let html = build_embed_html_with_subtitles("T", "https://x.example/a.mp4", None, Some(&track));
    assert!(
        html.contains("&quot;"),
        "quotes must be entity-escaped: {html}"
    );
    assert!(
        !html.contains("\" injected=\"x"),
        "no attribute breakout: {html}"
    );
    assert!(html.contains("font-size:50%"), "size clamped low: {html}");

    let huge = SubtitleTrack {
        size_percent: 9999,
        ..track
    };
    let html = build_embed_html_with_subtitles("T", "https://x.example/a.mp4", None, Some(&huge));
    assert!(html.contains("font-size:300%"), "size clamped high: {html}");
}

#[test]
fn subtitle_track_from_path_encodes_url_copies_language_and_clamps_size() {
    use super::SubtitleTrack;
    use std::path::Path;
    let track = SubtitleTrack::from_path(
        Path::new("/tmp/a b/Sub.vtt"),
        Some("pt-BR".to_string()),
        999,
    );
    assert_eq!(track.src, "file:///tmp/a%20b/Sub.vtt");
    assert_eq!(track.lang.as_deref(), Some("pt-BR"));
    assert_eq!(track.label.as_deref(), Some("pt-BR"));
    assert_eq!(track.size_percent, 300);
    let no_lang = SubtitleTrack::from_path(Path::new("C:\\Videos\\x.vtt"), None, 10);
    assert_eq!(no_lang.src, "file:///C:/Videos/x.vtt");
    assert_eq!(no_lang.lang, None);
    assert_eq!(no_lang.label, None);
    assert_eq!(no_lang.size_percent, 50);
}

#[test]
fn embed_html_without_subtitles_has_no_track_or_cue_style() {
    use super::build_embed_html_with_subtitles;
    let plain = build_embed_html("Sintel", "https://cdn.example.com/sintel.mp4", None);
    let none =
        build_embed_html_with_subtitles("Sintel", "https://cdn.example.com/sintel.mp4", None, None);
    assert_eq!(plain, none, "absent track keeps the legacy page");
    assert!(!plain.contains("<track"), "no track element: {plain}");
    assert!(
        !plain.contains("<style id=\"wx-sub-style\">"),
        "no cue style element (the JS setters stay as no-ops): {plain}"
    );
}
