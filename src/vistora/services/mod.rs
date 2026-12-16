//! Application services: the only layer allowed to touch the playr backend.
//!
//! UI components receive the DTOs defined here and never see backend types
//! (`Hit`, `HistoryEntry`, …). Every blocking backend call (network, walks,
//! subprocesses) runs behind these functions so views can dispatch it to a
//! background executor and stay responsive.

pub(crate) mod catalog;
pub(crate) mod collections_service;
pub(crate) mod command_palette;
pub(crate) mod diagnostics_service;
pub(crate) mod error;
pub(crate) mod history_service;
pub(crate) mod library;
pub(crate) mod metadata;
#[cfg_attr(
    not(test),
    allow(
        unused_imports,
        reason = "unit tests name the index as services::library_index"
    )
)]
pub(crate) use library::library_service::index as library_index;
pub(crate) mod playback_decision;
pub(crate) mod playback_service;
pub mod profile_service;
pub(crate) mod ratings_service;
pub(crate) mod recommender;
pub(crate) mod remux_service;
pub(crate) mod report_service;
pub(crate) mod settings_service;
pub(crate) mod stats_service;
pub(crate) mod storage_service;
pub(crate) mod stream_format_service;
pub(crate) mod subtitle_service;
pub(crate) mod visibility_service;
pub(crate) mod watchlist_service;

pub(crate) use catalog::catalog_service;
pub(crate) use catalog::query_translation;
pub(crate) use catalog::search_recents;
pub(crate) use catalog::search_service;
pub(crate) use library::episode_service;
pub(crate) use library::library_service;
pub(crate) use metadata::artwork_service;
pub(crate) use metadata::metadata_service;
pub(crate) mod dto;
pub(crate) mod store;
#[cfg(test)]
mod test_support;

pub use dto::ProfileContext;
pub(crate) use dto::{kind_label_for, profile_scoped_path, ExternalIds, MediaKind, MediaRef};
pub(crate) use store::save_json_to;
#[cfg(test)]
pub(crate) use test_support::{corrupt_backups, StateHomeGuard, STATE_HOME_ENV_LOCK};
