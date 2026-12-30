#[cfg(feature = "vistora-tests")]
use super::*;

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn settings_collect_form_maps_field_strings(cx: &mut gpui_kit::TestAppContext) {
    let state = settings_form_state_fixture(cx);

    let (settings, cap_invalid) = state.collect_form(&SettingsFormFields {
        player: "mpv --fs",
        subtitle: "en",
        library_raw: "a; ;b ;",
        ytdlp: "yt-dlp",
        tmdb: "",
        opensubtitles: "subtitles-key",
        vpn: "wg0",
        artwork_cap_raw: "1024",
        screenshots_folder: "/tmp/shots\u{0007}",
        recordings_folder: "  ",
    });

    assert!(!cap_invalid, "a numeric cap parses cleanly");
    assert_eq!(
        settings
            .player_preferences
            .capture
            .screenshots_folder
            .as_deref(),
        Some("/tmp/shots"),
        "capture screenshot folder maps and sanitizes"
    );
    assert_eq!(
        settings.player_preferences.capture.recordings_folder, None,
        "blank recordings folder maps to None"
    );
    assert_eq!(settings.player, "mpv --fs", "player comes from the field");
    assert_eq!(
        settings.subtitle_lang.as_deref(),
        Some("en"),
        "a present subtitle language maps to Some"
    );
    assert_eq!(
        settings.library_dirs,
        vec!["a".to_string(), "b".to_string()],
        "blank library entries are dropped, order kept"
    );
    assert_eq!(
        settings.ytdlp_bin.as_deref(),
        Some("yt-dlp"),
        "a present yt-dlp override maps to Some"
    );
    assert_eq!(
        settings.tmdb_api_key, None,
        "an empty TMDB key maps to None"
    );
    assert_eq!(
        settings.opensubtitles_api_key.as_deref(),
        Some("subtitles-key"),
        "a present OpenSubtitles key maps to Some"
    );
    assert_eq!(
        settings.vpn_iface.as_deref(),
        Some("wg0"),
        "a present VPN iface maps to Some"
    );
    assert_eq!(
        settings.artwork_cache_cap_mib, 1024,
        "a valid cap is taken from the field"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn settings_has_tmdb_key_reads_the_in_memory_settings_snapshot(cx: &mut gpui_kit::TestAppContext) {
    let mut state = settings_form_state_fixture(cx);
    state.settings.tmdb_api_key = Some("snapshot-key".to_string());
    assert!(
        state.has_tmdb_key_snapshot(),
        "non-blank snapshot key is configured"
    );
    state.settings.tmdb_api_key = Some("   ".to_string());
    assert_eq!(
        state.has_tmdb_key_snapshot(),
        crate::services::metadata_service::has_api_key_in_settings(Some("   ")),
        "blank snapshot key falls back exactly like the pure settings/env resolver"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn settings_collect_form_normalizes_accessibility_and_shortcuts_once(
    cx: &mut gpui_kit::TestAppContext,
) {
    use crate::services::playback::player_keymap::{KeyChord, KeyModifiers, ShortcutAction};
    use crate::services::settings_service::{from_json_value, to_json_value};

    let mut state = settings_form_state_fixture(cx);
    state.settings.accessibility.text_scale_percent = 999;
    let reserved = KeyChord::from_parts("escape", KeyModifiers::NONE)
        .expect("escape normalizes before validation");
    state
        .settings
        .shortcuts
        .insert_raw_binding_for_test(ShortcutAction::ToggleInfo, vec![reserved]);
    let (settings, _) = state.collect_form(&SettingsFormFields {
        player: "vlc",
        subtitle: "",
        library_raw: "",
        ytdlp: "",
        tmdb: "",
        opensubtitles: "",
        vpn: "",
        artwork_cap_raw: "512",
        screenshots_folder: "",
        recordings_folder: "",
    });
    assert_eq!(settings.accessibility.text_scale_percent, 150);
    assert_eq!(
        settings.shortcuts.bindings_for(ShortcutAction::ToggleInfo),
        []
    );
    assert_eq!(settings, settings.normalized());
    assert_eq!(from_json_value(&to_json_value(&settings)), settings);
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
#[expect(
    clippy::too_many_lines,
    reason = "one form round-trip asserts every preserved in-memory settings field"
)]
fn settings_collect_form_preserves_in_memory_fields(cx: &mut gpui_kit::TestAppContext) {
    let mut state = settings_form_state_fixture(cx);
    state.settings.quality_cap = Some(720);
    state.settings.playback_mode = PlaybackMode::AlwaysExternal;
    state.settings.profile = "kids".to_string();
    state.settings.playback_speed = 2.0;
    state.settings.player_volume = 0.5;
    state.settings.player_muted = true;
    state.settings.autoplay_next_episode = true;
    state.settings.autoplay_countdown_secs = 5;
    state.settings.audio_track = Some(2);
    state.settings.subtitle_size = 150;
    state.settings.subtitle_delay_secs = 1.5;
    state.settings.player_preferences.video.brightness = 0.25;
    state.settings.player_preferences.playback.exact_seek = true;
    state.settings.player_preferences.playback.repeat =
        crate::state::player_ui_state::RepeatMode::File;
    state.settings.player_preferences.playback.seek_step_secs = 30;
    state.settings.player_preferences.subtitle_style.position =
        crate::state::player_ui_state::SubtitlePosition::Middle;
    state.settings.player_preferences.subtitle_style.outline_px = 2.0;
    state.settings.player_preferences.audio.output_device =
        crate::state::player_ui_state::AudioOutputDeviceSelection::Named("pulse".to_string());
    state
        .settings
        .player_preferences
        .audio
        .volume_ceiling_percent = 150;
    state.settings.player_preferences.audio.replay_gain =
        crate::state::player_ui_state::ReplayGainMode::Track;
    state.settings.player_preferences.audio.channel_layout =
        crate::state::player_ui_state::AudioChannelLayout::Stereo;
    state.settings.player_preferences.audio.passthrough =
        crate::state::player_ui_state::AudioPassthrough::Ac3Dts;
    state.settings.catalog_filters = super::CatalogFilters {
        genres: vec!["Drama".to_string()],
        min_rating: Some(7.0),
        ..super::CatalogFilters::default()
    };
    state.settings.hash_duplicates = true;
    state.settings.allow_torrents_without_vpn = true;
    let filters_before = state.settings.catalog_filters.clone();

    let (settings, cap_invalid) = state.collect_form(&SettingsFormFields {
        player: "mpv",
        subtitle: "",
        library_raw: "",
        ytdlp: "",
        tmdb: "",
        opensubtitles: "",
        vpn: "",
        artwork_cap_raw: "256",
        screenshots_folder: "",
        recordings_folder: "",
    });

    assert!(!cap_invalid, "a numeric cap parses cleanly");
    assert_eq!(
        settings.quality_cap,
        Some(720),
        "the cycled quality cap is preserved"
    );
    assert_eq!(
        settings.playback_mode,
        PlaybackMode::AlwaysExternal,
        "the playback mode is preserved"
    );
    assert!(
        !settings.embedded_player,
        "normalized derives embedded_player from the mode"
    );
    assert!(settings.safe_filter, "safe_filter always saves true");
    assert_eq!(settings.profile, "kids", "the active profile is preserved");
    assert_eq!(
        settings.playback_speed, 2.0,
        "the in-memory speed is preserved"
    );
    assert_eq!(
        settings.player_volume, 0.5,
        "the in-memory volume is preserved"
    );
    assert!(
        settings.player_muted,
        "the in-memory muted flag is preserved"
    );
    assert!(
        settings.autoplay_next_episode,
        "the autoplay-next toggle is preserved"
    );
    assert_eq!(
        settings.autoplay_countdown_secs, 5,
        "the autoplay countdown is preserved"
    );
    assert_eq!(
        settings.audio_track,
        Some(2),
        "the preferred audio track is preserved"
    );
    assert_eq!(
        settings.subtitle_size, 150,
        "the preferred subtitle size is preserved"
    );
    assert_eq!(
        settings.subtitle_delay_secs, 1.5,
        "the preferred subtitle delay is preserved"
    );
    assert_eq!(
        settings.player_preferences.video.brightness, 0.25,
        "typed video preference defaults are preserved"
    );
    assert!(
        settings.player_preferences.playback.exact_seek,
        "typed playback preference defaults are preserved"
    );
    assert_eq!(
        settings.player_preferences.playback.repeat,
        crate::state::player_ui_state::RepeatMode::File
    );
    assert_eq!(settings.player_preferences.playback.seek_step_secs, 30);
    assert_eq!(
        settings.player_preferences.subtitle_style.position,
        crate::state::player_ui_state::SubtitlePosition::Middle,
        "typed subtitle style defaults are preserved"
    );
    assert_eq!(settings.player_preferences.subtitle_style.outline_px, 2.0);
    assert_eq!(
        settings.player_preferences.audio.output_device,
        crate::state::player_ui_state::AudioOutputDeviceSelection::Named("pulse".to_string()),
        "typed audio output device defaults are preserved"
    );
    assert_eq!(
        settings.player_preferences.audio.volume_ceiling_percent,
        150
    );
    assert_eq!(
        settings.player_preferences.audio.replay_gain,
        crate::state::player_ui_state::ReplayGainMode::Track
    );
    assert_eq!(
        settings.player_preferences.audio.channel_layout,
        crate::state::player_ui_state::AudioChannelLayout::Stereo
    );
    assert_eq!(
        settings.player_preferences.audio.passthrough,
        crate::state::player_ui_state::AudioPassthrough::Ac3Dts
    );
    assert_eq!(
        settings.catalog_filters, filters_before,
        "the in-memory filter set is preserved"
    );
    assert_eq!(
        settings.filter_presets, state.settings.filter_presets,
        "the in-memory filter presets are preserved"
    );
    assert!(settings.hash_duplicates, "the hashing opt-in is preserved");
    assert!(
        settings.allow_torrents_without_vpn,
        "the no-VPN torrent opt-in is preserved through form collection"
    );
    let policy =
        state.torrent_vpn_policy(crate::services::settings_service::TorrentStartIntent::Manual);
    assert_eq!(
        policy,
        crate::services::settings_service::VpnPolicy::AllowNoVpn,
        "the settings helper maps an opted-in manual start to AllowNoVpn"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn settings_collect_form_empty_optionals_invalid_cap_and_normalized(
    cx: &mut gpui_kit::TestAppContext,
) {
    let mut state = settings_form_state_fixture(cx);
    state.settings.playback_speed = 99.0;
    state.settings.subtitle_size = 10;

    let (settings, cap_invalid) = state.collect_form(&SettingsFormFields {
        player: "mpv",
        subtitle: "",
        library_raw: "",
        ytdlp: "",
        tmdb: "",
        opensubtitles: "",
        vpn: "",
        artwork_cap_raw: "abc",
        screenshots_folder: "",
        recordings_folder: "",
    });

    assert!(cap_invalid, "a non-numeric cap is reported invalid");
    assert_eq!(
        settings.artwork_cache_cap_mib, 256,
        "an unparseable cap keeps the current value"
    );
    assert_eq!(settings.subtitle_lang, None, "empty subtitle maps to None");
    assert_eq!(settings.ytdlp_bin, None, "empty yt-dlp maps to None");
    assert_eq!(settings.tmdb_api_key, None, "empty TMDB key maps to None");
    assert_eq!(
        settings.opensubtitles_api_key, None,
        "empty OpenSubtitles key maps to None"
    );
    assert_eq!(settings.vpn_iface, None, "empty VPN iface maps to None");
    assert!(
        settings.library_dirs.is_empty(),
        "an empty library field yields no dirs"
    );
    assert_eq!(
        settings.playback_speed, 16.0,
        "normalized clamps the preserved speed to the native range"
    );
    assert_eq!(
        settings.subtitle_size, 50,
        "normalized clamps the preserved subtitle size to the bridge range"
    );

    let (settings, cap_invalid) = state.collect_form(&SettingsFormFields {
        player: "mpv",
        subtitle: "",
        library_raw: "",
        ytdlp: "",
        tmdb: "",
        opensubtitles: "",
        vpn: "",
        artwork_cap_raw: "1",
        screenshots_folder: "",
        recordings_folder: "",
    });
    assert!(!cap_invalid, "a numeric cap parses cleanly");
    assert_eq!(
        settings.artwork_cache_cap_mib, 16,
        "a valid cap is sanitized up to the minimum"
    );
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn settings_seed_pairs_values_and_entities_in_order(cx: &mut gpui_kit::TestAppContext) {
    let state = settings_form_state_fixture(cx);

    let pairs = state.seed_pairs();

    assert_eq!(pairs.len(), 10, "ten form fields are seeded");
    assert_eq!(pairs[0].1, "mpv", "player seeds first");
    assert_eq!(pairs[1].1, "", "a missing subtitle language seeds empty");
    assert_eq!(pairs[2].1, "/a; /b", "library dirs join with '; '");
    assert_eq!(pairs[3].1, "yt-dlp", "the yt-dlp override seeds");
    assert_eq!(pairs[4].1, "", "a missing TMDB key seeds empty");
    assert_eq!(pairs[5].1, "", "a missing OpenSubtitles key seeds empty");
    assert_eq!(pairs[6].1, "wg0", "the VPN iface seeds");
    assert_eq!(pairs[7].1, "256", "the artwork cap seeds as its decimal");
    assert_eq!(pairs[0].0, state.settings_player, "pair 0 targets player");
    assert_eq!(
        pairs[1].0, state.settings_subtitle,
        "pair 1 targets subtitle"
    );
    assert_eq!(pairs[2].0, state.settings_library, "pair 2 targets library");
    assert_eq!(pairs[3].0, state.settings_ytdlp, "pair 3 targets yt-dlp");
    assert_eq!(pairs[4].0, state.settings_tmdb, "pair 4 targets TMDB");
    assert_eq!(
        pairs[5].0, state.settings_opensubtitles,
        "pair 5 targets OpenSubtitles"
    );
    assert_eq!(pairs[6].0, state.settings_vpn, "pair 6 targets VPN");
    assert_eq!(
        pairs[7].0, state.settings_artwork_cap,
        "pair 7 targets the artwork cap"
    );
    assert_eq!(pairs[8].1, "", "a missing screenshot folder seeds empty");
    assert_eq!(pairs[9].1, "", "a missing recordings folder seeds empty");
    assert_eq!(
        pairs[8].0, state.settings_capture_screenshots,
        "pair 8 targets the screenshots folder"
    );
    assert_eq!(
        pairs[9].0, state.settings_capture_recordings,
        "pair 9 targets the recordings folder"
    );
}
