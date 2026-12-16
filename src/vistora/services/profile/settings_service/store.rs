use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::super::super::catalog_service::{
    CatalogFilters, filter_presets_from_json_value, filter_presets_to_json_value,
};
use super::super::super::error::{Result, ServiceError};
use super::super::super::playback_decision::PlaybackMode;
use super::super::super::{ProfileContext, decode_string_array, save_json_to};
use super::model::UserSettings;
use super::paths::{SETTINGS_FILE, canonical_settings_path, settings_path_for_profile};
use super::sanitize::{
    DEFAULT_ARTWORK_CACHE_CAP_MIB, DEFAULT_AUTOPLAY_COUNTDOWN_SECS, sanitize_artwork_cache_cap_mib,
    sanitize_autoplay_countdown_secs, sanitize_playback_speed, sanitize_player_volume,
    sanitize_subtitle_delay_secs, sanitize_subtitle_size, valid_quality_cap,
};
use crate::history;

/// The active profile's settings, in boot order (issue #32), failing
/// closed on an invalid explicit profile (issue #51): a valid
/// `$PLAYR_PROFILE` wins; else the canonical settings file's `profile`
/// field selects a named profile whose settings are loaded instead;
/// else (no explicit profile anywhere) the canonical settings
/// themselves are the legitimate default profile. `state_home` is
/// the boot-captured state root (issue #85); every path derives from
/// it, never from a per-call env read.
///
/// # Errors
/// `ServiceError::Validation` or `ServiceError::Containment` — and no
/// settings are loaded at all — when an
/// explicitly-set profile is invalid (non-blank `$PLAYR_PROFILE`, or a
/// non-blank/invalid/wrong-typed `profile` field in the canonical
/// file), or when the selected named profile's directory fails the
/// symlink-containment check (`history::check_profile_dir`). The
/// caller (the Vistora shell) surfaces the message and refuses to
/// load or write any profile state for that boot, rather than
/// silently falling back to the default profile and recording
/// history/watchlist/settings there. The tolerant core path helpers
/// (`history::default_history_path` & friends, used by the CLI) are
/// unchanged; fail-closed lives here, at the GUI boot layer.
///
/// When a named profile is selected, the returned settings carry that
/// slug in `profile` even if the profile's file was missing (fresh
/// defaults) or stale, so in-process saves stay in the profile's file.
/// The GUI calls this once at construction and derives its
/// `ProfileContext` from the returned `profile` (no env write,
/// issue #85 S9); sibling services (history/watchlist/recents)
/// resolve the same profile by threading that ctx.
pub(crate) fn load_for_boot(state_home: Option<&Path>) -> Result<UserSettings> {
    let canonical = canonical_settings_path(state_home);
    let profiles_root = canonical
        .parent()
        .map_or_else(|| PathBuf::from("profiles"), |dir| dir.join("profiles"));
    // Boot boundary (issue #85): the one remaining env read here is
    // the raw `$PLAYR_PROFILE` slug, resolved strictly (fail-closed)
    // by `load_for_boot_from`. The state root arrives explicitly via
    // `state_home` (captured once by the caller at boot), so no
    // per-call env resolution remains after boot.
    let raw_env =
        std::env::var_os(history::PROFILE_ENV).map(|value| value.to_string_lossy().into_owned());
    load_for_boot_from(&canonical, raw_env.as_deref(), &profiles_root, &|slug| {
        settings_path_for_profile(state_home, Some(slug))
    })
}

/// The canonical file's raw `profile` field, strictly (issue #51):
/// `Ok(None)` when the file is missing/corrupt/non-object (no explicit
/// selection discernible — the corrupt-file quarantine/default rules
/// in [`load_from`] still apply to the default load), missing, `null`,
/// or blank; `Ok(Some(slug))` for a valid slug;
/// `Err(ServiceError::Validation(..))` for any other
/// present value (invalid slug string or wrong-typed field).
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

