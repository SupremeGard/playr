use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::super::super::catalog_service::{
    CatalogFilters, filter_presets_from_json_value, filter_presets_to_json_value,
};
use super::super::super::error::{Result, ServiceError};
use super::super::super::playback::bookmarks::BookmarkStore;
use super::super::super::playback::player_accessibility::AccessibilitySettings;
use super::super::super::playback::player_keymap::ShortcutSettings;
use super::super::super::playback::sleep_timer::SleepTimerAction;
use super::super::super::playback_decision::PlaybackMode;
use super::super::super::player_preferences::PlayerPreferences;
use super::super::super::{ProfileContext, decode_string_array, save_json_to};
use super::model::UserSettings;
use super::paths::{SETTINGS_FILE, canonical_settings_path, settings_path_for_profile};
use super::sanitize::{
    DEFAULT_ARTWORK_CACHE_CAP_MIB, DEFAULT_AUTOPLAY_COUNTDOWN_SECS, sanitize_artwork_cache_cap_mib,
    sanitize_autoplay_countdown_secs, sanitize_playback_speed, sanitize_player_volume,
    sanitize_subtitle_delay_secs, sanitize_subtitle_size, valid_quality_cap,
};
use playr::backend::download::{DiscoveryMode, SeedingPolicy};
use playr::backend::history;

pub(crate) fn load_for_boot(state_home: Option<&Path>) -> Result<UserSettings> {
    let canonical = canonical_settings_path(state_home);
    let profiles_root = canonical
        .parent()
        .map_or_else(|| PathBuf::from("profiles"), |dir| dir.join("profiles"));
    let raw_env =
        std::env::var_os(history::PROFILE_ENV).map(|value| value.to_string_lossy().into_owned());
    load_for_boot_from(&canonical, raw_env.as_deref(), &profiles_root, &|slug| {
        settings_path_for_profile(state_home, Some(slug))
    })
}

fn raw_canonical_profile(canonical: &Path) -> Result<Option<String>> {
    let Ok(text) = fs::read_to_string(canonical) else {
        return Ok(None);
    };
    let Ok(value) = serde_json::from_str::<Value>(&text) else {
        return Ok(None);
    };
    let Some(object) = value.as_object() else {
        return Ok(None);
    };
    match object.get("profile") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(raw)) => history::resolve_profile_strict(Some(raw)).map_err(|bad| {
            ServiceError::Validation(format!(
                "invalid profile {bad:?} in {} (expected a lowercase slug or \"\")",
                canonical.display()
            ))
        }),
        Some(other) => Err(ServiceError::Validation(format!(
            "invalid profile value {other} in {} (expected a lowercase slug or \"\")",
            canonical.display()
        ))),
    }
}

pub(super) fn load_for_boot_from(
    canonical: &Path,
    env_raw: Option<&str>,
    profiles_root: &Path,
    profile_path: &dyn Fn(&str) -> PathBuf,
) -> Result<UserSettings> {
    if let Some(slug) = history::resolve_profile_strict(env_raw).map_err(|bad| {
        ServiceError::Validation(format!(
            "invalid profile {bad:?} in ${} (expected a valid slug); refusing to load the default profile",
            history::PROFILE_ENV
        ))
    })? {
        history::check_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
        let mut settings = load_from(&profile_path(&slug));
        settings.profile = slug;
        return Ok(settings);
    }
    match raw_canonical_profile(canonical)? {
        Some(slug) => {
            history::check_profile_dir(profiles_root, &slug).map_err(ServiceError::Containment)?;
            let mut settings = load_from(&profile_path(&slug));
            settings.profile = slug;
            Ok(settings)
        }
        None => Ok(load_from(canonical)),
    }
}

#[must_use]
pub(crate) fn load(ctx: &ProfileContext) -> UserSettings {
    let path = ctx.path(SETTINGS_FILE);
    if history::validate_profile_containment(&path).is_err() {
        return UserSettings::default();
    }
    load_from(&path)
}

fn load_from(path: &Path) -> UserSettings {
    match fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(value) if value.is_object() => from_json_value(&value),
            Ok(_) | Err(_) => {
                history::quarantine_corrupt(path);
                UserSettings::default()
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            history::quarantine_corrupt(path);
            UserSettings::default()
        }
        Err(_) => UserSettings::default(),
    }
}

pub(crate) fn save(ctx: &ProfileContext, settings: &UserSettings) -> Result<()> {
    if playr::backend::history::parse_profile_value(Some(&settings.profile)).as_deref()
        != ctx.slug()
    {
        return Err(ServiceError::InvalidProfile {
            env: history::PROFILE_ENV,
        });
    }
    save_to(&ctx.path(SETTINGS_FILE), settings)?;
    super::super::super::metadata_service::invalidate_api_key_cache();
    Ok(())
}

