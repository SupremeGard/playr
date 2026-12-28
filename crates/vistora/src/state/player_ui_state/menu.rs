use std::fmt::Write as _;

use serde::Serialize;

use super::{
    AudioOutputDeviceSelection, ChapterUi, EQ_BAND_MAX_DB, EQ_BAND_MIN_DB, Equalizer,
    PITCH_SEMITONES_MAX, PITCH_SEMITONES_MIN, PlayerCommand, PlayerMenu, PlayerMenuInfo,
    PlayerTrack, PlayerUiState, SLEEP_TIMER_MINUTE_CHOICES, SUBTITLE_OFFSET_STEP_SECS,
    SleepTimerChoice, SubtitleSearchPhase, TrackId, VideoAdjustments, active_equalizer_preset_name,
    audio_effect_on_off_label, audio_eq_band_display_label, audio_track_aria_label,
    custom_audio_filters_valid, equalizer_preset_choices, format_clock, format_effect_percent,
    format_eq_db, format_pitch_semitones, format_video_brightness, format_video_contrast,
    format_video_gamma, format_video_hue, format_video_pan, format_video_saturation,
    stereo_mode_label, video_aspect_is_default, video_aspect_label, video_crop_is_default,
    video_crop_label, video_deinterlace_is_default, video_deinterlace_label, video_flip_is_default,
    video_flip_label, video_rotation_is_default, video_rotation_label, video_zoom_is_default,
    video_zoom_label,
};
use crate::services::playback::subtitle_search_service::SubtitleSearchResult;

mod from_state;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PlayerMenuKind {
    #[default]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AudioDeviceListState {
    #[default]
    Unavailable,
    Empty,
    Ready,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SubtitleSearchPhaseKind {
    KeyMissing,
    #[default]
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

#[derive(Debug, Clone, PartialEq, Serialize, Default)]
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
