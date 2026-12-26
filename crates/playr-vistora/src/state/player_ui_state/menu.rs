use std::fmt::Write as _;

use serde::Serialize;

use super::{
    AUDIO_DELAY_MAX_SECS, AUDIO_DEVICE_EMPTY_MESSAGE, AUDIO_DEVICE_UNAVAILABLE_MESSAGE,
    AudioOutputDeviceSelection, ChapterUi, EQ_BAND_MAX_DB, EQ_BAND_MIN_DB, Equalizer,
    PITCH_SEMITONES_MAX, PITCH_SEMITONES_MIN, PlayerCommand, PlayerMenu, PlayerMenuInfo,
    PlayerTrack, PlayerUiState, RepeatMode, SLEEP_TIMER_MINUTE_CHOICES, SUBTITLE_OFFSET_MAX_SECS,
    SUBTITLE_OFFSET_STEP_SECS, SleepTimerChoice, SubtitleSearchPhase, TrackId, TrackKind,
    VideoAdjustments, active_equalizer_preset_name, audio_channel_layout_label,
    audio_effect_on_off_label, audio_eq_band_display_label, audio_output_device_label,
    audio_output_device_label_for, audio_passthrough_label, audio_track_aria_label,
    audio_track_descriptor, current_chapter_index, custom_audio_filters_valid,
    equalizer_preset_choices, format_audio_delay, format_audio_track_label_with_tracks,
    format_clock, format_effect_percent, format_eq_db, format_pitch_semitones,
    format_subtitle_offset, format_subtitle_px, format_subtitle_size_percent,
    format_video_brightness, format_video_contrast, format_video_gamma, format_video_hue,
    format_video_pan, format_video_saturation, format_volume_ceiling, next_chapter_target,
    prev_chapter_target, repeat_mode_label, replay_gain_label, sanitize_audio_delay,
    seek_step_label, speed_preset_aria_label, speed_preset_slug, stereo_mode_label,
    subtitle_ass_override_label, subtitle_background_color_label, subtitle_position_label,
    subtitle_text_color_label, video_aspect_is_default, video_aspect_label, video_crop_is_default,
    video_crop_label, video_deinterlace_is_default, video_deinterlace_label, video_flip_is_default,
    video_flip_label, video_rotation_is_default, video_rotation_label, video_zoom_is_default,
    video_zoom_label,
};
use crate::services::playback::subtitle_search_service::SubtitleSearchResult;

