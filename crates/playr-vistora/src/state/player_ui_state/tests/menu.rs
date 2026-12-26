use super::*;

#[test]
fn active_menu_payload_is_null_when_closed_or_not_embeddable() {
    let mut state = PlayerUiState::new("Sintel");
    assert_eq!(state.active_menu_model(), None);
    assert_eq!(state.active_menu_payload(), None);

    state.toggle_menu(PlayerMenu::Tracks);
    assert!(state.active_menu_payload().is_some());
    state.can_embed = false;
    assert_eq!(state.active_menu_model(), None);
    assert_eq!(state.active_menu_payload(), None);
}

#[test]
fn tracks_payload_carries_audio_and_subtitle_state_without_position() {
    let mut state = PlayerUiState {
        position_secs: 42.0,
        audio_track_count: 3,
        audio_active: Some(1),
        subtitle_available: true,
        subtitles_enabled: false,
        subtitle_offset_secs: 0.5,
        subtitle_size_percent: 125,
        subtitle_note: Some("Couldn’t load subtitle: bad cues".to_string()),
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::Tracks);

    let model = state.active_menu_model().expect("tracks menu model");
    assert_eq!(model.kind, PlayerMenuKind::Tracks);
    assert!(model.can_embed);
    assert_eq!(model.audio_track_count, 3);
    assert_eq!(model.audio_active, Some(1));
    assert_eq!(model.audio_label.as_deref(), Some("2/3"));
    assert!(model.subtitle_available);
    assert!(!model.subtitles_enabled);
    assert_eq!(model.subtitle_offset_secs, 0.5);
    assert_eq!(model.subtitle_offset_label, "+0.5s");
    assert!(model.subtitle_offset_earlier_disabled);
    assert!(model.subtitle_offset_later_disabled);
    assert_eq!(model.subtitle_size_percent, 125);
    assert_eq!(model.subtitle_size_label, "125%");
    assert_eq!(
        model.subtitle_note.as_deref(),
        Some("Couldn’t load subtitle: bad cues")
    );
    assert_eq!(model.chapters, Vec::<PlayerMenuChapter>::new());
    assert_eq!(model.current_chapter, None);

    let json = state.active_menu_payload().expect("tracks payload");
    let value: serde_json::Value = serde_json::from_str(&json).expect("valid menu json");
    assert_eq!(value["kind"], "tracks");
    assert_eq!(value["audio_track_count"], 3);
    assert_eq!(value["audio_active"], 1);
    assert_eq!(value["audio_label"], "2/3");
    assert_eq!(value["subtitle_available"], true);
    assert_eq!(value["subtitles_enabled"], false);
    assert_eq!(value["subtitle_offset_secs"], 0.5);
    assert_eq!(value["subtitle_offset_label"], "+0.5s");
    assert_eq!(value["subtitle_offset_earlier_disabled"], true);
    assert_eq!(value["subtitle_offset_later_disabled"], true);
    assert_eq!(value["subtitle_size_percent"], 125);
    assert_eq!(value["subtitle_size_label"], "125%");
    assert_eq!(value["subtitle_note"], "Couldn’t load subtitle: bad cues");
    assert_eq!(value["current_chapter"], serde_json::Value::Null);
    assert!(value.get("position").is_none(), "position is not sent");
    assert!(value.get("position_secs").is_none(), "position is not sent");
}

