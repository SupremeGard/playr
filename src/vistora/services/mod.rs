//! Application services: the only layer allowed to touch the playr backend.
//!
//! UI components receive the DTOs in [`dto`] and never see backend types
//! (`Hit`, `HistoryEntry`, …). Every blocking backend call (network, walks,
//! subprocesses) runs behind these functions so views can dispatch it to a
//! background executor and stay responsive.

pub(crate) mod catalog;
pub(crate) mod dto;
pub(crate) mod library;
pub(crate) mod metadata;
pub(crate) mod personalization;
pub(crate) mod playback;
pub(crate) mod profile;
pub(crate) mod store;
pub(crate) mod system;
#[cfg(test)]
mod test_support;

// Compatibility aliases (issue #105): every pre-existing
// `services::<name>` path keeps resolving after the domain grouping
// below `catalog/`, `library/`, … Removal is a later cleanup PR.
pub(crate) use catalog::catalog_service;
pub(crate) use catalog::query_translation;
pub(crate) use catalog::search_recents;
pub(crate) use catalog::search_service;
pub(crate) use dto::ProfileContext;
pub(crate) use dto::{
    ExternalIds, MediaKind, MediaRef, kind_label_for, profile_scoped_path, state_dir_at,
};
pub(crate) use library::episode_service;
pub(crate) use library::library_service;
#[cfg_attr(
    not(test),
    allow(
        unused_imports,
        reason = "unit tests name the index as services::library_index"
    )
)]
pub(crate) use library::library_service::index as library_index;
pub(crate) use metadata::artwork_service;
pub(crate) use metadata::metadata_service;
pub(crate) use personalization::collections_service;
pub(crate) use personalization::history_service;
pub(crate) use personalization::recommender;
pub(crate) use personalization::stats_service;
pub(crate) use personalization::watchlist_service;
pub(crate) use playback::playback_decision;
pub(crate) use playback::playback_service;
pub(crate) use playback::ratings_service;
pub(crate) use playback::remux_service;
pub(crate) use playback::stream_format_service;
pub(crate) use playback::subtitle_service;
pub use profile::profile_service;
pub(crate) use profile::settings_service;
pub(crate) use profile::storage_service;
pub(crate) use store::{
    decode_string_array, guarded_profile_path, load_json_from, save_json_array_to, save_json_to,
};
pub(crate) use system::command_palette;
pub(crate) use system::diagnostics_service;
pub(crate) use system::error;
pub(crate) use system::report_service;
pub(crate) use system::visibility_service;
#[cfg(test)]
pub(crate) use test_support::{StateHomeGuard, corrupt_backups};
