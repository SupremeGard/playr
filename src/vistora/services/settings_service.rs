//! Persistent user settings (VISTORA-only state, never read by the CLI).
//!
//! One small JSON file next to the watch history
//! (`<state-home>/playr/vistora-settings.json`), written atomically via a
//! sibling temp file + rename, mirroring `watchlist_service::save`.
//!
//! Validation mirrors the CLI flags (`src/cli.rs`): `player` is a free-form
//! command (default `vlc`, may carry arguments such as `mpv --fs`),
//! `quality_cap` is a vertical-pixel cap in
//! [`Height::MIN`]..=[`Height::MAX`] (144..=4320), `subtitle_lang` is a
//! language code such as `en`/`pt-BR`, `library_dirs` are directories to
//! search, `ytdlp_bin` overrides the yt-dlp executable, and
//! The persisted `safe_filter` field is legacy and ignored (see its
//! doc): adult blocking is always on and is not a user setting.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use super::playback_decision::PlaybackMode;
use crate::history;
use crate::media::Height;

/// User settings persisted by VISTORA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserSettings {
    /// Player command; may contain arguments, e.g. `mpv --fs`.
    pub player: String,
    /// Quality cap in vertical pixels (144..=4320), when set.
    pub quality_cap: Option<u32>,
    /// Preferred subtitle language code (`en`, `pt-BR`, …), when set.
    pub subtitle_lang: Option<String>,
    /// Directories searched for local media, in order.
    pub library_dirs: Vec<String>,
    /// yt-dlp executable override, when set (else the default lookup).
    pub ytdlp_bin: Option<String>,
    /// TMDB API key (user-supplied, free from themoviedb.org), when set.
    /// Stored in plaintext in this VISTORA-only settings file — anyone
    /// with access to this file can read it (on unix the file is written
    /// owner-only `0600`, see [`save`], which limits that to the owning
    /// user but does not encrypt it); env `TMDB_API_KEY` remains
    /// an alternative and a set value here wins over the environment.
    pub tmdb_api_key: Option<String>,
    /// Exact VPN interface name required for torrent playback
    /// (`--vpn-iface`), when set; blank means auto-detect
    /// (`tun*`/`wg*`/`tailscale0`). Desktop VPNs (NordVPN, Mullvad, …)
    /// usually need their adapter name here.
    pub vpn_iface: Option<String>,
    /// Three-state playback mode (authoritative; default
    /// [`PlaybackMode::IntegratedFallback`]: integrated player first,
    /// VLC only offered when the integrated player cannot play).
    ///
    /// Precedence: when both this and the legacy `embedded_player`
    /// mirror are set (UI/settings saves), `playback_mode` wins and
    /// `embedded_player` is derived from it (see
    /// [`normalized`](Self::normalized)).
    pub playback_mode: PlaybackMode,
    /// Legacy mirror of `playback_mode`, kept in sync as
    /// `playback_mode != PlaybackMode::AlwaysExternal` so older builds
    /// (and not-yet-migrated readers) see a sane boolean: `true` meant
    /// "play browser-embeddable streams inside VISTORA (WebView video)
    /// instead of always launching the external player". New code
    /// should read `playback_mode`; this field is kept only for
    /// transition/file compatibility and is rewritten on every save
    /// (and written back to JSON alongside `playback_mode`).
    pub embedded_player: bool,
    /// Legacy, ignored: blocking is always on.
    ///
    /// Kept only for file compatibility — old settings files that
    /// carry `"safe_filter": false` still load, and the key still
    /// round-trips, but nothing honors it as a user toggle any more:
    /// normal users cannot disable adult filtering (STRICT mode;
    /// only the machine admin can override, via the moderation env,
    /// for support use). New saves always write `true`.
    pub safe_filter: bool,
    /// Autoplay the next episode when integrated playback ends
    /// (issue #25), default `false`. List-verified only: the next
    /// episode must come from the verified TVMaze episode list for
    /// the series — never the CLI `--next` unverified `+1` heuristic.
    /// Applies to integrated (embedded) plays only: the GUI never
    /// learns when an external player finishes, so external plays
    /// cannot autoplay (accepted residual). A missing key in an older
    /// settings file loads as `false`.
    pub autoplay_next_episode: bool,
}