#[test]
fn tracks_payload_exposes_subtitle_track_rows_and_off_selection() {
    let mut state = PlayerUiState {
        subtitle_available: true,
        subtitles_enabled: true,
        selected_subtitle_track: Some(TrackId(7)),
        tracks: vec![
            PlayerTrack {
                id: TrackId(4),
                kind: TrackKind::Subtitle,
                title: Some("English".to_string()),
                language: Some("eng".to_string()),
                codec: Some("ass".to_string()),
                selected: false,
                ..PlayerTrack::default()
            },
            PlayerTrack {
                id: TrackId(7),
                kind: TrackKind::Subtitle,
                title: Some("Commentary".to_string()),
                language: Some("fr".to_string()),
                codec: Some("subrip".to_string()),
                external_path: Some("/tmp/movie.fr.srt".to_string()),
                selected: true,
                ..PlayerTrack::default()
            },
        ],
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::Tracks);
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(model.subtitle_active, Some(TrackId(7)));
    assert!(!model.subtitle_off_selected);
    assert_eq!(
        model.subtitle_tracks,
        vec![
            PlayerMenuSubtitleTrack {
                id: TrackId(4),
                label: "eng · English".to_string(),
                detail: "ass · Embedded".to_string(),
                selected: false,
            },
            PlayerMenuSubtitleTrack {
                id: TrackId(7),
                label: "fr · Commentary".to_string(),
                detail: "subrip · External".to_string(),
                selected: true,
            },
        ]
    );
    let value: serde_json::Value =
        serde_json::from_str(&state.active_menu_payload().expect("tracks payload"))
            .expect("tracks json");
    assert_eq!(value["subtitle_active"], 7);
    assert_eq!(value["subtitle_off_selected"], false);
    assert_eq!(value["subtitle_tracks"].as_array().map(Vec::len), Some(2));
    assert_eq!(value["subtitle_tracks"][0]["id"], 4);
    assert_eq!(value["subtitle_tracks"][0]["label"], "eng · English");
    assert_eq!(value["subtitle_tracks"][0]["detail"], "ass · Embedded");
    assert_eq!(value["subtitle_tracks"][0]["selected"], false);
    assert_eq!(value["subtitle_tracks"][1]["id"], 7);
    assert_eq!(value["subtitle_tracks"][1]["selected"], true);

    state.subtitles_enabled = false;
    let model = state.active_menu_model().expect("tracks model");
    assert!(model.subtitle_off_selected);
    assert!(model.subtitle_tracks.iter().all(|track| !track.selected));

    state.subtitles_enabled = true;
    state.selected_subtitle_track = None;
    state
        .tracks
        .iter_mut()
        .for_each(|track| track.selected = false);
    let model = state.active_menu_model().expect("tracks model");
    assert!(model.subtitle_off_selected);
    assert!(model.subtitle_tracks.iter().all(|track| !track.selected));

    state.tracks[0].selected = true;
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(model.subtitle_active, Some(TrackId(4)));
    assert!(!model.subtitle_off_selected);
    assert!(model.subtitle_tracks[0].selected);
}

#[test]
fn tracks_payload_subtitle_track_labels_fall_back_and_dedupe_language() {
    let mut state = PlayerUiState {
        subtitle_available: true,
        selected_subtitle_track: Some(TrackId(1)),
        tracks: vec![
            PlayerTrack {
                id: TrackId(1),
                kind: TrackKind::Subtitle,
                title: Some("English".to_string()),
                language: Some("english".to_string()),
                ..PlayerTrack::default()
            },
            PlayerTrack {
                id: TrackId(2),
                kind: TrackKind::Subtitle,
                ..PlayerTrack::default()
            },
        ],
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::Tracks);
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(model.subtitle_tracks[0].label, "english");
    assert_eq!(model.subtitle_tracks[0].detail, "Embedded");
    assert_eq!(model.subtitle_tracks[1].label, "Subtitle 2");
    assert_eq!(model.subtitle_tracks[1].detail, "Embedded");
}

#[test]
fn tracks_payload_uses_rich_audio_track_descriptor_when_present() {
    let mut state = PlayerUiState {
        audio_track_count: 2,
        audio_active: Some(1),
        tracks: vec![
            PlayerTrack {
                id: TrackId(1),
                kind: TrackKind::Audio,
                language: Some("eng".to_string()),
                codec: Some("aac".to_string()),
                ..PlayerTrack::default()
            },
            PlayerTrack {
                id: TrackId(2),
                kind: TrackKind::Audio,
                title: Some("Commentary".to_string()),
                language: Some("eng".to_string()),
                codec: Some("ac3".to_string()),
                selected: true,
                ..PlayerTrack::default()
            },
        ],
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::Tracks);
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(model.audio_label.as_deref(), Some("2/2 · Commentary · ac3"));

    state.audio_active = Some(0);
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(model.audio_label.as_deref(), Some("1/2 · eng · aac"));

    state.tracks.clear();
    state.audio_active = Some(1);
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(
        model.audio_label.as_deref(),
        Some("2/2"),
        "missing rich tracks keep the compact label"
    );
}

