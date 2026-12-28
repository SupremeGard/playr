use super::super::{
    AUDIO_DELAY_MAX_SECS, AUDIO_DEVICE_EMPTY_MESSAGE, AUDIO_DEVICE_UNAVAILABLE_MESSAGE,
    AudioOutputDeviceSelection, CaptureNote, PlayerMenu, PlayerMenuInfo, PlayerUiState, RepeatMode,
    SUBTITLE_OFFSET_MAX_SECS, SubtitleSearchPhase, TrackId, TrackKind, audio_channel_layout_label,
    audio_output_device_label, audio_output_device_label_for, audio_passthrough_label,
    audio_track_descriptor, current_chapter_index, format_audio_delay,
    format_audio_track_label_with_tracks, format_clock, format_speed_label, format_subtitle_offset,
    format_subtitle_px, format_subtitle_size_percent, format_volume_ceiling, next_chapter_target,
    prev_chapter_target, repeat_mode_label, replay_gain_label, sanitize_audio_delay,
    seek_step_label, speed_preset_aria_label, speed_preset_slug, subtitle_ass_override_label,
    subtitle_background_color_label, subtitle_position_label, subtitle_search,
    subtitle_text_color_label,
};
use super::{
    AudioDeviceListState, PlayerMenuAudioDevice, PlayerMenuAudioEffects, PlayerMenuAudioTrack,
    PlayerMenuBookmark, PlayerMenuKind, PlayerMenuModel, PlayerMenuSpeedPreset,
    PlayerMenuSubtitleSearchResult, PlayerMenuSubtitleTrack, PlayerMenuVideo,
    SubtitleSearchPhaseKind, format_loop_status, format_sleep_timer_status, menu_chapter,
    sleep_timer_rows, subtitle_track_descriptor, usable_marker,
};

impl PlayerMenuModel {
    pub(crate) fn from_state(state: &PlayerUiState, menu: PlayerMenu) -> Self {
        let mut model = Self {
            kind: PlayerMenuKind::from(menu),
            can_embed: state.can_embed,
            ..Self::default()
        };
        fill_audio_tracks_and_delay(&mut model, state, menu);
        fill_audio_device_and_preferences(&mut model, state, menu);
        fill_subtitle_tracks(&mut model, state, menu);
        fill_subtitle_style(&mut model, state);
        fill_subtitle_search(&mut model, state, menu);
        fill_loop_fields(&mut model, state);
        fill_speed_fields(&mut model, state, menu);
        fill_transport_fields(&mut model, state, menu);
        fill_media_panels(&mut model, state, menu);
        fill_capture_and_sleep_fields(&mut model, state, menu);
        fill_bookmark_fields(&mut model, state, menu);
        model
    }
}

fn fill_audio_tracks_and_delay(
    model: &mut PlayerMenuModel,
    state: &PlayerUiState,
    menu: PlayerMenu,
) {
    let is_tracks = matches!(menu, PlayerMenu::Tracks);
    let audio_caps = state.audio_capabilities;
    let audio_tracks: Vec<PlayerMenuAudioTrack> = if is_tracks && audio_caps.rich_tracks {
        state
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Audio)
            .enumerate()
            .map(|(index, track)| {
                let (label, detail) = audio_track_descriptor(track, index);
                let selected = state
                    .audio_active
                    .map_or(track.selected, |active| active == index);
                PlayerMenuAudioTrack {
                    index,
                    id: track.id,
                    label,
                    detail,
                    selected,
                }
            })
            .collect()
    } else {
        Vec::new()
    };
    let audio_delay = sanitize_audio_delay(state.audio_delay_secs);
    let audio_delay_available = is_tracks && audio_caps.delay;
    model.audio_track_count = state.audio_track_count;
    model.audio_active = state.audio_active;
    model.audio_label = format_audio_track_label_with_tracks(
        &state.tracks,
        state.audio_track_count,
        state.audio_active,
    );
    model.audio_tracks = audio_tracks;
    model.audio_delay_available = audio_delay_available;
    model.audio_delay_secs = audio_delay;
    model.audio_delay_label = format_audio_delay(audio_delay);
    model.audio_delay_earlier_disabled =
        !state.can_embed || !audio_caps.delay || audio_delay <= -AUDIO_DELAY_MAX_SECS;
    model.audio_delay_later_disabled =
        !state.can_embed || !audio_caps.delay || audio_delay >= AUDIO_DELAY_MAX_SECS;
}

