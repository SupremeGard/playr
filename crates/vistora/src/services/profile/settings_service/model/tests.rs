use serde_json::json;

use super::super::super::super::catalog_service::{CatalogFilters, FilterPreset};
use super::super::super::super::playback::bookmarks::BookmarkStore;
use super::super::super::super::playback::player_accessibility::ReduceMotionSetting;
use super::super::super::super::playback::player_keymap::ShortcutPreset;
use super::super::super::super::playback::sleep_timer::SleepTimerAction;
use super::super::super::super::playback_decision::PlaybackMode;
use super::super::super::super::player_preferences::PlayerPreferences;
use super::super::{from_json_value, to_json_value};
use super::*;

fn populated() -> UserSettings {
    UserSettings {
        profile: String::new(),
        player: "mpv --fs".to_string(),
        quality_cap: Some(720),
        subtitle_lang: Some("pt-BR".to_string()),
        library_dirs: vec!["/films".to_string(), "/shows".to_string()],
        ytdlp_bin: Some("/opt/yt-dlp".to_string()),
        tmdb_api_key: None,
        opensubtitles_api_key: None,
        vpn_iface: None,
        allow_torrents_without_vpn: true,
        playback_mode: PlaybackMode::IntegratedOnly,
        embedded_player: true,
        safe_filter: false,
        autoplay_next_episode: true,
        autoplay_countdown_secs: 5,
        playback_speed: 1.25,
        player_volume: 0.75,
        player_muted: true,
        audio_track: Some(1),
        subtitle_size: 125,
        subtitle_delay_secs: 2.5,
        player_preferences: PlayerPreferences::default(),
        sleep_timer_action: SleepTimerAction::Pause,
        bookmarks: BookmarkStore::default(),
        catalog_filters: CatalogFilters::default(),
        filter_presets: Vec::new(),
        hash_duplicates: true,
        artwork_cache_cap_mib: 1024,
        shortcuts: ShortcutSettings::for_preset(ShortcutPreset::Mpv),
        torrent_discovery: playr::backend::download::DiscoveryMode::Public,
        accessibility: AccessibilitySettings {
            text_scale_percent: 130,
            high_contrast: true,
            reduce_motion: ReduceMotionSetting::Reduced,
        },
        seeding_policy: SeedingPolicy::Seed,
        download_limit_bps: 1024 * 1024,
        upload_limit_bps: 2 * 1024 * 1024,
    }
}

#[test]
fn defaults_are_vlc_with_everything_unset() {
    let settings = UserSettings::default();
    assert_eq!(settings.player, "vlc");
    assert_eq!(settings.quality_cap, None);
    assert_eq!(settings.subtitle_lang, None);
    assert_eq!(settings.library_dirs.len(), 0);
    assert_eq!(settings.ytdlp_bin, None);
    assert!(settings.validate().is_ok());
}

#[test]
fn quality_cap_is_bounded_by_validate() {
    for pixels in [144, 720, 4320] {
        let settings = UserSettings {
            quality_cap: Some(pixels),
            ..UserSettings::default()
        };
        assert!(settings.validate().is_ok(), "{pixels} should validate");
    }
    for pixels in [0, 143, 4321, u32::MAX] {
        let settings = UserSettings {
            quality_cap: Some(pixels),
            ..UserSettings::default()
        };
        assert!(settings.validate().is_err(), "{pixels} should not validate");
    }
}

#[test]
fn safe_filter_defaults_on_and_roundtrips() {
    assert!(UserSettings::default().safe_filter);
    assert_eq!(to_json_value(&UserSettings::default())["safe_filter"], true);
    assert!(!populated().safe_filter);
    assert_eq!(from_json_value(&to_json_value(&populated())), populated());
    assert!(from_json_value(&json!({ "safe_filter": true })).safe_filter);
    assert!(!from_json_value(&json!({ "safe_filter": false })).safe_filter);
    assert!(from_json_value(&json!({})).safe_filter);
    assert!(from_json_value(&json!({ "safe_filter": "no" })).safe_filter);
    let off = UserSettings {
        safe_filter: false,
        ..UserSettings::default()
    };
    assert!(!off.normalized().safe_filter);
}