#[test]
fn tracks_payload_subtitle_offset_limits_only_disable_their_side() {
    let mut state = PlayerUiState {
        subtitle_available: true,
        subtitles_enabled: true,
        subtitle_offset_secs: -SUBTITLE_OFFSET_MAX_SECS,
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::Tracks);
    let model = state.active_menu_model().expect("tracks model");
    assert!(model.subtitle_offset_earlier_disabled);
    assert!(!model.subtitle_offset_later_disabled);

    state.subtitle_offset_secs = SUBTITLE_OFFSET_MAX_SECS;
    let model = state.active_menu_model().expect("tracks model");
    assert!(!model.subtitle_offset_earlier_disabled);
    assert!(model.subtitle_offset_later_disabled);

    state.subtitles_enabled = false;
    let model = state.active_menu_model().expect("tracks model");
    assert!(model.subtitle_offset_earlier_disabled);
    assert!(model.subtitle_offset_later_disabled);
}

#[test]
fn options_payload_formats_loop_markers_and_status() {
    let mut state = PlayerUiState {
        loop_a: Some(12.0),
        loop_b: None,
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::Options);
    let model = state.active_menu_model().expect("options model");
    assert_eq!(model.kind, PlayerMenuKind::Options);
    assert_eq!(model.current_chapter, None);
    assert_eq!(model.loop_a, Some(12.0));
    assert_eq!(model.loop_b, None);
    assert_eq!(model.loop_a_label.as_deref(), Some("0:12"));
    assert_eq!(model.loop_b_label, None);
    assert_eq!(model.loop_status.as_deref(), Some("A 0:12 · B unset"));

    state.loop_b = Some(30.0);
    let model = state.active_menu_model().expect("options model");
    assert_eq!(model.loop_status.as_deref(), Some("Loop A–B 0:12–0:30"));
    assert_eq!(model.loop_b_label.as_deref(), Some("0:30"));

    state.loop_a = None;
    let model = state.active_menu_model().expect("options model");
    assert_eq!(model.loop_status.as_deref(), Some("A unset · B 0:30"));

    state.loop_b = None;
    let model = state.active_menu_model().expect("options model");
    assert_eq!(model.loop_status, None);
    assert_eq!(model.loop_a_label, None);
    assert_eq!(model.loop_b_label, None);
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one fixture asserts every style label, reset state, and secondary row payload"
)]
fn tracks_payload_exposes_subtitle_style_and_secondary_tracks() {
    let mut state = PlayerUiState {
        subtitle_available: true,
        subtitles_enabled: true,
        selected_subtitle_track: Some(TrackId(4)),
        secondary_subtitle_track: Some(TrackId(7)),
        tracks: vec![
            PlayerTrack {
                id: TrackId(4),
                kind: TrackKind::Subtitle,
                title: Some("English".to_string()),
                language: Some("eng".to_string()),
                codec: Some("ass".to_string()),
                selected: true,
                ..PlayerTrack::default()
            },
            PlayerTrack {
                id: TrackId(7),
                kind: TrackKind::Subtitle,
                title: Some("Commentary".to_string()),
                language: Some("fr".to_string()),
                codec: Some("subrip".to_string()),
                external_path: Some("/tmp/movie.fr.srt".to_string()),
                ..PlayerTrack::default()
            },
        ],
        session_overrides: PlayerSessionOverrides {
            subtitle_style: Some(SubtitleStyle {
                text_color: RgbaColor {
                    r: 255,
                    g: 230,
                    b: 120,
                    a: 255,
                },
                background_color: RgbaColor {
                    r: 0,
                    g: 0,
                    b: 0,
                    a: 224,
                },
                position: SubtitlePosition::Top,
                outline_px: 2.5,
                shadow_px: 1.0,
                ass_override: AssOverride::Force,
                ..SubtitleStyle::default()
            }),
            ..PlayerSessionOverrides::default()
        },
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::Tracks);
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(model.subtitle_text_color_label, "Yellow");
    assert_eq!(model.subtitle_background_label, "Solid");
    assert_eq!(model.subtitle_position_label, "Top");
    assert_eq!(model.subtitle_outline_label, "2.5 px");
    assert_eq!(model.subtitle_shadow_label, "1 px");
    assert_eq!(model.subtitle_ass_override_label, "Force");
    assert!(model.subtitle_style_reset_enabled);
    assert_eq!(model.subtitle_active, Some(TrackId(4)));
    assert_eq!(model.secondary_subtitle_active, Some(TrackId(7)));
    assert!(!model.secondary_subtitle_off_selected);
    assert_eq!(
        model.secondary_subtitle_tracks,
        vec![
            PlayerMenuSubtitleTrack {
                id: TrackId(4),
                label: "eng · English".to_string(),
                detail: "ass · Embedded".to_string(),
                selected: false,
            },
            PlayerMenuSubtitleTrack {
                id: TrackId(7),
                label: "fr · Commentary".to_string(),
                detail: "subrip · External".to_string(),
                selected: true,
            },
        ]
    );
    let value: serde_json::Value =
        serde_json::from_str(&state.active_menu_payload().expect("tracks payload"))
            .expect("tracks json");
    assert_eq!(value["subtitle_text_color_label"], "Yellow");
    assert_eq!(value["subtitle_background_label"], "Solid");
    assert_eq!(value["subtitle_position_label"], "Top");
    assert_eq!(value["subtitle_outline_label"], "2.5 px");
    assert_eq!(value["subtitle_shadow_label"], "1 px");
    assert_eq!(value["subtitle_ass_override_label"], "Force");
    assert_eq!(value["subtitle_style_reset_enabled"], true);
    assert_eq!(value["secondary_subtitle_active"], 7);
    assert_eq!(value["secondary_subtitle_off_selected"], false);
    assert_eq!(
        value["secondary_subtitle_tracks"].as_array().map(Vec::len),
        Some(2)
    );
    assert_eq!(value["secondary_subtitle_tracks"][1]["selected"], true);

    state.secondary_subtitle_track = None;
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(model.secondary_subtitle_active, None);
    assert!(model.secondary_subtitle_off_selected);
    assert!(
        model
            .secondary_subtitle_tracks
            .iter()
            .all(|row| !row.selected)
    );

    state.session_overrides.subtitle_style = None;
    let model = state.active_menu_model().expect("tracks model");
    assert!(!model.subtitle_style_reset_enabled);
    assert_eq!(model.subtitle_text_color_label, "White");
    assert_eq!(model.subtitle_background_label, "Dark");
    assert_eq!(model.subtitle_position_label, "Bottom");
    assert_eq!(model.subtitle_outline_label, "1 px");
    assert_eq!(model.subtitle_shadow_label, "Off");
    assert_eq!(model.subtitle_ass_override_label, "Scale");

    state.toggle_menu(PlayerMenu::Options);
    let model = state.active_menu_model().expect("options model");
    assert_eq!(
        model.secondary_subtitle_tracks,
        Vec::<PlayerMenuSubtitleTrack>::new()
    );
    assert_eq!(model.secondary_subtitle_active, None);
    assert!(!model.secondary_subtitle_off_selected);
}