impl Default for UserSettings {
    fn default() -> Self {
        Self {
            player: "vlc".to_string(),
            quality_cap: None,
            subtitle_lang: None,
            library_dirs: Vec::new(),
            ytdlp_bin: None,
            tmdb_api_key: None,
            vpn_iface: None,
            playback_mode: PlaybackMode::default(),
            embedded_player: true,
            safe_filter: true,
            autoplay_next_episode: false,
        }
    }
}

/// The quality cap unchanged when it is a usable vertical-pixel cap.
///
/// `Height::new` alone only rejects `0` (see `media.rs`); the accepted
/// `--quality` range is [`Height::MIN`]..=[`Height::MAX`], so both checks
/// are applied here.
const fn valid_quality_cap(pixels: u32) -> Option<u32> {
    if Height::new(pixels).is_some() && pixels >= Height::MIN && pixels <= Height::MAX {
        Some(pixels)
    } else {
        None
    }
}

/// Trimmed `value`, or `None` when it is missing or blank after trimming.
fn normalized_optional(value: Option<&String>) -> Option<String> {
    value
        .map(|text| text.trim())
        .filter(|text| !text.is_empty())
        .map(ToString::to_string)
}

impl UserSettings {
    /// This settings value with every string trimmed.
    ///
    /// `subtitle_lang`/`ytdlp_bin` that are blank after trimming become
    /// `None`; blank `library_dirs` entries are dropped (order and
    /// duplicates otherwise preserved). An empty `player` stays empty so
    /// [`validate`](Self::validate) can reject it rather than silently
    /// substituting the default.
    #[must_use]
    pub fn normalized(&self) -> Self {
        Self {
            player: self.player.trim().to_string(),
            quality_cap: self.quality_cap,
            subtitle_lang: normalized_optional(self.subtitle_lang.as_ref()),
            library_dirs: self
                .library_dirs
                .iter()
                .map(|dir| dir.trim())
                .filter(|dir| !dir.is_empty())
                .map(ToString::to_string)
                .collect(),
            ytdlp_bin: normalized_optional(self.ytdlp_bin.as_ref()),
            tmdb_api_key: normalized_optional(self.tmdb_api_key.as_ref()),
            vpn_iface: normalized_optional(self.vpn_iface.as_ref()),
            playback_mode: self.playback_mode,
            // `playback_mode` is authoritative: the legacy mirror is
            // always re-derived from it, never the other way round here.
            embedded_player: self.playback_mode != PlaybackMode::AlwaysExternal,
            safe_filter: self.safe_filter,
            autoplay_next_episode: self.autoplay_next_episode,
        }
    }

    /// Whether these settings are usable as-is.
    ///
    /// Only two things are hard errors: a `player` that is empty after
    /// trimming, and a `quality_cap` outside
    /// [`Height::MIN`]..=[`Height::MAX`]. Blank optional strings
    /// (`subtitle_lang`, `ytdlp_bin`) and blank `library_dirs` entries are
    /// accepted because [`normalized`](Self::normalized) treats them as
    /// absent; call `normalized` (or `save`, which does) to drop them.
    ///
    /// # Errors
    /// `Err(message)` describing the first offending field.
    pub fn validate(&self) -> Result<(), String> {
        if self.player.trim().is_empty() {
            return Err("player must not be empty".to_string());
        }
        if let Some(pixels) = self.quality_cap {
            if valid_quality_cap(pixels).is_none() {
                return Err(format!(
                    "quality_cap must be within {}..={} vertical pixels (got {pixels})",
                    Height::MIN,
                    Height::MAX
                ));
            }
        }
        Ok(())
    }
}

/// The settings file for this process, next to the watch history.
#[must_use]
pub fn settings_path() -> PathBuf {
    history::default_history_path().parent().map_or_else(
        || PathBuf::from("vistora-settings.json"),
        |dir| dir.join("vistora-settings.json"),
    )
}

