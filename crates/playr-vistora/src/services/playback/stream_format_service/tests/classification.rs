use super::*;

#[test]
fn classify_embeddable_table() {
    use EmbedCapability::{Embeddable, ExternalOnly, Unknown};

    let cases: &[(&str, EmbedCapability)] = &[
        (
            "https://cdn.example.com/film.mp4?token=1&sig=.mkv",
            Embeddable,
        ),
        ("https://cdn.example.com/Film.MP4#t=10", Embeddable),
        ("https://cdn.example.com/film.m4v", Embeddable),
        ("/home/user/film.m4v", Embeddable),
        (r"C:\Users\playground\Videos\clip.webm", Embeddable),
        ("movie.mov", Embeddable),
        ("movie.ogv", Embeddable),
        ("sound.ogg", Embeddable),
        ("sound.oga", Embeddable),
        ("track.mp3", Embeddable),
        ("track.m4a", Embeddable),
        ("track.aac", Embeddable),
        ("track.opus", Embeddable),
        ("track.wav", Embeddable),
        ("track.flac", Embeddable),
        ("https://cdn.example.com/live.m3u8?sig=abc", Embeddable),
        ("http://127.0.0.1:3347/Sintel.mp4", Embeddable),
        ("http://127.0.0.1:3347/My%20Film%2Emp4", Embeddable),
        ("  https://cdn.example.com/trimmed.mp4  ", Embeddable),
        ("movie.mkv", ExternalOnly),
        ("movie.avi", ExternalOnly),
        ("movie.ts", ExternalOnly),
        ("movie.m2ts", ExternalOnly),
        ("movie.mts", ExternalOnly),
        ("movie.flv", ExternalOnly),
        ("movie.wmv", ExternalOnly),
        ("movie.mpg", ExternalOnly),
        ("movie.mpeg", ExternalOnly),
        ("https://cdn.example.com/manifest.mpd?token=1", ExternalOnly),
        ("song.wma", ExternalOnly),
        ("https://cdn.example.com/FILM.MKV?x=1", ExternalOnly),
        ("http://127.0.0.1:3347/Sintel.mkv", ExternalOnly),
        ("magnet:?xt=urn:btih:abc&dn=film.mp4", Unknown),
        ("MAGNET:?xt=urn:btih:abc&dn=film.mkv", Unknown),
        ("https://www.youtube.com/watch?v=abc123", Unknown),
        ("https://example.com/watch?v=film.mp4", Unknown),
        ("https://cdn.example.com/stream/12345", Unknown),
        ("http://127.0.0.1:3347/media", Unknown),
        ("Sintel", Unknown),
        ("Sintel.2010", Unknown),
        ("https://example.com/poster.jpg", Unknown),
        ("https://example.com/movie.torrent", Unknown),
        ("movie.", Unknown),
        ("https://example.com/movie.mp4/", Unknown),
        ("", Unknown),
        ("   ", Unknown),
    ];
    for (target, expected) in cases {
        assert_eq!(classify_embeddable(target), *expected, "target: {target:?}");
    }
}

#[test]
fn every_direct_media_extension_is_classified() {
    let extensions = [
        ".mp4", ".m4v", ".mkv", ".webm", ".ogv", ".mov", ".avi", ".flv", ".ts", ".m2ts", ".mpg",
        ".mpeg", ".m3u8", ".mpd", ".mp3", ".m4a", ".aac", ".flac", ".ogg", ".opus", ".wav", ".wma",
    ];
    for ext in extensions {
        let target = format!("https://cdn.example.com/file{ext}?token=1");
        assert_ne!(
            classify_embeddable(&target),
            EmbedCapability::Unknown,
            "extension: {ext}"
        );
    }
}

#[test]
fn container_descriptors_have_unique_extensions_and_mime_types() {
    let mut extensions = std::collections::BTreeSet::new();
    for container in CONTAINER_DESCRIPTORS {
        assert!(
            extensions.insert(container.extension),
            "duplicate container extension: {}",
            container.extension
        );
        assert!(
            !container.mime.is_empty(),
            "empty MIME type for container: {}",
            container.extension
        );
    }
}

#[test]
fn browser_playable_container_accepts_ext_path_and_mime() {
    for playable in [
        "mp4",
        ".MP4",
        "webm",
        "video/mp4",
        "audio/mpeg",
        "audio/mp4",
        "application/vnd.apple.mpegurl",
        "application/x-mpegURL; charset=utf-8",
        "https://cdn.example.com/a.m3u8?sig=1",
        r"C:\Videos\a.mov",
    ] {
        assert!(
            is_browser_playable_container(playable),
            "playable: {playable:?}"
        );
    }
    for not_playable in [
        "mkv",
        ".mkv",
        "video/x-matroska",
        "video/mpeg",
        "mpd",
        "",
        "   ",
        "https://www.youtube.com/watch?v=abc.mp4",
    ] {
        assert!(
            !is_browser_playable_container(not_playable),
            "not playable: {not_playable:?}"
        );
    }
}