#[test]
fn autoplay_next_episode_defaults_off_and_roundtrips() {
    assert!(!UserSettings::default().autoplay_next_episode);
    assert_eq!(
        to_json_value(&UserSettings::default())["autoplay_next_episode"],
        false
    );
    assert!(!from_json_value(&json!({})).autoplay_next_episode);
    assert!(!from_json_value(&json!({ "player": "mpv" })).autoplay_next_episode);
    assert!(!from_json_value(&json!({ "autoplay_next_episode": "yes" })).autoplay_next_episode);
    assert!(!from_json_value(&json!({ "autoplay_next_episode": 1 })).autoplay_next_episode);
    assert!(from_json_value(&json!({ "autoplay_next_episode": true })).autoplay_next_episode);
    assert!(!from_json_value(&json!({ "autoplay_next_episode": false })).autoplay_next_episode);
    let on = UserSettings {
        autoplay_next_episode: true,
        ..UserSettings::default()
    };
    assert_eq!(from_json_value(&to_json_value(&on)), on);
    assert!(on.normalized().autoplay_next_episode);
}

#[test]
fn profile_field_defaults_to_empty_and_roundtrips() {
    assert_eq!(UserSettings::default().profile, "");
    assert_eq!(to_json_value(&UserSettings::default())["profile"], "");
    assert_eq!(from_json_value(&json!({})).profile, "");
    assert_eq!(from_json_value(&json!({ "player": "mpv" })).profile, "");
    for value in [json!(42), json!(null), json!(""), json!("  ")] {
        assert_eq!(from_json_value(&json!({ "profile": value })).profile, "");
    }
    for bad in ["../x", "a/b", "Alice", "-a", "a-", "a_b", "a.b"] {
        assert_eq!(
            from_json_value(&json!({ "profile": bad })).profile,
            "",
            "invalid profile {bad:?} must load as default"
        );
    }
    let named = UserSettings {
        profile: "alice".to_string(),
        ..UserSettings::default()
    };
    assert_eq!(to_json_value(&named)["profile"], "alice");
    assert_eq!(from_json_value(&to_json_value(&named)), named);
    assert_eq!(
        from_json_value(&json!({ "profile": " alice " })).profile,
        "alice"
    );
}

#[test]
fn profile_is_normalized_and_validated() {
    let padded = UserSettings {
        profile: " alice ".to_string(),
        ..UserSettings::default()
    };
    assert_eq!(padded.normalized().profile, "alice");
    assert!(padded.validate().is_ok());
    for bad in ["../x", "Alice", "a/b"] {
        let settings = UserSettings {
            profile: bad.to_string(),
            ..UserSettings::default()
        };
        assert_eq!(settings.normalized().profile, "", "{bad:?}");
        assert!(settings.normalized().validate().is_ok(), "{bad:?}");
        assert!(settings.validate().is_err(), "{bad:?}");
    }
}

#[test]
fn playback_mode_roundtrips_each_mode() {
    for mode in [
        PlaybackMode::IntegratedOnly,
        PlaybackMode::IntegratedFallback,
        PlaybackMode::AlwaysExternal,
    ] {
        let settings = UserSettings {
            playback_mode: mode,
            embedded_player: mode != PlaybackMode::AlwaysExternal,
            ..UserSettings::default()
        };
        let loaded = from_json_value(&to_json_value(&settings));
        assert_eq!(loaded, settings, "{mode:?} should round-trip");
        let value = to_json_value(&settings);
        assert_eq!(value["playback_mode"], mode.as_str());
        assert_eq!(
            value["embedded_player"],
            mode != PlaybackMode::AlwaysExternal
        );
    }
    assert_eq!(from_json_value(&to_json_value(&populated())), populated());
}

#[test]
fn playback_mode_defaults_to_integrated_fallback() {
    assert_eq!(
        UserSettings::default().playback_mode,
        PlaybackMode::IntegratedFallback
    );
    let settings = from_json_value(&json!({}));
    assert_eq!(settings.playback_mode, PlaybackMode::IntegratedFallback);
    assert!(settings.embedded_player);
}

#[test]
fn legacy_embedded_player_migrates_when_playback_mode_missing() {
    let settings = from_json_value(&json!({ "embedded_player": false }));
    assert_eq!(settings.playback_mode, PlaybackMode::AlwaysExternal);
    assert!(!settings.embedded_player);

    let settings = from_json_value(&json!({ "embedded_player": true }));
    assert_eq!(settings.playback_mode, PlaybackMode::IntegratedFallback);
    assert!(settings.embedded_player);
}

#[test]
fn garbage_playback_mode_falls_back_to_legacy_then_default() {
    let settings = from_json_value(&json!({
        "playback_mode": "banana",
        "embedded_player": false,
    }));
    assert_eq!(settings.playback_mode, PlaybackMode::AlwaysExternal);
    assert!(!settings.embedded_player);

    let settings = from_json_value(&json!({
        "playback_mode": "banana",
        "embedded_player": true,
    }));
    assert_eq!(settings.playback_mode, PlaybackMode::IntegratedFallback);

    let settings = from_json_value(&json!({ "playback_mode": "banana" }));
    assert_eq!(settings.playback_mode, PlaybackMode::IntegratedFallback);
    assert!(settings.embedded_player);

    let settings = from_json_value(&json!({ "playback_mode": 42 }));
    assert_eq!(settings.playback_mode, PlaybackMode::IntegratedFallback);
}