/// Load the settings; a missing/corrupt file loads as the default.
///
/// Per-field fallbacks apply (see [`from_json_value`]), so the result
/// always passes [`UserSettings::validate`]. A file that exists but is
/// unparseable (invalid UTF-8/JSON or a non-object top level) is
/// quarantined once via [`history::quarantine_corrupt`] before the
/// default is returned, so the next [`save`] cannot destroy the only
/// copy; a missing or otherwise unreadable file quarantines nothing.
#[must_use]
pub fn load() -> UserSettings {
    load_from(&settings_path())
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

/// Persist `settings` atomically (sibling temp file + rename).
///
/// The normalized form is validated before anything touches disk and is
/// what gets written. On a successful persist the metadata service's
/// cached TMDB key is invalidated, so the next TMDB call re-reads this
/// file; a failed save touches neither the file nor the cache.
///
/// This file holds the TMDB key in plaintext (by design — see
/// [`UserSettings::tmdb_api_key`]), so on unix the temp file is created
/// owner-only (`0600`, tightened with an explicit `set_permissions`
/// before any content is written, in case a stale temp file with looser
/// permissions is lying around) and the rename carries that mode onto
/// the destination: a pre-existing settings file with looser
/// permissions is tightened on the next successful save. On non-unix
/// targets the permission tightening is a no-op.
///
/// # Errors
/// `Err(message)` when validation fails or the file cannot be written.
pub fn save(settings: &UserSettings) -> Result<(), String> {
    save_to(&settings_path(), settings)?;
    // The file changed: drop the metadata service's cached resolved
    // TMDB key so its next call re-reads settings (and the env vars).
    // Invalidation happens only here, after `save_to`'s rename has
    // succeeded — a failed save leaves the cached key untouched.
    super::metadata_service::invalidate_api_key_cache();
    Ok(())
}

/// Write `settings` to `path` atomically (sibling temp file + rename);
/// the seam [`save`] delegates to with [`settings_path`], split out so
/// the write — in particular its unix `0600` permissions — is testable
/// against a tempdir without touching the process-global path.
///
/// The mode is set on the temp file *before* the rename, so it carries
/// onto `path`; tightening an existing loose destination is a side
/// effect of the rename replacing it. See [`save`] for the rationale.
///
/// # Errors
/// `Err(message)` when validation fails or the file cannot be written.
fn save_to(path: &Path, settings: &UserSettings) -> Result<(), String> {
    let normalized = settings.normalized();
    normalized.validate()?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
    }
    let text =
        serde_json::to_string_pretty(&to_json_value(&normalized)).map_err(|e| e.to_string())?;
    let temp = path.with_extension("json.tmp");
    write_settings_temp(&temp, &format!("{text}\n"))?;
    fs::rename(&temp, path).map_err(|e| {
        let _ = fs::remove_file(&temp);
        e.to_string()
    })?;
    Ok(())
}

