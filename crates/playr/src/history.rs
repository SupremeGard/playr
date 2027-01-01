mod containment;
mod data;
mod index;
mod json;
mod paths;
mod persistence;
mod profile;
mod store;

pub use containment::ensure_profile_containment;
#[cfg(any(feature = "frontend-api", test))]
pub use containment::{check_profile_dir, ensure_profile_dir, validate_profile_containment};
#[cfg(test)]
pub(crate) use data::FORMAT_VERSION;
pub use data::{HistoryEntry, HistoryKind, SubtitlePref};
#[cfg(feature = "frontend-api")]
pub use paths::env_profile;
#[cfg(test)]
pub(crate) use paths::history_path;
#[cfg(any(feature = "frontend-api", test))]
pub use paths::history_path_for_profile;
pub use paths::resolve_state_home;
pub(crate) use paths::{canonical_history_path, cli_history_path, default_history_path};

#[must_use]
pub(crate) fn state_dir_for_profile_slug(profile: Option<&str>) -> std::path::PathBuf {
    paths::state_dir_for_profile(profile::parse_profile_value(profile).as_deref())
}
#[cfg(any(feature = "frontend-api", test))]
pub use persistence::quarantine_corrupt;
pub use persistence::{load, save};
#[cfg(feature = "frontend-api")]
pub use profile::PROFILE_ENV;
#[cfg(any(feature = "frontend-api", test))]
pub use profile::{parse_profile_value, resolve_profile_strict, valid_profile_slug};
pub use store::History;

pub(crate) use persistence::has_supported_shape;

#[cfg(test)]
mod tests_facts;
#[cfg(test)]
mod tests_json;
#[cfg(test)]
mod tests_persistence;
#[cfg(test)]
mod tests_playback;
#[cfg(test)]
mod tests_resolution;
#[cfg(test)]
mod tests_support;