#[test]
fn tracks_payload_formats_subtitle_offset_grid() {
    let mut state = PlayerUiState {
        subtitle_available: true,
        subtitles_enabled: true,
        subtitle_offset_secs: 0.34,
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::Tracks);
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(model.subtitle_offset_secs, 0.3);
    assert_eq!(model.subtitle_offset_label, "+0.3s");
    state.subtitle_offset_secs = 0.24;
    assert_eq!(
        state
            .active_menu_model()
            .expect("tracks model")
            .subtitle_offset_label,
        "+0.2s"
    );
    state.subtitle_offset_secs = 10.0;
    assert!(
        state
            .active_menu_model()
            .expect("tracks model")
            .subtitle_offset_later_disabled
    );
}

#[test]
fn chapters_payload_lists_valid_chapters_only_when_chapters_menu_is_open() {
    let mut state = PlayerUiState {
        chapters: vec![
            ChapterUi {
                start_secs: 0.0,
                title: "Opening".to_string(),
            },
            ChapterUi {
                start_secs: 300.0,
                title: "Part Two".to_string(),
            },
            ChapterUi {
                start_secs: f64::NAN,
                title: "Bad".to_string(),
            },
        ],
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::Options);
    assert_eq!(
        state.active_menu_model().expect("options model").chapters,
        Vec::<PlayerMenuChapter>::new()
    );

    state.toggle_menu(PlayerMenu::Chapters);
    let model = state.active_menu_model().expect("chapters model");
    assert_eq!(model.kind, PlayerMenuKind::Chapters);
    assert_eq!(model.current_chapter, Some(0));
    assert_eq!(
        model.chapters,
        vec![
            PlayerMenuChapter {
                start_secs: 0.0,
                title: "Opening".to_string(),
            },
            PlayerMenuChapter {
                start_secs: 300.0,
                title: "Part Two".to_string(),
            },
        ]
    );
    let json = state.active_menu_payload().expect("chapters payload");
    let value: serde_json::Value = serde_json::from_str(&json).expect("chapters json");
    assert_eq!(value["kind"], "chapters");
    assert_eq!(value["chapters"][1]["start_secs"], 300.0);
    assert_eq!(value["chapters"][1]["title"], "Part Two");
    assert_eq!(value["current_chapter"], 0);
}

