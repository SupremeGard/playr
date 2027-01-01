//! Neutral torrent discovery configuration shared by torrent and embedded layers.

use std::path::{Path, PathBuf};

/// Torrent discovery policy configured for a session.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum DiscoveryMode {
    /// Public discovery: fallback trackers, DHT, LSD, UPnP, and TCP+uTP.
    #[default]
    Public,
    /// Local-only discovery: loopback listen address, explicit loopback peers
    /// and loopback trackers only, with no DHT, LSD, or UPnP.
    Local,
}

impl DiscoveryMode {
    /// Stable lowercase label used in persisted settings.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Local => "local",
        }
    }

    /// Parse a persisted or environment mode label.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        if raw.trim().eq_ignore_ascii_case("public") {
            Some(Self::Public)
        } else if raw.trim().eq_ignore_ascii_case("local") {
            Some(Self::Local)
        } else {
            None
        }
    }

    /// Whether this mode is local-only.
    #[must_use]
    pub const fn is_local(self) -> bool {
        matches!(self, Self::Local)
    }
}

impl std::fmt::Display for DiscoveryMode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Discovery and state configuration for embedded torrent sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TorrentDiscoveryConfig {
    mode: DiscoveryMode,
    state_dir: Option<PathBuf>,
}

impl TorrentDiscoveryConfig {
    /// Local-only discovery with no state files.
    #[must_use]
    pub const fn local() -> Self {
        Self {
            mode: DiscoveryMode::Local,
            state_dir: None,
        }
    }

    /// Public discovery storing DHT and listen-port state under `state_dir`.
    #[must_use]
    pub fn public_in(state_dir: impl Into<PathBuf>) -> Self {
        Self {
            mode: DiscoveryMode::Public,
            state_dir: Some(state_dir.into()),
        }
    }

    /// Build a discovery configuration for `mode` under `state_dir`.
    #[must_use]
    pub const fn for_mode(mode: DiscoveryMode, state_dir: Option<PathBuf>) -> Self {
        Self { mode, state_dir }
    }

    /// Configured discovery mode.
    #[must_use]
    pub const fn mode(&self) -> DiscoveryMode {
        self.mode
    }

    /// Configured state directory, when supplied.
    #[must_use]
    pub fn state_dir(&self) -> Option<&Path> {
        self.state_dir.as_deref()
    }
}
