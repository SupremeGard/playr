use crate::media::Height;

/// Preferred playback speed: finite values clamp to `0.25..=4.0`
/// (the bridge's range); non-finite input is the `1.0` default.
#[must_use]
pub(crate) const fn sanitize_playback_speed(speed: f32) -> f32 {
    if speed.is_finite() {
        speed.clamp(0.25, 4.0)
    } else {
        1.0
    }
}

/// Preferred player volume: finite values clamp to `0.0..=1.0`;
/// non-finite input is the `1.0` default.
#[must_use]
pub(crate) const fn sanitize_player_volume(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

/// Preferred subtitle size percent (issue #55): clamped to the
/// bridge's `::cue` range `50..=300`.
#[must_use]
pub(crate) const fn sanitize_subtitle_size(size: u32) -> u32 {
    if size < 50 {
        50
    } else if size > 300 {
        300
    } else {
        size
    }
}

/// Default autoplay-next countdown in seconds (issue #67).
pub(crate) const DEFAULT_AUTOPLAY_COUNTDOWN_SECS: u32 = 10;
/// Maximum autoplay-next countdown in seconds (issue #67).
pub(crate) const MAX_AUTOPLAY_COUNTDOWN_SECS: u32 = 30;

/// Autoplay-next countdown seconds (issue #67): clamped to
/// `0..=30` (`0` = immediate legacy autoplay, no Up-Next card).
#[must_use]
pub(crate) const fn sanitize_autoplay_countdown_secs(secs: u32) -> u32 {
    if secs > MAX_AUTOPLAY_COUNTDOWN_SECS {
        MAX_AUTOPLAY_COUNTDOWN_SECS
    } else {
        secs
    }
}

/// Default artwork-cache cap in MiB (issue #68): the former
/// hardcoded 512 MiB sweep cap.
pub(crate) const DEFAULT_ARTWORK_CACHE_CAP_MIB: u32 = 512;
/// Smallest accepted artwork-cache cap in MiB (issue #68).
pub(crate) const MIN_ARTWORK_CACHE_CAP_MIB: u32 = 16;
/// Largest accepted artwork-cache cap in MiB (issue #68).
pub(crate) const MAX_ARTWORK_CACHE_CAP_MIB: u32 = 8192;

/// Artwork-cache cap in MiB (issue #68): clamped to
/// `16..=8192` so a hand-edited settings file can neither starve
/// the cache to uselessness nor unbound it.
#[must_use]
pub(crate) const fn sanitize_artwork_cache_cap_mib(mib: u32) -> u32 {
    if mib < MIN_ARTWORK_CACHE_CAP_MIB {
        MIN_ARTWORK_CACHE_CAP_MIB
    } else if mib > MAX_ARTWORK_CACHE_CAP_MIB {
        MAX_ARTWORK_CACHE_CAP_MIB
    } else {
        mib
    }
}

/// Next autoplay countdown in the Settings cycle
/// `0 → 5 → 10 → 15 → 30 → 0`; off-cycle (or over-max, sanitized
/// first) values restart at `0` (immediate). Pure.
#[must_use]
pub(crate) const fn next_autoplay_countdown_secs(current: u32) -> u32 {
    match sanitize_autoplay_countdown_secs(current) {
        0 => 5,
        5 => 10,
        10 => 15,
        15 => 30,
        _ => 0,
    }
}

/// Preferred subtitle delay in seconds (issue #55): snapped to the
/// player UI's `0.5s` grid and clamped to `-10.0..=10.0`;
/// non-finite input is the `0.0` default.
#[must_use]
#[allow(
    clippy::float_cmp,
    reason = "normalizing -0.0 to the 0.0 default after snapping"
)]
pub(crate) fn sanitize_subtitle_delay_secs(secs: f64) -> f64 {
    if !secs.is_finite() {
        return 0.0;
    }
    let clamped = ((secs / 0.5).round() * 0.5).clamp(-10.0, 10.0);
    if clamped == 0.0 {
        0.0
    } else {
        clamped
    }
}

/// The quality cap unchanged when it is a usable vertical-pixel cap.
///
/// `Height::new` alone only rejects `0` (see `media.rs`); the accepted
/// `--quality` range is [`Height::MIN`]..=[`Height::MAX`], so both checks
/// are applied here.
pub(super) const fn valid_quality_cap(pixels: u32) -> Option<u32> {
    if Height::new(pixels).is_some() && pixels >= Height::MIN && pixels <= Height::MAX {
        Some(pixels)
    } else {
        None
    }
}

