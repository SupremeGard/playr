use serde_json::json;

use super::*;

fn chosen(files: &[Value], quality: Option<Height>) -> Option<Choice> {
    match choose_file(files, quality)? {
        FileChoice::Playable(choice) => Some(choice),
        FileChoice::TooLarge(choice) => panic!("expected playable, got too large: {choice:?}"),
    }
}

fn too_large(files: &[Value], quality: Option<Height>) -> Choice {
    match choose_file(files, quality) {
        Some(FileChoice::TooLarge(choice)) => choice,
        other => panic!("expected TooLarge, got {other:?}"),
    }
}

#[test]
fn taller_file_wins_and_cap_is_respected() {
    let files = vec![
        json!({"name": "film-240.mp4", "size": "100", "height": "240"}),
        json!({"name": "film-1080.mp4", "size": "500", "height": "1080"}),
        json!({"name": "film.en.srt", "size": "1"}),
        json!({"name": "poster.jpg", "size": "9"}),
    ];

    let best = chosen(&files, None).expect("a video");
    assert_eq!(best.name, "film-1080.mp4");

    let capped = chosen(&files, Height::new(720)).expect("a video");
    assert_eq!(capped.name, "film-240.mp4");
}

#[test]
fn preview_files_lose_to_a_real_feature_even_when_taller_and_bigger() {
    let files = vec![
        json!({"name": "movie-1080.mp4", "size": "500", "height": "1080"}),
        json!({"name": "sample-1080.mp4", "size": "9999", "height": "2160"}),
        json!({"name": "movie-trailer.mp4", "size": "8888", "height": "2160"}),
        json!({"name": "movie.en.srt", "size": "1"}),
    ];
    let best = chosen(&files, None).expect("a video");
    assert_eq!(best.name, "movie-1080.mp4");
}

#[test]
fn preview_files_still_win_when_they_are_the_only_choice() {
    let files = vec![
        json!({"name": "sample-720.mp4", "size": "100", "height": "720"}),
        json!({"name": "sample-1080.mp4", "size": "50", "height": "1080"}),
    ];
    let best = chosen(&files, None).expect("a video");
    assert_eq!(best.name, "sample-1080.mp4");
}

#[test]
fn title_start_trailer_series_is_not_a_preview() {
    let files = vec![
        json!({"name": "Trailer Park Boys S01E01-1080.mp4", "size": "10", "height": "720"}),
        json!({"name": "Trailer Park Boys S01E01-sample.mp4", "size": "9999", "height": "1080"}),
    ];
    let best = chosen(&files, None).expect("a video");
    assert_eq!(best.name, "Trailer Park Boys S01E01-1080.mp4");
}

#[test]
fn skips_private_and_subtitle_files() {
    let files = vec![
        json!({"name": "film.mkv", "size": "10", "private": "true"}),
        json!({"name": "film.en.srt", "size": "1"}),
    ];
    assert!(choose_file(&files, None).is_none());
}

#[test]
fn size_cap_boundary_allows_exact_limit_and_rejects_one_byte_over() {
    let at_cap = vec![json!({
        "name": "film-at-cap.mp4",
        "size": MAX_REMOTE_VIDEO_BYTES,
        "height": "1080"
    })];
    assert_eq!(
        chosen(&at_cap, None).expect("exact cap is allowed").name,
        "film-at-cap.mp4"
    );

    let over_cap = vec![json!({
        "name": "film-over-cap.mp4",
        "size": MAX_REMOTE_VIDEO_BYTES + 1,
        "height": "1080"
    })];
    let best = too_large(&over_cap, None);
    assert_eq!(best.name, "film-over-cap.mp4");
    assert_eq!(best.size, MAX_REMOTE_VIDEO_BYTES + 1);
}

#[test]
fn oversized_2160p_falls_back_to_under_cap_1080p() {
    let files = vec![
        json!({"name": "film-2160.mp4", "size": 78_000_000_000_u64, "height": "2160"}),
        json!({"name": "film-1080.mp4", "size": 5_000_000_000_u64, "height": "1080"}),
    ];
    let best = chosen(&files, None).expect("a fitting video");
    assert_eq!(best.name, "film-1080.mp4");
}

#[test]
fn unknown_size_zero_is_allowed_and_can_win_by_height() {
    let files = vec![
        json!({"name": "film-1080.mp4", "size": "0", "height": "1080"}),
        json!({"name": "film-720.mp4", "size": "100", "height": "720"}),
    ];
    let best = chosen(&files, None).expect("unknown size is streamable");
    assert_eq!(best.name, "film-1080.mp4");
    assert_eq!(best.size, 0);

    let missing_size = vec![json!({"name": "film.mp4", "height": "480"})];
    assert_eq!(
        chosen(&missing_size, None)
            .expect("missing size is unknown")
            .name,
        "film.mp4"
    );
}

#[test]
fn all_oversized_returns_best_candidate_absent_cap_not_nomatch() {
    let files = vec![
        json!({"name": "film-1080.mp4", "size": MAX_REMOTE_VIDEO_BYTES + 1, "height": "1080"}),
        json!({"name": "film-2160.mp4", "size": MAX_REMOTE_VIDEO_BYTES + 2, "height": "2160"}),
    ];
    let best = too_large(&files, None);
    assert_eq!(best.name, "film-2160.mp4");
    assert_eq!(best.height, 2160);
    assert_eq!(best.size, MAX_REMOTE_VIDEO_BYTES + 2);
}

#[test]
fn oversized_real_feature_does_not_fall_back_to_fitting_preview() {
    let files = vec![
        json!({"name": "movie-1080.mp4", "size": MAX_REMOTE_VIDEO_BYTES + 1, "height": "1080"}),
        json!({"name": "movie-sample-720.mp4", "size": "100", "height": "720"}),
    ];
    let best = too_large(&files, None);
    assert_eq!(best.name, "movie-1080.mp4");
    assert_eq!(best.size, MAX_REMOTE_VIDEO_BYTES + 1);
}

#[test]
fn quality_cap_tier_runs_before_size_cap() {
    let files = vec![
        json!({"name": "film-2160.mp4", "size": MAX_REMOTE_VIDEO_BYTES + 1, "height": "2160"}),
        json!({"name": "film-1080.mp4", "size": "500", "height": "1080"}),
        json!({"name": "film-720.mp4", "size": "100", "height": "720"}),
    ];
    let best = chosen(&files, Height::new(1080)).expect("capped pool picks 1080");
    assert_eq!(best.name, "film-1080.mp4");
}

#[test]
fn choose_file_accepts_canonical_video_extensions_case_insensitively() {
    for name in [
        "film.flv",
        "film.wmv",
        "film.m2ts",
        "film.FLV",
        "film.Wmv",
        "film.M2TS",
        "film.MP4",
    ] {
        let files = vec![json!({"name": name, "size": "10", "height": "720"})];
        assert_eq!(
            chosen(&files, None)
                .expect("canonical video extension must be selectable")
                .name,
            name
        );
    }
    for name in ["film.mp3", "film.srt", "film.iso", "film.jpg"] {
        let files = vec![json!({"name": name, "size": "10", "height": "720"})];
        assert!(
            choose_file(&files, None).is_none(),
            "{name} must stay excluded"
        );
    }
}