#[test]
fn chapters_current_chapter_tracks_position_and_is_absent_for_other_menus() {
    let mut state = PlayerUiState {
        position_secs: 299.9,
        chapters: vec![
            ChapterUi {
                start_secs: 0.0,
                title: "Opening".to_string(),
            },
            ChapterUi {
                start_secs: 300.0,
                title: "Part Two".to_string(),
            },
        ],
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::Chapters);
    assert_eq!(
        state
            .active_menu_model()
            .expect("chapters model")
            .current_chapter,
        Some(0)
    );
    let value: serde_json::Value =
        serde_json::from_str(&state.active_menu_payload().expect("chapters payload"))
            .expect("chapters json");
    assert_eq!(value["current_chapter"], 0);

    state.position_secs = 300.0;
    assert_eq!(
        state
            .active_menu_model()
            .expect("chapters model")
            .current_chapter,
        Some(1)
    );
    let value: serde_json::Value =
        serde_json::from_str(&state.active_menu_payload().expect("chapters payload"))
            .expect("chapters json");
    assert_eq!(value["current_chapter"], 1);

    state.position_secs = -0.1;
    assert_eq!(
        state
            .active_menu_model()
            .expect("chapters model")
            .current_chapter,
        None
    );

    state.position_secs = 350.0;
    state.toggle_menu(PlayerMenu::Options);
    assert_eq!(
        state
            .active_menu_model()
            .expect("options model")
            .current_chapter,
        None
    );
    let value: serde_json::Value =
        serde_json::from_str(&state.active_menu_payload().expect("options payload"))
            .expect("options json");
    assert_eq!(value["current_chapter"], serde_json::Value::Null);
}

