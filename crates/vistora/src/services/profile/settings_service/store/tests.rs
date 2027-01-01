use std::fs;
#[cfg(unix)]
use std::path::Path;

use serde_json::json;

use super::super::super::super::error::ServiceError;
use super::super::super::super::playback::bookmarks::BookmarkStore;
use super::super::super::super::playback::player_accessibility::ReduceMotionSetting;
use super::super::super::super::playback::player_keymap::ShortcutPreset;
use super::super::super::super::playback::sleep_timer::SleepTimerAction;
use super::super::super::super::playback_decision::PlaybackMode;
use super::super::super::super::player_preferences::PlayerPreferences;
use super::super::super::super::{ProfileContext, StateHomeGuard, corrupt_backups};
use super::super::paths::SETTINGS_FILE;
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
        opensubtitles_api_key: Some("subtitle-key".to_string()),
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
        torrent_discovery: playr::backend::download::DiscoveryMode::Public,
        shortcuts: ShortcutSettings::for_preset(ShortcutPreset::Vlc),
        accessibility: AccessibilitySettings {
            text_scale_percent: 150,
            high_contrast: true,
            reduce_motion: ReduceMotionSetting::Reduced,
        },
        seeding_policy: SeedingPolicy::Stop,
        download_limit_bps: 512 * 1024,
        upload_limit_bps: 0,
    }
}

fn filters_with_preset() -> (CatalogFilters, Vec<FilterPreset>) {
    (
        CatalogFilters {
            min_rating: Some(7.5),
            genres: vec!["Drama".to_string()],
            watched: WatchedStatus::Unwatched,
            available_only: true,
            ..CatalogFilters::default()
        },
        vec![FilterPreset {
            name: "Weekend".to_string(),
            filters: CatalogFilters {
                genres: vec!["Comedy".to_string()],
                ..CatalogFilters::default()
            },
        }],
    )
}

#[test]
fn roundtrips_through_json() {
    let settings = populated();
    assert_eq!(from_json_value(&to_json_value(&settings)), settings);
    assert_eq!(
        from_json_value(&to_json_value(&UserSettings::default())),
        UserSettings::default()
    );
}

#[test]
fn serializes_unset_options_as_null() {
    let value = to_json_value(&UserSettings::default());
    assert_eq!(value["player"], "vlc");
    assert!(value["quality_cap"].is_null());
    assert!(value["subtitle_lang"].is_null());
    assert_eq!(value["library_dirs"], json!([]));
    assert!(value["ytdlp_bin"].is_null());
    assert!(value["opensubtitles_api_key"].is_null());
}

#[test]
fn corrupt_and_non_object_values_load_as_default() {
    for value in [Value::Null, json!([]), json!("nope"), json!(42)] {
        assert_eq!(from_json_value(&value), UserSettings::default());
    }
}

#[test]
fn missing_and_wrong_typed_fields_fall_back_per_field() {
    let settings = from_json_value(&json!({ "player": "mpv --fs" }));
    assert_eq!(settings.player, "mpv --fs");
    assert_eq!(settings.quality_cap, None);
    assert_eq!(settings.subtitle_lang, None);
    assert_eq!(settings.library_dirs.len(), 0);
    assert_eq!(settings.ytdlp_bin, None);

    let settings = from_json_value(&json!({
        "player": 42,
        "quality_cap": "720",
        "subtitle_lang": 123,
        "library_dirs": "/films",
        "ytdlp_bin": true,
        "unknown": [1, 2, 3],
    }));
    assert_eq!(settings, UserSettings::default());

    let settings = from_json_value(&json!({
        "player": "mpv",
        "quality_cap": "720",
        "subtitle_lang": "en",
    }));
    assert_eq!(settings.player, "mpv");
    assert_eq!(settings.quality_cap, None);
    assert_eq!(settings.subtitle_lang.as_deref(), Some("en"));

    let settings = from_json_value(&json!({
        "player": "   ",
        "subtitle_lang": "  ",
        "ytdlp_bin": "",
    }));
    assert_eq!(settings, UserSettings::default());
}