pub(crate) fn parse_menu_action(action: &str) -> Option<PlayerCommand> {
    if let Some(seconds) = action.strip_prefix("chapter:") {
        let secs = seconds.parse::<f64>().ok()?;
        return (secs.is_finite() && secs >= 0.0).then_some(PlayerCommand::SeekTo(secs));
    }
    if let Some(selection) = action.strip_prefix("subtitle_track:") {
        if selection == "off" {
            return Some(PlayerCommand::SelectSubtitleTrack(None));
        }
        let track_id = selection.parse::<i64>().ok()?;
        return Some(PlayerCommand::SelectSubtitleTrack(Some(TrackId(track_id))));
    }
    Some(match action {
        "close" => PlayerCommand::CloseMenu,
        "toggle_subtitles" => PlayerCommand::ToggleSubtitles,
        "sub_offset_earlier" => PlayerCommand::AdjustSubtitleOffset(-SUBTITLE_OFFSET_STEP_SECS),
        "sub_offset_later" => PlayerCommand::AdjustSubtitleOffset(SUBTITLE_OFFSET_STEP_SECS),
        "cycle_subtitle_size" => PlayerCommand::CycleSubtitleSize,
        "load_subtitle" => PlayerCommand::PickSubtitleFile,
        "cycle_audio_track" => PlayerCommand::CycleAudioTrack,
        "loop_set_a" => PlayerCommand::SetLoopA,
        "loop_set_b" => PlayerCommand::SetLoopB,
        "loop_clear" => PlayerCommand::ClearLoop,
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PlayerMenuKind {
    Tracks,
    Options,
    Chapters,
    Video,
    AudioEffects,
    Info,
    Bookmarks,
}

impl From<PlayerMenu> for PlayerMenuKind {
    fn from(menu: PlayerMenu) -> Self {
        match menu {
            PlayerMenu::Tracks => Self::Tracks,
            PlayerMenu::Options => Self::Options,
            PlayerMenu::Chapters => Self::Chapters,
            PlayerMenu::Video => Self::Video,
            PlayerMenu::AudioEffects => Self::AudioEffects,
            PlayerMenu::Info => Self::Info,
            PlayerMenu::Bookmarks => Self::Bookmarks,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct PlayerMenuChapter {
    pub(crate) start_secs: f64,
    pub(crate) title: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct PlayerMenuSpeedPreset {
    pub(crate) speed: f32,
    pub(crate) label: String,
    pub(crate) aria_label: String,
    pub(crate) slug: String,
    pub(crate) selected: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct PlayerMenuSleepTimerChoice {
    pub(crate) choice: SleepTimerChoice,
    pub(crate) slug: String,
    pub(crate) label: String,
    pub(crate) aria_label: String,
    pub(crate) selected: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct PlayerMenuBookmark {
    pub(crate) index: usize,
    pub(crate) position_secs: f64,
    pub(crate) time_label: String,
    pub(crate) label: String,
    pub(crate) aria_label: String,
}

impl PlayerMenuBookmark {
    #[must_use]
    pub(crate) fn remove_aria_label(&self) -> String {
        format!("Remove bookmark at {} · {}", self.time_label, self.label)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct PlayerMenuSubtitleTrack {
    pub(crate) id: TrackId,
    pub(crate) label: String,
    pub(crate) detail: String,
    pub(crate) selected: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct PlayerMenuAudioTrack {
    pub(crate) index: usize,
    pub(crate) id: TrackId,
    pub(crate) label: String,
    pub(crate) detail: String,
    pub(crate) selected: bool,
}

impl PlayerMenuAudioTrack {
    pub(crate) fn aria_label(&self) -> String {
        audio_track_aria_label(&self.label, &self.detail)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct PlayerMenuAudioDevice {
    pub(crate) selection: AudioOutputDeviceSelection,
    pub(crate) label: String,
    pub(crate) selected: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AudioDeviceListState {
    Unavailable,
    Empty,
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SubtitleSearchPhaseKind {
    KeyMissing,
    Idle,
    Searching,
    Results,
    Empty,
    Downloading,
    Failed,
}

impl From<&SubtitleSearchPhase> for SubtitleSearchPhaseKind {
    fn from(phase: &SubtitleSearchPhase) -> Self {
        match phase {
            SubtitleSearchPhase::KeyMissing => Self::KeyMissing,
            SubtitleSearchPhase::Idle => Self::Idle,
            SubtitleSearchPhase::Searching => Self::Searching,
            SubtitleSearchPhase::Results(_) => Self::Results,
            SubtitleSearchPhase::Empty => Self::Empty,
            SubtitleSearchPhase::Downloading { .. } => Self::Downloading,
            SubtitleSearchPhase::Failed { .. } => Self::Failed,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct PlayerMenuSubtitleSearchResult {
    pub(crate) file_id: u64,
    pub(crate) file_name: String,
    pub(crate) language: String,
    pub(crate) format: String,
    pub(crate) download_count: u64,
    pub(crate) hearing_impaired: bool,
    pub(crate) from_trusted: bool,
    pub(crate) exact_match: bool,
}

impl From<&SubtitleSearchResult> for PlayerMenuSubtitleSearchResult {
    fn from(result: &SubtitleSearchResult) -> Self {
        Self {
            file_id: result.file_id,
            file_name: result.file_name.clone(),
            language: result.language.clone(),
            format: result.format.clone(),
            download_count: result.download_count,
            hearing_impaired: result.hearing_impaired,
            from_trusted: result.from_trusted,
            exact_match: result.exact_match,
        }
    }
}

pub(crate) fn subtitle_search_result_detail(result: &PlayerMenuSubtitleSearchResult) -> String {
    let language = if result.language.is_empty() {
        "und".to_string()
    } else {
        result.language.to_ascii_uppercase()
    };
    let mut detail = format!("{language} · {}", result.format);
    if result.download_count > 0 {
        let _ = write!(detail, " · {} downloads", result.download_count);
    }
    if result.hearing_impaired {
        detail.push_str(" · HI");
    }
    detail
}

pub(crate) fn subtitle_search_result_aria_label(result: &PlayerMenuSubtitleSearchResult) -> String {
    let mut label = format!(
        "{} · {}",
        result.file_name,
        subtitle_search_result_detail(result)
    );
    if result.exact_match {
        label.push_str(" · Exact match");
    }
    label
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "flat serializable video menu model carries independent toggle flags"
)]
pub(crate) struct PlayerMenuVideo {
    pub(crate) aspect_label: String,
    pub(crate) aspect_selected: bool,
    pub(crate) crop_label: String,
    pub(crate) crop_selected: bool,
    pub(crate) zoom_label: String,
    pub(crate) zoom_selected: bool,
    pub(crate) rotation_label: String,
    pub(crate) rotation_selected: bool,
    pub(crate) flip_label: String,
    pub(crate) flip_selected: bool,
    pub(crate) deinterlace_label: String,
    pub(crate) deinterlace_selected: bool,
    pub(crate) pan_x_label: String,
    pub(crate) pan_y_label: String,
    pub(crate) brightness_label: String,
    pub(crate) contrast_label: String,
    pub(crate) saturation_label: String,
    pub(crate) gamma_label: String,
    pub(crate) hue_label: String,
    pub(crate) high_quality_scaling: bool,
    pub(crate) high_quality_label: String,
    pub(crate) custom_filters: String,
    pub(crate) custom_filters_valid: bool,
    pub(crate) reset_enabled: bool,
    pub(crate) note: Option<String>,
}

impl PlayerMenuVideo {
    pub(crate) fn from_adjustments(adjustments: &VideoAdjustments, note: Option<String>) -> Self {
        let adjustments = adjustments.sanitized();
        let custom_filters_valid = super::custom_video_filters_valid(&adjustments.custom_filters);
        let reset_enabled = !adjustments.is_neutral();
        Self {
            aspect_label: video_aspect_label(adjustments.aspect).to_string(),
            aspect_selected: !video_aspect_is_default(adjustments.aspect),
            crop_label: video_crop_label(adjustments.crop).to_string(),
            crop_selected: !video_crop_is_default(adjustments.crop),
            zoom_label: video_zoom_label(adjustments.zoom).to_string(),
            zoom_selected: !video_zoom_is_default(adjustments.zoom),
            rotation_label: video_rotation_label(adjustments.rotation).to_string(),
            rotation_selected: !video_rotation_is_default(adjustments.rotation),
            flip_label: video_flip_label(adjustments.flip).to_string(),
            flip_selected: !video_flip_is_default(adjustments.flip),
            deinterlace_label: video_deinterlace_label(adjustments.deinterlace).to_string(),
            deinterlace_selected: !video_deinterlace_is_default(adjustments.deinterlace),
            pan_x_label: format_video_pan(adjustments.pan_x),
            pan_y_label: format_video_pan(adjustments.pan_y),
            brightness_label: format_video_brightness(adjustments.brightness),
            contrast_label: format_video_contrast(adjustments.contrast),
            saturation_label: format_video_saturation(adjustments.saturation),
            gamma_label: format_video_gamma(adjustments.gamma),
            hue_label: format_video_hue(adjustments.hue),
            high_quality_scaling: adjustments.high_quality_scaling,
            high_quality_label: if adjustments.high_quality_scaling {
                "On".to_string()
            } else {
                "Off".to_string()
            },
            custom_filters: adjustments.custom_filters,
            custom_filters_valid,
            reset_enabled,
            note,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct PlayerMenuEqualizerBand {
    pub(crate) index: usize,
    pub(crate) label: String,
    pub(crate) value_label: String,
    pub(crate) decrement_disabled: bool,
    pub(crate) increment_disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct PlayerMenuEqualizerPreset {
    pub(crate) name: String,
    pub(crate) slug: String,
    pub(crate) built_in: bool,
    pub(crate) selected: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "flat serializable audio effects menu model carries independent toggle flags and bounds"
)]
pub(crate) struct PlayerMenuAudioEffects {
    pub(crate) equalizer_enabled: bool,
    pub(crate) equalizer_label: String,
    pub(crate) headroom: bool,
    pub(crate) headroom_label: String,
    pub(crate) preamp_label: String,
    pub(crate) preamp_decrement_disabled: bool,
    pub(crate) preamp_increment_disabled: bool,
    pub(crate) bands: Vec<PlayerMenuEqualizerBand>,
    pub(crate) preset_label: String,
    pub(crate) presets: Vec<PlayerMenuEqualizerPreset>,
    pub(crate) compressor: bool,
    pub(crate) compressor_label: String,
    pub(crate) normalizer: bool,
    pub(crate) normalizer_label: String,
    pub(crate) stereo_widen_label: String,
    pub(crate) stereo_widen_decrement_disabled: bool,
    pub(crate) stereo_widen_increment_disabled: bool,
    pub(crate) crossfeed_label: String,
    pub(crate) crossfeed_decrement_disabled: bool,
    pub(crate) crossfeed_increment_disabled: bool,
    pub(crate) spatializer: bool,
    pub(crate) spatializer_label: String,
    pub(crate) stereo_mode_label: String,
    pub(crate) pitch_label: String,
    pub(crate) pitch_decrement_disabled: bool,
    pub(crate) pitch_increment_disabled: bool,
    pub(crate) pitch_correction: bool,
    pub(crate) pitch_correction_label: String,
    pub(crate) custom_filters: String,
    pub(crate) custom_filters_valid: bool,
    pub(crate) reset_enabled: bool,
    pub(crate) note: Option<String>,
}

impl PlayerMenuAudioEffects {
    pub(crate) fn from_effects(effects: &super::AudioEffects, note: Option<String>) -> Self {
        let effects = effects.sanitized();
        let reset_enabled = !effects.is_neutral();
        let custom_filters_valid = custom_audio_filters_valid(&effects.custom_filters);
        let equalizer: Equalizer = effects.equalizer;
        let bands = equalizer
            .bands_db
            .into_iter()
            .enumerate()
            .map(|(index, db)| PlayerMenuEqualizerBand {
                index,
                label: audio_eq_band_display_label(index),
                value_label: format_eq_db(db),
                decrement_disabled: db <= EQ_BAND_MIN_DB + 0.001,
                increment_disabled: db >= EQ_BAND_MAX_DB - 0.001,
            })
            .collect();
        let presets = equalizer_preset_choices(&equalizer)
            .into_iter()
            .map(|preset| PlayerMenuEqualizerPreset {
                name: preset.name,
                slug: preset.slug,
                built_in: preset.built_in,
                selected: preset.selected,
            })
            .collect();
        let preset_label =
            active_equalizer_preset_name(&equalizer).unwrap_or_else(|| "Custom".to_string());
        let custom_filters = effects.custom_filters;
        Self {
            equalizer_enabled: equalizer.enabled,
            equalizer_label: audio_effect_on_off_label(equalizer.enabled).to_string(),
            headroom: equalizer.headroom,
            headroom_label: audio_effect_on_off_label(equalizer.headroom).to_string(),
            preamp_label: format_eq_db(equalizer.preamp_db),
            preamp_decrement_disabled: equalizer.preamp_db <= EQ_BAND_MIN_DB + 0.001,
            preamp_increment_disabled: equalizer.preamp_db >= EQ_BAND_MAX_DB - 0.001,
            bands,
            preset_label,
            presets,
            compressor: effects.compressor,
            compressor_label: audio_effect_on_off_label(effects.compressor).to_string(),
            normalizer: effects.normalizer,
            normalizer_label: audio_effect_on_off_label(effects.normalizer).to_string(),
            stereo_widen_label: format_effect_percent(effects.stereo_widen),
            stereo_widen_decrement_disabled: effects.stereo_widen <= 0.001,
            stereo_widen_increment_disabled: effects.stereo_widen >= 0.999,
            crossfeed_label: format_effect_percent(effects.crossfeed),
            crossfeed_decrement_disabled: effects.crossfeed <= 0.001,
            crossfeed_increment_disabled: effects.crossfeed >= 0.999,
            spatializer: effects.spatializer,
            spatializer_label: audio_effect_on_off_label(effects.spatializer).to_string(),
            stereo_mode_label: stereo_mode_label(effects.stereo_mode).to_string(),
            pitch_label: format_pitch_semitones(effects.pitch_semitones),
            pitch_decrement_disabled: effects.pitch_semitones <= PITCH_SEMITONES_MIN + 0.001,
            pitch_increment_disabled: effects.pitch_semitones >= PITCH_SEMITONES_MAX - 0.001,
            pitch_correction: effects.pitch_correction,
            pitch_correction_label: audio_effect_on_off_label(effects.pitch_correction).to_string(),
            custom_filters_valid,
            custom_filters,
            reset_enabled,
            note,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent menu state flags (embed, subtitle availability/enabled, two offset limits) sent as a flat view model"
)]
pub(crate) struct PlayerMenuModel {
    pub(crate) kind: PlayerMenuKind,
    pub(crate) can_embed: bool,
    pub(crate) audio_track_count: i32,
    pub(crate) audio_active: Option<usize>,
    pub(crate) audio_label: Option<String>,
    pub(crate) audio_tracks: Vec<PlayerMenuAudioTrack>,
    pub(crate) audio_delay_available: bool,
    pub(crate) audio_delay_secs: f64,
    pub(crate) audio_delay_label: String,
    pub(crate) audio_delay_earlier_disabled: bool,
    pub(crate) audio_delay_later_disabled: bool,
    pub(crate) audio_device_available: bool,
    pub(crate) audio_device_picker_open: bool,
    pub(crate) audio_device_label: String,
    pub(crate) audio_device_list_state: AudioDeviceListState,
    pub(crate) audio_device_options: Vec<PlayerMenuAudioDevice>,
    pub(crate) audio_device_message: Option<String>,
    pub(crate) volume_ceiling_available: bool,
    pub(crate) volume_ceiling_label: String,
    pub(crate) replay_gain_available: bool,
    pub(crate) replay_gain_label: String,
    pub(crate) channel_layout_available: bool,
    pub(crate) channel_layout_label: String,
    pub(crate) passthrough_available: bool,
    pub(crate) passthrough_label: String,
    pub(crate) external_audio_available: bool,
    pub(crate) audio_note: Option<String>,
    pub(crate) subtitle_available: bool,
    pub(crate) subtitles_enabled: bool,
    pub(crate) subtitle_tracks: Vec<PlayerMenuSubtitleTrack>,
    pub(crate) subtitle_active: Option<TrackId>,
    pub(crate) subtitle_off_selected: bool,
    pub(crate) subtitle_offset_secs: f64,
    pub(crate) subtitle_offset_label: String,
    pub(crate) subtitle_offset_earlier_disabled: bool,
    pub(crate) subtitle_offset_later_disabled: bool,
    pub(crate) subtitle_size_percent: u32,
    pub(crate) subtitle_size_label: String,
    pub(crate) subtitle_text_color_label: String,
    pub(crate) subtitle_background_label: String,
    pub(crate) subtitle_position_label: String,
    pub(crate) subtitle_outline_label: String,
    pub(crate) subtitle_shadow_label: String,
    pub(crate) subtitle_ass_override_label: String,
    pub(crate) subtitle_style_reset_enabled: bool,
    pub(crate) secondary_subtitle_tracks: Vec<PlayerMenuSubtitleTrack>,
    pub(crate) secondary_subtitle_active: Option<TrackId>,
    pub(crate) secondary_subtitle_off_selected: bool,
    pub(crate) subtitle_note: Option<String>,
    pub(crate) subtitle_search_note: Option<String>,
    pub(crate) subtitle_search_available: bool,
    pub(crate) subtitle_search_open: bool,
    pub(crate) subtitle_search_query: String,
    pub(crate) subtitle_search_language: String,
    pub(crate) subtitle_search_phase: SubtitleSearchPhaseKind,
    pub(crate) subtitle_search_message: Option<String>,
    pub(crate) subtitle_search_results: Vec<PlayerMenuSubtitleSearchResult>,
    pub(crate) loop_a: Option<f64>,
    pub(crate) loop_b: Option<f64>,
    pub(crate) loop_a_label: Option<String>,
    pub(crate) loop_b_label: Option<String>,
    pub(crate) loop_status: Option<String>,
    pub(crate) speed_min: f32,
    pub(crate) speed_max: f32,
    pub(crate) speed_label: String,
    pub(crate) speed_presets: Vec<PlayerMenuSpeedPreset>,
    pub(crate) repeat_file_available: bool,
    pub(crate) repeat_file: bool,
    pub(crate) repeat_file_label: String,
    pub(crate) frame_step_available: bool,
    pub(crate) shuttle_available: bool,
    pub(crate) chapter_navigation_available: bool,
    pub(crate) prev_chapter_disabled: bool,
    pub(crate) next_chapter_disabled: bool,
    pub(crate) go_to_time_available: bool,
    pub(crate) exact_seek_available: bool,
    pub(crate) exact_seek: bool,
    pub(crate) seek_step_secs: u32,
    pub(crate) seek_step_label: String,
    pub(crate) chapters: Vec<PlayerMenuChapter>,
    pub(crate) current_chapter: Option<usize>,
    pub(crate) video_adjust_available: bool,
    pub(crate) video: Option<PlayerMenuVideo>,
    pub(crate) audio_effects_available: bool,
    pub(crate) audio_effects: Option<PlayerMenuAudioEffects>,
    pub(crate) media_info_available: bool,
    pub(crate) info: Option<PlayerMenuInfo>,
    pub(crate) screenshot_available: bool,
    pub(crate) clipboard_available: bool,
    pub(crate) recording_available: bool,
    pub(crate) recording_active: bool,
    pub(crate) recording_can_toggle: bool,
    pub(crate) recording_toggle_label: String,
    pub(crate) recording_label: Option<String>,
    pub(crate) capture_note: Option<String>,
    pub(crate) capture_note_error: bool,
    pub(crate) sleep_timer_available: bool,
    pub(crate) sleep_timer_active: bool,
    pub(crate) sleep_timer_status: String,
    pub(crate) sleep_timer_action_label: String,
    pub(crate) sleep_timer_clear_enabled: bool,
    pub(crate) sleep_timer_choices: Vec<PlayerMenuSleepTimerChoice>,
    pub(crate) bookmarks_panel_available: bool,
    pub(crate) bookmark_source_available: bool,
    pub(crate) bookmark_add_aria_label: String,
    pub(crate) bookmarks: Vec<PlayerMenuBookmark>,
    pub(crate) bookmark_note: Option<String>,
}

impl PlayerMenuModel {
    pub(crate) fn subtitle_search_message(&self) -> &str {
        self.subtitle_search_message.as_deref().unwrap_or_default()
    }

    #[expect(
        clippy::too_many_lines,
        reason = "the flat serializable view model assembles every menu field in one match-free pass"
    )]
    pub(crate) fn from_state(state: &PlayerUiState, menu: PlayerMenu) -> Self {
        let offset = state.effective_subtitle_offset_secs();
        let subtitles_active = state.can_embed && state.subtitles_enabled;
        let loop_a = usable_marker(state.loop_a);
        let loop_b = usable_marker(state.loop_b);
        let is_chapters = matches!(menu, PlayerMenu::Chapters);
        let is_tracks = matches!(menu, PlayerMenu::Tracks);
        let is_video = matches!(menu, PlayerMenu::Video);
        let is_audio_effects = matches!(menu, PlayerMenu::AudioEffects);
        let is_info = matches!(menu, PlayerMenu::Info);
        let is_options = matches!(menu, PlayerMenu::Options);
        let is_bookmarks = matches!(menu, PlayerMenu::Bookmarks);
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
        let bookmarks_panel_available =
            is_bookmarks && state.can_embed && state.bookmarks_available;
        let bookmark_source_available =
            bookmarks_panel_available && state.bookmark_source_available;
        let bookmark_add_aria_label =
            format!("Add bookmark at {}", format_clock(state.position_secs));
        let bookmarks = if bookmarks_panel_available {
            state
                .bookmarks
                .iter()
                .enumerate()
                .map(|(index, bookmark)| {
                    let time_label = format_clock(bookmark.position_secs);
                    let aria_label =
                        format!("Jump to bookmark at {time_label} · {}", bookmark.label);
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
        let transport = state.transport_capabilities;
        let effective_playback = state.effective_playback_extras();
        let speed_presets = if is_options && state.can_embed {
            transport
                .speed_range
                .presets()
                .into_iter()
                .map(|speed| PlayerMenuSpeedPreset {
                    speed,
                    label: super::format_speed_label(speed),
                    aria_label: speed_preset_aria_label(speed),
                    slug: speed_preset_slug(speed),
                    selected: (speed - state.speed).abs() < 0.001,
                })
                .collect()
        } else {
            Vec::new()
        };
        let chapter_navigation_available = !state.chapters.is_empty();
        let prev_chapter_disabled =
            prev_chapter_target(&state.chapters, state.position_secs).is_none();
        let next_chapter_disabled =
            next_chapter_target(&state.chapters, state.position_secs).is_none();
        let repeat_file = effective_playback.repeat == RepeatMode::File;
        let screenshot_available = is_options && state.screenshot_controls_available();
        let clipboard_available = is_options && state.clipboard_controls_available();
        let recording_available = is_options && state.recording_controls_available();
        let recording_note = is_options.then_some(state.capture_note.as_ref()).flatten();
        let capture_note = recording_note.map(|note| note.message().to_string());
        let capture_note_error = recording_note.is_some_and(super::CaptureNote::is_error);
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
        let audio_caps = state.audio_capabilities;
        let audio_prefs = state.effective_audio_preferences().sanitized();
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
        let audio_delay = sanitize_audio_delay(state.audio_delay_secs);
        let audio_delay_available = is_tracks && audio_caps.delay;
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
        let subtitle_off_selected = !subtitle_tracks.is_empty()
            && (!state.subtitles_enabled || selected_subtitle_id.is_none());
        let subtitle_available = state.subtitle_available || !subtitle_tracks.is_empty();
        let menu_subtitle_active = (!subtitle_tracks.is_empty())
            .then_some(selected_subtitle_id)
            .flatten();
        let subtitle_style = state.effective_subtitle_style();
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
        let subtitle_search_available =
            is_tracks && state.can_embed && state.subtitle_search_available;
        let subtitle_search_open = subtitle_search_available && state.subtitle_search.open;
        let (subtitle_search_phase, subtitle_search_message, subtitle_search_results) =
            if subtitle_search_open {
                let phase = &state.subtitle_search.phase;
                let message = match phase {
                    SubtitleSearchPhase::KeyMissing => Some(
                        super::subtitle_search::SUBTITLE_SEARCH_KEY_MISSING_MESSAGE.to_string(),
                    ),
                    SubtitleSearchPhase::Searching => Some("Searching OpenSubtitles…".to_string()),
                    SubtitleSearchPhase::Empty => {
                        Some(super::subtitle_search::SUBTITLE_SEARCH_EMPTY_MESSAGE.to_string())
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
        Self {
            kind: PlayerMenuKind::from(menu),
            can_embed: state.can_embed,
            audio_track_count: state.audio_track_count,
            audio_active: state.audio_active,
            audio_label: format_audio_track_label_with_tracks(
                &state.tracks,
                state.audio_track_count,
                state.audio_active,
            ),
            audio_tracks,
            audio_delay_available,
            audio_delay_secs: audio_delay,
            audio_delay_label: format_audio_delay(audio_delay),
            audio_delay_earlier_disabled: !state.can_embed
                || !audio_caps.delay
                || audio_delay <= -AUDIO_DELAY_MAX_SECS,
            audio_delay_later_disabled: !state.can_embed
                || !audio_caps.delay
                || audio_delay >= AUDIO_DELAY_MAX_SECS,
            audio_device_available,
            audio_device_picker_open,
            audio_device_label: audio_output_device_label_for(
                state
                    .audio_observed
                    .device
                    .as_ref()
                    .unwrap_or(&audio_prefs.output_device),
                state.audio_observed.devices.as_deref(),
            ),
            audio_device_list_state,
            audio_device_options,
            audio_device_message,
            volume_ceiling_available: is_tracks && audio_caps.volume_ceiling,
            volume_ceiling_label: format_volume_ceiling(audio_prefs.volume_ceiling_percent),
            replay_gain_available: is_tracks && audio_caps.replay_gain,
            replay_gain_label: replay_gain_label(audio_prefs.replay_gain).to_string(),
            channel_layout_available: is_tracks && audio_caps.channel_layout,
            channel_layout_label: audio_channel_layout_label(audio_prefs.channel_layout)
                .to_string(),
            passthrough_available: is_tracks && audio_caps.passthrough,
            passthrough_label: audio_passthrough_label(audio_prefs.passthrough).to_string(),
            external_audio_available: is_tracks && audio_caps.external_file,
            audio_note: is_tracks.then(|| state.audio_note.clone()).flatten(),
            subtitle_available,
            subtitles_enabled: state.subtitles_enabled,
            subtitle_tracks,
            subtitle_active: menu_subtitle_active,
            subtitle_off_selected,
            subtitle_offset_secs: offset,
            subtitle_offset_label: format_subtitle_offset(offset),
            subtitle_offset_earlier_disabled: !subtitles_active
                || offset <= -SUBTITLE_OFFSET_MAX_SECS,
            subtitle_offset_later_disabled: !subtitles_active || offset >= SUBTITLE_OFFSET_MAX_SECS,
            subtitle_size_percent: state.subtitle_size_percent,
            subtitle_size_label: format_subtitle_size_percent(state.subtitle_size_percent),
            subtitle_text_color_label: subtitle_text_color_label(subtitle_style.text_color),
            subtitle_background_label: subtitle_background_color_label(
                subtitle_style.background_color,
            ),
            subtitle_position_label: subtitle_position_label(subtitle_style.position).to_string(),
            subtitle_outline_label: format_subtitle_px(subtitle_style.outline_px),
            subtitle_shadow_label: format_subtitle_px(subtitle_style.shadow_px),
            subtitle_ass_override_label: subtitle_ass_override_label(subtitle_style.ass_override)
                .to_string(),
            subtitle_style_reset_enabled: state.session_overrides.subtitle_style.is_some(),
            secondary_subtitle_tracks,
            secondary_subtitle_active,
            secondary_subtitle_off_selected,
            subtitle_note: state.subtitle_note.clone(),
            subtitle_search_note: is_tracks
                .then(|| state.subtitle_search_note.clone())
                .flatten(),
            subtitle_search_available,
            subtitle_search_open,
            subtitle_search_query,
            subtitle_search_language,
            subtitle_search_phase,
            subtitle_search_message,
            subtitle_search_results,
            loop_a,
            loop_b,
            loop_a_label: loop_a.map(format_clock),
            loop_b_label: loop_b.map(format_clock),
            loop_status: format_loop_status(loop_a, loop_b),
            speed_min: transport.speed_range.min,
            speed_max: transport.speed_range.max,
            speed_label: super::format_speed_label(state.speed),
            speed_presets,
            repeat_file_available: transport.repeat_file,
            repeat_file,
            repeat_file_label: repeat_mode_label(effective_playback.repeat).to_string(),
            frame_step_available: transport.frame_step,
            shuttle_available: transport.shuttle,
            chapter_navigation_available,
            prev_chapter_disabled,
            next_chapter_disabled,
            go_to_time_available: state.can_embed,
            exact_seek_available: transport.exact_seek,
            exact_seek: effective_playback.exact_seek,
            seek_step_secs: effective_playback.seek_step_secs,
            seek_step_label: seek_step_label(effective_playback.seek_step_secs),
            chapters,
            current_chapter,
            video_adjust_available,
            video,
            audio_effects_available,
            audio_effects,
            media_info_available,
            info,
            screenshot_available,
            clipboard_available,
            recording_available,
            recording_active: is_options && state.recording.is_recording(),
            recording_can_toggle: is_options
                && state.recording_controls_available()
                && state.recording.can_toggle(),
            recording_toggle_label: state.recording.toggle_label().to_string(),
            recording_label: is_options.then(|| state.recording.menu_label()).flatten(),
            capture_note,
            capture_note_error,
            sleep_timer_available,
            sleep_timer_active,
            sleep_timer_status,
            sleep_timer_action_label: effective_sleep_timer_action.label().to_string(),
            sleep_timer_clear_enabled: sleep_timer_available && sleep_timer_active,
            sleep_timer_choices,
            bookmarks_panel_available,
            bookmark_source_available,
            bookmark_add_aria_label,
            bookmarks,
            bookmark_note,
        }
    }
}

fn sleep_timer_rows(active: Option<&super::SleepTimerUi>) -> Vec<PlayerMenuSleepTimerChoice> {
    let active_choice = active.map(|timer| timer.choice);
    let mut choices: Vec<SleepTimerChoice> = SLEEP_TIMER_MINUTE_CHOICES
        .iter()
        .copied()
        .map(SleepTimerChoice::Minutes)
        .collect();
    choices.push(SleepTimerChoice::EndOfVideo);
    choices.push(SleepTimerChoice::EndOfEpisodeSequence);
    choices
        .into_iter()
        .map(|choice| PlayerMenuSleepTimerChoice {
            choice,
            slug: choice.slug(),
            label: choice.display_label(),
            aria_label: choice.aria_label(),
            selected: active_choice == Some(choice),
        })
        .collect()
}

pub(crate) fn format_sleep_timer_status(active: Option<&super::SleepTimerUi>) -> String {
    let Some(active) = active else {
        return "No sleep timer set.".to_string();
    };
    let action = active.action.label();
    match active.choice {
        SleepTimerChoice::Minutes(_) => {
            let remaining = active
                .remaining_secs
                .map_or_else(|| "…".to_string(), |secs| format_clock(f64::from(secs)));
            format!("Sleep timer · {remaining} remaining · {action}")
        }
        choice => format!("Sleep timer · {} · {action}", choice.display_label()),
    }
}

fn menu_chapter(chapter: &ChapterUi) -> PlayerMenuChapter {
    PlayerMenuChapter {
        start_secs: chapter.start_secs,
        title: chapter.title.clone(),
    }
}

fn subtitle_track_descriptor(track: &PlayerTrack, index: usize) -> (String, String) {
    let language = track
        .language
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let title = track
        .title
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let mut label_parts: Vec<&str> = Vec::new();
    if let Some(language) = language {
        label_parts.push(language);
    }
    if let Some(title) = title
        && !language.is_some_and(|language| language.eq_ignore_ascii_case(title))
    {
        label_parts.push(title);
    }
    let label = if label_parts.is_empty() {
        format!("Subtitle {}", index + 1)
    } else {
        label_parts.join(" · ")
    };
    let mut detail_parts: Vec<&str> = Vec::new();
    if let Some(codec) = track
        .codec
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        detail_parts.push(codec);
    }
    detail_parts.push(if track.external_path.is_some() {
        "External"
    } else {
        "Embedded"
    });
    (label, detail_parts.join(" · "))
}

fn usable_marker(marker: Option<f64>) -> Option<f64> {
    marker.filter(|value| value.is_finite() && *value >= 0.0)
}

pub(crate) fn format_loop_status(a: Option<f64>, b: Option<f64>) -> Option<String> {
    match (usable_marker(a), usable_marker(b)) {
        (Some(a), Some(b)) => Some(format!("Loop A–B {}–{}", format_clock(a), format_clock(b))),
        (Some(a), None) => Some(format!("A {} · B unset", format_clock(a))),
        (None, Some(b)) => Some(format!("A unset · B {}", format_clock(b))),
        (None, None) => None,
    }
}

impl PlayerUiState {
    pub(crate) fn active_menu_model(&self) -> Option<PlayerMenuModel> {
        let menu = self.active_menu?;
        if matches!(menu, PlayerMenu::Video) && !self.video_adjust_available {
            return None;
        }
        if matches!(menu, PlayerMenu::AudioEffects) && !self.audio_effects_available() {
            return None;
        }
        if matches!(menu, PlayerMenu::Info) && !self.media_info_available {
            return None;
        }
        if matches!(menu, PlayerMenu::Bookmarks) && !self.bookmarks_available {
            return None;
        }
        self.can_embed
            .then(|| PlayerMenuModel::from_state(self, menu))
    }

    pub(crate) fn active_menu_payload(&self) -> Option<String> {
        self.active_menu_model()
            .and_then(|model| serde_json::to_string(&model).ok())
    }
}