fn fill_audio_device_and_preferences(
    model: &mut PlayerMenuModel,
    state: &PlayerUiState,
    menu: PlayerMenu,
) {
    let is_tracks = matches!(menu, PlayerMenu::Tracks);
    let audio_caps = state.audio_capabilities;
    let audio_prefs = state.effective_audio_preferences().sanitized();
    let audio_device_available = is_tracks && audio_caps.output_device;
    let audio_device_picker_open = audio_device_available && state.audio_device_picker_open;
    let (audio_device_list_state, audio_device_options, audio_device_message) =
        if audio_device_available {
            match state.audio_observed.devices.as_deref() {
                None => (
                    AudioDeviceListState::Unavailable,
                    Vec::new(),
                    Some(AUDIO_DEVICE_UNAVAILABLE_MESSAGE.to_string()),
                ),
                Some([]) => (
                    AudioDeviceListState::Empty,
                    Vec::new(),
                    Some(AUDIO_DEVICE_EMPTY_MESSAGE.to_string()),
                ),
                Some(devices) => {
                    let active_selection = state
                        .audio_observed
                        .device
                        .as_ref()
                        .unwrap_or(&audio_prefs.output_device);
                    let auto_selection = AudioOutputDeviceSelection::Auto;
                    let mut options = vec![PlayerMenuAudioDevice {
                        selection: auto_selection.clone(),
                        label: "Auto".to_string(),
                        selected: active_selection.matches(&auto_selection),
                    }];
                    let mut seen: Vec<String> = Vec::new();
                    for device in devices {
                        let name = device.name.trim();
                        if name.is_empty()
                            || name.eq_ignore_ascii_case("auto")
                            || seen
                                .iter()
                                .any(|seen_name| seen_name.eq_ignore_ascii_case(name))
                        {
                            continue;
                        }
                        seen.push(name.to_string());
                        let selection = AudioOutputDeviceSelection::Named(name.to_string());
                        let selected = active_selection.matches(&selection);
                        options.push(PlayerMenuAudioDevice {
                            selection,
                            label: audio_output_device_label(device),
                            selected,
                        });
                    }
                    (AudioDeviceListState::Ready, options, None)
                }
            }
        } else {
            (AudioDeviceListState::Unavailable, Vec::new(), None)
        };
    model.audio_device_available = audio_device_available;
    model.audio_device_picker_open = audio_device_picker_open;
    model.audio_device_label = audio_output_device_label_for(
        state
            .audio_observed
            .device
            .as_ref()
            .unwrap_or(&audio_prefs.output_device),
        state.audio_observed.devices.as_deref(),
    );
    model.audio_device_list_state = audio_device_list_state;
    model.audio_device_options = audio_device_options;
    model.audio_device_message = audio_device_message;
    model.volume_ceiling_available = is_tracks && audio_caps.volume_ceiling;
    model.volume_ceiling_label = format_volume_ceiling(audio_prefs.volume_ceiling_percent);
    model.replay_gain_available = is_tracks && audio_caps.replay_gain;
    model.replay_gain_label = replay_gain_label(audio_prefs.replay_gain).to_string();
    model.channel_layout_available = is_tracks && audio_caps.channel_layout;
    model.channel_layout_label = audio_channel_layout_label(audio_prefs.channel_layout).to_string();
    model.passthrough_available = is_tracks && audio_caps.passthrough;
    model.passthrough_label = audio_passthrough_label(audio_prefs.passthrough).to_string();
    model.external_audio_available = is_tracks && audio_caps.external_file;
    model.audio_note = is_tracks.then(|| state.audio_note.clone()).flatten();
}

