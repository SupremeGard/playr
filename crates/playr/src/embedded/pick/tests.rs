use super::*;
use crate::error::Error;
use crate::media_limit::MAX_REMOTE_VIDEO_BYTES;

#[test]
fn chosen_file_gate_allows_clean_names() {
    let _env = crate::moderation::lock_moderation_admin_env();
    assert!(!chosen_file_blocked(
        "Sintel.2010.1080p.mkv",
        None,
        None,
        &[],
        None
    ));
    assert!(!chosen_file_blocked(
        "Sintel.2010.1080p.mkv",
        Some("Sintel 2010"),
        Some("Sintel 2010"),
        &["https://tracker.example.org/announce".to_string()],
        Some("Sintel.2010.srt"),
    ));
    assert!(chosen_file_blocked(
        "Hot.Porn.Stars.XXX.2023.mkv",
        None,
        None,
        &[],
        None
    ));
    assert!(chosen_file_blocked(
        "movie.mkv",
        Some("Hot.Porn.Stars.XXX.2023"),
        None,
        &[],
        None
    ));
}

#[test]
fn chosen_file_gate_blocks_on_adult_internal_name_behind_clean_file() {
    let _env = crate::moderation::lock_moderation_admin_env();
    assert!(chosen_file_blocked(
        "video.mkv",
        None,
        Some("Hot.Porn.Stars.XXX.2023"),
        &[],
        None,
    ));
    assert!(chosen_file_blocked(
        "video.mkv",
        Some("A Clean Name"),
        Some("Hot.Porn.Stars.XXX.2023"),
        &[],
        None,
    ));
}

#[test]
fn chosen_file_gate_blocks_on_denylisted_tracker_host() {
    let _env = crate::moderation::lock_moderation_admin_env();
    assert!(chosen_file_blocked(
        "Sintel.2010.1080p.mkv",
        Some("Sintel 2010"),
        Some("Sintel 2010"),
        &[
            "https://tracker.example.org/announce".to_string(),
            "https://pornhub.example/announce".to_string(),
        ],
        None,
    ));
    assert!(!chosen_file_blocked(
        "Sintel.2010.1080p.mkv",
        Some("Sintel 2010"),
        Some("Sintel 2010"),
        &["https://tracker.example.org/announce".to_string()],
        None,
    ));
}

#[test]
fn chosen_file_gate_blocks_on_adult_subtitle_name() {
    let _env = crate::moderation::lock_moderation_admin_env();
    assert!(chosen_file_blocked(
        "Sintel.2010.1080p.mkv",
        Some("Sintel 2010"),
        Some("Sintel 2010"),
        &[],
        Some("Hot.Porn.Stars.XXX.2023.srt"),
    ));
}

#[test]
fn chosen_file_gate_admin_override_lifts_all_new_inputs() {
    let trackers = vec!["https://pornhub.example/announce".to_string()];
    let inputs = ChosenFileGateInputs {
        name: "video.mkv",
        torrent_name: None,
        internal_name: Some("Hot.Porn.Stars.XXX.2023"),
        trackers: &trackers,
        subtitle_name: Some("Hot.Porn.Stars.XXX.2023.srt"),
    };
    assert!(!chosen_file_blocked_with_override(&inputs, true));
    assert!(chosen_file_blocked_with_override(&inputs, false));
}

fn file(id: usize, name: &str, len: u64) -> TorrentFile {
    TorrentFile {
        id,
        name: name.to_string(),
        len,
    }
}

#[test]
fn choose_file_prefers_the_requested_episode_then_the_largest_video() {
    let files = vec![
        file(0, "Show.S01E01.1080p.mkv", 900),
        file(1, "Show.S01E02.1080p.mkv", 300),
        file(2, "Show.S01E02.720p.mp4", 800),
        file(3, "Show.S01E02.srt", 5000),
        file(4, "poster.jpg", 9999),
    ];
    assert_eq!(choose_file(&files, Some(1), Some(2), None), Ok(2));
    assert_eq!(choose_file(&files, Some(1), None, None), Ok(0));
    assert_eq!(choose_file(&files, None, None, None), Ok(0));
    assert_eq!(
        choose_file(&files, Some(1), Some(9), None),
        Err(FileChoiceError::RequestedEpisodeNotFound)
    );
}

