use super::snapshot_fixture as snapshot;
use super::*;
use crate::state::player_ui_state::{ChapterUi, MediaInfo, PlayerTrack, TrackId, TrackKind};
#[test]
fn parse_player_snapshot_reads_volume_muted_ended_rate() {
    let snap = parse_player_snapshot(&serde_json::json!({
        "t": 12.0, "d": 100.0, "paused": false,
        "vol": 0.4, "muted": true, "ended": false, "rate": 1.5,
    }));
    assert_eq!(snap.volume, Some(0.4));
    assert_eq!(snap.muted, Some(true));
    assert_eq!(snap.ended, Some(false));
    assert_eq!(snap.rate, Some(1.5));

    let ended = parse_player_snapshot(&serde_json::json!({ "ended": true }));
    assert_eq!(ended.ended, Some(true));

    let progressive = parse_player_snapshot(&serde_json::json!({ "st": 3, "rs": 4 }));
    assert_eq!(progressive.source_token, 3);
    assert_eq!(progressive.ready_state, Some(4));
    let missing = parse_player_snapshot(&serde_json::json!({}));
    assert_eq!(missing.source_token, 0);
    assert_eq!(missing.ready_state, None);
}
#[test]
fn parse_player_snapshot_missing_new_fields_fall_back_to_none() {
    let snap = parse_player_snapshot(&serde_json::json!({}));
    assert_eq!(snap.volume, None);
    assert_eq!(snap.muted, None);
    assert_eq!(snap.ended, None);
    assert_eq!(snap.rate, None);
    let nulls = parse_player_snapshot(&serde_json::Value::Null);
    assert_eq!(nulls.volume, None);
    assert_eq!(nulls.muted, None);
    assert_eq!(nulls.ended, None);
    assert_eq!(nulls.rate, None);
    assert_eq!(nulls.menu_events.len(), 0);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one fixture asserts every rich track, chapter, and media field"
)]
fn parse_player_snapshot_parses_rich_tracks_chapters_and_media_info() {
    let snap = parse_player_snapshot(&serde_json::json!({
        "tracks": [
            {
                "id": 1, "kind": "video", "title": "Feature", "language": "und",
                "codec": "hevc", "external_path": null, "rotation": 90,
                "width": 3840, "height": 2160, "albumart": false, "selected": true
            },
            {
                "id": 2, "kind": "audio", "title": "Commentary",
                "language": "eng", "codec": "eac3", "external_path": "/tmp/audio.eac3",
                "rotation": null, "width": null, "height": null,
                "albumart": false, "selected": false
            },
            { "id": 3, "kind": "unknown", "selected": false },
            "garbage",
        ],
        "chapters": [
            { "time": 300.0, "title": "Part Two" },
            { "start_secs": 0.0, "title": "  " },
            { "start_secs": 300.0, "title": "Duplicate" },
            { "start_secs": -1.0, "title": "Bad" },
            { "title": "No time" },
        ],
        "media": {
            "container": "matroska,webm",
            "file_size_bytes": 8_589_934_592_u64,
            "video_codec": "hevc",
            "video_width": 3840,
            "video_height": 2160,
            "video_fps": 23.976,
            "video_fps_estimated": 59.94,
            "video_bitrate_bps": 40_000_000,
            "video_pixel_format": "yuv420p10le",
            "video_color_matrix": "bt2020nc",
            "video_color_transfer": "smpte2084",
            "video_color_primaries": "bt2020",
            "video_color_range": "limited",
            "video_decoder": "hevc",
            "video_hwdec": "vaapi",
            "audio_codec": "eac3",
            "audio_channels": 6,
            "audio_channel_layout": "5.1",
            "audio_sample_rate": 48_000,
            "audio_bitrate_bps": 640_000,
            "dropped_frames": 2,
            "decoder_dropped_frames": 1,
            "buffered_secs": 12.5,
            "cache_paused": true,
            "av_sync_secs": 0.004,
        }
    }));
    assert_eq!(
        snap.tracks.as_deref(),
        Some(
            &[
                PlayerTrack {
                    id: TrackId(1),
                    kind: TrackKind::Video,
                    title: Some("Feature".to_string()),
                    language: Some("und".to_string()),
                    codec: Some("hevc".to_string()),
                    external_path: None,
                    rotation: Some(90),
                    width: Some(3840),
                    height: Some(2160),
                    albumart: false,
                    selected: true,
                },
                PlayerTrack {
                    id: TrackId(2),
                    kind: TrackKind::Audio,
                    title: Some("Commentary".to_string()),
                    language: Some("eng".to_string()),
                    codec: Some("eac3".to_string()),
                    external_path: Some("/tmp/audio.eac3".to_string()),
                    rotation: None,
                    width: None,
                    height: None,
                    albumart: false,
                    selected: false,
                },
            ][..]
        )
    );
    assert_eq!(
        snap.chapters,
        Some(vec![
            ChapterUi {
                start_secs: 0.0,
                title: "Chapter 1".to_string(),
            },
            ChapterUi {
                start_secs: 300.0,
                title: "Part Two".to_string(),
            },
        ])
    );
    let media = snap.media_info.as_ref().expect("media info parsed");
    assert_eq!(media.container.as_deref(), Some("matroska,webm"));
    assert_eq!(media.file_size_bytes, Some(8_589_934_592));
    assert_eq!(media.video_codec.as_deref(), Some("hevc"));
    assert_eq!(media.video_width, Some(3840));
    assert_eq!(media.video_height, Some(2160));
    assert_eq!(media.video_fps, Some(23.976));
    assert_eq!(media.video_fps_estimated, Some(59.94));
    assert_eq!(media.video_bitrate_bps, Some(40_000_000));
    assert_eq!(media.video_pixel_format.as_deref(), Some("yuv420p10le"));
    assert_eq!(media.video_color_matrix.as_deref(), Some("bt2020nc"));
    assert_eq!(media.video_color_transfer.as_deref(), Some("smpte2084"));
    assert_eq!(media.video_color_primaries.as_deref(), Some("bt2020"));
    assert_eq!(media.video_color_range.as_deref(), Some("limited"));
    assert_eq!(media.video_decoder.as_deref(), Some("hevc"));
    assert_eq!(media.video_hwdec.as_deref(), Some("vaapi"));
    assert_eq!(media.audio_codec.as_deref(), Some("eac3"));
    assert_eq!(media.audio_channels, Some(6));
    assert_eq!(media.audio_channel_layout.as_deref(), Some("5.1"));
    assert_eq!(media.audio_sample_rate, Some(48_000));
    assert_eq!(media.audio_bitrate_bps, Some(640_000));
    assert_eq!(media.dropped_frames, Some(2));
    assert_eq!(media.decoder_dropped_frames, Some(1));
    assert_eq!(media.buffered_secs, Some(12.5));
    assert_eq!(media.cache_paused, Some(true));
    assert_eq!(media.av_sync_secs, Some(0.004));
}

