use super::{
    PlayerTransportKey, details_tmdb_media_type, player_transport_key_action, seeded_player_ui,
    seek_step_feedback,
};
use crate::player_backend::BackendCapabilities;
use crate::services::settings_service::UserSettings;
use crate::services::{MediaKind, MediaRef};

#[test]
fn details_tmdb_media_type_maps_series_kinds_to_tv() {
    for kind in [MediaKind::Series, MediaKind::Season, MediaKind::Episode] {
        assert_eq!(details_tmdb_media_type(kind), "tv", "{kind:?}");
    }
    for kind in [
        MediaKind::Movie,
        MediaKind::LocalVideo,
        MediaKind::LocalAudio,
        MediaKind::ExternalRef,
        MediaKind::Generic,
    ] {
        assert_eq!(details_tmdb_media_type(kind), "movie", "{kind:?}");
    }
}

#[test]
fn seeded_player_ui_copies_typed_player_preferences() {
    let mut settings = UserSettings::default();
    settings.player_preferences.video.brightness = 0.5;
    settings.player_preferences.playback.exact_seek = true;
    settings.player_preferences.audio_effects.compressor = true;
    settings.player_preferences.audio_effects.pitch_semitones = 3.0;
    settings.player_preferences.subtitle_style.position =
        crate::state::player_ui_state::SubtitlePosition::Top;
    settings.subtitle_size = 150;
    settings.subtitle_delay_secs = -1.7;
    let media = MediaRef {
        title: "Film".to_string(),
        ..MediaRef::default()
    };
    let seeded = seeded_player_ui(
        &media,
        &settings,
        (false, false),
        BackendCapabilities::native(),
    );
    assert_eq!(seeded.ui.preferences.video.brightness, 0.5);
    assert!(seeded.ui.preferences.playback.exact_seek);
    assert!(seeded.ui.preferences.audio_effects.compressor);
    assert_eq!(seeded.ui.preferences.audio_effects.pitch_semitones, 3.0);
    assert!(seeded.ui.preferences.audio_effects.pitch_correction);
    assert_eq!(
        seeded.ui.preferences.subtitle_style.position,
        crate::state::player_ui_state::SubtitlePosition::Top
    );
    assert_eq!(
        seeded.ui.preferences.subtitle_style.size_percent, 150,
        "legacy flat subtitle size stays aligned with the seeded typed style"
    );
    assert_eq!(seeded.ui.subtitle_size_percent, 150);
    assert_eq!(seeded.ui.subtitle_offset_secs, -1.7);
    assert_eq!(
        seeded.ui.session_overrides,
        crate::state::player_ui_state::PlayerSessionOverrides::default()
    );
}

#[test]
fn seeded_player_ui_sets_episode_label_only_for_episode_coords() {
    let settings = UserSettings::default();
    for (kind, label) in [
        (MediaKind::Episode, Some("S01E02")),
        (MediaKind::Series, Some("S02E03")),
        (MediaKind::Season, Some("S03E04")),
    ] {
        let media = MediaRef {
            title: "Signal Lost".to_string(),
            kind,
            episode_label: label.map(ToString::to_string),
            ..MediaRef::default()
        };
        let seeded = seeded_player_ui(
            &media,
            &settings,
            (true, true),
            BackendCapabilities::native(),
        );
        assert_eq!(seeded.ui.episode_label.as_deref(), label, "{kind:?}");
    }
    for (kind, label) in [
        (MediaKind::Movie, None),
        (MediaKind::Movie, Some("S01E02")),
        (MediaKind::Series, None),
        (MediaKind::Series, Some("S01")),
    ] {
        let media = MediaRef {
            title: "Film".to_string(),
            kind,
            episode_label: label.map(ToString::to_string),
            ..MediaRef::default()
        };
        let seeded = seeded_player_ui(
            &media,
            &settings,
            (false, false),
            BackendCapabilities::native(),
        );
        assert_eq!(seeded.ui.episode_label, None, "{kind:?} {label:?}");
    }
}

#[test]
fn seeded_player_ui_derives_shell_capabilities_from_backend() {
    let settings = UserSettings::default();
    let media = MediaRef {
        title: "Film".to_string(),
        play_target: Some("/library/Film.mkv".to_string()),
        ..MediaRef::default()
    };
    let native = seeded_player_ui(
        &media,
        &settings,
        (false, false),
        BackendCapabilities::native(),
    );
    assert!(native.ui.sleep_timer_available);
    assert!(native.ui.bookmarks_available);
    assert!(native.ui.bookmark_source_available);
    let webview = seeded_player_ui(
        &media,
        &settings,
        (false, false),
        BackendCapabilities::webview(),
    );
    assert!(!webview.ui.sleep_timer_available);
    assert!(!webview.ui.bookmarks_available);
    assert!(
        webview.ui.bookmark_source_available,
        "webview still seeds source identity even though the panel is hidden"
    );
}

#[test]
fn transport_keys_map_without_touching_existing_shortcuts() {
    assert_eq!(
        player_transport_key_action("j", false),
        Some(PlayerTransportKey::ShuttleSlower)
    );
    assert_eq!(
        player_transport_key_action("l", false),
        Some(PlayerTransportKey::ShuttleFaster)
    );
    assert_eq!(
        player_transport_key_action("g", false),
        Some(PlayerTransportKey::GoToTime)
    );
    assert_eq!(
        player_transport_key_action("pageup", false),
        Some(PlayerTransportKey::PrevChapter)
    );
    assert_eq!(
        player_transport_key_action("pagedown", false),
        Some(PlayerTransportKey::NextChapter)
    );
    assert_eq!(
        player_transport_key_action("left", true),
        Some(PlayerTransportKey::FrameBack)
    );
    assert_eq!(
        player_transport_key_action("right", true),
        Some(PlayerTransportKey::FrameForward)
    );
    assert_eq!(
        player_transport_key_action("b", true),
        Some(PlayerTransportKey::AddBookmark)
    );
    assert_eq!(
        player_transport_key_action("B", true),
        Some(PlayerTransportKey::AddBookmark)
    );
    for (key, shift) in [
        ("left", false),
        ("right", false),
        ("j", true),
        ("l", true),
        ("g", true),
        ("b", false),
        ("B", false),
        ("k", false),
        ("space", false),
        (",", false),
        (".", false),
    ] {
        assert_eq!(
            player_transport_key_action(key, shift),
            None,
            "{key} shift={shift}"
        );
    }
}

#[test]
fn seek_step_feedback_formats_back_and_forward_steps() {
    assert_eq!(seek_step_feedback(-10.0), "Back 10 seconds");
    assert_eq!(seek_step_feedback(15.0), "Forward 15 seconds");
    assert_eq!(seek_step_feedback(-7.5), "Back 7.5 seconds");
    assert_eq!(seek_step_feedback(f64::NAN), "Seek");
}