/// [`load_for_boot`] over explicit paths (the boot seam the tests drive
/// against a tempdir): `env_raw` is the raw `$PLAYR_PROFILE` value,
/// `profiles_root` is the containment root for the selected slug, and
/// `profile_path` maps a slug to its settings file. Precedence: valid
/// env slug > canonical file's `profile` > canonical file as-is.
/// An explicitly-set but invalid env or canonical `profile`, or a
/// symlinked/escaping `profiles/<slug>`, is `Err` (fail closed).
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

/// Load the settings for `ctx`'s profile; a missing/corrupt file
/// loads as the default.
///
/// The file is `ctx.path(SETTINGS_FILE)` — the boot-resolved profile
/// (see [`load_for_boot`], the boot resolution point) selects it, so
/// no process-env profile is re-read mid-session. Containment is
/// still validated: a symlinked `profiles/<slug>` (or an escaping
/// path) yields the default rather than following the link.
///
/// Per-field fallbacks apply (see [`from_json_value`]), so the result
/// always passes [`UserSettings::validate`]. A file that exists but is
/// unparseable (invalid UTF-8/JSON or a non-object top level) is
/// quarantined once via `history::quarantine_corrupt` before the
/// default is returned, so the next [`save`] cannot destroy the only
/// copy; a missing or otherwise unreadable file quarantines nothing.
#[must_use]
pub(crate) fn load(ctx: &ProfileContext) -> UserSettings {
    let path = ctx.path(SETTINGS_FILE);
    if history::validate_profile_containment(&path).is_err() {
        return UserSettings::default();
    }
    load_from(&path)
}

/// Load the settings at `path`; see [`load`] for the fallback rules.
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

/// Persist `settings` for `ctx`'s profile atomically (sibling temp
/// file + rename).
///
/// The normalized form is validated before anything touches disk and is
/// what gets written. On a successful persist the metadata service's
/// cached TMDB key is invalidated, so the next TMDB call re-reads this
/// file; a failed save touches neither the file nor the cache.
///
/// This file holds the TMDB key in plaintext (by design — see
/// [`UserSettings::tmdb_api_key`]), so on unix the unique temp file is
/// created owner-only (`0600` at creation, before any content is
/// written — issue #51, via `crate::util::atomic_write_unique`) and
/// the rename carries that mode onto the destination: a pre-existing
/// settings file with looser permissions is tightened on the next
/// successful save. On non-unix targets the permission tightening is
/// a no-op.
///
/// # Errors
/// `ServiceError::InvalidProfile` when `settings.profile` does not
/// match `ctx`'s slug (a mismatched save would write one profile's
/// settings into another profile's file, or the default profile's
/// file), `ServiceError::Validation` when validation fails, or
/// `ServiceError::Containment` / `ServiceError::Io` /
/// `ServiceError::Json` when the file cannot be written.
pub(crate) fn save(ctx: &ProfileContext, settings: &UserSettings) -> Result<()> {
    if crate::history::parse_profile_value(Some(&settings.profile)).as_deref() != ctx.slug() {
        return Err(ServiceError::InvalidProfile {
            env: history::PROFILE_ENV,
        });
    }
    save_to(&ctx.path(SETTINGS_FILE), settings)?;
    // The file changed: drop the metadata service's cached resolved
    // TMDB key so its next call re-reads settings (and the env vars).
    // Invalidation happens only here, after `save_to`'s rename has
    // succeeded — a failed save leaves the cached key untouched.
    super::super::super::metadata_service::invalidate_api_key_cache();
    Ok(())
}

/// Write `settings` to `path` atomically (sibling temp file + rename);
/// the seam [`save`] delegates to with `ctx.path(SETTINGS_FILE)`, split
/// out so the write — in particular its unix `0600` permissions — is
/// testable against a tempdir without touching the process-global path.
///
/// The mode is set on the temp file *before* the rename, so it carries
/// onto `path`; tightening an existing loose destination is a side
/// effect of the rename replacing it. See [`save`] for the rationale.
///
/// # Errors
/// `ServiceError::Validation` when validation fails,
/// `ServiceError::Containment` when profile containment refuses the
/// path, or `ServiceError::Io` / `ServiceError::Json` when the file
/// cannot be written.
fn save_to(path: &Path, settings: &UserSettings) -> Result<()> {
    let normalized = settings.normalized();
    // Validate before containment (unlike other stores); preserve.
    normalized.validate()?;
    save_json_to(
        path,
        &to_json_value(&normalized),
        crate::util::FileMode::OwnerOnly,
    )
}