/// Trimmed `value`, or `None` when it is missing or blank after trimming.
pub(super) fn normalized_optional(value: Option<&String>) -> Option<String> {
    value
        .map(|text| text.trim())
        .filter(|text| !text.is_empty())
        .map(ToString::to_string)
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::super::super::super::catalog_service::CatalogFilters;
    use super::super::super::super::playback_decision::PlaybackMode;
    use super::super::model::UserSettings;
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
    fn artwork_cache_cap_defaults_clamps_and_roundtrips() {
        // Issue #68: default is the former hardcoded 512 MiB; older
        // files without the key load it; values clamp to 16..=8192.
        assert_eq!(UserSettings::default().artwork_cache_cap_mib, 512);
        assert_eq!(from_json_value(&json!({})).artwork_cache_cap_mib, 512);
        assert_eq!(
            from_json_value(&json!({ "artwork_cache_cap_mib": "lots" })).artwork_cache_cap_mib,
            512
        );
        for (input, expected) in [
            (0_u32, 16_u32),
            (15, 16),
            (16, 16),
            (512, 512),
            (8192, 8192),
            (8193, 8192),
            (999_999, 8192),
        ] {
            assert_eq!(
                sanitize_artwork_cache_cap_mib(input),
                expected,
                "input {input}"
            );
            assert_eq!(
                from_json_value(&json!({ "artwork_cache_cap_mib": input })).artwork_cache_cap_mib,
                expected,
                "input {input}"
            );
        }
        // Negative / fractional / oversized JSON numbers -> default.
        for input in [json!(-5), json!(1.5), json!(5_000_000_000_u64)] {
            assert_eq!(
                from_json_value(&json!({ "artwork_cache_cap_mib": input })).artwork_cache_cap_mib,
                512,
                "input {input}"
            );
        }
        // Explicit values round-trip (populated carries 1024); the
        // normalized form clamps in-memory garbage too.
        assert_eq!(to_json_value(&populated())["artwork_cache_cap_mib"], 1024);
        assert_eq!(from_json_value(&to_json_value(&populated())), populated());
        let garbage = UserSettings {
            artwork_cache_cap_mib: 0,
            ..UserSettings::default()
        };
        assert_eq!(garbage.normalized().artwork_cache_cap_mib, 16);
    }

    #[test]
    fn autoplay_countdown_defaults_clamps_roundtrips_and_cycles() {
        // Issue #67: default ON with 10s for legacy files; 0 = immediate.
        assert_eq!(
            UserSettings::default().autoplay_countdown_secs,
            DEFAULT_AUTOPLAY_COUNTDOWN_SECS
        );
        assert_eq!(DEFAULT_AUTOPLAY_COUNTDOWN_SECS, 10);
        assert_eq!(MAX_AUTOPLAY_COUNTDOWN_SECS, 30);
        assert_eq!(from_json_value(&json!({})).autoplay_countdown_secs, 10);
        assert_eq!(
            from_json_value(&json!({ "autoplay_countdown_secs": "soon" })).autoplay_countdown_secs,
            10
        );
        for (input, expected) in [(0_u32, 0_u32), (5, 5), (30, 30), (31, 30), (999, 30)] {
            assert_eq!(
                from_json_value(&json!({ "autoplay_countdown_secs": input }))
                    .autoplay_countdown_secs,
                expected,
                "input {input}"
            );
            assert_eq!(sanitize_autoplay_countdown_secs(input), expected);
        }
        let custom = UserSettings {
            autoplay_countdown_secs: 5,
            ..UserSettings::default()
        };
        assert_eq!(to_json_value(&custom)["autoplay_countdown_secs"], 5);
        assert_eq!(from_json_value(&to_json_value(&custom)), custom);
        // Settings cycle: 0 (immediate) → 5 → 10 → 15 → 30 → 0;
        // off-cycle values restart at 0 via the sanitized match.
        assert_eq!(next_autoplay_countdown_secs(0), 5);
        assert_eq!(next_autoplay_countdown_secs(5), 10);
        assert_eq!(next_autoplay_countdown_secs(10), 15);
        assert_eq!(next_autoplay_countdown_secs(15), 30);
        assert_eq!(next_autoplay_countdown_secs(30), 0);
        assert_eq!(next_autoplay_countdown_secs(7), 0);
        assert_eq!(next_autoplay_countdown_secs(999), 0);
    }

    #[test]
    fn playback_prefs_default_roundtrip_and_sanitize() {
        // Issue #36 additive keys: old files without them load defaults.
        let defaults = UserSettings::default();
        assert_eq!(defaults.playback_speed, 1.0);
        assert_eq!(defaults.player_volume, 1.0);
        assert!(!defaults.player_muted);
        let loaded = from_json_value(&json!({ "player": "mpv" }));
        assert_eq!(loaded.playback_speed, 1.0);
        assert_eq!(loaded.player_volume, 1.0);
        assert!(!loaded.player_muted);
        // Explicit values round-trip.
        let custom = UserSettings {
            playback_speed: 1.5,
            player_volume: 0.4,
            player_muted: true,
            ..UserSettings::default()
        };
        assert_eq!(from_json_value(&to_json_value(&custom)), custom);
        let value = to_json_value(&custom);
        assert_eq!(value["playback_speed"], 1.5);
        assert_eq!(value["player_volume"], f64::from(0.4_f32));
        assert_eq!(value["player_muted"], true);
        // Out-of-range finite values clamp; wrong-typed -> defaults.
        let clamped = from_json_value(&json!({
            "playback_speed": 99.0, "player_volume": -2.0, "player_muted": "yes",
        }));
        assert_eq!(clamped.playback_speed, 4.0);
        assert_eq!(clamped.player_volume, 0.0);
        assert!(!clamped.player_muted);
        let clamped_low = from_json_value(&json!({
            "playback_speed": 0.01, "player_volume": 7.0,
        }));
        assert_eq!(clamped_low.playback_speed, 0.25);
        assert_eq!(clamped_low.player_volume, 1.0);
        // Normalized form sanitizes in-memory garbage too.
        let garbage = UserSettings {
            playback_speed: f32::NAN,
            player_volume: f32::INFINITY,
            ..UserSettings::default()
        };
        let normalized = garbage.normalized();
        assert_eq!(normalized.playback_speed, 1.0);
        assert_eq!(normalized.player_volume, 1.0);
    }

    #[test]
    fn issue55_new_playback_fields_default_roundtrip_and_sanitize() {
        // Defaults + legacy files without the keys.
        let defaults = UserSettings::default();
        assert_eq!(defaults.audio_track, None);
        assert_eq!(defaults.subtitle_size, 100);
        assert_eq!(defaults.subtitle_delay_secs, 0.0);
        let legacy = from_json_value(&json!({ "player": "mpv" }));
        assert_eq!(legacy.audio_track, None);
        assert_eq!(legacy.subtitle_size, 100);
        assert_eq!(legacy.subtitle_delay_secs, 0.0);

        // Explicit values round-trip; huge audio index retained as a
        // harmless preference (applied only if that index exists).
        let custom = UserSettings {
            audio_track: Some(9999),
            subtitle_size: 150,
            subtitle_delay_secs: -1.5,
            autoplay_next_episode: true,
            ..UserSettings::default()
        };
        assert_eq!(from_json_value(&to_json_value(&custom)), custom);
        let value = to_json_value(&custom);
        assert_eq!(value["audio_track"], 9999);
        assert_eq!(value["subtitle_size"], 150);
        assert_eq!(value["subtitle_delay_secs"], -1.5);
        assert_eq!(
            to_json_value(&UserSettings::default())["audio_track"],
            Value::Null
        );

        // Size clamps into 50..=300 (0 -> 50, oversized -> 300);
        // wrong-typed/negative fall back to the 100 default.
        for (input, expected) in [
            (json!(0), 50_u32),
            (json!(10), 50),
            (json!(50), 50),
            (json!(300), 300),
            (json!(999), 300),
            (json!(-5), 100),
            (json!("150"), 100),
            (json!(150.5), 100),
        ] {
            let settings = from_json_value(&json!({ "subtitle_size": input }));
            assert_eq!(
                settings.subtitle_size, expected,
                "subtitle_size {input} -> {expected}"
            );
        }

        // Delay clamps to -10..=10 and snaps to 0.5 steps;
        // wrong-typed -> 0.0.
        for (input, expected) in [
            (json!(99.0), 10.0),
            (json!(-99.0), -10.0),
            (json!(0.24), 0.0),
            (json!(0.26), 0.5),
            (json!(-0.26), -0.5),
            (json!(1e308), 10.0),
            (json!("1.0"), 0.0),
        ] {
            let settings = from_json_value(&json!({ "subtitle_delay_secs": input }));
            assert_eq!(
                settings.subtitle_delay_secs, expected,
                "subtitle_delay_secs {input} -> {expected}"
            );
        }

        // Audio track: wrong-typed/negative/non-integer -> None (auto).
        for input in [json!(-1), json!("1"), json!(1.5), json!(true)] {
            let settings = from_json_value(&json!({ "audio_track": input }));
            assert_eq!(settings.audio_track, None, "audio_track {input}");
        }
        assert_eq!(
            from_json_value(&json!({ "audio_track": 2 })).audio_track,
            Some(2)
        );
        assert_eq!(
            from_json_value(&json!({ "audio_track": null })).audio_track,
            None
        );

        // Normalized form sanitizes in-memory garbage too.
        let garbage = UserSettings {
            subtitle_size: 0,
            subtitle_delay_secs: f64::NAN,
            ..UserSettings::default()
        };
        let normalized = garbage.normalized();
        assert_eq!(normalized.subtitle_size, 50);
        assert_eq!(normalized.subtitle_delay_secs, 0.0);
        let infinite = UserSettings {
            subtitle_size: 10_000,
            subtitle_delay_secs: f64::INFINITY,
            ..UserSettings::default()
        };
        let normalized = infinite.normalized();
        assert_eq!(normalized.subtitle_size, 300);
        assert_eq!(normalized.subtitle_delay_secs, 0.0);
        // Sanitizer free functions agree.
        assert_eq!(sanitize_subtitle_size(0), 50);
        assert_eq!(sanitize_subtitle_size(999), 300);
        assert_eq!(sanitize_subtitle_delay_secs(f64::NAN), 0.0);
        assert_eq!(sanitize_subtitle_delay_secs(0.26), 0.5);
        assert_eq!(sanitize_subtitle_delay_secs(-99.0), -10.0);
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
}