#[test]
fn choose_file_season_only_picks_largest_episode_while_explicit_episode_picks_requested() {
    let files: Vec<TorrentFile> = (0..16)
        .map(|index| {
            let episode = index + 1;
            file(
                index,
                &format!("The.O.C.S01E{episode:02}.1080p.mkv"),
                u64::try_from(episode * 100).expect("episode size"),
            )
        })
        .collect();
    assert_eq!(
        choose_file(&files, Some(1), None, None),
        Ok(15),
        "season-only coordinates pick the largest episode, S01E16"
    );
    assert_eq!(
        choose_file(&files, Some(1), Some(1), None),
        Ok(0),
        "explicit S01E01 coordinates pick S01E01 instead of the largest episode"
    );
}

#[test]
fn choose_file_rejects_missing_requested_season_or_episode_without_largest_fallback() {
    let files = vec![
        file(0, "The.O.C.S01E01.1080p.mkv", 900),
        file(1, "The.O.C.S01E02.1080p.mkv", 300),
        file(2, "The.O.C.S02E01.1080p.mkv", 1200),
    ];
    assert!(
        choose_file(&files, Some(1), Some(9), None).is_err(),
        "a missing requested episode must not fall back to an unrelated largest episode"
    );
    assert!(
        choose_file(&files, Some(3), None, None).is_err(),
        "a missing requested season must not fall back to another season's largest video"
    );
    let untagged = vec![
        file(0, "The.O.C.1080p.mkv", 2000),
        file(1, "Some.Other.Show.1080p.mp4", 9999),
    ];
    assert!(
        choose_file(&untagged, Some(1), Some(2), None).is_err(),
        "untagged files cannot prove the requested season/episode and must be rejected"
    );
    assert_eq!(choose_file(&files, Some(1), Some(2), None), Ok(1));
}

#[test]
fn choose_file_handles_ranges_and_unplayable_torrents() {
    let files = vec![
        file(0, "Show.S01E02-E03.mkv", 100),
        file(1, "readme.txt", 10),
    ];
    assert_eq!(choose_file(&files, Some(1), Some(3), None), Ok(0));
    assert_eq!(
        choose_file(&files, Some(2), Some(1), None),
        Err(FileChoiceError::RequestedEpisodeNotFound)
    );
    let subs_only = vec![file(0, "movie.srt", 100), file(1, "cover.jpg", 100)];
    assert_eq!(
        choose_file(&subs_only, None, None, None),
        Err(FileChoiceError::NoPlayableFile)
    );
    assert_eq!(
        choose_file(&[], None, None, None),
        Err(FileChoiceError::NoPlayableFile)
    );
}

#[test]
fn choose_file_hint_beats_episode_and_largest() {
    let files = vec![
        file(0, "Show.S01E01.1080p.mkv", 900),
        file(1, "Show.S01E02.1080p.mkv", 300),
        file(2, "Show.S01E02.720p.mp4", 800),
        file(3, "Show.S01E02.srt", 5000),
    ];
    assert_eq!(choose_file(&files, Some(1), Some(2), Some("720p")), Ok(2));
    assert_eq!(choose_file(&files, Some(1), Some(9), Some("e01")), Ok(0));
    let nested = vec![
        file(0, "Season 1/Show.S01E01.mkv", 900),
        file(1, "Extras/Show.Trailer.mkv", 100),
    ];
    assert_eq!(choose_file(&nested, None, None, Some("EXTRAS/")), Ok(1));
    let multi = vec![
        file(0, "a/movie.mkv", 100),
        file(1, "b/movie.mkv", 300),
        file(2, "c/movie.mkv", 300),
        file(3, "d/other.mkv", 9999),
    ];
    assert_eq!(choose_file(&multi, None, None, Some("movie")), Ok(1));
}