#[test]
fn parse_player_snapshot_missing_metadata_is_none_and_empty_lists_are_authoritative() {
    let missing = parse_player_snapshot(&serde_json::json!({}));
    assert_eq!(missing.tracks, None);
    assert_eq!(missing.chapters, None);
    assert_eq!(missing.media_info, None);

    let malformed = parse_player_snapshot(&serde_json::json!({
        "tracks": "nope",
        "chapters": { "bad": true },
        "media": [1, 2],
    }));
    assert_eq!(malformed.tracks, None);
    assert_eq!(malformed.chapters, None);
    assert_eq!(malformed.media_info, None);

    let empty = parse_player_snapshot(&serde_json::json!({
        "tracks": [],
        "chapters": [],
        "media": {},
    }));
    assert_eq!(empty.tracks, Some(Vec::new()));
    assert_eq!(empty.chapters, Some(Vec::new()));
    assert_eq!(empty.media_info, Some(MediaInfo::default()));
}

#[test]
fn reconcile_updates_and_clears_native_metadata_without_touching_legacy_snapshots() {
    let mut ui = PlayerUiState {
        chapters: vec![ChapterUi {
            start_secs: 0.0,
            title: "Probed".to_string(),
        }],
        ..PlayerUiState::default()
    };
    let mut completed = false;
    let mut rate = 1.0_f32;
    let rich = parse_player_snapshot(&serde_json::json!({
        "tracks": [{
            "id": 2, "kind": "audio", "title": "English", "language": "eng",
            "codec": "aac", "selected": true
        }],
        "chapters": [{ "start_secs": 10.0, "title": "Snapshot" }],
        "media": { "container": "mp4", "audio_codec": "aac" }
    }));
    reconcile_player_snapshot_fields(&mut ui, &rich, &mut completed, &mut rate, true);
    assert_eq!(ui.tracks.len(), 1);
    assert_eq!(ui.tracks[0].title.as_deref(), Some("English"));
    assert_eq!(ui.chapters.len(), 1);
    assert_eq!(ui.chapters[0].title, "Snapshot");
    assert_eq!(ui.media_info.container.as_deref(), Some("mp4"));

    let legacy = snapshot(None, 0, 0.0, -1);
    reconcile_player_snapshot_fields(&mut ui, &legacy, &mut completed, &mut rate, true);
    assert_eq!(ui.tracks.len(), 1, "missing fields keep previous tracks");
    assert_eq!(ui.chapters[0].title, "Snapshot");
    assert_eq!(ui.media_info.container.as_deref(), Some("mp4"));

    let cleared = parse_player_snapshot(&serde_json::json!({
        "tracks": [],
        "chapters": [],
        "media": {},
    }));
    reconcile_player_snapshot_fields(&mut ui, &cleared, &mut completed, &mut rate, false);
    assert!(
        ui.tracks.is_empty(),
        "authoritative empty list clears tracks"
    );
    assert!(
        ui.chapters.is_empty(),
        "authoritative empty list clears chapters"
    );
    assert_eq!(ui.media_info, MediaInfo::default());
}

