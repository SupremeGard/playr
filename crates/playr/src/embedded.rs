mod magnet;
#[cfg(any(feature = "embedded-torrent", test))]
mod pick;
#[cfg(any(feature = "embedded-torrent", test))]
mod range;
mod session;
pub(crate) mod subtitle;
#[cfg(any(feature = "embedded-torrent", test))]
mod subtitle_pick;
mod vpn;

#[cfg(any(feature = "embedded-torrent", test))]
mod discovery;

pub use crate::torrent::discovery::{DiscoveryMode, TorrentDiscoveryConfig};
#[cfg(feature = "embedded-torrent")]
pub(crate) use discovery::{effective_trackers, probe_magnet};
#[cfg(feature = "embedded-torrent")]
pub(crate) use discovery::{
    filter_initial_peers, persist_bound_listen_port, prepare_session_options,
};
pub use magnet::{ParsedMagnet, parse_magnet};
#[cfg(any(feature = "embedded-torrent", test))]
pub(crate) use pick::TorrentFile;
pub use session::MagnetServeOptions;
#[cfg(not(feature = "frontend-api"))]
pub(crate) use session::ServedMagnet;
#[cfg(all(feature = "embedded-torrent", test))]
pub(crate) use session::download_test_hook;
#[cfg(all(feature = "embedded-torrent", any(feature = "frontend-api", test)))]
pub(crate) use session::{
    DownloadSetup, DownloadSetupOptions, create_download_runtime, create_download_session,
    prepare_download_with_progress, stop_torrent_session,
};
pub(crate) use session::{EmbeddedOutcome, serve_magnet};
#[cfg(feature = "frontend-api")]
pub use session::{LiveTorrentStats, ServeSubtitleOptions, ServedMagnet, serve_magnet_subtitled};
#[cfg(feature = "embedded-torrent")]
pub(crate) use session::{MagnetPlayOptions, play_magnet};
#[cfg(all(test, feature = "embedded-torrent"))]
pub(crate) use vpn::TestVpnGate;
#[cfg(all(feature = "embedded-torrent", any(feature = "frontend-api", test)))]
pub(crate) use vpn::VpnWatch;
#[cfg(not(feature = "embedded-torrent"))]
pub use vpn::ensure_vpn;
#[cfg(all(feature = "embedded-torrent", any(feature = "frontend-api", test)))]
pub(crate) use vpn::ensure_vpn;
pub use vpn::{
    SERVED_VPN_RECHECK_INTERVAL, VpnGateStatus, VpnPolicy, list_interfaces, vpn_gate_status,
    vpn_present, wait_served_vpn,
};