#[test]
fn playback_mode_wins_over_contradictory_legacy_key() {
    let settings = from_json_value(&json!({
        "playback_mode": "integrated_only",
        "embedded_player": false,
    }));
    assert_eq!(settings.playback_mode, PlaybackMode::IntegratedOnly);
    assert!(settings.embedded_player);

    let settings = from_json_value(&json!({
        "playback_mode": "always_external",
        "embedded_player": true,
    }));
    assert_eq!(settings.playback_mode, PlaybackMode::AlwaysExternal);
    assert!(!settings.embedded_player);
}

#[test]
fn normalized_syncs_embedded_player_from_playback_mode() {
    for (mode, expected) in [
        (PlaybackMode::IntegratedOnly, true),
        (PlaybackMode::IntegratedFallback, true),
        (PlaybackMode::AlwaysExternal, false),
    ] {
        let settings = UserSettings {
            playback_mode: mode,
            embedded_player: !expected,
            ..UserSettings::default()
        };
        assert_eq!(settings.normalized().embedded_player, expected);
        assert_eq!(settings.normalized().playback_mode, mode);
    }
}

#[test]
fn normalize_trims_and_drops_blanks() {
    let settings = UserSettings {
        player: "  mpv --fs  ".to_string(),
        quality_cap: Some(1080),
        subtitle_lang: Some("  en ".to_string()),
        library_dirs: vec![
            "  /films ".to_string(),
            String::new(),
            "   ".to_string(),
            "/shows".to_string(),
        ],
        ytdlp_bin: Some("  yt-dlp ".to_string()),
        tmdb_api_key: None,
        opensubtitles_api_key: None,
        vpn_iface: None,
        playback_mode: PlaybackMode::IntegratedFallback,
        embedded_player: true,
        safe_filter: true,
        autoplay_next_episode: false,
        autoplay_countdown_secs: 999,
        profile: String::new(),
        playback_speed: 1.0,
        player_volume: 1.0,
        player_muted: false,
        audio_track: None,
        subtitle_size: 100,
        subtitle_delay_secs: 0.0,
        player_preferences: PlayerPreferences::default(),
        sleep_timer_action: SleepTimerAction::Pause,
        bookmarks: BookmarkStore::default(),
        catalog_filters: CatalogFilters::default(),
        filter_presets: Vec::new(),
        hash_duplicates: false,
        artwork_cache_cap_mib: 512,
        ..UserSettings::default()
    };
    let normalized = settings.normalized();
    assert_eq!(normalized.autoplay_countdown_secs, 30);
    assert_eq!(normalized.player, "mpv --fs");
    assert_eq!(normalized.quality_cap, Some(1080));
    assert_eq!(normalized.subtitle_lang.as_deref(), Some("en"));
    assert_eq!(normalized.library_dirs, ["/films", "/shows"]);
    assert_eq!(normalized.ytdlp_bin.as_deref(), Some("yt-dlp"));
}

#[test]
fn normalize_turns_blank_optionals_into_none() {
    let settings = UserSettings {
        subtitle_lang: Some("   ".to_string()),
        ytdlp_bin: Some(String::new()),
        tmdb_api_key: None,
        opensubtitles_api_key: None,
        vpn_iface: None,
        embedded_player: true,
        ..UserSettings::default()
    };
    let normalized = settings.normalized();
    assert_eq!(normalized.subtitle_lang, None);
    assert_eq!(normalized.ytdlp_bin, None);
}

#[test]
fn blank_tmdb_api_key_loads_and_normalizes_as_none() {
    for text in ["", "   ", "\t\n"] {
        let settings = from_json_value(&json!({ "tmdb_api_key": text }));
        assert_eq!(settings.tmdb_api_key, None, "input: {text:?}");
    }
    let settings = UserSettings {
        tmdb_api_key: Some("  ".to_string()),
        ..UserSettings::default()
    };
    assert_eq!(settings.normalized().tmdb_api_key, None);
    let settings = from_json_value(&json!({ "tmdb_api_key": "  key  " }));
    assert_eq!(settings.tmdb_api_key.as_deref(), Some("key"));
}