#[test]
fn parse_player_snapshot_parses_bounded_menu_events_defensively() {
    let snap = parse_player_snapshot(&serde_json::json!({
        "me": [
            [1, "toggle_subtitles"],
            [2, "chapter:12.5"],
            ["bad-id", "close"],
            [3, 4],
            [4],
            [5, "loop_set_a", "extra"],
            [-1, "close"],
            [2.5, "close"],
            [6, "unknown_action"],
        ],
    }));
    assert_eq!(
        snap.menu_events,
        vec![
            MenuActionEvent {
                id: 1,
                action: "toggle_subtitles".to_string(),
            },
            MenuActionEvent {
                id: 2,
                action: "chapter:12.5".to_string(),
            },
            MenuActionEvent {
                id: 6,
                action: "unknown_action".to_string(),
            },
        ],
        "valid pairs preserve order and malformed entries are ignored"
    );

    for missing in [
        serde_json::json!({}),
        serde_json::json!({ "me": null }),
        serde_json::json!({ "me": "not-an-array" }),
    ] {
        assert_eq!(
            parse_player_snapshot(&missing).menu_events.len(),
            0,
            "missing or malformed me yields no events: {missing}"
        );
    }

    let many: Vec<serde_json::Value> = (1..=40)
        .map(|id| serde_json::json!([id, "close"]))
        .collect();
    let bounded = parse_player_snapshot(&serde_json::json!({ "me": many }));
    assert_eq!(bounded.menu_events.len(), 32, "parsing stays bounded");
    assert_eq!(bounded.menu_events.first().map(|event| event.id), Some(1));
    assert_eq!(bounded.menu_events.last().map(|event| event.id), Some(32));
}
#[test]
fn snapshot_reconciles_page_mute_volume_and_rate_into_ui() {
    let mut ui = PlayerUiState::default();
    let mut completed = false;
    let mut rate = 1.0_f32;
    let snap = PlayerSnapshot {
        volume: Some(0.4),
        muted: Some(true),
        ended: Some(false),
        rate: Some(1.5),
        ..snapshot(None, 0, 0.0, -1)
    };
    reconcile_player_snapshot_fields(&mut ui, &snap, &mut completed, &mut rate, true);
    assert!((ui.volume - 0.4).abs() < f32::EPSILON);
    assert!(ui.muted);
    assert!((rate - 1.5).abs() < f32::EPSILON);
    assert!(!completed);

    let snap = PlayerSnapshot {
        volume: Some(9.0),
        muted: Some(false),
        ended: None,
        rate: Some(f32::NAN),
        ..snapshot(None, 0, 0.0, -1)
    };
    reconcile_player_snapshot_fields(&mut ui, &snap, &mut completed, &mut rate, true);
    assert_eq!(ui.volume, 1.0);
    assert!(!ui.muted);
    assert!((rate - 1.5).abs() < f32::EPSILON, "NaN rate ignored");
}
#[test]
fn snapshot_ended_latches_completion_and_clears_on_replay() {
    let mut ui = PlayerUiState {
        playing: true,
        buffering: true,
        ..PlayerUiState::default()
    };
    let mut completed = false;
    let mut rate = 1.0_f32;
    let ended = PlayerSnapshot {
        ended: Some(true),
        ..snapshot(None, 0, 0.0, -1)
    };
    reconcile_player_snapshot_fields(&mut ui, &ended, &mut completed, &mut rate, true);
    assert!(completed, "ended latches the session-completed flag");
    assert!(!ui.playing, "completed presentation: not playing");
    assert!(!ui.buffering, "completed presentation: not buffering");
    assert!(ui.can_embed, "ended is completion, not a failure latch");

    let replay = PlayerSnapshot {
        ended: Some(false),
        ..snapshot(None, 0, 0.0, -1)
    };
    reconcile_player_snapshot_fields(&mut ui, &replay, &mut completed, &mut rate, true);
    assert!(!completed);
}
#[test]
fn snapshot_missing_new_fields_leave_ui_state_untouched() {
    let mut ui = PlayerUiState {
        volume: 0.3,
        muted: true,
        playing: true,
        ..PlayerUiState::default()
    };
    let mut completed = true;
    let mut rate = 1.5_f32;
    let snap = snapshot(None, 0, 0.0, -1);
    reconcile_player_snapshot_fields(&mut ui, &snap, &mut completed, &mut rate, true);
    assert!((ui.volume - 0.3).abs() < f32::EPSILON);
    assert!(ui.muted);
    assert!(ui.playing);
    assert!(completed, "missing ended must not clear the latch");
    assert!((rate - 1.5).abs() < f32::EPSILON);
}
#[test]
fn no_video_snapshot_detects_audio_only_playback() {
    assert!(snapshot_has_no_video(&snapshot(Some(3.0), 0, 0.0, 0)));
    assert!(!snapshot_has_no_video(&snapshot(Some(1.0), 0, 0.0, 0)));
    assert!(!snapshot_has_no_video(&snapshot(Some(3.0), 0, 1920.0, 1)));
    assert!(!snapshot_has_no_video(&snapshot(Some(3.0), 0, 0.0, -1)));
    assert!(!snapshot_has_no_video(&snapshot(Some(3.0), 4, 0.0, 0)));
    assert!(!snapshot_has_no_video(&snapshot(None, 0, 0.0, 0)));
}
#[test]
fn command_debounce_collapses_duplicate_deliveries() {
    let t0 = Instant::now();
    assert!(debounce_allows(None, t0));
    assert!(!debounce_allows(Some(t0), t0));
    assert!(!debounce_allows(Some(t0), t0 + Duration::from_millis(599)));
    assert!(debounce_allows(Some(t0), t0 + COMMAND_DEBOUNCE));
    assert!(debounce_allows(
        Some(t0),
        t0 + COMMAND_DEBOUNCE + Duration::from_secs(5)
    ));
    assert!(!debounce_allows(Some(t0 + Duration::from_secs(1)), t0));
}
#[test]
fn activity_instant_from_idle_rejects_garbage() {
    let now = Instant::now();
    let at = activity_instant_from_idle(now, 1500.0).expect("valid idle");
    assert!(at < now);
    assert!(now.duration_since(at) >= Duration::from_millis(1500));
    assert_eq!(activity_instant_from_idle(now, -1.0), None);
    assert_eq!(activity_instant_from_idle(now, f64::NAN), None);
    assert_eq!(activity_instant_from_idle(now, f64::INFINITY), None);
}
#[test]
fn fold_page_activity_keeps_freshest_instant() {
    let old = Instant::now()
        .checked_sub(Duration::from_secs(10))
        .expect("10s ago is representable");
    let mut last = old;
    fold_page_activity(&mut last, None);
    assert_eq!(last, old);
    fold_page_activity(&mut last, Some(-1.0));
    assert_eq!(last, old);
    fold_page_activity(&mut last, Some(100.0));
    assert!(last > old);
    assert!(last <= Instant::now());
    let fresh = last;
    fold_page_activity(&mut last, Some(3_600_000.0));
    assert_eq!(last, fresh);
}
#[test]
fn gesture_seq_fires_only_on_increase() {
    assert!(!command_should_fire(0, 0));
    assert!(!command_should_fire(3, 3));
    assert!(command_should_fire(0, 1));
    assert!(command_should_fire(3, 4));
    assert!(command_should_fire(3, 7));
    assert!(!command_should_fire(5, 0));
    assert!(!command_should_fire(5, 3));
}
#[test]
fn ipc_recent_matches_same_kind_within_dedup_window() {
    let t0 = Instant::now();
    assert!(!ipc_recent(None, IPC_KIND_BACK, t0));
    assert!(ipc_recent(Some((IPC_KIND_BACK, t0)), IPC_KIND_BACK, t0));
    assert!(ipc_recent(
        Some((IPC_KIND_BACK, t0)),
        IPC_KIND_BACK,
        t0 + IPC_DEDUP_WINDOW,
    ));
    assert!(ipc_recent(
        Some((IPC_KIND_FULLSCREEN, t0)),
        IPC_KIND_FULLSCREEN,
        t0 + Duration::from_millis(700),
    ));
    assert!(!ipc_recent(
        Some((IPC_KIND_BACK, t0)),
        IPC_KIND_BACK,
        t0 + IPC_DEDUP_WINDOW + Duration::from_millis(1),
    ));
    assert!(!ipc_recent(
        Some((IPC_KIND_BACK, t0)),
        IPC_KIND_BACK,
        t0 + Duration::from_secs(60),
    ));
    assert!(!ipc_recent(
        Some((IPC_KIND_FULLSCREEN, t0)),
        IPC_KIND_BACK,
        t0 + Duration::from_millis(10),
    ));
    assert!(!ipc_recent(
        Some((IPC_KIND_BACK, t0)),
        IPC_KIND_FULLSCREEN,
        t0 + Duration::from_millis(10),
    ));
    assert!(!ipc_recent(
        Some((IPC_KIND_BACK, t0 + Duration::from_secs(1))),
        IPC_KIND_BACK,
        t0,
    ));
}
#[test]
fn extra_shortcut_ipc_kinds_dedup_like_back_and_fullscreen() {
    use super::{IPC_KIND_NEXT_EPISODE, IPC_KIND_PREV_EPISODE, IPC_KIND_SPEED_CYCLE};
    let t0 = Instant::now();
    let soon = t0 + Duration::from_millis(700);
    for kind in [
        IPC_KIND_SPEED_CYCLE,
        IPC_KIND_NEXT_EPISODE,
        IPC_KIND_PREV_EPISODE,
    ] {
        assert!(
            ipc_recent(Some((kind, t0)), kind, soon),
            "kind {kind} recent"
        );
        assert!(
            !ipc_recent(
                Some((kind, t0)),
                kind,
                t0 + IPC_DEDUP_WINDOW + Duration::from_millis(1)
            ),
            "kind {kind} stale"
        );
        assert!(
            !ipc_recent(Some((IPC_KIND_BACK, t0)), kind, soon),
            "other kind must not suppress {kind}"
        );
    }
}
#[test]
fn snapshot_emptiness() {
    assert!(snapshot_is_empty(None, None, None));
    assert!(snapshot_is_empty(Some(0.0), Some(0.0), Some(0.0)));
    assert!(!snapshot_is_empty(Some(0.0), Some(42.0), Some(0.0)));
    assert!(!snapshot_is_empty(Some(0.0), Some(0.0), Some(3.0)));
    assert!(!snapshot_is_empty(Some(1.5), Some(0.0), Some(0.0)));
    assert!(snapshot_is_empty(Some(f64::NAN), Some(0.0), Some(0.0)));
}
#[test]
fn media_error_codes_surface() {
    assert_eq!(error_surface_for(0, ""), ErrorSurface::None);
    for code in [3, 4] {
        assert!(
            matches!(
                error_surface_for(code, ""),
                ErrorSurface::Unsupported { .. }
            ),
            "code {code} should latch unsupported"
        );
    }
    for code in [1, 2, 99] {
        assert!(
            matches!(error_surface_for(code, ""), ErrorSurface::Temporary { .. }),
            "code {code} should be temporary, never unsupported"
        );
    }
    match error_surface_for(4, "MEDIA_ERR_SRC_NOT_SUPPORTED") {
        ErrorSurface::Unsupported { note, reason } => {
            assert!(note.contains("MEDIA_ERR_SRC_NOT_SUPPORTED"), "{note}");
            assert!(note.contains("can't play this file"), "{note}");
            assert!(
                reason.contains("can't be played by the integrated player"),
                "{reason}"
            );
        }
        other => panic!("expected Unsupported, got {other:?}"),
    }
    match error_surface_for(4, "  ") {
        ErrorSurface::Unsupported { note, .. } => {
            assert_eq!(note, "The integrated player can't play this file.");
        }
        other => panic!("expected Unsupported, got {other:?}"),
    }
}
#[test]
fn snapshot_parses_audio_fields_defensively() {
    let snap = parse_player_snapshot(&serde_json::json!({
        "ac": 2, "aa": 1, "rate": 1.5,
    }));
    assert_eq!(snap.audio_count, Some(2));
    assert_eq!(snap.audio_active, Some(1));
    let unknown = parse_player_snapshot(&serde_json::json!({ "ac": -1, "aa": -1 }));
    assert_eq!(unknown.audio_count, Some(-1));
    assert_eq!(unknown.audio_active, None);
    let missing = parse_player_snapshot(&serde_json::json!({}));
    assert_eq!(missing.audio_count, None);
    assert_eq!(missing.audio_active, None);
    let garbage = parse_player_snapshot(&serde_json::json!({
        "ac": "many", "aa": -7,
    }));
    assert_eq!(garbage.audio_count, None);
    assert_eq!(garbage.audio_active, None);
}
#[test]
fn parse_player_snapshot_parses_native_and_webview_subtitle_fields() {
    let native = parse_player_snapshot(&serde_json::json!({
        "sc": 2, "sa": 1, "subEnabled": false,
    }));
    assert_eq!(native.subtitle_count, Some(2));
    assert_eq!(native.subtitle_active, Some(1));
    assert_eq!(native.subtitle_available, Some(true));
    assert_eq!(native.subtitle_visible, Some(false));

    let no_tracks = parse_player_snapshot(&serde_json::json!({
        "sc": 0, "sa": -1, "subEnabled": true,
    }));
    assert_eq!(no_tracks.subtitle_count, Some(0));
    assert_eq!(no_tracks.subtitle_active, None);
    assert_eq!(no_tracks.subtitle_available, Some(false));
    assert_eq!(no_tracks.subtitle_visible, Some(true));

    let showing = parse_player_snapshot(&serde_json::json!({
        "subs": "showing", "subEnabled": true,
    }));
    assert_eq!(showing.subtitle_available, Some(true));
    assert_eq!(showing.subtitle_visible, Some(true));

    let hidden = parse_player_snapshot(&serde_json::json!({ "subs": "hidden" }));
    assert_eq!(hidden.subtitle_available, Some(true));
    assert_eq!(hidden.subtitle_visible, Some(false));

    let empty_mode = parse_player_snapshot(&serde_json::json!({
        "subs": "", "subEnabled": true,
    }));
    assert_eq!(empty_mode.subtitle_available, None);
    assert_eq!(empty_mode.subtitle_visible, Some(true));

    let missing = parse_player_snapshot(&serde_json::json!({}));
    assert_eq!(missing.subtitle_count, None);
    assert_eq!(missing.subtitle_active, None);
    assert_eq!(missing.subtitle_available, None);
    assert_eq!(missing.subtitle_visible, None);

    let garbage = parse_player_snapshot(&serde_json::json!({
        "sc": "two", "sa": -4, "subs": 7, "subEnabled": "yes",
    }));
    assert_eq!(garbage.subtitle_count, None);
    assert_eq!(garbage.subtitle_active, None);
    assert_eq!(garbage.subtitle_available, None);
    assert_eq!(garbage.subtitle_visible, None);
}