#[test]
fn parse_menu_action_maps_every_page_action_and_rejects_malformed_chapters() {
    for (action, expected) in [
        ("close", PlayerCommand::CloseMenu),
        ("toggle_subtitles", PlayerCommand::ToggleSubtitles),
        (
            "sub_offset_earlier",
            PlayerCommand::AdjustSubtitleOffset(-SUBTITLE_OFFSET_STEP_SECS),
        ),
        (
            "sub_offset_later",
            PlayerCommand::AdjustSubtitleOffset(SUBTITLE_OFFSET_STEP_SECS),
        ),
        ("cycle_subtitle_size", PlayerCommand::CycleSubtitleSize),
        ("load_subtitle", PlayerCommand::PickSubtitleFile),
        ("cycle_audio_track", PlayerCommand::CycleAudioTrack),
        ("loop_set_a", PlayerCommand::SetLoopA),
        ("loop_set_b", PlayerCommand::SetLoopB),
        ("loop_clear", PlayerCommand::ClearLoop),
        ("chapter:0", PlayerCommand::SeekTo(0.0)),
        ("chapter:12.5", PlayerCommand::SeekTo(12.5)),
        ("chapter:300", PlayerCommand::SeekTo(300.0)),
        (
            "subtitle_track:off",
            PlayerCommand::SelectSubtitleTrack(None),
        ),
        (
            "subtitle_track:7",
            PlayerCommand::SelectSubtitleTrack(Some(TrackId(7))),
        ),
    ] {
        assert_eq!(
            parse_menu_action(action),
            Some(expected),
            "menu action {action:?}"
        );
    }
    for invalid in [
        "",
        "unknown",
        "chapter:",
        "chapter:-1",
        "chapter:NaN",
        "chapter:inf",
        "chapter:1e999",
        "chapter:12s",
        "chapter: 12",
        "subtitle_track:",
        "subtitle_track:abc",
        "subtitle_track:1.5",
    ] {
        assert_eq!(
            parse_menu_action(invalid),
            None,
            "invalid action {invalid:?}"
        );
    }
}

#[test]
fn subtitle_search_row_and_panel_are_capability_gated_and_prefilled() {
    let mut state = PlayerUiState::new("Sintel");
    state.subtitle_search_available = false;
    state.toggle_menu(PlayerMenu::Tracks);
    let model = state.active_menu_model().expect("tracks model");
    assert!(!model.subtitle_search_available);
    assert!(!model.subtitle_search_open);

    let mut state = PlayerUiState::new("Sintel");
    state.subtitle_search_available = true;
    state.toggle_menu(PlayerMenu::Tracks);
    let model = state.active_menu_model().expect("tracks model");
    assert!(model.subtitle_search_available);
    assert!(!model.subtitle_search_open);
    assert_eq!(model.subtitle_search_phase, SubtitleSearchPhaseKind::Idle);

    state.open_subtitle_search(Some("pt-BR"), true);
    let model = state.active_menu_model().expect("tracks model");
    assert!(model.subtitle_search_open);
    assert_eq!(model.subtitle_search_query, "Sintel");
    assert_eq!(model.subtitle_search_language, "pt-BR");
    assert_eq!(model.subtitle_search_phase, SubtitleSearchPhaseKind::Idle);
    assert_eq!(model.subtitle_search_message, None);
    let value: serde_json::Value =
        serde_json::from_str(&state.active_menu_payload().expect("tracks payload"))
            .expect("tracks json");
    assert_eq!(value["subtitle_search_available"], true);
    assert_eq!(value["subtitle_search_open"], true);
    assert_eq!(value["subtitle_search_query"], "Sintel");
    assert_eq!(value["subtitle_search_language"], "pt-BR");
    assert_eq!(value["subtitle_search_phase"], "idle");

    state.open_subtitle_search(Some("none"), true);
    assert_eq!(
        state
            .active_menu_model()
            .expect("tracks model")
            .subtitle_search_language,
        "en",
        "the subtitle-disabled marker defaults to English"
    );
    state.open_subtitle_search(None, false);
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(
        model.subtitle_search_language, "en",
        "missing preference defaults to English"
    );
    assert_eq!(
        model.subtitle_search_phase,
        SubtitleSearchPhaseKind::KeyMissing
    );
    assert_eq!(
        model.subtitle_search_message.as_deref(),
        Some(SUBTITLE_SEARCH_KEY_MISSING_MESSAGE)
    );

    state.close_subtitle_search();
    let model = state.active_menu_model().expect("tracks model");
    assert!(!model.subtitle_search_open);
    assert_eq!(model.subtitle_search_phase, SubtitleSearchPhaseKind::Idle);
}