#[test]
fn choose_file_hint_matching_no_video_is_hint_not_found() {
    let files = vec![
        file(0, "Show.S01E01.mkv", 900),
        file(1, "Show.S01E02.srt", 5000),
        file(2, "poster.jpg", 10),
    ];
    assert_eq!(
        choose_file(&files, Some(1), Some(1), Some("S01E02")),
        Err(FileChoiceError::HintNotFound)
    );
    assert_eq!(
        choose_file(&files, None, None, Some("absent")),
        Err(FileChoiceError::HintNotFound)
    );
    assert_eq!(
        choose_file(&[], None, None, Some("x")),
        Err(FileChoiceError::HintNotFound)
    );
    let public = match choose_file(&files, None, None, Some("S01E02")) {
        Err(FileChoiceError::HintNotFound) => Error::TorrentFileNotFound {
            hint: "S01E02".to_string(),
        },
        other => panic!("expected HintNotFound, got {other:?}"),
    };
    assert_eq!(
        public.to_string(),
        "torrent failed: no file matching \"S01E02\" in this torrent"
    );
    assert!(!public.is_usage());
}

#[test]
fn choose_file_skips_largest_preview_when_a_real_feature_exists() {
    let files = vec![
        file(0, "Game.iso", 9_000_000),
        file(1, "Movie.2024.1080p.mkv", 1_000),
        file(2, "Movie.2024.sample.mkv", 5_000),
        file(3, "Movie.2024.Trailer.mkv", 4_000),
        file(4, "setup.exe", 8_000_000),
    ];
    assert_eq!(choose_file(&files, None, None, None), Ok(1));
    assert_eq!(
        choose_file(&files, Some(1), Some(2), None),
        Err(FileChoiceError::RequestedEpisodeNotFound)
    );
}

#[test]
fn choose_file_non_video_payloads_alone_are_no_playable_file() {
    let files = vec![
        file(0, "Game.iso", 9_000_000),
        file(1, "setup.exe", 8_000_000),
        file(2, "crack/keygen.exe", 10),
        file(3, "readme.nfo", 10),
    ];
    assert_eq!(
        choose_file(&files, None, None, None),
        Err(FileChoiceError::NoPlayableFile)
    );
}

#[test]
fn choose_file_falls_back_to_largest_preview_when_only_previews_exist() {
    let files = vec![
        file(0, "Movie.sample.mkv", 300),
        file(1, "Movie.trailer.mkv", 900),
        file(2, "Movie.teaser.mkv", 100),
    ];
    assert_eq!(choose_file(&files, None, None, None), Ok(1));
}

#[test]
fn choose_file_hint_still_selects_a_preview_explicitly() {
    let files = vec![
        file(0, "Movie.2024.mkv", 5_000),
        file(1, "Movie.Trailer.mkv", 900),
    ];
    assert_eq!(choose_file(&files, None, None, Some("trailer")), Ok(1));
    assert_eq!(
        choose_file(&files, None, None, Some("absent")),
        Err(FileChoiceError::HintNotFound)
    );
}

#[test]
fn is_preview_name_detects_markers_without_nuking_title_start_markers() {
    assert!(is_pick_preview_name("Movie.2024.sample.mkv"));
    assert!(is_pick_preview_name("Movie Trailer.mp4"));
    assert!(is_pick_preview_name("Movie.teaser.mkv"));
    assert!(is_pick_preview_name("Extras/Bonus Feature.mkv"));
    assert!(is_pick_preview_name("proof.mkv"));
    assert!(is_pick_preview_name("Sample.mkv"));
    assert!(is_pick_preview_name("Trailer.2024.1080p.mkv"));
    assert!(!is_pick_preview_name("Trailer Park Boys S01E01.mkv"));
    assert!(!is_pick_preview_name("Trailer Park Boys.mkv"));
    assert!(!is_pick_preview_name("Movie.2024.1080p.mkv"));
    assert!(!is_pick_preview_name("The Sampler mit.mkv"));
}

#[test]
fn choose_file_with_limit_allows_exact_cap_and_rejects_cap_plus_one() {
    let cap = 1_000;
    let at_cap = vec![file(0, "Movie.mkv", cap)];
    assert_eq!(
        choose_file_with_limit(&at_cap, None, None, None, cap),
        Ok(0)
    );

    let over_cap = vec![file(0, "Movie.mkv", cap + 1)];
    assert_eq!(
        choose_file_with_limit(&over_cap, None, None, None, cap),
        Err(FileChoiceError::TooLarge {
            name: "Movie.mkv".to_string(),
            bytes: cap + 1,
        })
    );
}