#[test]
fn issue55_two_profiles_keep_independent_new_values_via_save_to() {
    let dir = tempfile::tempdir().expect("tempdir");
    let alice_path = dir
        .path()
        .join("profiles")
        .join("alice")
        .join("vistora-settings.json");
    let bob_path = dir
        .path()
        .join("profiles")
        .join("bob")
        .join("vistora-settings.json");
    let alice = UserSettings {
        profile: "alice".to_string(),
        audio_track: Some(1),
        subtitle_size: 125,
        subtitle_delay_secs: 2.0,
        autoplay_next_episode: true,
        allow_torrents_without_vpn: true,
        ..UserSettings::default()
    };
    let bob = UserSettings {
        profile: "bob".to_string(),
        audio_track: Some(3),
        subtitle_size: 75,
        subtitle_delay_secs: -3.5,
        autoplay_next_episode: false,
        allow_torrents_without_vpn: false,
        ..UserSettings::default()
    };
    save_to(&alice_path, &alice).expect("save alice");
    save_to(&bob_path, &bob).expect("save bob");
    let loaded_alice = load_from(&alice_path);
    let loaded_bob = load_from(&bob_path);
    assert_eq!(loaded_alice, alice.normalized());
    assert_eq!(loaded_bob, bob.normalized());
    assert_ne!(loaded_alice.audio_track, loaded_bob.audio_track);
    assert_ne!(loaded_alice.subtitle_size, loaded_bob.subtitle_size);
    assert_ne!(
        loaded_alice.subtitle_delay_secs,
        loaded_bob.subtitle_delay_secs
    );
    assert!(loaded_alice.autoplay_next_episode);
    assert!(!loaded_bob.autoplay_next_episode);
    assert!(loaded_alice.allow_torrents_without_vpn);
    assert!(!loaded_bob.allow_torrents_without_vpn);
    let alice_changed = UserSettings {
        audio_track: Some(0),
        subtitle_size: 200,
        subtitle_delay_secs: 0.5,
        ..alice.clone()
    };
    save_to(&alice_path, &alice_changed).expect("re-save alice");
    assert_eq!(load_from(&bob_path), bob.normalized());
    assert_eq!(load_from(&alice_path), alice_changed.normalized());
}

#[test]
fn save_refuses_slug_mismatch_and_roundtrips_matching_ctx() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = StateHomeGuard::set(dir.path());
    let alice_ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let alice = UserSettings {
        profile: "alice".to_string(),
        player: "mpv".to_string(),
        ..UserSettings::default()
    };

    let default_ctx = ProfileContext::from_validated_slug(None);
    let refused = save(&default_ctx, &alice).expect_err("named settings under default ctx");
    assert!(
        matches!(refused, ServiceError::InvalidProfile { .. }),
        "expected InvalidProfile, got {refused:?}"
    );
    let bob = UserSettings {
        profile: "bob".to_string(),
        ..alice.clone()
    };
    let refused = save(&alice_ctx, &bob).expect_err("bob settings under alice ctx");
    assert!(
        matches!(refused, ServiceError::InvalidProfile { .. }),
        "expected InvalidProfile, got {refused:?}"
    );
    assert!(
        !alice_ctx.path(SETTINGS_FILE).exists(),
        "refused saves write nothing"
    );
    assert!(
        !default_ctx.path(SETTINGS_FILE).exists(),
        "refused saves write no default-profile file either"
    );

    save(&alice_ctx, &alice).expect("matching named save");
    assert_eq!(load(&alice_ctx), alice.normalized());

    save(&default_ctx, &UserSettings::default()).expect("matching default save");
    assert_eq!(load(&default_ctx), UserSettings::default());
}

#[test]
fn from_json_skips_non_string_library_entries() {
    let settings = from_json_value(&json!({
        "library_dirs": [" /films ", 42, "", null, "/shows"],
    }));
    assert_eq!(settings.library_dirs, ["/films", "/shows"]);
}

#[test]
fn load_from_quarantines_garbage_file_once_and_returns_default() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-settings.json");
    let garbage: &[u8] = b"\xff\xfe\x00 not json {";
    fs::write(&path, garbage).expect("write garbage file");

    assert_eq!(load_from(&path), UserSettings::default());
    assert!(!path.exists(), "corrupt original must be moved aside");

    let backups = corrupt_backups(dir.path(), "vistora-settings.json");
    assert_eq!(backups.len(), 1, "exactly one quarantine backup");
    assert_eq!(fs::read(&backups[0]).expect("read backup"), garbage);

    assert_eq!(load_from(&path), UserSettings::default());
    assert_eq!(
        corrupt_backups(dir.path(), "vistora-settings.json").len(),
        1
    );
}