#[test]
fn subtitle_search_model_exposes_every_phase_and_exact_match_results() {
    let mut state = PlayerUiState::new("Sintel");
    state.subtitle_search_available = true;
    state.toggle_menu(PlayerMenu::Tracks);
    state.open_subtitle_search(Some("en"), true);
    state.begin_subtitle_search("Sintel".to_string(), "en".to_string());
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(
        model.subtitle_search_phase,
        SubtitleSearchPhaseKind::Searching
    );
    assert_eq!(
        model.subtitle_search_message.as_deref(),
        Some("Searching OpenSubtitles…")
    );

    let result = |file_id: u64, file_name: &str, exact_match: bool| {
        crate::services::playback::subtitle_search_service::SubtitleSearchResult {
            file_id,
            file_name: file_name.to_string(),
            language: "en".to_string(),
            format: "SRT".to_string(),
            download_count: 12,
            hearing_impaired: true,
            from_trusted: true,
            exact_match,
        }
    };
    state.apply_subtitle_search_results(vec![
        result(101, "Sintel.2008.en.srt", true),
        result(202, "Sintel.2008.en.2.srt", false),
    ]);
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(
        model.subtitle_search_phase,
        SubtitleSearchPhaseKind::Results
    );
    assert_eq!(model.subtitle_search_results.len(), 2);
    assert!(model.subtitle_search_results[0].exact_match);
    assert!(!model.subtitle_search_results[1].exact_match);
    assert_eq!(
        subtitle_search_result_detail(&model.subtitle_search_results[0]),
        "EN · SRT · 12 downloads · HI"
    );
    assert!(
        subtitle_search_result_aria_label(&model.subtitle_search_results[0])
            .contains("Exact match")
    );
    let value: serde_json::Value =
        serde_json::from_str(&state.active_menu_payload().expect("tracks payload"))
            .expect("tracks json");
    assert_eq!(value["subtitle_search_phase"], "results");
    assert_eq!(value["subtitle_search_results"][0]["file_id"], 101);
    assert_eq!(value["subtitle_search_results"][0]["exact_match"], true);
    assert_eq!(value["subtitle_search_results"][1]["exact_match"], false);

    state.apply_subtitle_search_results(Vec::new());
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(model.subtitle_search_phase, SubtitleSearchPhaseKind::Empty);
    assert_eq!(
        model.subtitle_search_message.as_deref(),
        Some(SUBTITLE_SEARCH_EMPTY_MESSAGE)
    );

    state.begin_subtitle_download("Sintel.2008.en.srt".to_string());
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(
        model.subtitle_search_phase,
        SubtitleSearchPhaseKind::Downloading
    );
    assert_eq!(
        model.subtitle_search_message.as_deref(),
        Some("Downloading “Sintel.2008.en.srt”…")
    );

    state.fail_subtitle_search("OpenSubtitles request timed out.".to_string());
    let model = state.active_menu_model().expect("tracks model");
    assert_eq!(model.subtitle_search_phase, SubtitleSearchPhaseKind::Failed);
    assert_eq!(
        model.subtitle_search_message.as_deref(),
        Some("OpenSubtitles request timed out.")
    );

    state.finish_subtitle_download("Loaded “Sintel.2008.en.srt” from OpenSubtitles".to_string());
    let model = state.active_menu_model().expect("tracks model");
    assert!(!model.subtitle_search_open);
    assert_eq!(
        model.subtitle_search_note.as_deref(),
        Some("Loaded “Sintel.2008.en.srt” from OpenSubtitles")
    );

    state.toggle_menu(PlayerMenu::Options);
    let model = state.active_menu_model().expect("options model");
    assert_eq!(model.subtitle_search_phase, SubtitleSearchPhaseKind::Idle);
    assert_eq!(model.subtitle_search_results.len(), 0);
    assert_eq!(model.subtitle_search_note, None);
}

