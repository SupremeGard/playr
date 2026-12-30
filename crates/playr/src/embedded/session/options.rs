#[cfg(feature = "embedded-torrent")]
use std::net::SocketAddr;

#[cfg(all(feature = "embedded-torrent", any(feature = "frontend-api", test)))]
pub(crate) const GUI_STREAM_DOWNLOAD_LIMIT_BPS: u32 = 16 * 1024 * 1024;
#[cfg(all(feature = "embedded-torrent", any(feature = "frontend-api", test)))]
pub(crate) const GUI_STREAM_UPLOAD_LIMIT_BPS: u32 = 1024 * 1024;

use super::super::vpn::VpnPolicy;
#[cfg(not(feature = "embedded-torrent"))]
use super::super::vpn::VpnProtection;
use crate::embedded::TorrentDiscoveryConfig;
use crate::history::SubtitlePref;
#[cfg(feature = "embedded-torrent")]
use crate::player::Audio;

#[cfg(feature = "embedded-torrent")]
use super::EmbeddedSession;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EmbeddedOutcome {
    pub position_secs: Option<u64>,
    pub subtitle_pref: Option<SubtitlePref>,
}

/// Options for serving a magnet through the embedded torrent engine.
#[derive(Debug, Clone)]
pub struct MagnetServeOptions<'a> {
    /// Season number to prefer.
    pub season: Option<u32>,
    /// Episode number to prefer.
    pub episode: Option<u32>,
    /// File-name hint used to pick a video in the torrent.
    pub file_hint: Option<&'a str>,
    /// Keep the session directory after playback.
    pub keep: bool,
    /// Required VPN interface name.
    pub vpn_iface: Option<&'a str>,
    /// VPN enforcement policy; unattended callers must use [`VpnPolicy::Required`].
    pub vpn_policy: VpnPolicy,
    /// Discovery and persistent network-state configuration.
    pub discovery: TorrentDiscoveryConfig,
}

/// Running served magnet handle.
#[cfg(feature = "embedded-torrent")]
pub type ServedMagnet = EmbeddedSession;

/// Snapshot of live torrent transfer statistics.
#[cfg(feature = "frontend-api")]
#[derive(Debug, Clone, PartialEq)]
pub struct LiveTorrentStats {
    /// Torrent session state label.
    pub state: String,
    /// Bytes downloaded so far.
    pub progress_bytes: u64,
    /// Total bytes in the torrent.
    pub total_bytes: u64,
    /// Bytes uploaded so far.
    pub uploaded_bytes: u64,
    /// Whether the torrent completed downloading.
    pub finished: bool,
    /// Current live peer count.
    pub live_peers: Option<usize>,
    /// Download speed in MiB/s as reported by librqbit.
    pub down_mbps: Option<f64>,
    /// Upload speed in MiB/s as reported by librqbit.
    pub up_mbps: Option<f64>,
}

/// Running served magnet handle for builds without the embedded engine.
#[cfg(not(feature = "embedded-torrent"))]
pub struct ServedMagnet {
    url: String,
}

#[cfg(not(feature = "embedded-torrent"))]
impl ServedMagnet {
    /// Loopback URL serving the selected video.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Close the session.
    pub fn close(self) {
        drop(self);
    }

    /// Recheck the VPN gate while serving.
    ///
    /// # Errors
    ///
    /// This stub never fails.
    #[cfg_attr(
        not(feature = "frontend-api"),
        expect(
            clippy::unnecessary_wraps,
            reason = "mirrors the engine-backed ServedMagnet signature so callers compile in both builds"
        )
    )]
    pub const fn recheck_vpn(&self) -> crate::error::Result<()> {
        let _ = self;
        Ok(())
    }

    /// Resolved VPN protection for this session; no session runs in this build.
    #[must_use]
    #[cfg_attr(
        not(any(feature = "frontend-api", test)),
        expect(
            dead_code,
            reason = "getter mirrors the engine-backed ServedMagnet API in builds without frontend consumers"
        )
    )]
    pub const fn vpn_protection(&self) -> VpnProtection {
        let _ = self;
        VpnProtection::Unprotected
    }

    /// Local subtitle path, if any.
    #[must_use]
    #[cfg(any(feature = "frontend-api", test))]
    pub const fn subtitle_path(&self) -> Option<&std::path::Path> {
        let _ = self;
        None
    }

    /// Subtitle language tag, if any.
    #[must_use]
    #[cfg(feature = "frontend-api")]
    pub const fn subtitle_lang(&self) -> Option<&str> {
        let _ = self;
        None
    }

    /// Subtitle loading error, if any.
    #[must_use]
    #[cfg(feature = "frontend-api")]
    pub const fn subtitle_error(&self) -> Option<&str> {
        let _ = self;
        None
    }

    /// Snapshot of live torrent transfer statistics.
    #[must_use]
    #[cfg(feature = "frontend-api")]
    pub const fn live_stats(&self) -> Option<LiveTorrentStats> {
        let _ = self;
        None
    }
}

/// Options for selecting subtitles in a served magnet.
#[cfg(feature = "frontend-api")]
#[derive(Debug, Clone, Copy)]
pub struct ServeSubtitleOptions<'a> {
    /// Whether to include subtitle tracks.
    pub include_subtitles: bool,
    /// Preferred subtitle language tag.
    pub sub_lang: Option<&'a str>,
    /// Preferred subtitle candidate index.
    pub sub_pick: Option<usize>,
}

#[cfg(feature = "embedded-torrent")]
#[derive(Debug, Clone)]
pub(crate) struct MagnetPlayOptions<'a> {
    pub player_args: &'a [String],
    pub audio: Audio,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub file_hint: Option<&'a str>,
    pub sub_lang: Option<&'a str>,
    pub sub_pick: Option<usize>,
    pub keep: bool,
    pub start_secs: Option<u64>,
    pub initial_peers: Option<&'a [SocketAddr]>,
    pub discovery: TorrentDiscoveryConfig,
    pub download_limit_bps: Option<u32>,
    pub upload_limit_bps: Option<u32>,
    pub vpn_iface: Option<&'a str>,
    pub vpn_policy: VpnPolicy,
}

#[cfg(all(test, not(feature = "embedded-torrent")))]
mod tests {
    use super::{ServedMagnet, VpnProtection};

    #[test]
    fn stub_subtitle_path_is_none() {
        let served = ServedMagnet { url: String::new() };
        assert_eq!(served.subtitle_path(), None);
    }

    #[test]
    fn stub_vpn_protection_is_unprotected() {
        let served = ServedMagnet { url: String::new() };
        assert_eq!(served.vpn_protection(), VpnProtection::Unprotected);
    }
}
