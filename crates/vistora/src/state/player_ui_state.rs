pub(crate) mod audio;
pub(crate) mod audio_effects;
mod capture;
mod chapters;
mod feedback;
mod info;
mod media;
mod menu;
pub(crate) mod preferences;
mod seek;
mod state;
mod subtitle_search;
#[cfg(test)]
mod tests;
mod track_descriptor;
pub(crate) mod transport;
mod video_adjust;

#[cfg(test)]
pub(crate) use crate::services::playback::bookmarks::BookmarkStore;
pub(crate) use crate::services::playback::bookmarks::{
    Bookmark, BookmarkAddOutcome, BookmarkSourceKey, bookmark_source_key,
};
pub(crate) use crate::services::playback::capture::CaptureCapabilities;
#[cfg(any(test, feature = "native-player"))]
pub(crate) use crate::services::playback::player_preferences::PlaybackExtras;
pub(crate) use crate::services::playback::player_preferences::{
    AssOverride, RgbaColor, SubtitlePosition,
};
pub(crate) use crate::services::playback::player_preferences::{
    EQ_BAND_MAX_DB, EQ_BAND_MIN_DB, PITCH_SEMITONES_MAX, PITCH_SEMITONES_MIN,
    validate_audio_filter_chain,
};
pub(crate) use crate::services::playback::sleep_timer::{
    ActiveSleepTimer, SLEEP_TIMER_MINUTE_CHOICES, SleepTimerAction, SleepTimerBoundaryOutcome,
    SleepTimerBoundaryState, SleepTimerChoice, SleepTimerEffect, SleepTimerTick,
    sleep_timer_at_boundary, sleep_timer_effect, sleep_timer_tick, sleep_timer_wake_delay,
};
pub(crate) use audio::{
    AUDIO_DELAY_MAX_SECS, AUDIO_DELAY_STEP_SECS, AUDIO_DEVICE_EMPTY_MESSAGE,
    AUDIO_DEVICE_GONE_MESSAGE, AUDIO_DEVICE_UNAVAILABLE_MESSAGE, AUDIO_EARLIER_LABEL,
    AUDIO_LATER_LABEL, AudioCapabilities, AudioChannelLayout, AudioObserved, AudioOutputDevice,
    AudioOutputDeviceSelection, AudioPassthrough, AudioPreferences, ReplayGainMode,
    audio_channel_layout_label, audio_device_selection_available, audio_output_device_label,
    audio_output_device_label_for, audio_passthrough_label, audio_track_aria_label,
    audio_track_descriptor, format_audio_delay, format_volume_ceiling, next_audio_channel_layout,
    next_audio_delay, next_audio_passthrough, next_replay_gain_mode, next_volume_ceiling,
    replay_gain_label, sanitize_audio_delay,
};
#[cfg(any(test, feature = "native-player"))]
pub(crate) use audio::{
    audio_channel_layout_mpv_value, audio_device_mpv_value, audio_passthrough_mpv_value,
    replay_gain_mpv_value, sanitize_volume_ceiling,
};
pub(crate) use audio_effects::{
    AUDIO_PRESET_DELETED_NOTE, AUDIO_PRESET_MISSING_NOTE, AudioEffectControl, AudioEffectsCommand,
    CUSTOM_AUDIO_FILTERS_INVALID_NOTE, EQ_DB_STEP, PITCH_STEP_SEMITONES, PREAMP_DB_STEP,
    STEREO_AMOUNT_STEP, active_equalizer_preset_name, adjust_audio_effect,
    audio_effect_on_off_label, audio_eq_band_display_label, custom_audio_filters_valid,
    equalizer_preset_choices, format_effect_percent, format_eq_db, format_pitch_semitones,
    next_stereo_mode, sanitize_custom_audio_filters, stereo_mode_label,
};
#[cfg(test)]
pub(crate) use capture::BackendRecordingOutcomeStatus;
#[cfg(all(test, feature = "vistora-tests"))]
pub(crate) use capture::RecordingPhase;
pub(crate) use capture::{
    BackendRecordingOutcome, BackendRecordingState, CaptureNote, RecordingToggleIntent, RecordingUi,
};
#[cfg(test)]
pub(crate) use chapters::ab_loop_target;
pub(crate) use chapters::{
    ab_marker_after_set, current_chapter_index, next_chapter_target, prev_chapter_target,
};
pub(crate) use feedback::{
    PlayerFeedback, feedback_animation, feedback_duration, feedback_should_clear,
};
pub(crate) use info::{
    INFO_EMPTY_MESSAGE, INFO_PANEL_TITLE, MediaInfo, PlayerMenuInfo, PlayerMenuInfoRow,
    PlayerTrack, TrackId, TrackKind,
};
pub(crate) use media::{
    BUFFERING_LABEL, OPEN_EXTERNAL_PLAYER_LABEL, SUBTITLE_EARLIER_LABEL, SUBTITLE_LATER_LABEL,
    SUBTITLE_OFFSET_MAX_SECS, SUBTITLE_OFFSET_STEP_SECS, SUBTITLE_SIZE_LABEL, clamp_speed,
    exact_seek_label, format_audio_track_label_with_tracks, format_speed_label,
    format_subtitle_offset, format_subtitle_px, format_subtitle_size_percent, next_audio_track,
    next_repeat_mode, next_seek_step_secs, next_subtitle_ass_override,
    next_subtitle_background_color, next_subtitle_offset, next_subtitle_outline_px,
    next_subtitle_position, next_subtitle_shadow_px, next_subtitle_size, next_subtitle_text_color,
    play_pause_label, repeat_mode_label, seek_step_label, subtitle_ass_override_label,
    subtitle_background_color_label, subtitle_position_label, subtitle_text_color_label,
};
#[cfg(test)]
pub(crate) use media::{SEEK_BACK_LABEL, SEEK_FORWARD_LABEL, format_audio_track_label, next_speed};
#[cfg(test)]
pub(crate) use menu::AudioDeviceListState;
#[cfg(test)]
pub(crate) use menu::format_loop_status;
#[cfg(test)]
pub(crate) use menu::format_sleep_timer_status;
pub(crate) use menu::{
    PlayerMenuAudioDevice, PlayerMenuAudioEffects, PlayerMenuAudioTrack, PlayerMenuBookmark,
    PlayerMenuChapter, PlayerMenuEqualizerPreset, PlayerMenuKind, PlayerMenuModel,
    PlayerMenuSleepTimerChoice, PlayerMenuSpeedPreset, PlayerMenuSubtitleSearchResult,
    PlayerMenuSubtitleTrack, PlayerMenuVideo, SubtitleSearchPhaseKind, parse_menu_action,
    subtitle_search_result_aria_label, subtitle_search_result_detail,
};
#[cfg(test)]
pub(crate) use preferences::{
    AspectRatio, CropPreset, DeinterlaceMode, FlipMode, Rotation, ZoomMode,
};
pub(crate) use preferences::{
    AudioEffects, CapturePreferences, Equalizer, PlayerPreferences, PlayerSessionOverrides,
    RepeatMode, ScreenshotFormat, SubtitleStyle, VideoAdjustments,
};
pub use seek::SeekDragState;
#[cfg(test)]
use seek::seek_target_for_fraction;
pub(crate) use seek::{
    SeekDragEvent, SeekDragOutcome, clamp_volume, digit_seek_fraction, display_fraction,
    display_position_secs, duration_known, format_clock, percent_seek_target, preview_caption,
    reduce_seek_drag, seek_controls_enabled, seek_fraction, seek_preview_chapter,
    seek_preview_text, volume_after_step,
};
pub use state::{ChapterUi, PlayerMenu, PlayerUiState, UpNextCard};
pub(crate) use state::{PlayerCommand, PlayerErrorAction, SleepTimerUi, up_next_label};
pub(crate) use subtitle_search::SubtitleSearchPhase;
pub(crate) use subtitle_search::{
    FIND_SUBTITLES_LABEL, FIND_SUBTITLES_ROW_LABEL, SUBTITLE_SEARCH_BACK_LABEL,
    SUBTITLE_SEARCH_CANCEL_LABEL, SUBTITLE_SEARCH_CLOSE_LABEL, SUBTITLE_SEARCH_IDLE_HINT,
    SUBTITLE_SEARCH_PANEL_LABEL, SUBTITLE_SEARCH_RETRY_LABEL, SUBTITLE_SEARCH_SETTINGS_LABEL,
    SUBTITLE_SEARCH_SUBMIT_LABEL,
};
#[cfg(test)]
pub(crate) use subtitle_search::{
    SUBTITLE_SEARCH_EMPTY_MESSAGE, SUBTITLE_SEARCH_KEY_MISSING_MESSAGE,
};
pub(crate) use transport::{
    FrameStepDirection, GoToTimeError, SeekMode, ShuttleAction, SpeedRange, TransportCapabilities,
    WHEEL_LINE_PX, WHEEL_VOLUME_STEP, WheelAccumulator, next_speed_in_range, parse_go_to_time,
    shuttle_feedback, shuttle_transition, speed_preset_aria_label, speed_preset_slug,
};
pub(crate) use video_adjust::{
    CUSTOM_VIDEO_FILTERS_INVALID_NOTE, VIDEO_BRIGHTNESS_STEP, VIDEO_CONTRAST_STEP,
    VIDEO_GAMMA_STEP, VIDEO_HUE_STEP, VIDEO_PAN_STEP, VIDEO_SATURATION_STEP, VideoAdjustControl,
    adjust_video_control, custom_video_filters_valid, format_video_brightness,
    format_video_contrast, format_video_gamma, format_video_hue, format_video_pan,
    format_video_saturation, next_video_aspect, next_video_crop, next_video_deinterlace,
    next_video_flip, next_video_rotation, next_video_zoom, sanitize_custom_video_filters,
    validate_filter_chain, video_aspect_is_default, video_aspect_label, video_crop_is_default,
    video_crop_label, video_deinterlace_is_default, video_deinterlace_label, video_flip_is_default,
    video_flip_label, video_rotation_is_default, video_rotation_label, video_zoom_is_default,
    video_zoom_label,
};
