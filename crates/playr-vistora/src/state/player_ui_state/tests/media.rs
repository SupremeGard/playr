use super::*;

#[test]
fn player_copy_constants_pin_exact_strings() {
    assert_eq!(SUBTITLE_EARLIER_LABEL, "Subtitles earlier (0.5s)");
    assert_eq!(SUBTITLE_LATER_LABEL, "Subtitles later (0.5s)");
    assert_eq!(SUBTITLE_SIZE_LABEL, "Subtitle size");
    assert_eq!(SEEK_BACK_LABEL, "Back 10 seconds");
    assert_eq!(SEEK_FORWARD_LABEL, "Forward 10 seconds");
    assert_eq!(BUFFERING_LABEL, "Buffering…");
    assert_eq!(OPEN_EXTERNAL_PLAYER_LABEL, "OPEN IN EXTERNAL PLAYER");
}

#[test]
fn format_subtitle_size_percent_formats_exact_percent() {
    assert_eq!(format_subtitle_size_percent(100), "100%");
    assert_eq!(format_subtitle_size_percent(125), "125%");
    assert_eq!(format_subtitle_size_percent(150), "150%");
    assert_eq!(format_subtitle_size_percent(75), "75%");
}

#[test]
fn play_pause_label_matches_playing_state() {
    assert_eq!(play_pause_label(true), "PAUSE");
    assert_eq!(play_pause_label(false), "PLAY");
}