#[test]
fn load_from_quarantines_non_object_json() {
    for text in ["[]", "\"nope\"", "42"] {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-settings.json");
        fs::write(&path, text).expect("write non-object file");

        assert_eq!(load_from(&path), UserSettings::default(), "input: {text}");
        assert!(!path.exists(), "non-object original quarantined: {text}");
        let backups = corrupt_backups(dir.path(), "vistora-settings.json");
        assert_eq!(backups.len(), 1, "input: {text}");
        assert_eq!(
            fs::read_to_string(&backups[0]).expect("read backup"),
            text,
            "input: {text}"
        );
    }
}

#[test]
fn load_from_missing_file_does_not_quarantine_anything() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-settings.json");
    assert_eq!(load_from(&path), UserSettings::default());
    assert_eq!(
        corrupt_backups(dir.path(), "vistora-settings.json").len(),
        0
    );
    assert_eq!(
        fs::read_dir(dir.path()).expect("read dir").count(),
        0,
        "missing-file load must not create files"
    );
}

#[cfg(unix)]
#[test]
fn save_to_writes_owner_only_permissions_on_unix() {
    use std::os::unix::fs::PermissionsExt;

    let mode_of = |path: &Path| fs::metadata(path).expect("metadata").permissions().mode() & 0o777;

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-settings.json");
    let mut settings = populated();
    settings.tmdb_api_key = Some("test-key".to_string());
    save_to(&path, &settings).expect("save_to fresh");
    assert_eq!(mode_of(&path), 0o600, "fresh save must be owner-only");
    assert_eq!(load_from(&path), settings.normalized());

    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("loosen destination");
    assert_eq!(mode_of(&path), 0o644);
    save_to(&path, &settings).expect("save_to over loose file");
    assert_eq!(mode_of(&path), 0o600, "loose destination tightened");

    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-settings.json");
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, "stale").expect("write stale temp");
    fs::set_permissions(&temp, fs::Permissions::from_mode(0o644)).expect("loosen temp");
    save_to(&path, &settings).expect("save_to over stale temp");
    assert_eq!(mode_of(&path), 0o600, "stale loose temp tightened");
}

#[cfg(unix)]
#[test]
fn save_to_rejects_symlinked_profile_dir_escaping_state_home() {
    let dir = tempfile::tempdir().expect("tempdir");
    let outside = tempfile::tempdir().expect("outside tempdir");
    let profiles = dir.path().join("profiles");
    fs::create_dir_all(&profiles).expect("mkdir profiles");
    std::os::unix::fs::symlink(outside.path(), profiles.join("alice")).expect("plant symlink");
    let path = profiles.join("alice").join("vistora-settings.json");

    let result = save_to(&path, &populated());
    assert!(result.is_err(), "symlinked profile dir must be rejected");
    assert!(
        !outside.path().join("vistora-settings.json").exists(),
        "no write may escape through the symlink"
    );
}

#[test]
fn load_from_valid_object_with_wrong_typed_fields_does_not_quarantine() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vistora-settings.json");
    fs::write(
        &path,
        r#"{"player":"mpv","quality_cap":"720","subtitle_lang":"en"}"#,
    )
    .expect("write settings file");

    let loaded = load_from(&path);
    assert_eq!(loaded.player, "mpv");
    assert_eq!(loaded.quality_cap, None);
    assert_eq!(loaded.subtitle_lang.as_deref(), Some("en"));
    assert!(path.exists(), "partially valid file stays in place");
    assert_eq!(
        corrupt_backups(dir.path(), "vistora-settings.json").len(),
        0
    );
}

use crate::services::catalog_service::{CatalogFilters, FilterPreset, WatchedStatus};

#[test]
fn issue61_filters_and_presets_roundtrip_through_json() {
    let (filters, presets) = filters_with_preset();
    let settings = UserSettings {
        catalog_filters: filters,
        filter_presets: presets,
        ..UserSettings::default()
    };
    let value = to_json_value(&settings);
    assert_eq!(value["catalog_filters"]["min_rating"], 7.5);
    assert_eq!(value["catalog_filters"]["watched"], "unwatched");
    assert_eq!(value["filter_presets"][0]["name"], "Weekend");
    assert_eq!(from_json_value(&value), settings);
    assert_eq!(
        from_json_value(&to_json_value(&UserSettings::default())),
        UserSettings::default()
    );
}