#[test]
fn reconcile_promotes_subtitle_availability_and_tracks_visibility_safely() {
    let mut state = PlayerUiState::default();
    let mut completed = false;
    let mut rate = 1.0f32;
    let snap = parse_player_snapshot(&serde_json::json!({
        "sc": 2, "sa": 0, "subEnabled": false,
    }));
    reconcile_player_snapshot_fields(&mut state, &snap, &mut completed, &mut rate, true);
    assert!(state.subtitle_available);
    assert!(!state.subtitles_enabled);

    let mut seeded = PlayerUiState {
        subtitle_available: true,
        subtitles_enabled: true,
        ..PlayerUiState::default()
    };
    let empty = parse_player_snapshot(&serde_json::json!({
        "sc": 0, "sa": -1, "subEnabled": false,
    }));
    reconcile_player_snapshot_fields(&mut seeded, &empty, &mut completed, &mut rate, true);
    assert!(
        seeded.subtitle_available,
        "explicit sidecar seeding is preserved before the backend registers its track"
    );
    assert!(
        seeded.subtitles_enabled,
        "a known-empty subtitle snapshot does not overwrite the enabled toggle"
    );

    seeded.subtitles_enabled = false;
    let missing = parse_player_snapshot(&serde_json::json!({}));
    reconcile_player_snapshot_fields(&mut seeded, &missing, &mut completed, &mut rate, true);
    assert!(seeded.subtitle_available);
    assert!(
        !seeded.subtitles_enabled,
        "missing snapshot fields leave the toggle untouched"
    );

    let webview = parse_player_snapshot(&serde_json::json!({
        "subs": "showing", "subEnabled": true,
    }));
    reconcile_player_snapshot_fields(&mut state, &webview, &mut completed, &mut rate, true);
    assert!(state.subtitle_available);
    assert!(state.subtitles_enabled);

    let mut untouched = PlayerUiState::default();
    let visible = parse_player_snapshot(&serde_json::json!({
        "sc": 1, "subEnabled": false,
    }));
    reconcile_player_snapshot_fields(&mut untouched, &visible, &mut completed, &mut rate, false);
    assert!(!untouched.subtitle_available);
    assert!(
        untouched.subtitles_enabled,
        "skipped prefs sync leaves subtitle state untouched"
    );
}