/// `settings` as a JSON object (the normalized form), for persistence/tests.
///
/// Keys are `player`, `quality_cap`, `subtitle_lang`, `library_dirs`,
/// `ytdlp_bin`, `tmdb_api_key`, `vpn_iface`, `playback_mode`,
/// `embedded_player`, `safe_filter`, `autoplay_next_episode`,
/// `catalog_filters`, `filter_presets` (issue #61),
/// `hash_duplicates` (issue #62) and `artwork_cache_cap_mib`
/// (issue #68); unset options serialize as `null`.
///
/// Both `playback_mode` (via [`PlaybackMode::as_str`]) and the legacy
/// `embedded_player` mirror (`playback_mode != AlwaysExternal`, via
/// the normalized form) are written, so older builds reading the file
/// behave sanely.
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
        "vpn_iface": settings.vpn_iface,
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
        "catalog_filters": settings.catalog_filters.to_json_value(),
        "filter_presets": filter_presets_to_json_value(&settings.filter_presets),
        "hash_duplicates": settings.hash_duplicates,
        "artwork_cache_cap_mib": settings.artwork_cache_cap_mib,
    })
}

/// Settings from a JSON value; never panics and always returns a valid,
/// normalized value.
///
/// Fallbacks, per field: a non-object value, a missing field, a field of
/// the wrong type, or a blank `player` string yield that field's default
/// (`vlc`/`None`/empty); an out-of-range `quality_cap` (or a non-integer,
/// negative, or oversized one) yields `None`; blank `subtitle_lang`/
/// `ytdlp_bin` strings yield `None`; non-string or blank `library_dirs`
/// entries are skipped individually. Unknown fields are ignored.
///
/// `playback_mode` migration: a present, parseable `playback_mode`
/// string wins. Otherwise the legacy `embedded_player` boolean is
/// migrated (`true` → [`PlaybackMode::IntegratedFallback`], `false` →
/// [`PlaybackMode::AlwaysExternal`]); with neither (or an unparseable
/// `playback_mode` and no legacy key) the default
/// (`IntegratedFallback`) applies. The returned `embedded_player` is
/// always derived from the resolved mode.
/// Resolve the authoritative playback mode from a settings JSON object:
/// a parseable `playback_mode` wins; else migrate the legacy
/// `embedded_player` boolean; else the default.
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

