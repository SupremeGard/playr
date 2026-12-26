mod model;
mod paths;
mod sanitize;
mod store;

pub(crate) use super::super::playback::capture::sanitize_folder_input as sanitize_capture_folder;
pub(crate) use model::UserSettings;
pub(crate) use paths::canonical_settings_path;
pub(crate) use sanitize::{
    next_autoplay_countdown_secs, sanitize_artwork_cache_cap_mib, sanitize_autoplay_countdown_secs,
    sanitize_playback_speed, sanitize_player_volume, sanitize_subtitle_delay_secs,
    sanitize_subtitle_size,
};
#[cfg(test)]
pub(crate) use store::{from_json_value, to_json_value};
pub(crate) use store::{load, load_for_boot, save};
