pub(crate) mod catalog;
pub(crate) mod downloads_service;
pub(crate) mod dto;
mod entities;
pub(crate) mod library;
pub(crate) mod metadata;
pub(crate) mod personalization;
pub(crate) mod playback;
pub(crate) mod profile;
pub(crate) mod store;
mod string_recents;
pub(crate) mod system;
#[cfg(test)]
mod test_support;
pub(crate) mod text;

pub(crate) use catalog::catalog_service;
pub(crate) use catalog::display_title;
pub(crate) use catalog::episode_label;
pub(crate) use catalog::query_translation;
pub(crate) use catalog::search_recents;
pub(crate) use catalog::search_service;
pub(crate) use dto::ProfileContext;
pub(crate) use dto::{
    ExternalIds, MediaKind, MediaRef, kind_label_for, profile_scoped_path, state_dir_at,
};
pub(crate) use library::episode_service;
pub(crate) use library::library_service;
pub(crate) use metadata::artwork_service;
pub(crate) use metadata::metadata_service;
pub(crate) use personalization::collections_service;
pub(crate) use personalization::history_service;
pub(crate) use personalization::recommender;
pub(crate) use personalization::stats_service;
pub(crate) use personalization::watchlist_service;
pub(crate) use playback::metadata_resolution;
pub(crate) use playback::playback_decision;
pub(crate) use playback::playback_service;
pub(crate) use playback::player_audio;
pub(crate) use playback::player_html;
pub(crate) use playback::player_preferences;
pub(crate) use playback::player_preview;
pub(crate) use playback::player_subtitle;
pub(crate) use playback::range_proxy;
pub(crate) use playback::ratings_service;
pub(crate) use playback::remux_service;
pub(crate) use playback::stream_format_service;
pub(crate) use playback::subtitle_service;
pub use profile::profile_service;
pub(crate) use profile::profile_snapshot;
pub(crate) use profile::settings_service;
pub(crate) use profile::state_lock;
pub(crate) use profile::storage_service;
pub(crate) use store::{
    decode_string_array, guarded_profile_path, load_json_from, now_unix_secs, save_json_array_to,
    save_json_to,
};
pub(crate) use system::command_palette;
pub(crate) use system::diagnostics_service;
pub(crate) use system::error;
pub(crate) use system::media_controls;
pub(crate) use system::report_service;
pub(crate) use system::system_integration;
pub(crate) use system::visibility_service;
#[cfg(test)]
pub(crate) use test_support::{StateHomeGuard, corrupt_backups, state_home_override};