#[test]
fn reconcile_promotes_subtitle_tracks_and_active_selection() {
    let mut state = PlayerUiState::default();
    let mut completed = false;
    let mut rate = 1.0f32;
    let snap = parse_player_snapshot(&serde_json::json!({
        "subEnabled": true,
        "tracks": [
            { "id": 1, "kind": "video", "selected": true },
            {
                "id": 5, "kind": "subtitle", "title": "English",
                "language": "eng", "codec": "ass", "selected": true
            },
            {
                "id": 8, "kind": "subtitle", "title": "French",
                "language": "fra", "codec": "subrip",
                "external_path": "/tmp/movie.fr.srt", "selected": false
            }
        ]
    }));
    reconcile_player_snapshot_fields(&mut state, &snap, &mut completed, &mut rate, true);
    assert!(
        state.subtitle_available,
        "embedded subtitle tracks in a native snapshot make subtitles available"
    );
    assert!(state.subtitles_enabled);
    assert_eq!(state.selected_subtitle_track, Some(TrackId(5)));
    assert_eq!(state.tracks.len(), 3);
    assert_eq!(state.tracks[1].codec.as_deref(), Some("ass"));

    let mut indexed = PlayerUiState::default();
    let snap = parse_player_snapshot(&serde_json::json!({
        "sc": 2, "sa": 1, "subEnabled": false,
        "tracks": [
            { "id": 5, "kind": "subtitle", "selected": false },
            { "id": 8, "kind": "subtitle", "selected": false }
        ]
    }));
    reconcile_player_snapshot_fields(&mut indexed, &snap, &mut completed, &mut rate, true);
    assert_eq!(
        indexed.selected_subtitle_track,
        Some(TrackId(8)),
        "active subtitle index falls back to the matching track id"
    );
    assert!(!indexed.subtitles_enabled);
    assert!(indexed.subtitle_available);

    let mut cleared = PlayerUiState {
        selected_subtitle_track: Some(TrackId(5)),
        subtitle_available: true,
        ..PlayerUiState::default()
    };
    let no_tracks = parse_player_snapshot(&serde_json::json!({ "tracks": [] }));
    reconcile_player_snapshot_fields(&mut cleared, &no_tracks, &mut completed, &mut rate, true);
    assert_eq!(
        cleared.selected_subtitle_track, None,
        "a track list without subtitles clears the active subtitle track"
    );
}

