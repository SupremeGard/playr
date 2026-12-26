use super::{details_tmdb_media_type, seeded_player_ui};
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
    let media = MediaRef {
        title: "Film".to_string(),
        ..MediaRef::default()
    };
    let seeded = seeded_player_ui(&media, &settings, (false, false));
    assert_eq!(seeded.ui.preferences, settings.player_preferences);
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
        let seeded = seeded_player_ui(&media, &settings, (true, true));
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
        let seeded = seeded_player_ui(&media, &settings, (false, false));
        assert_eq!(seeded.ui.episode_label, None, "{kind:?} {label:?}");
    }
}