fn fill_subtitle_tracks(model: &mut PlayerMenuModel, state: &PlayerUiState, menu: PlayerMenu) {
    let offset = state.effective_subtitle_offset_secs();
    let subtitles_active = state.can_embed && state.subtitles_enabled;
    let is_tracks = matches!(menu, PlayerMenu::Tracks);
    let selected_subtitle_id = state.selected_subtitle_track.or_else(|| {
        state
            .tracks
            .iter()
            .find(|track| track.kind == TrackKind::Subtitle && track.selected)
            .map(|track| track.id)
    });
    let subtitle_descriptors: Vec<(TrackId, String, String)> = if is_tracks {
        state
            .tracks
            .iter()
            .filter(|track| track.kind == TrackKind::Subtitle)
            .enumerate()
            .map(|(index, track)| {
                let (label, detail) = subtitle_track_descriptor(track, index);
                (track.id, label, detail)
            })
            .collect()
    } else {
        Vec::new()
    };
    let subtitle_tracks: Vec<PlayerMenuSubtitleTrack> = subtitle_descriptors
        .iter()
        .map(|(id, label, detail)| PlayerMenuSubtitleTrack {
            id: *id,
            label: label.clone(),
            detail: detail.clone(),
            selected: state.subtitles_enabled && selected_subtitle_id == Some(*id),
        })
        .collect();
    let secondary_subtitle_track = state.secondary_subtitle_track;
    let secondary_subtitle_tracks: Vec<PlayerMenuSubtitleTrack> = subtitle_descriptors
        .iter()
        .map(|(id, label, detail)| PlayerMenuSubtitleTrack {
            id: *id,
            label: label.clone(),
            detail: detail.clone(),
            selected: secondary_subtitle_track == Some(*id),
        })
        .collect();
    let secondary_subtitle_off_selected =
        !secondary_subtitle_tracks.is_empty() && secondary_subtitle_track.is_none();
    let secondary_subtitle_active = (!secondary_subtitle_tracks.is_empty())
        .then_some(secondary_subtitle_track)
        .flatten();
    let subtitle_off_selected =
        !subtitle_tracks.is_empty() && (!state.subtitles_enabled || selected_subtitle_id.is_none());
    let subtitle_available = state.subtitle_available || !subtitle_tracks.is_empty();
    let menu_subtitle_active = (!subtitle_tracks.is_empty())
        .then_some(selected_subtitle_id)
        .flatten();
    model.subtitle_available = subtitle_available;
    model.subtitles_enabled = state.subtitles_enabled;
    model.subtitle_tracks = subtitle_tracks;
    model.subtitle_active = menu_subtitle_active;
    model.subtitle_off_selected = subtitle_off_selected;
    model.subtitle_offset_secs = offset;
    model.subtitle_offset_label = format_subtitle_offset(offset);
    model.subtitle_offset_earlier_disabled =
        !subtitles_active || offset <= -SUBTITLE_OFFSET_MAX_SECS;
    model.subtitle_offset_later_disabled = !subtitles_active || offset >= SUBTITLE_OFFSET_MAX_SECS;
    model.secondary_subtitle_tracks = secondary_subtitle_tracks;
    model.secondary_subtitle_active = secondary_subtitle_active;
    model.secondary_subtitle_off_selected = secondary_subtitle_off_selected;
    model.subtitle_note.clone_from(&state.subtitle_note);
}

fn fill_subtitle_style(model: &mut PlayerMenuModel, state: &PlayerUiState) {
    let subtitle_style = state.effective_subtitle_style();
    model.subtitle_size_percent = state.subtitle_size_percent;
    model.subtitle_size_label = format_subtitle_size_percent(state.subtitle_size_percent);
    model.subtitle_text_color_label = subtitle_text_color_label(subtitle_style.text_color);
    model.subtitle_background_label =
        subtitle_background_color_label(subtitle_style.background_color);
    model.subtitle_position_label = subtitle_position_label(subtitle_style.position).to_string();
    model.subtitle_outline_label = format_subtitle_px(subtitle_style.outline_px);
    model.subtitle_shadow_label = format_subtitle_px(subtitle_style.shadow_px);
    model.subtitle_ass_override_label =
        subtitle_ass_override_label(subtitle_style.ass_override).to_string();
    model.subtitle_style_reset_enabled = state.session_overrides.subtitle_style.is_some();
}

fn fill_subtitle_search(model: &mut PlayerMenuModel, state: &PlayerUiState, menu: PlayerMenu) {
    let is_tracks = matches!(menu, PlayerMenu::Tracks);
    let subtitle_search_available = is_tracks && state.can_embed && state.subtitle_search_available;
    let subtitle_search_open = subtitle_search_available && state.subtitle_search.open;
    let (subtitle_search_phase, subtitle_search_message, subtitle_search_results) =
        if subtitle_search_open {
            let phase = &state.subtitle_search.phase;
            let message = match phase {
                SubtitleSearchPhase::KeyMissing => {
                    Some(subtitle_search::SUBTITLE_SEARCH_KEY_MISSING_MESSAGE.to_string())
                }
                SubtitleSearchPhase::Searching => Some("Searching OpenSubtitles…".to_string()),
                SubtitleSearchPhase::Empty => {
                    Some(subtitle_search::SUBTITLE_SEARCH_EMPTY_MESSAGE.to_string())
                }
                SubtitleSearchPhase::Downloading { file_name } => {
                    Some(format!("Downloading “{file_name}”…"))
                }
                SubtitleSearchPhase::Failed { message } => Some(message.clone()),
                SubtitleSearchPhase::Idle | SubtitleSearchPhase::Results(_) => None,
            };
            let results = match phase {
                SubtitleSearchPhase::Results(items) => items
                    .iter()
                    .map(PlayerMenuSubtitleSearchResult::from)
                    .collect(),
                _ => Vec::new(),
            };
            (SubtitleSearchPhaseKind::from(phase), message, results)
        } else {
            (SubtitleSearchPhaseKind::Idle, None, Vec::new())
        };
    let subtitle_search_query = if is_tracks {
        state.subtitle_search.query.clone()
    } else {
        String::new()
    };
    let subtitle_search_language = if is_tracks {
        state.subtitle_search.language.clone()
    } else {
        String::new()
    };
    model.subtitle_search_note = is_tracks
        .then(|| state.subtitle_search_note.clone())
        .flatten();
    model.subtitle_search_available = subtitle_search_available;
    model.subtitle_search_open = subtitle_search_open;
    model.subtitle_search_query = subtitle_search_query;
    model.subtitle_search_language = subtitle_search_language;
    model.subtitle_search_phase = subtitle_search_phase;
    model.subtitle_search_message = subtitle_search_message;
    model.subtitle_search_results = subtitle_search_results;
}