#[test]
fn parse_and_reconcile_secondary_subtitle_id() {
    assert_eq!(
        parse_player_snapshot(&serde_json::json!({})).secondary_subtitle,
        SecondarySubtitleSnapshot::Unreported
    );
    assert_eq!(
        parse_player_snapshot(&serde_json::json!({ "ssid": null })).secondary_subtitle,
        SecondarySubtitleSnapshot::Off
    );
    assert_eq!(
        parse_player_snapshot(&serde_json::json!({ "ssid": -1 })).secondary_subtitle,
        SecondarySubtitleSnapshot::Off
    );
    assert_eq!(
        parse_player_snapshot(&serde_json::json!({ "ssid": "bad" })).secondary_subtitle,
        SecondarySubtitleSnapshot::Off
    );
    assert_eq!(
        parse_player_snapshot(&serde_json::json!({ "ssid": 8 })).secondary_subtitle,
        SecondarySubtitleSnapshot::Active(TrackId(8))
    );

    let mut state = PlayerUiState {
        secondary_subtitle_track: Some(TrackId(4)),
        session_overrides: crate::state::player_ui_state::PlayerSessionOverrides {
            secondary_subtitle_track: Some(TrackId(4)),
            ..Default::default()
        },
        ..PlayerUiState::default()
    };
    let mut completed = false;
    let mut rate = 1.0f32;
    let active = parse_player_snapshot(&serde_json::json!({ "ssid": 8 }));
    reconcile_player_snapshot_fields(&mut state, &active, &mut completed, &mut rate, true);
    assert_eq!(state.secondary_subtitle_track, Some(TrackId(8)));
    assert_eq!(
        state.session_overrides.secondary_subtitle_track,
        Some(TrackId(8)),
        "reconciled secondary track stays in the session override"
    );

    let off = parse_player_snapshot(&serde_json::json!({ "ssid": null }));
    reconcile_player_snapshot_fields(&mut state, &off, &mut completed, &mut rate, true);
    assert_eq!(state.secondary_subtitle_track, None);
    assert_eq!(state.session_overrides.secondary_subtitle_track, None);

    state.secondary_subtitle_track = Some(TrackId(8));
    let unreported = parse_player_snapshot(&serde_json::json!({}));
    reconcile_player_snapshot_fields(&mut state, &unreported, &mut completed, &mut rate, true);
    assert_eq!(
        state.secondary_subtitle_track,
        Some(TrackId(8)),
        "WebView snapshots without ssid leave secondary selection untouched"
    );
}

