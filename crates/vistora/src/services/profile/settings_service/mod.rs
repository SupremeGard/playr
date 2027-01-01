mod discovery;
mod model;
mod paths;
mod policy;
mod sanitize;
mod store;

pub(crate) use super::super::playback::capture::sanitize_folder_input as sanitize_capture_folder;
#[cfg(test)]
pub(crate) use discovery::effective_discovery_mode;
pub(crate) use discovery::effective_torrent_discovery_config;
pub(crate) use model::UserSettings;
pub(crate) use paths::canonical_settings_path;
pub(crate) use playr::backend::download::DiscoveryMode;
pub(crate) use playr::backend::download::{VpnPolicy, VpnProtection};
pub(crate) use policy::{
    TorrentStartIntent, is_unprotected, must_stop_share_start, must_stop_unprotected,
    next_seeding_policy, torrent_vpn_policy,
};
pub(crate) use sanitize::{
    next_autoplay_countdown_secs, sanitize_artwork_cache_cap_mib, sanitize_autoplay_countdown_secs,
    sanitize_playback_speed, sanitize_player_volume, sanitize_subtitle_delay_secs,
    sanitize_subtitle_size,
};
#[cfg(test)]
pub(crate) use store::{from_json_value, to_json_value};
pub(crate) use store::{load, load_for_boot, save};