#[test]
fn empty_player_fails_validation() {
    for player in ["", "   ", "\t\n"] {
        let settings = UserSettings {
            player: player.to_string(),
            ..UserSettings::default()
        };
        assert!(
            settings.validate().is_err(),
            "{player:?} should not validate"
        );
    }
}

#[test]
fn blank_optionals_and_library_entries_are_normalizable_not_invalid() {
    let settings = UserSettings {
        subtitle_lang: Some(String::new()),
        library_dirs: vec![String::new(), "  ".to_string()],
        ytdlp_bin: Some("   ".to_string()),
        tmdb_api_key: None,
        vpn_iface: None,
        embedded_player: true,
        ..UserSettings::default()
    };
    assert!(settings.validate().is_ok());
    assert!(settings.normalized().validate().is_ok());
}

#[test]
fn issue61_filter_fields_default_and_legacy_files_load_them() {
    let defaults = UserSettings::default();
    assert_eq!(defaults.catalog_filters, CatalogFilters::default());
    assert_eq!(defaults.filter_presets, [] as [FilterPreset; 0]);
    for value in [json!({}), json!({ "player": "mpv" })] {
        let loaded = from_json_value(&value);
        assert_eq!(loaded.catalog_filters, CatalogFilters::default(), "{value}");
        assert!(loaded.filter_presets.is_empty(), "{value}");
    }
    let loaded = from_json_value(&json!({
        "player": "mpv",
        "catalog_filters": "nope",
        "filter_presets": 42,
    }));
    assert_eq!(loaded.player, "mpv");
    assert_eq!(loaded.catalog_filters, CatalogFilters::default());
    assert_eq!(loaded.filter_presets, [] as [FilterPreset; 0]);
}

#[test]
fn issue61_normalized_sanitizes_filters_and_presets() {
    let settings = UserSettings {
        catalog_filters: CatalogFilters {
            min_rating: Some(f64::INFINITY),
            min_seeds: -4,
            genres: vec![" Drama ".to_string(), "drama".to_string()],
            ..CatalogFilters::default()
        },
        filter_presets: vec![
            FilterPreset {
                name: "  ".to_string(),
                filters: CatalogFilters::default(),
            },
            FilterPreset {
                name: format!(" {}", "x".repeat(50)),
                filters: CatalogFilters {
                    min_rating: Some(99.0),
                    ..CatalogFilters::default()
                },
            },
            FilterPreset {
                name: "x".repeat(50),
                filters: CatalogFilters::default(),
            },
        ],
        ..UserSettings::default()
    };
    let normalized = settings.normalized();
    assert_eq!(normalized.catalog_filters.min_rating, None);
    assert_eq!(normalized.catalog_filters.min_seeds, 0);
    assert_eq!(normalized.catalog_filters.genres, ["Drama"]);
    assert_eq!(normalized.filter_presets.len(), 1);
    assert_eq!(normalized.filter_presets[0].name.chars().count(), 40);
    assert_eq!(normalized.filter_presets[0].filters.min_rating, Some(10.0));
}

#[test]
fn opensubtitles_api_key_defaults_roundtrips_and_strips_blanks() {
    assert_eq!(UserSettings::default().opensubtitles_api_key, None);
    let legacy = from_json_value(&json!({ "player": "mpv" }));
    assert_eq!(legacy.opensubtitles_api_key, None);
    for text in ["", "   ", "\t\n"] {
        let blank = from_json_value(&json!({ "opensubtitles_api_key": text }));
        assert_eq!(blank.opensubtitles_api_key, None, "input: {text:?}");
    }
    let trimmed = from_json_value(&json!({ "opensubtitles_api_key": "  secret  " }));
    assert_eq!(trimmed.opensubtitles_api_key.as_deref(), Some("secret"));
    let settings = UserSettings {
        opensubtitles_api_key: Some("  key  ".to_string()),
        ..UserSettings::default()
    };
    assert_eq!(
        settings.normalized().opensubtitles_api_key.as_deref(),
        Some("key")
    );
    let custom = UserSettings {
        opensubtitles_api_key: Some("subtitle-key".to_string()),
        ..UserSettings::default()
    };
    let value = to_json_value(&custom);
    assert_eq!(value["opensubtitles_api_key"], "subtitle-key");
    assert_eq!(from_json_value(&value), custom);
    let blank = UserSettings {
        opensubtitles_api_key: Some("  ".to_string()),
        ..UserSettings::default()
    };
    assert_eq!(blank.normalized().opensubtitles_api_key, None);
}