fn save_to(path: &Path, settings: &UserSettings) -> Result<()> {
    let normalized = settings.normalized();
    normalized.validate()?;
    save_json_to(
        path,
        &to_json_value(&normalized),
        playr::backend::util::FileMode::OwnerOnly,
    )
}

#[must_use]
pub(crate) fn to_json_value(settings: &UserSettings) -> Value {
    let settings = settings.normalized();
    json!({
        "player": settings.player,
        "quality_cap": settings.quality_cap,
        "subtitle_lang": settings.subtitle_lang,
        "library_dirs": settings.library_dirs,
        "ytdlp_bin": settings.ytdlp_bin,
        "tmdb_api_key": settings.tmdb_api_key,
        "opensubtitles_api_key": settings.opensubtitles_api_key,
        "vpn_iface": settings.vpn_iface,
        "allow_torrents_without_vpn": settings.allow_torrents_without_vpn,
        "playback_mode": settings.playback_mode.as_str(),
        "embedded_player": settings.embedded_player,
        "safe_filter": settings.safe_filter,
        "autoplay_next_episode": settings.autoplay_next_episode,
        "autoplay_countdown_secs": settings.autoplay_countdown_secs,
        "profile": settings.profile,
        "playback_speed": settings.playback_speed,
        "player_volume": settings.player_volume,
        "player_muted": settings.player_muted,
        "audio_track": settings.audio_track,
        "subtitle_size": settings.subtitle_size,
        "subtitle_delay_secs": settings.subtitle_delay_secs,
        "player_preferences": settings.player_preferences.to_json_value(),
        "sleep_timer_action": settings.sleep_timer_action.as_str(),
        "bookmarks": settings.bookmarks.to_json_value(),
        "catalog_filters": settings.catalog_filters.to_json_value(),
        "filter_presets": filter_presets_to_json_value(&settings.filter_presets),
        "hash_duplicates": settings.hash_duplicates,
        "artwork_cache_cap_mib": settings.artwork_cache_cap_mib,
        "shortcuts": settings.shortcuts.to_json_value(),
        "accessibility": settings.accessibility.to_json_value(),
        "torrent_discovery": settings.torrent_discovery.as_str(),
        "seeding_policy": settings.seeding_policy.as_str(),
        "download_limit_bps": settings.download_limit_bps,
        "upload_limit_bps": settings.upload_limit_bps,
    })
}

fn resolve_playback_mode(object: &serde_json::Map<String, Value>) -> PlaybackMode {
    let legacy_embedded = object.get("embedded_player").and_then(Value::as_bool);
    object
        .get("playback_mode")
        .and_then(Value::as_str)
        .and_then(PlaybackMode::parse)
        .unwrap_or_else(|| match legacy_embedded {
            Some(true) => PlaybackMode::IntegratedFallback,
            Some(false) => PlaybackMode::AlwaysExternal,
            None => PlaybackMode::default(),
        })
}

fn parse_library_dirs(object: &serde_json::Map<String, Value>) -> Vec<String> {
    object
        .get("library_dirs")
        .and_then(decode_string_array)
        .unwrap_or_default()
        .into_iter()
        .map(|dir| dir.trim().to_string())
        .filter(|dir| !dir.is_empty())
        .collect()
}

fn parse_sleep_timer_action(object: &serde_json::Map<String, Value>) -> SleepTimerAction {
    object
        .get("sleep_timer_action")
        .and_then(Value::as_str)
        .and_then(SleepTimerAction::parse)
        .unwrap_or_default()
}

fn resolve_player_preferences(
    object: &serde_json::Map<String, Value>,
    legacy_subtitle_size: Option<u32>,
) -> PlayerPreferences {
    match object.get("player_preferences") {
        Some(value @ Value::Object(preferences)) => {
            let mut parsed = PlayerPreferences::from_json_value(Some(value));
            let style_has_size = preferences
                .get("subtitle_style")
                .and_then(Value::as_object)
                .is_some_and(|style| style.contains_key("size_percent"));
            if !style_has_size && let Some(size) = legacy_subtitle_size {
                parsed.subtitle_style.size_percent = size;
            }
            parsed
        }
        Some(_) => PlayerPreferences::from_json_value(object.get("player_preferences")),
        None => PlayerPreferences::from_legacy_flat(legacy_subtitle_size.unwrap_or(100)),
    }
}

