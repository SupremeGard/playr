use std::env;
use std::path::{Path, PathBuf};

use tracing::debug;

use super::profile::{PROFILE_ENV, parse_profile_value};

/// Profile selected by [`PROFILE_ENV`], when valid.
#[must_use]
pub fn env_profile() -> Option<String> {
    let raw = env::var(PROFILE_ENV).ok();
    let profile = parse_profile_value(raw.as_deref());
    if raw.is_some() && profile.is_none() {
        debug!(
            value = ?raw,
            "history: ignoring invalid {PROFILE_ENV} (using default profile)"
        );
    }
    profile
}

#[must_use]
pub(crate) fn history_path(state_home: Option<PathBuf>) -> PathBuf {
    state_home
        .unwrap_or_default()
        .join("playr")
        .join("history.json")
}

/// History file path for a state home and optional profile slug.
#[must_use]
pub fn history_path_for_profile(state_home: Option<PathBuf>, profile: Option<&str>) -> PathBuf {
    match parse_profile_value(profile) {
        Some(slug) => state_home
            .unwrap_or_default()
            .join("playr")
            .join("profiles")
            .join(slug)
            .join("history.json"),
        None => history_path(state_home),
    }
}

#[must_use]
pub(crate) fn state_dir_for_profile(profile: Option<&str>) -> PathBuf {
    history_path_for_profile(resolve_state_home(), profile)
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map_or_else(|| PathBuf::from("playr"), Path::to_path_buf)
}

#[must_use]
pub(crate) fn canonical_history_path() -> PathBuf {
    history_path(resolve_state_home())
}

#[must_use]
pub(crate) fn default_history_path() -> PathBuf {
    state_dir_for_profile(env_profile().as_deref()).join("history.json")
}

#[must_use]
pub(crate) fn cli_history_path(cli_profile: Option<&str>) -> PathBuf {
    cli_profile.map_or_else(default_history_path, |p| {
        history_path_for_profile(resolve_state_home(), Some(p))
    })
}

/// Resolve the state home from `XDG_STATE_HOME` or the home directory.
pub fn resolve_state_home() -> Option<PathBuf> {
    if let Some(state_home) = env::var_os("XDG_STATE_HOME") {
        let state_home = PathBuf::from(state_home);
        if state_home.is_absolute() {
            return Some(state_home);
        }
        debug!(
            path = %state_home.display(),
            "history: relative XDG_STATE_HOME ignored"
        );
    }
    let home = env::var_os("HOME")?;
    let home = PathBuf::from(home);
    if home.as_os_str().is_empty() {
        None
    } else {
        Some(home.join(".local").join("state"))
    }
}