fn fill_loop_fields(model: &mut PlayerMenuModel, state: &PlayerUiState) {
    let loop_a = usable_marker(state.loop_a);
    let loop_b = usable_marker(state.loop_b);
    model.loop_a = loop_a;
    model.loop_b = loop_b;
    model.loop_a_label = loop_a.map(format_clock);
    model.loop_b_label = loop_b.map(format_clock);
    model.loop_status = format_loop_status(loop_a, loop_b);
}

fn fill_speed_fields(model: &mut PlayerMenuModel, state: &PlayerUiState, menu: PlayerMenu) {
    let is_options = matches!(menu, PlayerMenu::Options);
    let transport = state.transport_capabilities;
    let effective_playback = state.effective_playback_extras();
    let repeat_file = effective_playback.repeat == RepeatMode::File;
    let speed_presets = if is_options && state.can_embed {
        transport
            .speed_range
            .presets()
            .into_iter()
            .map(|speed| PlayerMenuSpeedPreset {
                speed,
                label: format_speed_label(speed),
                aria_label: speed_preset_aria_label(speed),
                slug: speed_preset_slug(speed),
                selected: (speed - state.speed).abs() < 0.001,
            })
            .collect()
    } else {
        Vec::new()
    };
    model.speed_min = transport.speed_range.min;
    model.speed_max = transport.speed_range.max;
    model.speed_label = format_speed_label(state.speed);
    model.speed_presets = speed_presets;
    model.repeat_file_available = transport.repeat_file;
    model.repeat_file = repeat_file;
    model.repeat_file_label = repeat_mode_label(effective_playback.repeat).to_string();
}

fn fill_transport_fields(model: &mut PlayerMenuModel, state: &PlayerUiState, menu: PlayerMenu) {
    let is_chapters = matches!(menu, PlayerMenu::Chapters);
    let transport = state.transport_capabilities;
    let effective_playback = state.effective_playback_extras();
    let chapter_navigation_available = !state.chapters.is_empty();
    let prev_chapter_disabled = prev_chapter_target(&state.chapters, state.position_secs).is_none();
    let next_chapter_disabled = next_chapter_target(&state.chapters, state.position_secs).is_none();
    let chapters = if is_chapters {
        state
            .chapters
            .iter()
            .filter(|chapter| chapter.start_secs.is_finite() && chapter.start_secs >= 0.0)
            .map(menu_chapter)
            .collect()
    } else {
        Vec::new()
    };
    let current_chapter = if is_chapters {
        current_chapter_index(&state.chapters, state.position_secs)
    } else {
        None
    };
    model.frame_step_available = transport.frame_step;
    model.shuttle_available = transport.shuttle;
    model.chapter_navigation_available = chapter_navigation_available;
    model.prev_chapter_disabled = prev_chapter_disabled;
    model.next_chapter_disabled = next_chapter_disabled;
    model.go_to_time_available = state.can_embed;
    model.exact_seek_available = transport.exact_seek;
    model.exact_seek = effective_playback.exact_seek;
    model.seek_step_secs = effective_playback.seek_step_secs;
    model.seek_step_label = seek_step_label(effective_playback.seek_step_secs);
    model.chapters = chapters;
    model.current_chapter = current_chapter;
}

