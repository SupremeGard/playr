use super::*;

#[test]
fn player_copy_constants_pin_exact_strings() {
    assert_eq!(SUBTITLE_EARLIER_LABEL, "Subtitles earlier (0.1s)");
    assert_eq!(SUBTITLE_LATER_LABEL, "Subtitles later (0.1s)");
    assert_eq!(SUBTITLE_SIZE_LABEL, "Subtitle size");
    assert_eq!(SEEK_BACK_LABEL, "Back 10 seconds");
    assert_eq!(SEEK_FORWARD_LABEL, "Forward 10 seconds");
    assert_eq!(BUFFERING_LABEL, "Buffering…");
    assert_eq!(OPEN_EXTERNAL_PLAYER_LABEL, "OPEN IN EXTERNAL PLAYER");
}

#[test]
fn subtitle_style_presets_cycle_and_label() {
    let mut color = SubtitleStyle::default().text_color;
    assert_eq!(subtitle_text_color_label(color), "White");
    color = next_subtitle_text_color(color);
    assert_eq!(
        color,
        RgbaColor {
            r: 255,
            g: 230,
            b: 120,
            a: 255
        }
    );
    assert_eq!(subtitle_text_color_label(color), "Yellow");
    for _ in 0..4 {
        color = next_subtitle_text_color(color);
    }
    assert_eq!(subtitle_text_color_label(color), "White");
    let custom = RgbaColor {
        r: 1,
        g: 2,
        b: 3,
        a: 4,
    };
    assert_eq!(subtitle_text_color_label(custom), "Custom");
    assert_eq!(
        next_subtitle_text_color(custom),
        RgbaColor {
            r: 255,
            g: 255,
            b: 255,
            a: 255
        },
        "an unknown color restarts at the first preset"
    );

    let mut background = SubtitleStyle::default().background_color;
    assert_eq!(subtitle_background_color_label(background), "Dark");
    background = next_subtitle_background_color(background);
    assert_eq!(
        background,
        RgbaColor {
            r: 0,
            g: 0,
            b: 0,
            a: 224
        }
    );
    assert_eq!(subtitle_background_color_label(background), "Solid");
    for _ in 0..3 {
        background = next_subtitle_background_color(background);
    }
    assert_eq!(subtitle_background_color_label(background), "Dark");

    assert_eq!(
        subtitle_position_label(SubtitleStyle::default().position),
        "Bottom"
    );
    let mut position = SubtitleStyle::default().position;
    for expected in [
        SubtitlePosition::LowerThird,
        SubtitlePosition::Middle,
        SubtitlePosition::Top,
        SubtitlePosition::Bottom,
    ] {
        position = next_subtitle_position(position);
        assert_eq!(position, expected);
    }
    assert_eq!(
        subtitle_position_label(SubtitlePosition::LowerThird),
        "Lower third"
    );

    assert_eq!(
        subtitle_ass_override_label(SubtitleStyle::default().ass_override),
        "Scale"
    );
    let mut ass_override = SubtitleStyle::default().ass_override;
    for expected in [
        AssOverride::Yes,
        AssOverride::Force,
        AssOverride::Strip,
        AssOverride::No,
        AssOverride::Scale,
    ] {
        ass_override = next_subtitle_ass_override(ass_override);
        assert_eq!(ass_override, expected);
    }
}

#[test]
fn subtitle_outline_and_shadow_steps_snap_and_format_px() {
    assert_eq!(next_subtitle_outline_px(1.0), 2.0);
    assert_eq!(next_subtitle_outline_px(4.0), 0.0);
    assert_eq!(next_subtitle_outline_px(0.0), 1.0);
    assert_eq!(
        next_subtitle_outline_px(2.5),
        1.0,
        "off-grid values restart at the default"
    );
    assert_eq!(next_subtitle_outline_px(f32::NAN), 1.0);
    assert_eq!(next_subtitle_shadow_px(0.0), 1.0);
    assert_eq!(next_subtitle_shadow_px(4.0), 0.0);
    assert_eq!(next_subtitle_shadow_px(f32::NAN), 0.0);
    assert_eq!(format_subtitle_px(0.0), "Off");
    assert_eq!(format_subtitle_px(1.0), "1 px");
    assert_eq!(format_subtitle_px(1.5), "1.5 px");
    assert_eq!(format_subtitle_px(-2.0), "Off");
    assert_eq!(format_subtitle_px(f32::NAN), "Off");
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

#[test]
fn playback_choice_helpers_cycle_sanitize_and_label() {
    assert_eq!(next_repeat_mode(RepeatMode::Off), RepeatMode::File);
    assert_eq!(next_repeat_mode(RepeatMode::File), RepeatMode::Off);
    assert_eq!(repeat_mode_label(RepeatMode::Off), "Off");
    assert_eq!(repeat_mode_label(RepeatMode::File), "On");
    for (current, expected) in [(5, 10), (10, 15), (15, 30), (30, 5)] {
        assert_eq!(next_seek_step_secs(current), expected);
        assert_eq!(seek_step_label(current), format!("{current}s"));
    }
    assert_eq!(next_seek_step_secs(12), 15);
    assert_eq!(seek_step_label(12), "10s");
    assert_eq!(exact_seek_label(true), "Exact");
    assert_eq!(exact_seek_label(false), "Keyframe");
}