#[test]
fn parse_and_reconcile_audio_io_snapshot_fields() {
    use crate::state::player_ui_state::{
        AudioObserved, AudioOutputDevice, AudioOutputDeviceSelection,
    };

    let snap = parse_player_snapshot(&serde_json::json!({
        "audioDevice": " pulse ",
        "audioDevices": [
            { "name": "auto", "description": "Autoselect" },
            { "name": "pulse", "description": "Speakers", "driver": "pulse" },
            { "name": "pulse", "description": "Duplicate" },
            { "name": "  " }
        ]
    }));
    assert_eq!(
        snap.audio_device,
        Some(AudioOutputDeviceSelection::Named("pulse".to_string()))
    );
    assert_eq!(
        parse_player_snapshot(&serde_json::json!({ "audioDevice": "auto" })).audio_device,
        Some(AudioOutputDeviceSelection::Auto)
    );
    assert_eq!(
        parse_player_snapshot(&serde_json::json!({ "audioDevice": "" })).audio_device,
        Some(AudioOutputDeviceSelection::Auto)
    );
    assert_eq!(
        snap.audio_devices,
        Some(vec![
            AudioOutputDevice {
                name: "auto".to_string(),
                description: "Autoselect".to_string(),
                driver: None,
            },
            AudioOutputDevice {
                name: "pulse".to_string(),
                description: "Speakers".to_string(),
                driver: Some("pulse".to_string()),
            },
        ])
    );

    let mut state = PlayerUiState::new("Dark");
    let mut completed = false;
    let mut rate = 1.0f32;
    reconcile_player_snapshot_fields(&mut state, &snap, &mut completed, &mut rate, true);
    assert_eq!(
        state.audio_observed,
        AudioObserved {
            device: Some(AudioOutputDeviceSelection::Named("pulse".to_string())),
            devices: snap.audio_devices.clone(),
        }
    );
    assert_eq!(
        state.audio_delay_secs, 0.0,
        "observed device state never overwrites the session command state"
    );

    let empty = parse_player_snapshot(&serde_json::json!({
        "audioDevices": []
    }));
    assert_eq!(empty.audio_devices, Some(Vec::new()));
    reconcile_player_snapshot_fields(&mut state, &empty, &mut completed, &mut rate, false);
    assert_eq!(state.audio_observed.devices, Some(Vec::new()));
    assert_eq!(state.audio_observed.device, None);

    let invalid = parse_player_snapshot(&serde_json::json!({
        "audioDevices": "bad",
    }));
    assert_eq!(invalid.audio_devices, None);
}

