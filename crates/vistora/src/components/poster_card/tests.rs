use super::labels::card_title_with_episode;
use super::{
    card_subline, episode_resume_label, format_runtime_secs, media_from_title, play_button_label,
};
use crate::services::MediaRef;

#[test]
fn card_subline_shows_episode_code_before_resume_then_year_genre() {
    let mut media = MediaRef {
        title: "The O.C.".to_string(),
        year: Some(2014),
        genres: vec!["Comedy".to_string(), "Drama".to_string()],
        episode_label: Some("S03E02".to_string()),
        resume_position_secs: Some(546),
        ..MediaRef::default()
    };
    assert_eq!(card_subline(&media), "S03E02 · Resume at 09:06");
    assert_eq!(card_title_with_episode(&media), "The O.C. · S03E02");
    media.resume_position_secs = Some(3);
    assert_eq!(card_subline(&media), "S03E02");
    media.episode_label = None;
    assert_eq!(card_title_with_episode(&media), "The O.C.");
    assert_eq!(card_subline(&media), "2014 · Comedy");
    media.genres.clear();
    assert_eq!(card_subline(&media), "2014");
    let bare = MediaRef::default();
    assert_eq!(card_subline(&bare), "");
    let unavailable = MediaRef {
        year: Some(2024),
        available: false,
        ..MediaRef::default()
    };
    assert_eq!(card_subline(&unavailable), "2024 · Unavailable");
}

#[test]
fn play_button_label_resumes_only_above_three_seconds() {
    assert_eq!(play_button_label(None), "Play");
    assert_eq!(play_button_label(Some(0)), "Play");
    assert_eq!(play_button_label(Some(3)), "Play");
    assert_eq!(play_button_label(Some(4)), "Resume at 00:04");
    assert_eq!(play_button_label(Some(65)), "Resume at 01:05");
    assert_eq!(play_button_label(Some(3661)), "Resume at 1:01:01");
}

#[test]
fn episode_resume_label_is_empty_at_or_below_three_seconds() {
    assert_eq!(episode_resume_label(None), "");
    assert_eq!(episode_resume_label(Some(3)), "");
    assert_eq!(episode_resume_label(Some(83)), "Resume at 01:23");
}

#[test]
fn media_from_title_cleans_display_title_and_keeps_raw_identity_and_target() {
    let raw = "Spider.Man.No.Way.Home.2021.1080p";
    let media = media_from_title(raw, "History");
    assert_eq!(media.title, "Spider-Man No Way Home");
    assert_eq!(media.id, raw);
    assert_eq!(media.play_target.as_deref(), Some(raw));
}

#[test]
fn issue63_format_runtime_secs_under_and_over_an_hour() {
    assert_eq!(format_runtime_secs(45 * 60), "45 min");
    assert_eq!(format_runtime_secs(59 * 60 + 59), "59 min");
    assert_eq!(format_runtime_secs(60 * 60), "1h 0m");
    assert_eq!(format_runtime_secs(121 * 60), "2h 1m");
    assert_eq!(format_runtime_secs(0), "0 min");
}