#[test]
fn issue62_hash_duplicates_defaults_off_and_loads_legacy_as_off() {
    assert!(!UserSettings::default().hash_duplicates);
    assert_eq!(
        to_json_value(&UserSettings::default())["hash_duplicates"],
        false
    );
    assert!(!from_json_value(&json!({})).hash_duplicates);
    assert!(!from_json_value(&json!({ "player": "mpv" })).hash_duplicates);
    assert!(!from_json_value(&json!({ "hash_duplicates": "yes" })).hash_duplicates);
    assert!(!from_json_value(&json!({ "hash_duplicates": 1 })).hash_duplicates);
    assert!(!from_json_value(&json!({ "hash_duplicates": null })).hash_duplicates);
    assert!(from_json_value(&json!({ "hash_duplicates": true })).hash_duplicates);
    let on = UserSettings {
        hash_duplicates: true,
        ..UserSettings::default()
    };
    assert_eq!(from_json_value(&to_json_value(&on)), on);
    assert!(on.normalized().hash_duplicates);
    assert!(!UserSettings::default().normalized().hash_duplicates);
}

#[test]
fn allow_torrents_without_vpn_defaults_off_roundtrips_and_rejects_bad_types() {
    assert!(!UserSettings::default().allow_torrents_without_vpn);
    assert!(!from_json_value(&json!({})).allow_torrents_without_vpn);
    for bad in [json!("true"), json!(1), json!(null), json!([])] {
        assert!(
            !from_json_value(&json!({ "allow_torrents_without_vpn": bad }))
                .allow_torrents_without_vpn,
            "bad value {bad} must load as false"
        );
    }
    assert!(
        from_json_value(&json!({ "allow_torrents_without_vpn": true })).allow_torrents_without_vpn
    );
    let on = UserSettings {
        allow_torrents_without_vpn: true,
        ..UserSettings::default()
    };
    let stored = to_json_value(&on);
    assert_eq!(stored["allow_torrents_without_vpn"], json!(true));
    assert_eq!(from_json_value(&stored), on.normalized());
    assert!(on.normalized().allow_torrents_without_vpn);
    assert!(
        !UserSettings::default()
            .normalized()
            .allow_torrents_without_vpn
    );
}

#[test]
fn seeding_policy_and_transfer_limits_default_roundtrip_and_sanitize() {
    let defaults = UserSettings::default();
    assert_eq!(defaults.seeding_policy, SeedingPolicy::Ask);
    assert_eq!(defaults.download_limit_bps, 0);
    assert_eq!(defaults.upload_limit_bps, 0);

    let loaded = from_json_value(&json!({
        "player": "mpv",
        "seeding_policy": "seed",
        "download_limit_bps": 1024 * 1024,
        "upload_limit_bps": 256 * 1024,
    }));
    assert_eq!(loaded.seeding_policy, SeedingPolicy::Seed);
    assert_eq!(loaded.download_limit_bps, 1024 * 1024);
    assert_eq!(loaded.upload_limit_bps, 256 * 1024);
    let stored = to_json_value(&loaded);
    assert_eq!(stored["seeding_policy"], "seed");
    assert_eq!(stored["download_limit_bps"], 1024 * 1024);
    assert_eq!(from_json_value(&stored), loaded);

    for bad in [json!("always"), json!(true), json!(42), json!(null)] {
        assert_eq!(
            from_json_value(&json!({ "seeding_policy": bad })).seeding_policy,
            SeedingPolicy::Ask,
            "bad seeding policy {bad} falls back to safe Ask"
        );
    }
    for bad in [json!(-1), json!("fast"), json!(1.5), json!(null)] {
        assert_eq!(
            from_json_value(&json!({ "download_limit_bps": bad })).download_limit_bps,
            0,
            "bad limit {bad} falls back to unlimited"
        );
    }
    let rounded = from_json_value(&json!({
        "download_limit_bps": 300 * 1024,
        "upload_limit_bps": 99 * 1024 * 1024,
    }));
    assert_eq!(rounded.download_limit_bps, 256 * 1024);
    assert_eq!(rounded.upload_limit_bps, 32 * 1024 * 1024);
    assert_eq!(
        from_json_value(&json!({ "upload_limit_bps": 130 * 1024 })).upload_limit_bps,
        256 * 1024
    );

    let garbage = UserSettings {
        download_limit_bps: 1,
        upload_limit_bps: u32::MAX,
        ..UserSettings::default()
    }
    .normalized();
    assert_eq!(garbage.download_limit_bps, 256 * 1024);
    assert_eq!(garbage.upload_limit_bps, 32 * 1024 * 1024);
    assert_eq!(
        UserSettings {
            download_limit_bps: 33 * 1024 * 1024,
            ..UserSettings::default()
        }
        .normalized()
        .download_limit_bps,
        32 * 1024 * 1024
    );
}