/// Write `contents` to the sibling temp file at `temp`.
///
/// On unix the file is created owner-only (`0600`) via
/// [`OpenOptionsExt::mode`](std::os::unix::fs::OpenOptionsExt::mode)
/// and immediately tightened with an explicit `set_permissions(0o600)`
/// (a stale temp file from an older build would otherwise keep its
/// looser mode, since `mode` applies only at creation). Tightening
/// happens before any content is written. On non-unix targets this is
/// a plain `fs::write`.
///
/// # Errors
/// `Err(message)` when the temp file cannot be created or written.
fn write_settings_temp(temp: &Path, contents: &str) -> Result<(), String> {
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(temp)
            .map_err(|e| e.to_string())?;
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|e| e.to_string())?;
        file.write_all(contents.as_bytes())
            .map_err(|e| e.to_string())?;
    }
    #[cfg(not(unix))]
    {
        fs::write(temp, contents).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// `settings` as a JSON object (the normalized form), for persistence/tests.
///
/// Keys are `player`, `quality_cap`, `subtitle_lang`, `library_dirs`,
/// `ytdlp_bin`, `tmdb_api_key`, `vpn_iface`, `playback_mode`,
/// `embedded_player`, `safe_filter` and `autoplay_next_episode`; unset
/// options serialize as `null`.
///
/// Both `playback_mode` (via [`PlaybackMode::as_str`]) and the legacy
/// `embedded_player` mirror (`playback_mode != AlwaysExternal`, via
/// the normalized form) are written, so older builds reading the file
/// behave sanely.
#[must_use]
pub fn to_json_value(settings: &UserSettings) -> Value {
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
#[must_use]
pub fn from_json_value(value: &Value) -> UserSettings {
    let Some(object) = value.as_object() else {
        return UserSettings::default();
    };
    let string = |key: &str| object.get(key).and_then(Value::as_str);
    // Playback mode: parseable `playback_mode` wins; else migrate the
    // legacy `embedded_player` boolean; else the default.
    let legacy_embedded = object.get("embedded_player").and_then(Value::as_bool);
    let playback_mode = string("playback_mode")
        .and_then(PlaybackMode::parse)
        .unwrap_or_else(|| match legacy_embedded {
            Some(true) => PlaybackMode::IntegratedFallback,
            Some(false) => PlaybackMode::AlwaysExternal,
            None => PlaybackMode::default(),
        });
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
        library_dirs: object
            .get("library_dirs")
            .and_then(Value::as_array)
            .map_or_default(|rows| {
                rows.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|dir| !dir.is_empty())
                    .map(ToString::to_string)
                    .collect()
            }),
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
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;

    use super::*;

    fn populated() -> UserSettings {
        UserSettings {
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
    fn quality_cap_is_bounded_from_json() {
        for (input, expected) in [
            (0_i64, None),
            (143, None),
            (144, Some(144_u32)),
            (720, Some(720_u32)),
            (4320, Some(4320_u32)),
            (4321, None),
            (-720, None),
        ] {
            let settings = from_json_value(&json!({ "quality_cap": input }));
            assert_eq!(
                settings.quality_cap, expected,
                "quality_cap {input} should load as {expected:?}"
            );
        }
        // Non-integer / oversized numbers are also out.
        for input in [json!(720.5), json!(5_000_000_000_u64)] {
            let settings = from_json_value(&json!({ "quality_cap": input }));
            assert_eq!(settings.quality_cap, None);
        }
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
        // Legacy/ignored field: the JSON round-trip (old files load,
        // the key survives) is all that is still guaranteed — it no
        // longer acts as a user toggle.
        assert!(UserSettings::default().safe_filter);
        assert_eq!(to_json_value(&UserSettings::default())["safe_filter"], true);
        // `populated` carries `safe_filter: false`; it must survive JSON.
        assert!(!populated().safe_filter);
        assert_eq!(from_json_value(&to_json_value(&populated())), populated());
        // Explicit values load as given; missing/wrong-typed default on.
        assert!(from_json_value(&json!({ "safe_filter": true })).safe_filter);
        assert!(!from_json_value(&json!({ "safe_filter": false })).safe_filter);
        assert!(from_json_value(&json!({})).safe_filter);
        assert!(from_json_value(&json!({ "safe_filter": "no" })).safe_filter);
        // Normalized form preserves the flag untouched.
        let off = UserSettings {
            safe_filter: false,
            ..UserSettings::default()
        };
        assert!(!off.normalized().safe_filter);
    }

    #[test]
    fn autoplay_next_episode_defaults_off_and_roundtrips() {
        // Safe default off, including for pre-existing settings files
        // that carry no `autoplay_next_episode` key at all.
        assert!(!UserSettings::default().autoplay_next_episode);
        assert_eq!(
            to_json_value(&UserSettings::default())["autoplay_next_episode"],
            false
        );
        assert!(!from_json_value(&json!({})).autoplay_next_episode);
        assert!(!from_json_value(&json!({ "player": "mpv" })).autoplay_next_episode);
        // Wrong-typed values fall back to the safe default off.
        assert!(!from_json_value(&json!({ "autoplay_next_episode": "yes" })).autoplay_next_episode);
        assert!(!from_json_value(&json!({ "autoplay_next_episode": 1 })).autoplay_next_episode);
        // Explicit values load as given and survive a round-trip.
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
            // Both keys are written: the new string and the legacy mirror.
            let value = to_json_value(&settings);
            assert_eq!(value["playback_mode"], mode.as_str());
            assert_eq!(
                value["embedded_player"],
                mode != PlaybackMode::AlwaysExternal
            );
        }
        // `populated` carries a non-default mode; it must survive JSON.
        assert_eq!(from_json_value(&to_json_value(&populated())), populated());
    }

    #[test]
    fn playback_mode_defaults_to_integrated_fallback() {
        assert_eq!(
            UserSettings::default().playback_mode,
            PlaybackMode::IntegratedFallback
        );
        // Missing both keys -> default.
        let settings = from_json_value(&json!({}));
        assert_eq!(settings.playback_mode, PlaybackMode::IntegratedFallback);
        assert!(settings.embedded_player);
    }

    #[test]
    fn legacy_embedded_player_migrates_when_playback_mode_missing() {
        // Pinned migration: a legacy file with only the boolean.
        let settings = from_json_value(&json!({ "embedded_player": false }));
        assert_eq!(settings.playback_mode, PlaybackMode::AlwaysExternal);
        assert!(!settings.embedded_player);

        let settings = from_json_value(&json!({ "embedded_player": true }));
        assert_eq!(settings.playback_mode, PlaybackMode::IntegratedFallback);
        assert!(settings.embedded_player);
    }

    #[test]
    fn garbage_playback_mode_falls_back_to_legacy_then_default() {
        // Unparseable string -> legacy derivation.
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

        // Unparseable string and no legacy key -> default.
        let settings = from_json_value(&json!({ "playback_mode": "banana" }));
        assert_eq!(settings.playback_mode, PlaybackMode::IntegratedFallback);
        assert!(settings.embedded_player);

        // Wrong-typed playback_mode behaves like unparseable.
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
        // Mirror is re-derived, not taken from the file.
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
            // Deliberately inconsistent mirror on input: normalized wins.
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
            vpn_iface: None,
            playback_mode: PlaybackMode::IntegratedFallback,
            embedded_player: true,
            safe_filter: true,
            autoplay_next_episode: false,
        };
        let normalized = settings.normalized();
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
        // An empty-string key setting means "no key": it loads as `None`
        // (so the env fallback in metadata_service can still apply) and
        // a blank value being saved normalizes away the same way.
        for text in ["", "   ", "\t\n"] {
            let settings = from_json_value(&json!({ "tmdb_api_key": text }));
            assert_eq!(settings.tmdb_api_key, None, "input: {text:?}");
        }
        let settings = UserSettings {
            tmdb_api_key: Some("  ".to_string()),
            ..UserSettings::default()
        };
        assert_eq!(settings.normalized().tmdb_api_key, None);
        // A padded real key survives, trimmed.
        let settings = from_json_value(&json!({ "tmdb_api_key": "  key  " }));
        assert_eq!(settings.tmdb_api_key.as_deref(), Some("key"));
    }

    #[test]
    fn from_json_skips_non_string_library_entries() {
        let settings = from_json_value(&json!({
            "library_dirs": [" /films ", 42, "", null, "/shows"],
        }));
        assert_eq!(settings.library_dirs, ["/films", "/shows"]);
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
        // Documented decision: blanks mean "absent" after `normalized`, so
        // they validate; only player/quality_cap are hard errors.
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

    /// Sibling `.corrupt-*.bak` files for `file_name` inside `dir`, sorted.
    fn corrupt_backups(dir: &Path, file_name: &str) -> Vec<PathBuf> {
        let prefix = format!("{file_name}.corrupt-");
        let mut backups: Vec<PathBuf> = fs::read_dir(dir)
            .expect("read dir")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| {
                        name.starts_with(&prefix)
                            && std::path::Path::new(name)
                                .extension()
                                .is_some_and(|ext| ext == "bak")
                    })
            })
            .collect();
        backups.sort();
        backups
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
    /// `save` itself resolves the process-global [`settings_path`], so
    /// this exercises the extracted write helper (`save_to`, the seam
    /// `save` delegates to) against a tempdir instead of mutating any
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
}