#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "speed/volume prefs are f32 by design; the f64 JSON number is clamped right after"
)]
pub(crate) fn from_json_value(value: &Value) -> UserSettings {
    let Some(object) = value.as_object() else {
        return UserSettings::default();
    };
    let string = |key: &str| object.get(key).and_then(Value::as_str);
    let playback_mode = resolve_playback_mode(object);
    let optional = |key: &str| {
        string(key)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(ToString::to_string)
    };
    let legacy_subtitle_size = object
        .get("subtitle_size")
        .and_then(Value::as_u64)
        .and_then(|size| u32::try_from(size).ok())
        .map(sanitize_subtitle_size);
    let player_preferences = resolve_player_preferences(object, legacy_subtitle_size);
    let subtitle_size =
        legacy_subtitle_size.unwrap_or(player_preferences.subtitle_style.size_percent);
    UserSettings {
        player: string("player")
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map_or_else(|| UserSettings::default().player, ToString::to_string),
        quality_cap: parse_quality_cap(object),
        subtitle_lang: optional("subtitle_lang"),
        library_dirs: parse_library_dirs(object),
        ytdlp_bin: optional("ytdlp_bin"),
        tmdb_api_key: optional("tmdb_api_key"),
        opensubtitles_api_key: optional("opensubtitles_api_key"),
        vpn_iface: optional("vpn_iface"),
        allow_torrents_without_vpn: object
            .get("allow_torrents_without_vpn")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        playback_mode,
        embedded_player: playback_mode != PlaybackMode::AlwaysExternal,
        safe_filter: object
            .get("safe_filter")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        autoplay_next_episode: object
            .get("autoplay_next_episode")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        autoplay_countdown_secs: parse_autoplay_countdown_secs(object),
        profile: history::parse_profile_value(string("profile")).unwrap_or_default(),
        playback_speed: object
            .get("playback_speed")
            .and_then(Value::as_f64)
            .map_or(1.0, |speed| sanitize_playback_speed(speed as f32)),
        player_volume: object
            .get("player_volume")
            .and_then(Value::as_f64)
            .map_or(1.0, |volume| sanitize_player_volume(volume as f32)),
        player_muted: object
            .get("player_muted")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        audio_track: parse_audio_track(object),
        subtitle_size,
        subtitle_delay_secs: object
            .get("subtitle_delay_secs")
            .and_then(Value::as_f64)
            .map_or(0.0, sanitize_subtitle_delay_secs),
        player_preferences,
        sleep_timer_action: parse_sleep_timer_action(object),
        bookmarks: BookmarkStore::from_json_value(object.get("bookmarks")),
        catalog_filters: object
            .get("catalog_filters")
            .map_or_else(CatalogFilters::default, CatalogFilters::from_json_value),
        filter_presets: object
            .get("filter_presets")
            .map_or_else(Vec::new, filter_presets_from_json_value),
        hash_duplicates: object
            .get("hash_duplicates")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        artwork_cache_cap_mib: parse_artwork_cache_cap_mib(object),
        shortcuts: ShortcutSettings::from_json_value(object.get("shortcuts")),
        accessibility: AccessibilitySettings::from_json_value(object.get("accessibility")),
        torrent_discovery: parse_torrent_discovery(object),
        seeding_policy: parse_seeding_policy(object),
        download_limit_bps: parse_rate_limit(object, "download_limit_bps"),
        upload_limit_bps: parse_rate_limit(object, "upload_limit_bps"),
    }
}

fn parse_quality_cap(object: &serde_json::Map<String, Value>) -> Option<u32> {
    object
        .get("quality_cap")
        .and_then(Value::as_u64)
        .and_then(|pixels| u32::try_from(pixels).ok())
        .and_then(valid_quality_cap)
}

fn parse_autoplay_countdown_secs(object: &serde_json::Map<String, Value>) -> u32 {
    object
        .get("autoplay_countdown_secs")
        .and_then(Value::as_u64)
        .and_then(|secs| u32::try_from(secs).ok())
        .map_or(
            DEFAULT_AUTOPLAY_COUNTDOWN_SECS,
            sanitize_autoplay_countdown_secs,
        )
}

fn parse_audio_track(object: &serde_json::Map<String, Value>) -> Option<usize> {
    object
        .get("audio_track")
        .and_then(Value::as_u64)
        .and_then(|index| usize::try_from(index).ok())
}

fn parse_artwork_cache_cap_mib(object: &serde_json::Map<String, Value>) -> u32 {
    object
        .get("artwork_cache_cap_mib")
        .and_then(Value::as_u64)
        .and_then(|mib| u32::try_from(mib).ok())
        .map_or(
            DEFAULT_ARTWORK_CACHE_CAP_MIB,
            sanitize_artwork_cache_cap_mib,
        )
}

fn parse_seeding_policy(object: &serde_json::Map<String, Value>) -> SeedingPolicy {
    object
        .get("seeding_policy")
        .and_then(Value::as_str)
        .and_then(SeedingPolicy::parse)
        .unwrap_or_default()
}

fn parse_rate_limit(object: &serde_json::Map<String, Value>, key: &str) -> u32 {
    object
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|bps| u32::try_from(bps).ok())
        .map_or(0, playr::backend::download::sanitize_rate_limit_bps)
}

fn parse_torrent_discovery(object: &serde_json::Map<String, Value>) -> DiscoveryMode {
    object
        .get("torrent_discovery")
        .and_then(Value::as_str)
        .and_then(DiscoveryMode::parse)
        .unwrap_or(DiscoveryMode::Public)
}

#[cfg(test)]
mod tests;