#[test]
fn choose_file_default_wrapper_enforces_the_remote_video_cap() {
    let over_cap = vec![file(0, "Huge.mkv", MAX_REMOTE_VIDEO_BYTES + 1)];
    assert_eq!(
        choose_file(&over_cap, None, None, None),
        Err(FileChoiceError::TooLarge {
            name: "Huge.mkv".to_string(),
            bytes: MAX_REMOTE_VIDEO_BYTES + 1,
        })
    );
    let at_cap = vec![file(0, "Cap.mkv", MAX_REMOTE_VIDEO_BYTES)];
    assert_eq!(choose_file(&at_cap, None, None, None), Ok(0));
}

#[test]
fn choose_file_picks_largest_candidate_under_cap_not_oversized_larger_file() {
    let cap = MAX_REMOTE_VIDEO_BYTES;
    let files = vec![
        file(0, "Movie.2025.2160p.mkv", 78 * 1024 * 1024 * 1024),
        file(1, "Movie.2025.1080p.mkv", 8 * 1024 * 1024 * 1024),
    ];
    assert_eq!(choose_file_with_limit(&files, None, None, None, cap), Ok(1));
}

#[test]
fn choose_file_rejects_oversized_feature_instead_of_small_preview() {
    let files = vec![
        file(0, "Movie.2024.1080p.mkv", 2_000),
        file(1, "Movie.2024.720p.mkv", 1_500),
        file(2, "Movie.2024.sample.mkv", 10),
    ];
    assert_eq!(
        choose_file_with_limit(&files, None, None, None, 1_000),
        Err(FileChoiceError::TooLarge {
            name: "Movie.2024.1080p.mkv".to_string(),
            bytes: 2_000,
        })
    );
}

#[test]
fn choose_file_rejects_oversized_hint_or_episode_without_fallback() {
    let files = vec![
        file(0, "Show.S01E01.1080p.mkv", 2_000),
        file(1, "Show.S01E02.1080p.mkv", 500),
        file(2, "Show.S01E01.720p.mp4", 1_500),
    ];
    assert_eq!(
        choose_file_with_limit(&files, None, None, Some("720p"), 1_000),
        Err(FileChoiceError::TooLarge {
            name: "Show.S01E01.720p.mp4".to_string(),
            bytes: 1_500,
        })
    );
    assert_eq!(
        choose_file_with_limit(&files, Some(1), Some(1), None, 1_000),
        Err(FileChoiceError::TooLarge {
            name: "Show.S01E01.1080p.mkv".to_string(),
            bytes: 2_000,
        })
    );
    assert_eq!(
        choose_file_with_limit(&files, Some(1), Some(2), None, 1_000),
        Ok(1)
    );
}

#[test]
fn choose_file_pack_total_over_cap_is_allowed_when_selected_file_fits() {
    let cap = 1_000;
    let files = vec![
        file(0, "Show.S01E01.mkv", 700),
        file(1, "Show.S01E02.mkv", 700),
        file(2, "Show.S01E03.mkv", 700),
    ];
    assert!(files.iter().map(|file| file.len).sum::<u64>() > cap);
    assert_eq!(choose_file_with_limit(&files, None, None, None, cap), Ok(0));
    assert_eq!(
        choose_file_with_limit(&files, Some(1), Some(2), None, cap),
        Ok(1)
    );
}

#[test]
fn choose_file_preview_only_pool_all_oversized_reports_largest_preview() {
    let files = vec![
        file(0, "Movie.sample.mkv", 1_200),
        file(1, "Movie.trailer.mkv", 2_500),
    ];
    assert_eq!(
        choose_file_with_limit(&files, None, None, None, 1_000),
        Err(FileChoiceError::TooLarge {
            name: "Movie.trailer.mkv".to_string(),
            bytes: 2_500,
        })
    );
}