fn fill_media_panels(model: &mut PlayerMenuModel, state: &PlayerUiState, menu: PlayerMenu) {
    let is_video = matches!(menu, PlayerMenu::Video);
    let is_audio_effects = matches!(menu, PlayerMenu::AudioEffects);
    let is_info = matches!(menu, PlayerMenu::Info);
    let media_info_available = state.media_info_available;
    let info = (is_info && media_info_available)
        .then(|| PlayerMenuInfo::from_media_info(&state.media_info));
    let video_adjust_available = state.video_adjust_available;
    let video = (is_video && video_adjust_available).then(|| {
        PlayerMenuVideo::from_adjustments(
            &state.effective_video_adjustments(),
            state.video_note.clone(),
        )
    });
    let audio_effects_available = state.audio_effects_available();
    let audio_effects = (is_audio_effects && audio_effects_available).then(|| {
        PlayerMenuAudioEffects::from_effects(
            &state.effective_audio_effects(),
            state.audio_effects_note.clone(),
        )
    });
    model.video_adjust_available = video_adjust_available;
    model.video = video;
    model.audio_effects_available = audio_effects_available;
    model.audio_effects = audio_effects;
    model.media_info_available = media_info_available;
    model.info = info;
}

fn fill_capture_and_sleep_fields(
    model: &mut PlayerMenuModel,
    state: &PlayerUiState,
    menu: PlayerMenu,
) {
    let is_options = matches!(menu, PlayerMenu::Options);
    let screenshot_available = is_options && state.screenshot_controls_available();
    let clipboard_available = is_options && state.clipboard_controls_available();
    let recording_available = is_options && state.recording_controls_available();
    let recording_note = is_options.then_some(state.capture_note.as_ref()).flatten();
    let capture_note = recording_note.map(|note| note.message().to_string());
    let capture_note_error = recording_note.is_some_and(CaptureNote::is_error);
    let sleep_timer_available = is_options && state.can_embed && state.sleep_timer_available;
    let sleep_timer_active = state.sleep_timer.is_some();
    let effective_sleep_timer_action = state
        .sleep_timer
        .as_ref()
        .map_or(state.sleep_timer_action, |timer| timer.action);
    let sleep_timer_status = if sleep_timer_available {
        format_sleep_timer_status(state.sleep_timer.as_ref())
    } else {
        String::new()
    };
    let sleep_timer_choices = if sleep_timer_available {
        sleep_timer_rows(state.sleep_timer.as_ref())
    } else {
        Vec::new()
    };
    model.screenshot_available = screenshot_available;
    model.clipboard_available = clipboard_available;
    model.recording_available = recording_available;
    model.recording_active = is_options && state.recording.is_recording();
    model.recording_can_toggle =
        is_options && state.recording_controls_available() && state.recording.can_toggle();
    model.recording_toggle_label = state.recording.toggle_label().to_string();
    model.recording_label = is_options.then(|| state.recording.menu_label()).flatten();
    model.capture_note = capture_note;
    model.capture_note_error = capture_note_error;
    model.sleep_timer_available = sleep_timer_available;
    model.sleep_timer_active = sleep_timer_active;
    model.sleep_timer_status = sleep_timer_status;
    model.sleep_timer_action_label = effective_sleep_timer_action.label().to_string();
    model.sleep_timer_clear_enabled = sleep_timer_available && sleep_timer_active;
    model.sleep_timer_choices = sleep_timer_choices;
}

fn fill_bookmark_fields(model: &mut PlayerMenuModel, state: &PlayerUiState, menu: PlayerMenu) {
    let is_bookmarks = matches!(menu, PlayerMenu::Bookmarks);
    let bookmarks_panel_available = is_bookmarks && state.can_embed && state.bookmarks_available;
    let bookmark_source_available = bookmarks_panel_available && state.bookmark_source_available;
    let bookmark_add_aria_label = format!("Add bookmark at {}", format_clock(state.position_secs));
    let bookmarks = if bookmarks_panel_available {
        state
            .bookmarks
            .iter()
            .enumerate()
            .map(|(index, bookmark)| {
                let time_label = format_clock(bookmark.position_secs);
                let aria_label = format!("Jump to bookmark at {time_label} · {}", bookmark.label);
                PlayerMenuBookmark {
                    index,
                    position_secs: bookmark.position_secs,
                    time_label,
                    label: bookmark.label.clone(),
                    aria_label,
                }
            })
            .collect()
    } else {
        Vec::new()
    };
    let bookmark_note = if bookmarks_panel_available {
        state.bookmark_note.clone()
    } else {
        None
    };
    model.bookmarks_panel_available = bookmarks_panel_available;
    model.bookmark_source_available = bookmark_source_available;
    model.bookmark_add_aria_label = bookmark_add_aria_label;
    model.bookmarks = bookmarks;
    model.bookmark_note = bookmark_note;
}