#[test]
fn mime_for_maps_common_containers() {
    let cases: &[(&str, Option<&str>)] = &[
        ("https://cdn.example.com/a.mp4?token=1", Some("video/mp4")),
        ("https://cdn.example.com/A.MKV", Some("video/x-matroska")),
        ("/home/user/a.mov", Some("video/quicktime")),
        ("a.webm", Some("video/webm")),
        ("a.ogv", Some("video/ogg")),
        ("a.ogg", Some("audio/ogg")),
        ("a.m3u8", Some("application/vnd.apple.mpegurl")),
        ("a.mpd", Some("application/dash+xml")),
        ("a.mp3", Some("audio/mpeg")),
        ("a.m4a", Some("audio/mp4")),
        ("a.aac", Some("audio/aac")),
        ("a.flac", Some("audio/flac")),
        ("a.wav", Some("audio/wav")),
        ("a.avi", Some("video/x-msvideo")),
        ("a.ts", Some("video/mp2t")),
        ("a.wmv", Some("video/x-ms-wmv")),
        ("video/mp4", Some("video/mp4")),
        ("https://example.com/watch?v=abc", None),
        ("magnet:?xt=urn:btih:abc&dn=a.mp4", None),
        ("", None),
    ];
    for (target, expected) in cases {
        assert_eq!(mime_for(target), *expected, "target: {target:?}");
    }
}

#[test]
fn embed_plan_table() {
    let cases: &[(&str, EmbedPlan)] = &[
        (
            "https://cdn.example.com/film.mp4?token=1",
            EmbedPlan::Direct,
        ),
        ("https://cdn.example.com/film.webm", EmbedPlan::Direct),
        ("https://cdn.example.com/live.m3u8", EmbedPlan::Direct),
        ("/home/user/film.mp4", EmbedPlan::Direct),
        (r"C:\Users\playground\Videos\clip.webm", EmbedPlan::Direct),
        ("http://127.0.0.1:3347/Sintel.mp4", EmbedPlan::Direct),
        ("/home/user/film.mkv", EmbedPlan::RemuxCandidate),
        ("movie.MKV", EmbedPlan::RemuxCandidate),
        (r"C:\Videos\Film.mkv", EmbedPlan::RemuxCandidate),
        (
            "http://127.0.0.1:3347/Sintel.mkv",
            EmbedPlan::RemuxCandidate,
        ),
        (
            "http://127.0.0.1:3347/My%20Film%2Emkv",
            EmbedPlan::RemuxCandidate,
        ),
        ("/home/user/film.ts", EmbedPlan::RemuxCandidate),
        ("movie.m2ts", EmbedPlan::RemuxCandidate),
        ("movie.mts", EmbedPlan::RemuxCandidate),
        (
            "https://cdn.example.com/film.ts?sig=1",
            EmbedPlan::RemuxCandidate,
        ),
        ("/home/user/film.avi", EmbedPlan::ExternalOnly),
        ("movie.wmv", EmbedPlan::ExternalOnly),
        ("movie.flv", EmbedPlan::ExternalOnly),
        ("movie.mpg", EmbedPlan::ExternalOnly),
        ("movie.mpeg", EmbedPlan::ExternalOnly),
        (
            "https://cdn.example.com/manifest.mpd",
            EmbedPlan::ExternalOnly,
        ),
        ("http://127.0.0.1:3347/Sintel.avi", EmbedPlan::ExternalOnly),
        ("magnet:?xt=urn:btih:abc&dn=film.mkv", EmbedPlan::Unknown),
        ("https://www.youtube.com/watch?v=abc123", EmbedPlan::Unknown),
        ("https://example.com/watch?v=film.mp4", EmbedPlan::Unknown),
        ("http://127.0.0.1:3347/media", EmbedPlan::Unknown),
        ("Sintel", EmbedPlan::Unknown),
        ("", EmbedPlan::Unknown),
    ];
    for (target, expected) in cases {
        assert_eq!(embed_plan(target), *expected, "target: {target:?}");
    }
}

#[test]
fn known_container_token_only_for_known_containers() {
    let cases: &[(&str, Option<&str>)] = &[
        ("https://cdn.example.com/Film.MP4?token=1", Some("mp4")),
        ("/home/user/film.mkv", Some("mkv")),
        ("http://127.0.0.1:3347/Sintel.avi", Some("avi")),
        ("track.mp3", Some("mp3")),
        ("video/mp4", Some("mp4")),
        ("https://www.youtube.com/watch?v=abc123", None),
        ("https://cdn.example.com/stream/12345", None),
        ("magnet:?xt=urn:btih:abc&dn=film.mp4", None),
        ("Sintel", None),
        ("https://example.com/poster.jpg", None),
        ("", None),
    ];
    for (target, expected) in cases {
        assert_eq!(
            known_container_token(target).as_deref(),
            *expected,
            "target: {target:?}"
        );
    }
}
