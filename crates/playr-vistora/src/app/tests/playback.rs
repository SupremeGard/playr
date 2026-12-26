use super::*;

#[test]
fn up_next_arm_decision_preserves_autoplay_gates() {
    use super::{UpNextDecision, up_next_arm_action};
    assert_eq!(up_next_arm_action(true, 10), UpNextDecision::Countdown);
    assert_eq!(up_next_arm_action(true, 0), UpNextDecision::PlayNow);
    assert_eq!(up_next_arm_action(false, 10), UpNextDecision::None);
    assert_eq!(up_next_arm_action(false, 0), UpNextDecision::None);
    for (setting, transition, verified, source) in [
        (false, true, true, true),
        (true, false, true, true),
        (true, true, false, true),
        (true, true, true, false),
    ] {
        let would = should_autoplay_next_episode(setting, transition, verified, source);
        assert!(
            !would,
            "legacy gate row must not fire: {setting} {transition} {verified} {source}"
        );
        assert_eq!(up_next_arm_action(would, 10), UpNextDecision::None);
        assert_eq!(up_next_arm_action(would, 0), UpNextDecision::None);
    }
}

#[test]
fn up_next_pending_ticks_expires_cancels_and_guards_generation() {
    use super::{UpNextPending, UpNextTick, up_next_should_play_now, up_next_tick};
    let media = autoplay_series_ref(Some("S01E03"));
    let now = Instant::now();
    let pending = UpNextPending::new(media, 7, now, 10);
    assert_eq!(pending.remaining_secs(now), 10);
    assert_eq!(pending.remaining_secs(now + Duration::from_millis(900)), 10);
    assert_eq!(pending.remaining_secs(now + Duration::from_secs(1)), 9);
    assert_eq!(pending.remaining_secs(now + Duration::from_secs(10)), 0);
    assert_eq!(
        up_next_tick(Some(&pending), 7, true, now),
        UpNextTick::Remaining(10)
    );
    assert_eq!(
        up_next_tick(Some(&pending), 7, true, now + Duration::from_secs(1)),
        UpNextTick::Remaining(9)
    );
    assert_eq!(
        up_next_tick(Some(&pending), 7, true, now + Duration::from_secs(10)),
        UpNextTick::Fire
    );
    assert_eq!(
        up_next_tick(Some(&pending), 7, true, now + Duration::from_secs(11)),
        UpNextTick::Fire
    );
    assert_eq!(
        up_next_tick(Some(&pending), 8, true, now + Duration::from_secs(11)),
        UpNextTick::Cancel
    );
    assert_eq!(
        up_next_tick(Some(&pending), 7, false, now),
        UpNextTick::Cancel
    );
    assert_eq!(up_next_tick(None, 7, true, now), UpNextTick::None);
    assert!(up_next_should_play_now(&pending, 7));
    assert!(!up_next_should_play_now(&pending, 8));
}

#[test]
fn same_play_request_distinguishes_autoplay_next_from_reclick() {
    let current = autoplay_series_ref(Some("S01E02"));
    assert!(is_same_play_request(&current, &current));
    let next = episode_media_ref(&current, 1, 3);
    assert!(!is_same_play_request(&current, &next));
}

#[test]
fn stall_flags_only_at_threshold() {
    assert!(!stall_should_flag(0));
    assert!(!stall_should_flag(STALL_POLL_THRESHOLD - 1));
    assert!(stall_should_flag(STALL_POLL_THRESHOLD));
    assert!(stall_should_flag(STALL_POLL_THRESHOLD + 5));
}

#[test]
fn probed_direct_disposition_routes_remuxable_codecs_to_local_remux() {
    use crate::app_helpers::{ProbedDirectAction, probed_direct_action};
    fn probe(video: Option<&str>, audio: &[&str]) -> CodecProbe {
        CodecProbe {
            video: video.map(str::to_string),
            audio: audio.iter().map(|codec| (*codec).to_string()).collect(),
        }
    }
    let target = "/films/movie.mp4";
    assert_eq!(
        probed_direct_action(target, Some(&probe(Some("h264"), &["aac"]))),
        ProbedDirectAction::Play
    );
    assert_eq!(
        probed_direct_action(target, Some(&probe(Some("h264"), &["dts", "aac"]))),
        ProbedDirectAction::Play
    );
    assert_eq!(
        probed_direct_action(target, Some(&probe(Some("hevc"), &["aac"]))),
        ProbedDirectAction::Remux
    );
    assert_eq!(
        probed_direct_action(target, Some(&probe(Some("h264"), &["dts"]))),
        ProbedDirectAction::Remux
    );
    assert_eq!(
        probed_direct_action(target, Some(&probe(Some("hevc"), &["dts"]))),
        ProbedDirectAction::Remux
    );
    assert_eq!(
        probed_direct_action(target, Some(&probe(Some("mpeg4"), &["aac"]))),
        ProbedDirectAction::Remux
    );
}

