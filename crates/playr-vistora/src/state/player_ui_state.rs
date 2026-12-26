mod chapters;
mod info;
mod media;
mod menu;
pub(crate) mod preferences;
mod seek;
mod state;
mod subtitle_search;
#[cfg(test)]
mod tests;

pub(crate) use crate::services::playback::player_preferences::{
    AssOverride, RgbaColor, SubtitlePosition,
};
#[cfg(test)]
pub(crate) use chapters::ab_loop_target;
pub(crate) use chapters::{ab_marker_after_set, current_chapter_index};
#[cfg(test)]
pub(crate) use chapters::{next_chapter_target, prev_chapter_target};
pub(crate) use info::{MediaInfo, PlayerTrack, TrackId, TrackKind};
#[cfg(test)]
pub(crate) use media::format_audio_track_label;
pub(crate) use media::{
    BUFFERING_LABEL, OPEN_EXTERNAL_PLAYER_LABEL, SEEK_BACK_LABEL, SEEK_FORWARD_LABEL, SPEED_CYCLE,
    SUBTITLE_EARLIER_LABEL, SUBTITLE_LATER_LABEL, SUBTITLE_OFFSET_MAX_SECS,
    SUBTITLE_OFFSET_STEP_SECS, SUBTITLE_SIZE_LABEL, clamp_speed,
    format_audio_track_label_with_tracks, format_speed_label, format_subtitle_offset,
    format_subtitle_px, format_subtitle_size_percent, next_audio_track, next_speed,
    next_subtitle_ass_override, next_subtitle_background_color, next_subtitle_offset,
    next_subtitle_outline_px, next_subtitle_position, next_subtitle_shadow_px, next_subtitle_size,
    next_subtitle_text_color, play_pause_label, subtitle_ass_override_label,
    subtitle_background_color_label, subtitle_position_label, subtitle_text_color_label,
};
#[cfg(test)]
pub(crate) use menu::format_loop_status;
pub(crate) use menu::{
    PlayerMenuChapter, PlayerMenuKind, PlayerMenuModel, PlayerMenuSubtitleSearchResult,
    PlayerMenuSubtitleTrack, SubtitleSearchPhaseKind, parse_menu_action,
    subtitle_search_result_aria_label, subtitle_search_result_detail,
};
pub(crate) use preferences::{PlayerPreferences, PlayerSessionOverrides, SubtitleStyle};
pub use seek::SeekDragState;
#[cfg(test)]
use seek::seek_target_for_fraction;
pub(crate) use seek::{
    SeekDragEvent, SeekDragOutcome, clamp_volume, digit_seek_fraction, display_fraction,
    display_position_secs, duration_known, format_clock, percent_seek_target, reduce_seek_drag,
    seek_controls_enabled, seek_fraction, seek_preview_text, volume_after_step,
};
pub use state::{ChapterUi, PlayerMenu, PlayerUiState, UpNextCard};
pub(crate) use state::{PlayerCommand, up_next_label};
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