#[test]
fn reconcile_applies_audio_and_rate_to_ui_state() {
    let mut state = PlayerUiState::new("Dark");
    let mut completed = false;
    let mut rate = 1.0f32;
    let snap = parse_player_snapshot(&serde_json::json!({
        "ac": 3, "aa": 2, "rate": 1.25,
    }));
    reconcile_player_snapshot_fields(&mut state, &snap, &mut completed, &mut rate, true);
    assert_eq!(state.audio_track_count, 3);
    assert_eq!(state.audio_active, Some(2));
    assert_eq!(state.speed, 1.25);
    assert_eq!(rate, 1.25);
    let missing = parse_player_snapshot(&serde_json::json!({}));
    reconcile_player_snapshot_fields(&mut state, &missing, &mut completed, &mut rate, true);
    assert_eq!(state.audio_track_count, 3);
    assert_eq!(state.audio_active, Some(2));
    let unknown = parse_player_snapshot(&serde_json::json!({ "ac": -1, "aa": -1 }));
    reconcile_player_snapshot_fields(&mut state, &unknown, &mut completed, &mut rate, true);
    assert_eq!(state.audio_track_count, -1);
}

#[test]
fn reconcile_replaces_media_info_when_switching_sources_and_clears_unknown_fields() {
    let mut ui = PlayerUiState {
        media_info_available: true,
        ..PlayerUiState::default()
    };
    let mut completed = false;
    let mut rate = 1.0_f32;
    let first = parse_player_snapshot(&serde_json::json!({
        "st": 1,
        "media": {
            "container": "matroska,webm",
            "file_size_bytes": 4_294_967_296_u64,
            "video_codec": "hevc",
            "video_fps_estimated": 23.976,
            "video_hwdec": "vaapi",
            "audio_codec": "eac3",
            "audio_channel_layout": "5.1",
            "dropped_frames": 4,
            "buffered_secs": 12.5,
            "cache_paused": true,
            "av_sync_secs": -0.012,
        }
    }));
    reconcile_player_snapshot_fields(&mut ui, &first, &mut completed, &mut rate, true);
    assert_eq!(ui.media_info.container.as_deref(), Some("matroska,webm"));
    assert_eq!(ui.media_info.file_size_bytes, Some(4_294_967_296));
    assert_eq!(ui.media_info.cache_paused, Some(true));

    let second = parse_player_snapshot(&serde_json::json!({
        "st": 2,
        "media": {
            "container": "mp4",
            "file_size_bytes": 1_048_576,
            "video_codec": "h264",
            "video_fps": 30.0,
            "video_hwdec": "no",
            "audio_codec": "aac",
        }
    }));
    reconcile_player_snapshot_fields(&mut ui, &second, &mut completed, &mut rate, true);
    assert_eq!(ui.media_info.container.as_deref(), Some("mp4"));
    assert_eq!(ui.media_info.file_size_bytes, Some(1_048_576));
    assert_eq!(ui.media_info.video_codec.as_deref(), Some("h264"));
    assert_eq!(ui.media_info.video_fps, Some(30.0));
    assert_eq!(ui.media_info.video_hwdec.as_deref(), Some("no"));
    assert_eq!(ui.media_info.video_fps_estimated, None);
    assert_eq!(ui.media_info.audio_codec.as_deref(), Some("aac"));
    assert_eq!(ui.media_info.audio_channel_layout, None);
    assert_eq!(ui.media_info.dropped_frames, None);
    assert_eq!(ui.media_info.buffered_secs, None);
    assert_eq!(ui.media_info.av_sync_secs, None);

    let unavailable = parse_player_snapshot(&serde_json::json!({ "st": 3 }));
    reconcile_player_snapshot_fields(&mut ui, &unavailable, &mut completed, &mut rate, true);
    assert_eq!(
        ui.media_info.container.as_deref(),
        Some("mp4"),
        "legacy snapshots without media preserve existing media info"
    );

    let cleared = parse_player_snapshot(&serde_json::json!({ "st": 4, "media": {} }));
    reconcile_player_snapshot_fields(&mut ui, &cleared, &mut completed, &mut rate, true);
    assert_eq!(ui.media_info, MediaInfo::default());
}

#[test]
fn parse_player_snapshot_sanitizes_new_media_info_fields() {
    let snap = parse_player_snapshot(&serde_json::json!({
        "media": {
            "file_size_bytes": 0,
            "video_fps_estimated": -1.0,
            "video_hwdec": "  vaapi\n ",
            "audio_channel_layout": "\t",
            "audio_bitrate_bps": 0,
            "cache_paused": true,
            "av_sync_secs": 0.006,
        }
    }));
    let media = snap.media_info.as_ref().expect("media info parsed");
    assert_eq!(media.file_size_bytes, None);
    assert_eq!(media.video_fps_estimated, None);
    assert_eq!(media.video_hwdec.as_deref(), Some("vaapi"));
    assert_eq!(media.audio_channel_layout, None);
    assert_eq!(media.audio_bitrate_bps, None);
    assert_eq!(media.cache_paused, Some(true));
    assert_eq!(media.av_sync_secs, Some(0.006));
}
