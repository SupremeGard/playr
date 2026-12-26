use playr::backend::media::Height;

#[must_use]
pub(crate) const fn sanitize_playback_speed(speed: f32) -> f32 {
    if speed.is_finite() {
        speed.clamp(0.25, 16.0)
    } else {
        1.0
    }
}

#[must_use]
pub(crate) const fn sanitize_player_volume(volume: f32) -> f32 {
    if volume.is_finite() {
        volume.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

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

pub(crate) const DEFAULT_AUTOPLAY_COUNTDOWN_SECS: u32 = 10;
pub(crate) const MAX_AUTOPLAY_COUNTDOWN_SECS: u32 = 30;

#[must_use]
pub(crate) const fn sanitize_autoplay_countdown_secs(secs: u32) -> u32 {
    if secs > MAX_AUTOPLAY_COUNTDOWN_SECS {
        MAX_AUTOPLAY_COUNTDOWN_SECS
    } else {
        secs
    }
}

pub(crate) const DEFAULT_ARTWORK_CACHE_CAP_MIB: u32 = 512;
pub(crate) const MIN_ARTWORK_CACHE_CAP_MIB: u32 = 16;
pub(crate) const MAX_ARTWORK_CACHE_CAP_MIB: u32 = 8192;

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

#[must_use]
pub(crate) fn sanitize_subtitle_delay_secs(secs: f64) -> f64 {
    if !secs.is_finite() {
        return 0.0;
    }
    let tenths = (secs * 10.0).round().clamp(-100.0, 100.0);
    let clamped = tenths / 10.0;
    if clamped == 0.0 { 0.0 } else { clamped }
}

pub(super) const fn valid_quality_cap(pixels: u32) -> Option<u32> {
    if Height::new(pixels).is_some() && pixels >= Height::MIN && pixels <= Height::MAX {
        Some(pixels)
    } else {
        None
    }
}

pub(super) fn normalized_optional(value: Option<&String>) -> Option<String> {
    value
        .map(|text| text.trim())
        .filter(|text| !text.is_empty())
        .map(ToString::to_string)
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::super::super::super::catalog_service::CatalogFilters;
    use super::super::super::super::playback::bookmarks::BookmarkStore;
    use super::super::super::super::playback::sleep_timer::SleepTimerAction;
    use super::super::super::super::playback_decision::PlaybackMode;
    use super::super::super::super::player_preferences::{
        AssOverride, AudioChannelLayout, AudioOutputDeviceSelection, AudioPassthrough,
        PlaybackExtras, PlayerPreferences, RepeatMode, ReplayGainMode, RgbaColor, SubtitlePosition,
        SubtitleStyle, VideoAdjustments,
    };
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
            opensubtitles_api_key: None,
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
            player_preferences: PlayerPreferences::default(),
            sleep_timer_action: SleepTimerAction::Pause,
            bookmarks: BookmarkStore::default(),
            catalog_filters: CatalogFilters::default(),
            filter_presets: Vec::new(),
            hash_duplicates: true,
            artwork_cache_cap_mib: 1024,
            ..UserSettings::default()
        }
    }

    #[test]
    fn torrent_discovery_defaults_public_and_roundtrips_local() {
        use playr::backend::download::DiscoveryMode;

        assert_eq!(
            UserSettings::default().torrent_discovery,
            DiscoveryMode::Public
        );
        assert_eq!(
            from_json_value(&json!({})).torrent_discovery,
            DiscoveryMode::Public
        );
        let local = UserSettings {
            torrent_discovery: DiscoveryMode::Local,
            ..UserSettings::default()
        };
        assert_eq!(to_json_value(&local)["torrent_discovery"], "local");
        assert_eq!(from_json_value(&to_json_value(&local)), local);
        assert_eq!(
            from_json_value(&json!({"torrent_discovery": "LOCAL"})).torrent_discovery,
            DiscoveryMode::Local
        );
        for bad in [json!("auto"), json!(true), json!(42), json!(null)] {
            assert_eq!(
                from_json_value(&json!({"torrent_discovery": bad})).torrent_discovery,
                DiscoveryMode::Public,
                "bad input {bad} must fall back to public"
            );
        }
    }

    #[test]
    fn artwork_cache_cap_defaults_clamps_and_roundtrips() {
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
        for input in [json!(-5), json!(1.5), json!(5_000_000_000_u64)] {
            assert_eq!(
                from_json_value(&json!({ "artwork_cache_cap_mib": input })).artwork_cache_cap_mib,
                512,
                "input {input}"
            );
        }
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
        let defaults = UserSettings::default();
        assert_eq!(defaults.playback_speed, 1.0);
        assert_eq!(defaults.player_volume, 1.0);
        assert!(!defaults.player_muted);
        let loaded = from_json_value(&json!({ "player": "mpv" }));
        assert_eq!(loaded.playback_speed, 1.0);
        assert_eq!(loaded.player_volume, 1.0);
        assert!(!loaded.player_muted);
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
        let clamped = from_json_value(&json!({
            "playback_speed": 99.0, "player_volume": -2.0, "player_muted": "yes",
        }));
        assert_eq!(clamped.playback_speed, 16.0);
        assert_eq!(clamped.player_volume, 0.0);
        assert!(!clamped.player_muted);
        let clamped_low = from_json_value(&json!({
            "playback_speed": 0.01, "player_volume": 7.0,
        }));
        assert_eq!(clamped_low.playback_speed, 0.25);
        assert_eq!(clamped_low.player_volume, 1.0);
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
        let defaults = UserSettings::default();
        assert_eq!(defaults.audio_track, None);
        assert_eq!(defaults.subtitle_size, 100);
        assert_eq!(defaults.subtitle_delay_secs, 0.0);
        let legacy = from_json_value(&json!({ "player": "mpv" }));
        assert_eq!(legacy.audio_track, None);
        assert_eq!(legacy.subtitle_size, 100);
        assert_eq!(legacy.subtitle_delay_secs, 0.0);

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

        for (input, expected) in [
            (json!(99.0), 10.0),
            (json!(-99.0), -10.0),
            (json!(0.04), 0.0),
            (json!(0.06), 0.1),
            (json!(-0.06), -0.1),
            (json!(1e308), 10.0),
            (json!("1.0"), 0.0),
        ] {
            let settings = from_json_value(&json!({ "subtitle_delay_secs": input }));
            assert_eq!(
                settings.subtitle_delay_secs, expected,
                "subtitle_delay_secs {input} -> {expected}"
            );
        }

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
        assert_eq!(sanitize_subtitle_size(0), 50);
        assert_eq!(sanitize_subtitle_size(999), 300);
        assert_eq!(sanitize_subtitle_delay_secs(f64::NAN), 0.0);
        assert_eq!(sanitize_subtitle_delay_secs(0.06), 0.1);
        assert_eq!(sanitize_subtitle_delay_secs(-99.0), -10.0);
    }

    #[test]
    fn audio_effects_presets_headroom_and_pitch_roundtrip_and_sanitize() {
        let defaults = UserSettings::default();
        assert!(defaults.player_preferences.audio_effects.pitch_correction);
        assert_eq!(
            defaults
                .player_preferences
                .audio_effects
                .equalizer
                .saved_presets,
            Vec::new()
        );

        let loaded = from_json_value(&json!({
            "player": "mpv",
            "player_preferences": {
                "audio_effects": {
                    "equalizer": {
                        "enabled": true,
                        "headroom": true,
                        "preamp_db": 99.0,
                        "bands_db": [99.0, -99.0, 2.5, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                        "saved_presets": [
                            { "name": "  Warm  ", "preamp_db": -3.0, "bands_db": [1.0, 2.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0] },
                            { "name": "warm", "preamp_db": -4.0, "bands_db": [3.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0] },
                            { "name": "   ", "preamp_db": 0.0, "bands_db": [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0] }
                        ]
                    },
                    "compressor": true,
                    "normalizer": true,
                    "stereo_widen": 9.0,
                    "crossfeed": 0.4,
                    "spatializer": true,
                    "stereo_mode": "reverse",
                    "pitch_semitones": 99.0,
                    "pitch_correction": false,
                    "custom_filters": "  volume=-3dB\n , equalizer=f=100:g=2 "
                }
            }
        }));
        let effects = &loaded.player_preferences.audio_effects;
        assert!(effects.equalizer.enabled);
        assert!(effects.equalizer.headroom);
        assert_eq!(effects.equalizer.preamp_db, 12.0);
        assert_eq!(effects.equalizer.bands_db[0], 12.0);
        assert_eq!(effects.equalizer.bands_db[1], -12.0);
        assert_eq!(effects.equalizer.bands_db[2], 2.5);
        assert_eq!(effects.equalizer.saved_presets.len(), 1);
        assert_eq!(effects.equalizer.saved_presets[0].name, "warm");
        assert_eq!(effects.equalizer.saved_presets[0].preamp_db, -4.0);
        assert_eq!(effects.equalizer.saved_presets[0].bands_db[0], 3.0);
        assert!(effects.compressor);
        assert!(effects.normalizer);
        assert_eq!(effects.stereo_widen, 1.0);
        assert_eq!(effects.crossfeed, 0.4);
        assert!(effects.spatializer);
        assert_eq!(
            effects.stereo_mode,
            super::super::super::super::player_preferences::StereoMode::Reverse
        );
        assert_eq!(effects.pitch_semitones, 12.0);
        assert!(!effects.pitch_correction);

        let stored = to_json_value(&loaded);
        assert_eq!(
            stored["player_preferences"]["audio_effects"]["equalizer"]["headroom"],
            true
        );
        assert_eq!(
            stored["player_preferences"]["audio_effects"]["equalizer"]["saved_presets"][0]["name"],
            "warm"
        );
        assert_eq!(
            stored["player_preferences"]["audio_effects"]["pitch_correction"],
            false
        );
        assert_eq!(from_json_value(&stored), loaded);

        let malformed = from_json_value(&json!({
            "player_preferences": {
                "audio_effects": { "equalizer": { "saved_presets": "bad" } }
            }
        }));
        assert_eq!(
            malformed.player_preferences.audio_effects,
            super::super::super::super::player_preferences::AudioEffects::default()
        );
    }

    #[test]
    fn player_preferences_default_sanitize_and_legacy_roundtrip() {
        let defaults = UserSettings::default();
        assert_eq!(defaults.player_preferences, PlayerPreferences::default());

        let legacy = from_json_value(&json!({ "player": "mpv", "subtitle_size": 150 }));
        assert_eq!(
            legacy.player_preferences.subtitle_style.size_percent, 150,
            "legacy flat subtitle size seeds the typed subtitle style"
        );
        assert_eq!(from_json_value(&to_json_value(&legacy)), legacy);

        let nested = from_json_value(&json!({
            "player": "mpv",
            "player_preferences": {
                "video": {
                    "brightness": 9.0,
                    "rotation": "clockwise90",
                    "custom_filters": "  scale=2\n\t",
                },
                "subtitle_style": { "size_percent": 0, "font_family": "  Inter  " },
                "audio_effects": { "stereo_widen": 9.0, "pitch_semitones": -99.0 },
                "playback": { "seek_step_secs": 15, "exact_seek": true, "repeat": "file" }
            }
        }));
        assert_eq!(nested.player_preferences.video.brightness, 1.0);
        assert_eq!(nested.player_preferences.video.custom_filters, "scale=2");
        assert_eq!(nested.player_preferences.subtitle_style.size_percent, 50);
        assert_eq!(
            nested.player_preferences.subtitle_style.font_family,
            "Inter"
        );
        assert_eq!(nested.player_preferences.audio_effects.stereo_widen, 1.0);
        assert_eq!(
            nested.player_preferences.audio_effects.pitch_semitones,
            -12.0
        );
        assert_eq!(
            nested.player_preferences.playback,
            PlaybackExtras {
                repeat: RepeatMode::File,
                exact_seek: true,
                seek_step_secs: 15,
            }
        );
        assert_eq!(from_json_value(&to_json_value(&nested)), nested);
        let stored = to_json_value(&nested);
        assert_eq!(
            stored["player_preferences"]["playback"]["seek_step_secs"],
            15
        );
        assert_eq!(
            stored["player_preferences"]["video"]["rotation"],
            "clockwise90"
        );

        let malformed = from_json_value(&json!({
            "player_preferences": {
                "video": "bad",
                "playback": { "seek_step_secs": 12 },
            }
        }));
        assert_eq!(
            malformed.player_preferences.video,
            VideoAdjustments::default()
        );
        assert_eq!(
            malformed.player_preferences.playback.seek_step_secs, 10,
            "an unsupported seek step falls back to the 10s default"
        );
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one settings fixture covers every subtitle style default, fallback, and mirror"
    )]
    fn subtitle_style_defaults_persist_roundtrip_and_legacy_mirror() {
        let defaults = UserSettings::default();
        assert_eq!(
            defaults.player_preferences.subtitle_style,
            SubtitleStyle::default()
        );
        assert_eq!(defaults.subtitle_size, 100);
        assert_eq!(
            from_json_value(&json!({}))
                .player_preferences
                .subtitle_style,
            SubtitleStyle::default()
        );

        let legacy_only = from_json_value(&json!({
            "player": "mpv",
            "subtitle_size": 150,
        }));
        assert_eq!(
            legacy_only.player_preferences.subtitle_style.size_percent, 150,
            "flat legacy subtitle size seeds the typed style"
        );
        assert_eq!(legacy_only.subtitle_size, 150);

        let partial_preferences_with_legacy = from_json_value(&json!({
            "player": "mpv",
            "subtitle_size": 175,
            "player_preferences": {
                "subtitle_style": { "position": "top" },
            },
        }));
        assert_eq!(
            partial_preferences_with_legacy
                .player_preferences
                .subtitle_style
                .size_percent,
            175,
            "legacy flat size fills a typed style without size_percent"
        );
        assert_eq!(
            partial_preferences_with_legacy
                .player_preferences
                .subtitle_style
                .position,
            SubtitlePosition::Top
        );
        assert_eq!(partial_preferences_with_legacy.subtitle_size, 175);

        let typed_only = from_json_value(&json!({
            "player": "mpv",
            "player_preferences": {
                "subtitle_style": {
                    "font_family": " Fira Sans ",
                    "size_percent": 180,
                    "text_color": { "r": 255, "g": 230, "b": 120, "a": 255 },
                    "background_color": { "r": 12, "g": 22, "b": 44, "a": 180 },
                    "position": "middle",
                    "outline_px": 99.0,
                    "shadow_px": -4.0,
                    "ass_override": "force",
                    "codepage": "  UTF-8  ",
                    "embedded_fonts": false
                }
            },
        }));
        assert_eq!(
            typed_only.subtitle_size, 180,
            "typed style size mirrors into legacy flat subtitle_size"
        );
        let style = &typed_only.player_preferences.subtitle_style;
        assert_eq!(style.font_family, "Fira Sans");
        assert_eq!(
            style.text_color,
            RgbaColor {
                r: 255,
                g: 230,
                b: 120,
                a: 255
            }
        );
        assert_eq!(
            style.background_color,
            RgbaColor {
                r: 12,
                g: 22,
                b: 44,
                a: 180
            }
        );
        assert_eq!(style.position, SubtitlePosition::Middle);
        assert_eq!(style.outline_px, 8.0);
        assert_eq!(style.shadow_px, 0.0);
        assert_eq!(style.ass_override, AssOverride::Force);
        assert_eq!(style.codepage.as_deref(), Some("UTF-8"));
        assert!(!style.embedded_fonts);
        let roundtrip = from_json_value(&to_json_value(&typed_only));
        assert_eq!(roundtrip, typed_only);
        let stored = to_json_value(&typed_only);
        assert_eq!(stored["subtitle_size"], 180);
        assert_eq!(
            stored["player_preferences"]["subtitle_style"]["ass_override"],
            "force"
        );

        let malformed_style = from_json_value(&json!({
            "player_preferences": { "subtitle_style": "bad" },
        }));
        assert_eq!(
            malformed_style.player_preferences.subtitle_style,
            SubtitleStyle::default()
        );
    }

    #[test]
    #[expect(
        clippy::too_many_lines,
        reason = "one settings fixture covers audio default, legacy, malformed, backup round-trip, and sanitize cases"
    )]
    fn audio_preferences_default_roundtrip_sanitize_and_backup_compatibility() {
        let defaults = UserSettings::default();
        assert_eq!(
            defaults.player_preferences.audio.output_device,
            AudioOutputDeviceSelection::Auto
        );
        assert_eq!(
            defaults.player_preferences.audio.volume_ceiling_percent,
            100
        );
        assert_eq!(
            defaults.player_preferences.audio.replay_gain,
            ReplayGainMode::Off
        );
        assert_eq!(
            defaults.player_preferences.audio.channel_layout,
            AudioChannelLayout::Auto
        );
        assert_eq!(
            defaults.player_preferences.audio.passthrough,
            AudioPassthrough::Off
        );
        let legacy = from_json_value(&json!({ "player": "mpv" }));
        assert_eq!(
            legacy.player_preferences.audio,
            super::super::super::super::player_preferences::AudioPreferences::default(),
            "settings without audio defaults load the safe defaults"
        );

        let loaded = from_json_value(&json!({
            "player": "mpv",
            "player_preferences": {
                "audio": {
                    "output_device": "  pulse.alsa  ",
                    "volume_ceiling_percent": 999,
                    "replay_gain": "album",
                    "channel_layout": "surround51",
                    "passthrough": "ac3_dts"
                }
            }
        }));
        assert_eq!(
            loaded.player_preferences.audio.output_device,
            AudioOutputDeviceSelection::Named("pulse.alsa".to_string())
        );
        assert_eq!(loaded.player_preferences.audio.volume_ceiling_percent, 200);
        assert_eq!(
            loaded.player_preferences.audio.replay_gain,
            ReplayGainMode::Album
        );
        assert_eq!(
            loaded.player_preferences.audio.channel_layout,
            AudioChannelLayout::Surround51
        );
        assert_eq!(
            loaded.player_preferences.audio.passthrough,
            AudioPassthrough::Ac3Dts
        );
        let stored = to_json_value(&loaded);
        assert_eq!(
            stored["player_preferences"]["audio"]["output_device"],
            "pulse.alsa"
        );
        assert_eq!(
            stored["player_preferences"]["audio"]["replay_gain"],
            "album"
        );
        assert_eq!(
            stored["player_preferences"]["audio"]["volume_ceiling_percent"],
            200
        );
        assert_eq!(from_json_value(&stored), loaded);

        let auto = from_json_value(&json!({
            "player": "mpv",
            "player_preferences": { "audio": { "output_device": "  AUTO  " } }
        }));
        assert_eq!(
            auto.player_preferences.audio.output_device,
            AudioOutputDeviceSelection::Auto,
            "auto normalizes to the typed automatic device selection"
        );
        for legacy_auto in ["", "auto"] {
            let legacy_auto = from_json_value(&json!({
                "player": "mpv",
                "player_preferences": { "audio": { "output_device": legacy_auto } }
            }));
            assert_eq!(
                legacy_auto.player_preferences.audio.output_device,
                AudioOutputDeviceSelection::Auto
            );
        }
        assert_eq!(
            to_json_value(&UserSettings::default())
                .get("player_preferences")
                .and_then(|value| value.get("audio"))
                .and_then(|value| value.get("output_device"))
                .and_then(|value| value.as_str()),
            Some("auto")
        );

        let malformed = from_json_value(&json!({
            "player": "mpv",
            "player_preferences": { "audio": { "replay_gain": "loud" } }
        }));
        assert_eq!(
            malformed.player_preferences.audio,
            super::super::super::super::player_preferences::AudioPreferences::default()
        );

        let garbage = UserSettings {
            player_preferences: PlayerPreferences {
                audio: super::super::super::super::player_preferences::AudioPreferences {
                    output_device: AudioOutputDeviceSelection::Named(
                        "  device\u{0000}  ".to_string(),
                    ),
                    volume_ceiling_percent: 0,
                    ..Default::default()
                },
                ..PlayerPreferences::default()
            },
            ..UserSettings::default()
        }
        .normalized();
        assert_eq!(
            garbage.player_preferences.audio.output_device,
            AudioOutputDeviceSelection::Named("device".to_string())
        );
        assert_eq!(garbage.player_preferences.audio.volume_ceiling_percent, 100);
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
        for input in [json!(720.5), json!(5_000_000_000_u64)] {
            let settings = from_json_value(&json!({ "quality_cap": input }));
            assert_eq!(settings.quality_cap, None);
        }
    }
}