#[test]
fn loop_status_formats_all_marker_combinations() {
    assert_eq!(format_loop_status(None, None), None);
    assert_eq!(
        format_loop_status(Some(12.0), None).as_deref(),
        Some("A 0:12 · B unset")
    );
    assert_eq!(
        format_loop_status(None, Some(30.0)).as_deref(),
        Some("A unset · B 0:30")
    );
    assert_eq!(
        format_loop_status(Some(12.0), Some(30.0)).as_deref(),
        Some("Loop A–B 0:12–0:30")
    );
    assert_eq!(format_loop_status(Some(f64::NAN), None), None);
    assert_eq!(format_loop_status(Some(-1.0), None), None);
}

#[test]
fn options_payload_reports_native_and_webview_transport_capabilities() {
    let mut state = PlayerUiState {
        speed: 1.25,
        position_secs: 10.0,
        chapters: vec![
            ChapterUi {
                start_secs: 0.0,
                title: "Opening".to_string(),
            },
            ChapterUi {
                start_secs: 300.0,
                title: "Main".to_string(),
            },
        ],
        transport_capabilities: TransportCapabilities::native(),
        preferences: PlayerPreferences {
            playback: PlaybackExtras {
                repeat: RepeatMode::File,
                exact_seek: true,
                seek_step_secs: 30,
            },
            ..PlayerPreferences::default()
        },
        ..PlayerUiState::new("Sintel")
    };
    state.toggle_menu(PlayerMenu::Options);
    let model = state.active_menu_model().expect("native options model");
    assert_eq!(model.speed_min, 0.25);
    assert_eq!(model.speed_max, 16.0);
    assert_eq!(model.speed_label, "1.25x");
    assert_eq!(model.speed_presets.len(), 10);
    let selected = model
        .speed_presets
        .iter()
        .filter(|preset| preset.selected)
        .collect::<Vec<_>>();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].speed, 1.25);
    assert_eq!(selected[0].label, "1.25x");
    assert_eq!(selected[0].slug, "1-25x");
    assert_eq!(selected[0].aria_label, "Playback speed 1.25x");
    assert!(model.repeat_file_available);
    assert!(model.repeat_file);
    assert_eq!(model.repeat_file_label, "On");
    assert!(model.frame_step_available);
    assert!(model.shuttle_available);
    assert!(model.exact_seek_available);
    assert!(model.exact_seek);
    assert_eq!(model.seek_step_secs, 30);
    assert_eq!(model.seek_step_label, "30s");
    assert!(model.chapter_navigation_available);
    assert!(!model.prev_chapter_disabled);
    assert!(!model.next_chapter_disabled);
    assert!(model.go_to_time_available);
    let json: serde_json::Value =
        serde_json::from_str(&state.active_menu_payload().expect("options payload"))
            .expect("valid options json");
    assert_eq!(json["speed_min"], 0.25);
    assert_eq!(json["speed_max"], 16.0);
    assert_eq!(json["speed_presets"].as_array().map(Vec::len), Some(10));
    assert_eq!(json["repeat_file_available"], true);
    assert_eq!(json["frame_step_available"], true);
    assert_eq!(json["shuttle_available"], true);
    assert_eq!(json["exact_seek_available"], true);

    state.transport_capabilities = TransportCapabilities::webview();
    let model = state.active_menu_model().expect("webview options model");
    assert_eq!(model.speed_min, 0.25);
    assert_eq!(model.speed_max, 4.0);
    assert_eq!(model.speed_presets.len(), 8);
    assert!(!model.speed_presets.iter().any(|preset| preset.speed > 4.0));
    assert!(!model.repeat_file_available);
    assert!(!model.frame_step_available);
    assert!(!model.shuttle_available);
    assert!(!model.exact_seek_available);
    assert!(model.exact_seek, "the saved preference is still reported");
    assert_eq!(model.seek_step_secs, 30);
    assert!(!model.prev_chapter_disabled);
    assert!(!model.next_chapter_disabled);
}