#[test]
fn probed_direct_disposition_keeps_external_fallback_for_unremuxable_media() {
    use crate::app_helpers::{ProbedDirectAction, probed_direct_action};
    let target = "/films/audio-only.mp4";
    assert_eq!(
        probed_direct_action(
            target,
            Some(&CodecProbe {
                video: None,
                audio: vec!["ac3".to_string()],
            })
        ),
        ProbedDirectAction::External(FallbackReason::UnsupportedAudioCodec("ac3".to_string()))
    );
}

#[test]
fn probed_direct_disposition_treats_probe_failure_as_play() {
    use crate::app_helpers::{ProbedDirectAction, probed_direct_action};
    assert_eq!(
        probed_direct_action("/films/movie.mp4", None),
        ProbedDirectAction::Play
    );
}

#[test]
fn runtime_media_error_auto_remux_route_matches_only_remuxable_targets() {
    use crate::app_helpers::{AutoRemuxRoute, auto_remux_route_after_runtime_error};
    assert_eq!(
        auto_remux_route_after_runtime_error("https://example.com/movie.mp4", 3),
        Some(AutoRemuxRoute::Remote)
    );
    assert_eq!(
        auto_remux_route_after_runtime_error("https://example.com/live.m3u8", 4),
        None,
        "adaptive live streams are not file remux targets"
    );
    assert_eq!(
        auto_remux_route_after_runtime_error("https://example.com/movie.mp4", 2),
        None,
        "temporary network errors do not trigger a remux"
    );
    assert_eq!(
        auto_remux_route_after_runtime_error("A Movie Title", 4),
        None
    );
}

#[test]
fn seeded_player_prefs_come_from_settings_sanitized() {
    use crate::services::settings_service::UserSettings;
    let settings = UserSettings {
        playback_speed: 1.5,
        player_volume: 0.4,
        player_muted: true,
        audio_track: Some(2),
        subtitle_size: 150,
        subtitle_delay_secs: -1.5,
        ..UserSettings::default()
    };
    let seeded = seeded_player_prefs(&settings);
    assert_eq!(seeded.volume, 0.4);
    assert!(seeded.muted);
    assert_eq!(seeded.speed, 1.5);
    assert_eq!(seeded.audio_track, Some(2));
    assert_eq!(seeded.subtitle_size_percent, 150);
    assert_eq!(seeded.subtitle_offset_secs, -1.5);
    let garbage = UserSettings {
        playback_speed: 99.0,
        player_volume: f32::NAN,
        player_muted: false,
        audio_track: Some(9999),
        subtitle_size: 0,
        subtitle_delay_secs: f64::NAN,
        ..UserSettings::default()
    };
    let seeded = seeded_player_prefs(&garbage);
    assert_eq!(seeded.volume, 1.0);
    assert!(!seeded.muted);
    assert_eq!(seeded.speed, 16.0);
    assert_eq!(seeded.audio_track, Some(9999));
    assert_eq!(seeded.subtitle_size_percent, 50);
    assert_eq!(seeded.subtitle_offset_secs, 0.0);
    let fresh = UserSettings::default();
    let seeded = seeded_player_prefs(&fresh);
    assert_eq!(seeded.volume, 1.0);
    assert!(!seeded.muted);
    assert_eq!(seeded.speed, 1.0);
    assert_eq!(seeded.audio_track, None);
    assert_eq!(seeded.subtitle_size_percent, 100);
    assert_eq!(seeded.subtitle_offset_secs, 0.0);
}

#[test]
fn autoplay_toggle_flips_the_field_the_gate_reads() {
    use crate::services::settings_service::UserSettings;
    let mut settings = UserSettings::default();
    assert!(!settings.autoplay_next_episode);
    assert!(!should_autoplay_next_episode(
        settings.autoplay_next_episode,
        true,
        true,
        true
    ));
    toggle_autoplay_next_episode(&mut settings);
    assert!(settings.autoplay_next_episode);
    assert!(should_autoplay_next_episode(
        settings.autoplay_next_episode,
        true,
        true,
        true
    ));
    toggle_autoplay_next_episode(&mut settings);
    assert!(!settings.autoplay_next_episode);
    assert!(!should_autoplay_next_episode(
        settings.autoplay_next_episode,
        true,
        true,
        true
    ));
}

#[test]
fn mark_unavailable_by_id_only_marks_the_matching_ref() {
    let mut items = vec![
        MediaRef {
            id: "/lib/Gone (2021).mkv".to_string(),
            ..MediaRef::default()
        },
        MediaRef {
            id: "/lib/Present (2020).mkv".to_string(),
            ..MediaRef::default()
        },
    ];
    mark_unavailable_by_id(&mut items, "/lib/Gone (2021).mkv");
    assert!(!items[0].available);
    assert!(items[1].available);
    mark_unavailable_by_id(&mut items, "/no/such/id.mkv");
    assert!(items[1].available, "unknown id marks nothing");
}