#[test]
fn issue61_two_profiles_keep_independent_filters_via_save_to() {
    let dir = tempfile::tempdir().expect("tempdir");
    let alice_path = dir
        .path()
        .join("profiles")
        .join("alice")
        .join("vistora-settings.json");
    let bob_path = dir
        .path()
        .join("profiles")
        .join("bob")
        .join("vistora-settings.json");
    let (alice_filters, alice_presets) = filters_with_preset();
    let alice = UserSettings {
        profile: "alice".to_string(),
        catalog_filters: alice_filters,
        filter_presets: alice_presets,
        ..UserSettings::default()
    };
    let bob_filters = CatalogFilters {
        local_only: true,
        ..CatalogFilters::default()
    };
    let bob = UserSettings {
        profile: "bob".to_string(),
        catalog_filters: bob_filters,
        ..UserSettings::default()
    };
    save_to(&alice_path, &alice).expect("save alice");
    save_to(&bob_path, &bob).expect("save bob");
    let loaded_alice = load_from(&alice_path);
    let loaded_bob = load_from(&bob_path);
    assert_eq!(loaded_alice, alice.normalized());
    assert_eq!(loaded_bob, bob.normalized());
    assert_ne!(loaded_alice.catalog_filters, loaded_bob.catalog_filters);
    assert_eq!(loaded_alice.filter_presets.len(), 1);
    assert_eq!(loaded_bob.filter_presets, [] as [FilterPreset; 0]);
    let alice_changed = UserSettings {
        catalog_filters: CatalogFilters::default(),
        filter_presets: Vec::new(),
        ..alice.clone()
    };
    save_to(&alice_path, &alice_changed).expect("re-save alice");
    assert_eq!(load_from(&bob_path), bob.normalized());
    assert_eq!(load_from(&alice_path), alice_changed.normalized());
}

#[test]
fn bookmarks_and_sleep_timer_action_roundtrip_persist_and_recover_malformed_entries() {
    use super::super::super::super::playback::bookmarks::{
        BookmarkAddOutcome, BookmarkSourceKey, BookmarkStore,
    };
    use super::super::super::super::playback::sleep_timer::SleepTimerAction;

    let key = BookmarkSourceKey::parse("local:/library/Film.mkv").expect("valid key");
    let mut store = BookmarkStore::default();
    assert!(matches!(
        store.add(&key, 42.0, Some("Opening"), 7),
        BookmarkAddOutcome::Added { index: 0, .. }
    ));
    let settings = UserSettings {
        sleep_timer_action: SleepTimerAction::Quit,
        bookmarks: store,
        ..UserSettings::default()
    };
    let value = to_json_value(&settings);
    assert_eq!(value["sleep_timer_action"], "quit");
    assert_eq!(
        value["bookmarks"]["local:/library/Film.mkv"][0]["label"],
        "Opening"
    );
    let decoded = from_json_value(&value);
    assert_eq!(decoded, settings);
    assert_eq!(
        decoded.bookmarks.for_source(&key).len(),
        1,
        "bookmarks stay isolated by canonical source identity"
    );

    let dir = tempfile::tempdir().expect("state tempdir");
    let path = dir.path().join("vistora-settings.json");
    save_to(&path, &settings).expect("save bookmarked settings");
    let reopened = load_from(&path);
    assert_eq!(reopened, settings.normalized());
    assert_eq!(reopened.sleep_timer_action, SleepTimerAction::Quit);
    assert_eq!(
        reopened.bookmarks.for_source(&key)[0].position_secs,
        42.0,
        "reopening the isolated store restores the bookmark"
    );
    assert!(
        reopened
            .bookmarks
            .for_source(&BookmarkSourceKey::parse("local:/library/Other.mkv").expect("key"))
            .is_empty(),
        "another source identity stays empty"
    );

    let malformed = json!({
        "sleep_timer_action": "explode",
        "bookmarks": {
            "local:/library/Film.mkv": [
                {"position_secs": 12.0, "label": "Intro", "created_at_unix_secs": 1},
                {"position_secs": -2.0, "label": "Bad"},
                {"position_secs": "nan", "label": "Bad"},
                "junk"
            ],
            "not-a-source": [{"position_secs": 1.0, "label": "Ignored"}]
        }
    });
    let recovered = from_json_value(&malformed);
    assert_eq!(
        recovered.sleep_timer_action,
        SleepTimerAction::Pause,
        "unknown action falls back to Pause"
    );
    let list = recovered.bookmarks.for_source(&key);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].label, "Intro");
    assert_eq!(recovered.bookmarks.source_count(), 1);
}
