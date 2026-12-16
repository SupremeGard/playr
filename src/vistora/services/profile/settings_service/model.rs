use super::super::super::catalog_service::{sanitize_filter_presets, CatalogFilters, FilterPreset};
use super::super::super::error::{Result, ServiceError};
use super::super::super::playback_decision::PlaybackMode;
use super::sanitize::{
    normalized_optional, sanitize_artwork_cache_cap_mib, sanitize_autoplay_countdown_secs,
    sanitize_playback_speed, sanitize_player_volume, sanitize_subtitle_delay_secs,
    sanitize_subtitle_size, valid_quality_cap, DEFAULT_ARTWORK_CACHE_CAP_MIB,
    DEFAULT_AUTOPLAY_COUNTDOWN_SECS,
};
use crate::history;
use crate::media::Height;

/// User settings persisted by VISTORA.
// `PartialEq` only (no `Eq`): the issue #36 playback prefs are `f32`.
#[derive(Debug, Clone, PartialEq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent persisted toggles (embedded mirror, legacy safe_filter, autoplay, muted, hash_duplicates)"
)]
pub(crate) struct UserSettings {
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
    /// owner-only `0600`, see [`super::store::save`], which limits that to the owning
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
    /// the series — never an invented `S/E+1` (the same verified-only
    /// rule CLI `--next` follows since issue #52).
    /// Applies to integrated (embedded) plays only: the GUI never
    /// learns when an external player finishes, so external plays
    /// cannot autoplay (accepted residual). A missing key in an older
    /// settings file loads as `false`.
    pub autoplay_next_episode: bool,
    /// Cancelable delay before an autoplay-next play starts (issue
    /// #67): the Up-Next card counts down from this many seconds;
    /// `0` restores the legacy immediate autoplay. Default `10`
    /// (see [`DEFAULT_AUTOPLAY_COUNTDOWN_SECS`]); clamped to
    /// `0..=30` by [`sanitize_autoplay_countdown_secs`]. A missing/
    /// wrong-typed key in an older file loads as the default.
    pub autoplay_countdown_secs: u32,
    /// Active local profile slug (issue #32), `""` for the default
    /// profile. A valid named slug (see
    /// `history::valid_profile_slug`) means this settings file is the
    /// named profile's own file under `profiles/<slug>/`; the default
    /// profile's file is the canonical sibling of `history.json` and
    /// carries `""`. In the canonical file the field doubles as the
    /// boot-time selector (see [`super::load_for_boot`]). Per-field JSON
    /// loading normalizes invalid values to `""` (never a path part),
    /// but the boot path reads the raw canonical field and rejects an
    /// explicitly invalid value instead of selecting the default
    /// profile (issue #51).
    pub profile: String,
    /// Preferred integrated-player playback speed (issue #36),
    /// `0.25..=4.0`, persisted on every speed-button cycle. Default
    /// `1.0`. A missing/wrong-typed key in an older file loads as
    /// `1.0`; finite out-of-range values clamp (see
    /// [`sanitize_playback_speed`]).
    pub playback_speed: f32,
    /// Preferred integrated-player volume `0.0..=1.0` (issue #36),
    /// persisted when a player session closes (and when a new play
    /// supersedes one). Default `1.0`.
    pub player_volume: f32,
    /// Preferred integrated-player muted flag (issue #36), persisted
    /// with `player_volume`. Default `false`.
    pub player_muted: bool,
    /// Preferred audio-track index (issue #55): `None` = auto/first
    /// track. The stored index is only a preference — it is applied
    /// at session start only when the bridge reports that many
    /// tracks (see `seeded_audio_track` in `app.rs`); when the engine
    /// reports no `audioTracks` (WebKitGTK may not expose them, count
    /// unknown/hidden) the preference simply does not apply and no
    /// track is invented. A huge index is retained harmlessly.
    /// Persisted immediately on an explicit audio-cycle change.
    /// Default `None`; a missing/wrong-typed key loads as `None`.
    pub audio_track: Option<usize>,
    /// Preferred subtitle size percent (issue #55), seeded at every
    /// session start and persisted on an explicit size change.
    /// Default `100`; finite values clamp to `50..=300` (the bridge's
    /// `::cue` range, see `sanitize_subtitle_size`).
    pub subtitle_size: u32,
    /// Preferred subtitle delay in seconds (issue #55), seeded at
    /// every session start and persisted on an explicit delay
    /// change. Default `0.0`; clamped to `-10.0..=10.0` and snapped
    /// to `0.5s` steps like the player UI (see
    /// `sanitize_subtitle_delay_secs`).
    pub subtitle_delay_secs: f64,
    /// The active (Explore/Library) catalog filter set (issue #61),
    /// persisted on every filter-bar change and restored at boot.
    /// The Search page's narrowing set stays session-only in the
    /// shell. A missing/wrong-typed key in an older file loads as the
    /// unconstrained default (see `CatalogFilters::from_json_value`).
    pub catalog_filters: CatalogFilters,
    /// Named filter presets (issue #61), most recently saved first,
    /// bounded by `catalog_service::MAX_FILTER_PRESETS`. A
    /// missing/wrong-typed key loads as empty; bad entries are skipped
    /// individually on load.
    pub filter_presets: Vec<FilterPreset>,
    /// Opt-in duplicate content hashing (issue #62): when `true`, the
    /// Library duplicates view may hash (SHA-256, background,
    /// cancellable, never during playback) the same-size files inside
    /// duplicate candidate groups to verify exact content duplicates.
    /// Default `false`; a missing/wrong-typed key in an older file
    /// loads as `false`. Hashes themselves are in-memory only for
    /// this slice and are never persisted here.
    pub hash_duplicates: bool,
    /// Artwork-cache size cap in MiB (issue #68): the automatic
    /// oldest-first sweep evicts down to this total (files younger
    /// than 24 h are still never evicted). Default
    /// [`DEFAULT_ARTWORK_CACHE_CAP_MIB`] (512, the former hardcoded
    /// cap); clamped to `16..=8192` by
    /// [`sanitize_artwork_cache_cap_mib`]. A missing/wrong-typed key
    /// in an older file loads as the default. Read at sweep time by
    /// `artwork_service` from the persisted file, so a changed value
    /// applies from the next process's first artwork-cache sweep.
    pub artwork_cache_cap_mib: u32,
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
            autoplay_countdown_secs: DEFAULT_AUTOPLAY_COUNTDOWN_SECS,
            profile: String::new(),
            playback_speed: 1.0,
            player_volume: 1.0,
            player_muted: false,
            audio_track: None,
            subtitle_size: 100,
            subtitle_delay_secs: 0.0,
            catalog_filters: CatalogFilters::default(),
            filter_presets: Vec::new(),
            hash_duplicates: false,
            artwork_cache_cap_mib: DEFAULT_ARTWORK_CACHE_CAP_MIB,
        }
    }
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
            autoplay_countdown_secs: sanitize_autoplay_countdown_secs(self.autoplay_countdown_secs),
            // An invalid slug normalizes to the default profile so a
            // hand-edited file can never smuggle a traversal into a
            // path join; `validate` still rejects the raw value.
            profile: history::parse_profile_value(Some(&self.profile)).unwrap_or_default(),
            playback_speed: sanitize_playback_speed(self.playback_speed),
            player_volume: sanitize_player_volume(self.player_volume),
            player_muted: self.player_muted,
            // Audio index retained as-is (issue #55): applicability is
            // decided against the session's reported tracks, never
            // invented here.
            audio_track: self.audio_track,
            subtitle_size: sanitize_subtitle_size(self.subtitle_size),
            subtitle_delay_secs: sanitize_subtitle_delay_secs(self.subtitle_delay_secs),
            // Issue #61: filter set/presets sanitize via the catalog
            // service (genre bounds, rating clamp, preset bounds).
            catalog_filters: self.catalog_filters.normalized(),
            filter_presets: sanitize_filter_presets(&self.filter_presets),
            hash_duplicates: self.hash_duplicates,
            artwork_cache_cap_mib: sanitize_artwork_cache_cap_mib(self.artwork_cache_cap_mib),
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
    /// `ServiceError::Message` describing the first offending field.
    pub fn validate(&self) -> Result<()> {
        if self.player.trim().is_empty() {
            return Err(ServiceError::Message(
                "player must not be empty".to_string(),
            ));
        }
        if let Some(pixels) = self.quality_cap {
            if valid_quality_cap(pixels).is_none() {
                return Err(ServiceError::Message(format!(
                    "quality_cap must be within {}..={} vertical pixels (got {pixels})",
                    Height::MIN,
                    Height::MAX
                )));
            }
        }
        let profile = self.profile.trim();
        if !profile.is_empty() && !history::valid_profile_slug(profile) {
            return Err(ServiceError::Message(format!(
                "profile must be empty or a valid slug (lowercase letters, digits, dashes; got {:?})",
                self.profile
            )));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::super::super::catalog_service::{CatalogFilters, FilterPreset};
    use super::super::super::super::playback_decision::PlaybackMode;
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
    fn profile_field_defaults_to_empty_and_roundtrips() {
        // Default profile is "" (canonical paths, zero migration).
        assert_eq!(UserSettings::default().profile, "");
        assert_eq!(to_json_value(&UserSettings::default())["profile"], "");
        // Old files without the field load as the default profile.
        assert_eq!(from_json_value(&json!({})).profile, "");
        assert_eq!(from_json_value(&json!({ "player": "mpv" })).profile, "");
        // Wrong-typed / blank / invalid values load as default "".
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
        // A valid slug round-trips (padded input is trimmed).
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
        // Invalid slugs normalize away to the default profile on save,
        // but a raw invalid value fails validate().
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
            autoplay_countdown_secs: 999,
            profile: String::new(),
            playback_speed: 1.0,
            player_volume: 1.0,
            player_muted: false,
            audio_track: None,
            subtitle_size: 100,
            subtitle_delay_secs: 0.0,
            catalog_filters: CatalogFilters::default(),
            filter_presets: Vec::new(),
            hash_duplicates: false,
            artwork_cache_cap_mib: 512,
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

    #[test]
    fn issue61_filter_fields_default_and_legacy_files_load_them() {
        let defaults = UserSettings::default();
        assert_eq!(defaults.catalog_filters, CatalogFilters::default());
        assert_eq!(defaults.filter_presets, [] as [FilterPreset; 0]);
        // Legacy files without the keys load defaults for the new fields.
        for value in [json!({}), json!({ "player": "mpv" })] {
            let loaded = from_json_value(&value);
            assert_eq!(loaded.catalog_filters, CatalogFilters::default(), "{value}");
            assert!(loaded.filter_presets.is_empty(), "{value}");
        }
        // Wrong-typed containers fall back per-field, neighbours intact.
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
    fn issue62_hash_duplicates_defaults_off_and_loads_legacy_as_off() {
        // Opt-in only (issue #62): default, legacy files without the
        // key, and wrong-typed values all load as off.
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
        // An explicit true survives a round-trip and normalization.
        assert!(from_json_value(&json!({ "hash_duplicates": true })).hash_duplicates);
        let on = UserSettings {
            hash_duplicates: true,
            ..UserSettings::default()
        };
        assert_eq!(from_json_value(&to_json_value(&on)), on);
        assert!(on.normalized().hash_duplicates);
        assert!(!UserSettings::default().normalized().hash_duplicates);
    }
}