/// Parse `library_dirs` from a settings JSON object: non-string or blank
/// entries are skipped individually.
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
    UserSettings {
        player: string("player")
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map_or_else(|| UserSettings::default().player, ToString::to_string),
        quality_cap: object
            .get("quality_cap")
            .and_then(Value::as_u64)
            .and_then(|pixels| u32::try_from(pixels).ok())
            .and_then(valid_quality_cap),
        subtitle_lang: optional("subtitle_lang"),
        library_dirs: parse_library_dirs(object),
        ytdlp_bin: optional("ytdlp_bin"),
        tmdb_api_key: optional("tmdb_api_key"),
        vpn_iface: optional("vpn_iface"),
        playback_mode,
        // Legacy mirror, always derived from the authoritative mode.
        embedded_player: playback_mode != PlaybackMode::AlwaysExternal,
        safe_filter: object
            .get("safe_filter")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        // Issue #25: missing/wrong-typed key defaults off (safe).
        autoplay_next_episode: object
            .get("autoplay_next_episode")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        // Issue #67: missing/wrong-typed key defaults to 10s; finite
        // values clamp to 0..=30 (0 = immediate legacy autoplay).
        autoplay_countdown_secs: object
            .get("autoplay_countdown_secs")
            .and_then(Value::as_u64)
            .and_then(|secs| u32::try_from(secs).ok())
            .map_or(
                DEFAULT_AUTOPLAY_COUNTDOWN_SECS,
                sanitize_autoplay_countdown_secs,
            ),
        // Issue #32: missing/wrong-typed/blank/invalid slug -> default
        // profile (""); older files without the key are unaffected.
        profile: history::parse_profile_value(string("profile")).unwrap_or_default(),
        // Issue #36: missing/wrong-typed keys -> defaults (1.0/1.0/false);
        // finite out-of-range numbers clamp via the sanitizers.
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
        // Issue #55: missing/wrong-typed keys -> defaults
        // (None/100/0.0); out-of-range finite numbers sanitize.
        audio_track: object
            .get("audio_track")
            .and_then(Value::as_u64)
            .and_then(|index| usize::try_from(index).ok()),
        subtitle_size: object
            .get("subtitle_size")
            .and_then(Value::as_u64)
            .and_then(|size| u32::try_from(size).ok())
            .map_or(100, sanitize_subtitle_size),
        subtitle_delay_secs: object
            .get("subtitle_delay_secs")
            .and_then(Value::as_f64)
            .map_or(0.0, sanitize_subtitle_delay_secs),
        // Issue #61: missing/wrong-typed keys -> defaults (unconstrained
        // filter set, no presets); the catalog service sanitizes.
        catalog_filters: object
            .get("catalog_filters")
            .map_or_else(CatalogFilters::default, CatalogFilters::from_json_value),
        filter_presets: object
            .get("filter_presets")
            .map_or_else(Vec::new, filter_presets_from_json_value),
        // Issue #62: missing/wrong-typed key defaults off (opt-in).
        hash_duplicates: object
            .get("hash_duplicates")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        // Issue #68: missing/wrong-typed key -> the former hardcoded
        // 512 MiB default; finite values clamp to 16..=8192.
        artwork_cache_cap_mib: object
            .get("artwork_cache_cap_mib")
            .and_then(Value::as_u64)
            .and_then(|mib| u32::try_from(mib).ok())
            .map_or(
                DEFAULT_ARTWORK_CACHE_CAP_MIB,
                sanitize_artwork_cache_cap_mib,
            ),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use serde_json::json;

    use super::super::super::super::error::ServiceError;
    use super::super::super::super::playback_decision::PlaybackMode;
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
            vpn_iface: None,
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
            catalog_filters: CatalogFilters::default(),
            filter_presets: Vec::new(),
            hash_duplicates: true,
            artwork_cache_cap_mib: 1024,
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
    }

    #[test]
    fn corrupt_and_non_object_values_load_as_default() {
        for value in [Value::Null, json!([]), json!("nope"), json!(42)] {
            assert_eq!(from_json_value(&value), UserSettings::default());
        }
    }

    #[test]
    fn missing_and_wrong_typed_fields_fall_back_per_field() {
        // Missing fields take their defaults.
        let settings = from_json_value(&json!({ "player": "mpv --fs" }));
        assert_eq!(settings.player, "mpv --fs");
        assert_eq!(settings.quality_cap, None);
        assert_eq!(settings.subtitle_lang, None);
        assert_eq!(settings.library_dirs.len(), 0);
        assert_eq!(settings.ytdlp_bin, None);

        // Every field wrong-typed -> wholesale default; unknown ignored.
        let settings = from_json_value(&json!({
            "player": 42,
            "quality_cap": "720",
            "subtitle_lang": 123,
            "library_dirs": "/films",
            "ytdlp_bin": true,
            "unknown": [1, 2, 3],
        }));
        assert_eq!(settings, UserSettings::default());

        // A wrong-typed field does not poison its neighbours.
        let settings = from_json_value(&json!({
            "player": "mpv",
            "quality_cap": "720",
            "subtitle_lang": "en",
        }));
        assert_eq!(settings.player, "mpv");
        assert_eq!(settings.quality_cap, None);
        assert_eq!(settings.subtitle_lang.as_deref(), Some("en"));

        // Blank player -> default; blank optionals -> None.
        let settings = from_json_value(&json!({
            "player": "   ",
            "subtitle_lang": "  ",
            "ytdlp_bin": "",
        }));
        assert_eq!(settings, UserSettings::default());
    }

    #[test]
    fn issue55_two_profiles_keep_independent_new_values_via_save_to() {
        // Persist-on-change seam: values assigned as the player
        // handlers assign them, written via save_to into separate
        // temp profile homes, load back independently.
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
            ..UserSettings::default()
        };
        let bob = UserSettings {
            profile: "bob".to_string(),
            audio_track: Some(3),
            subtitle_size: 75,
            subtitle_delay_secs: -3.5,
            autoplay_next_episode: false,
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
        // Re-saving alice's changed values does not touch bob's file.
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
        // Issue #85 S6: `save(ctx, settings)` writes only when the
        // settings' profile matches the ctx slug; a mismatch is
        // `InvalidProfile` and writes nothing (never another
        // profile's file, never the default profile's file).
        let dir = tempfile::tempdir().expect("tempdir");
        let _state_home = StateHomeGuard::set(dir.path());
        let alice_ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
        let alice = UserSettings {
            profile: "alice".to_string(),
            player: "mpv".to_string(),
            ..UserSettings::default()
        };

        // Named settings under the default ctx, and another slug
        // under alice's ctx, both refuse before touching disk.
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

        // Matching named ctx saves and loads back through the same ctx.
        save(&alice_ctx, &alice).expect("matching named save");
        assert_eq!(load(&alice_ctx), alice.normalized());

        // Matching default ctx (empty profile) saves and loads back.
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

        // Second load sees a missing file: no further quarantine.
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

    /// The settings file holds the plaintext TMDB key, so on unix a
    /// save must land with owner-only (`0600`) permissions: the temp
    /// file is created `0600` and the rename carries that mode onto
    /// the destination, tightening a pre-existing loose file as well
    /// as a stale loose temp file.
    ///
    /// `save` itself resolves its path from the profile context
    /// against the process-global state home, so this exercises the
    /// extracted write helper (`save_to`, the seam `save` delegates
    /// to) against a tempdir instead of mutating any
    /// environment/global path.
    #[cfg(unix)]
    #[test]
    fn save_to_writes_owner_only_permissions_on_unix() {
        use std::os::unix::fs::PermissionsExt;

        let mode_of =
            |path: &Path| fs::metadata(path).expect("metadata").permissions().mode() & 0o777;

        // Fresh destination (nothing there yet).
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vistora-settings.json");
        let mut settings = populated();
        settings.tmdb_api_key = Some("test-key".to_string());
        save_to(&path, &settings).expect("save_to fresh");
        assert_eq!(mode_of(&path), 0o600, "fresh save must be owner-only");
        assert_eq!(load_from(&path), settings.normalized());

        // Pre-existing destination with loose perms is tightened by the
        // rename on the next save.
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).expect("loosen destination");
        assert_eq!(mode_of(&path), 0o644);
        save_to(&path, &settings).expect("save_to over loose file");
        assert_eq!(mode_of(&path), 0o600, "loose destination tightened");

        // A stale loose temp file must not carry its mode through the
        // rename either.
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
        // Issue #51: `profiles/<slug>` pre-planted as a symlink must be
        // rejected, not followed outside the state home.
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

    // ---- Issue #61: persisted catalog filters + presets ----

    use crate::vistora::services::catalog_service::{CatalogFilters, FilterPreset, WatchedStatus};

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
        // Re-saving alice's changed filters does not touch bob's file.
        let alice_changed = UserSettings {
            catalog_filters: CatalogFilters::default(),
            filter_presets: Vec::new(),
            ..alice.clone()
        };
        save_to(&alice_path, &alice_changed).expect("re-save alice");
        assert_eq!(load_from(&bob_path), bob.normalized());
        assert_eq!(load_from(&alice_path), alice_changed.normalized());
    }
}
