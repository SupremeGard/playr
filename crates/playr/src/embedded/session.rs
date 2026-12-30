#[cfg(feature = "embedded-torrent")]
use std::path::PathBuf;
#[cfg(feature = "embedded-torrent")]
use std::time::Instant;

#[cfg(all(test, feature = "embedded-torrent", unix))]
use std::net::SocketAddr;
#[cfg(feature = "embedded-torrent")]
use tracing::debug;

#[cfg(all(test, feature = "embedded-torrent", unix))]
use super::vpn::VpnPolicy;

#[cfg(not(feature = "embedded-torrent"))]
use crate::error::Error;
use crate::error::Result;
#[cfg(feature = "embedded-torrent")]
use crate::history::SubtitlePref;
#[cfg(feature = "embedded-torrent")]
use crate::player::Player;
#[cfg(feature = "embedded-torrent")]
use crate::player::{Audio, Plan, PlayOptions};

#[cfg(feature = "embedded-torrent")]
mod start;

#[cfg(feature = "embedded-torrent")]
use super::range::RangeServer;
#[cfg(feature = "embedded-torrent")]
use super::vpn::{SERVED_VPN_RECHECK_INTERVAL, VpnProtection, VpnWatch};
#[cfg(all(feature = "embedded-torrent", test))]
pub(crate) use start::download::test_hook as download_test_hook;
#[cfg(all(feature = "embedded-torrent", any(feature = "frontend-api", test)))]
pub(crate) use start::download::{
    DownloadSetup, DownloadSetupOptions, create_download_runtime, create_download_session,
    prepare_download_with_progress,
};
#[cfg(feature = "embedded-torrent")]
use start::start_embedded;

#[cfg(any(feature = "embedded-torrent", test))]
mod dir;
#[cfg(any(feature = "embedded-torrent", test))]
pub(crate) use dir::session_dir;
#[cfg(test)]
use dir::session_leaf_name;

mod options;

pub(crate) use options::EmbeddedOutcome;
#[cfg(feature = "embedded-torrent")]
pub(crate) use options::MagnetPlayOptions;
#[cfg(all(feature = "embedded-torrent", any(feature = "frontend-api", test)))]
pub(crate) use options::{GUI_STREAM_DOWNLOAD_LIMIT_BPS, GUI_STREAM_UPLOAD_LIMIT_BPS};
#[cfg(feature = "frontend-api")]
pub use options::{LiveTorrentStats, ServeSubtitleOptions};
pub use options::{MagnetServeOptions, ServedMagnet};

#[cfg(feature = "embedded-torrent")]
pub(crate) const SUBTITLE_TIMEOUT_SECS: u64 = 30;

#[cfg(feature = "embedded-torrent")]
pub(crate) const METADATA_TIMEOUT_SECS: u64 = 300;

#[cfg(feature = "embedded-torrent")]
const MAX_SUBTITLE_BYTES: u64 = 16 * 1024 * 1024;

#[cfg(feature = "embedded-torrent")]
#[cfg_attr(
    not(unix),
    expect(
        clippy::missing_const_for_fn,
        reason = "the Unix body calls std::fs::set_permissions and so cannot be const; only the non-Unix no-op body is const-eligible"
    )
)]
fn restrict_dir_perms(dir: &std::path::Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
}

#[cfg(feature = "embedded-torrent")]
pub(crate) fn stop_torrent_session(handle: &tokio::runtime::Handle, session: &librqbit::Session) {
    session.cancellation_token().cancel();
    std::thread::scope(|scope| {
        let _ = scope.spawn(|| {
            handle.block_on(session.stop());
        });
    });
}

#[cfg(feature = "embedded-torrent")]
fn remove_session_dir(dir: &std::path::Path, keep: bool) {
    if keep {
        return;
    }
    if let Err(error) = std::fs::remove_dir_all(dir)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        debug!(path = %dir.display(), %error, "could not remove torrent session directory");
    }
}

#[cfg(feature = "embedded-torrent")]
pub(crate) fn play_magnet(
    player: &Player,
    magnet: &str,
    infohash: &str,
    opts: &MagnetPlayOptions<'_>,
) -> Result<EmbeddedOutcome> {
    let started = start_embedded(magnet, infohash, opts, true, Some(player))?;
    let subtitle_pref = started.subtitle_pref.clone();
    let ipc_socket = Player::default_ipc_socket_path();
    let mut last_vpn_recheck = Instant::now();
    let result = player.play_from_guarded(
        PlayOptions {
            target: &started.url,
            extra: opts.player_args,
            audio: opts.audio,
            plan: Plan::Execute,
            subtitle: started.subtitle_path.as_deref(),
            start_secs: opts.start_secs,
            ipc_socket: Some(&ipc_socket),
        },
        || {
            if last_vpn_recheck.elapsed() < SERVED_VPN_RECHECK_INTERVAL {
                return Ok(());
            }
            last_vpn_recheck = Instant::now();
            started.recheck_vpn()
        },
    );
    started.close();
    result.map(|position_secs| EmbeddedOutcome {
        position_secs,
        subtitle_pref,
    })
}

#[cfg(feature = "embedded-torrent")]
fn magnet_play_options<'a>(opts: &MagnetServeOptions<'a>) -> MagnetPlayOptions<'a> {
    MagnetPlayOptions {
        player_args: &[],
        audio: Audio::WithVideo,
        season: opts.season,
        episode: opts.episode,
        file_hint: opts.file_hint,
        sub_lang: None,
        sub_pick: None,
        keep: opts.keep,
        start_secs: None,
        initial_peers: None,
        discovery: opts.discovery.clone(),
        download_limit_bps: None,
        upload_limit_bps: None,
        vpn_iface: opts.vpn_iface,
        vpn_policy: opts.vpn_policy,
    }
}

#[cfg_attr(
    not(feature = "embedded-torrent"),
    expect(
        clippy::missing_const_for_fn,
        reason = "const-eligible only in the no-engine build, where it just returns the disabled error"
    )
)]
pub(crate) fn serve_magnet(
    magnet: &str,
    infohash: &str,
    opts: &MagnetServeOptions<'_>,
) -> Result<ServedMagnet> {
    #[cfg(feature = "embedded-torrent")]
    {
        let play_opts = magnet_play_options(opts);
        start_embedded(magnet, infohash, &play_opts, false, None)
    }
    #[cfg(not(feature = "embedded-torrent"))]
    {
        let _ = (magnet, infohash, opts);
        Err(Error::EmbeddedTorrentDisabled)
    }
}

/// Serve a magnet with optional subtitle selection.
///
/// # Errors
///
/// Returns [`crate::error::Error::TorrentVpnDown`] or
/// [`crate::error::Error::TorrentVpnNotRouted`] when the VPN gate fails, or
/// another [`crate::error::Error`] when parsing or torrent startup fails.
#[cfg_attr(
    not(feature = "embedded-torrent"),
    expect(
        clippy::missing_const_for_fn,
        reason = "const-eligible only in the no-engine build, where it just returns the disabled error"
    )
)]
#[cfg(feature = "frontend-api")]
pub fn serve_magnet_subtitled(
    magnet: &str,
    infohash: &str,
    opts: &MagnetServeOptions<'_>,
    subs: &ServeSubtitleOptions<'_>,
) -> Result<ServedMagnet> {
    #[cfg(feature = "embedded-torrent")]
    {
        let play_opts = MagnetPlayOptions {
            sub_lang: subs.sub_lang,
            sub_pick: subs.sub_pick,
            download_limit_bps: Some(GUI_STREAM_DOWNLOAD_LIMIT_BPS),
            upload_limit_bps: Some(GUI_STREAM_UPLOAD_LIMIT_BPS),
            ..magnet_play_options(opts)
        };
        start_embedded(magnet, infohash, &play_opts, subs.include_subtitles, None)
    }
    #[cfg(not(feature = "embedded-torrent"))]
    {
        let _ = (magnet, infohash, opts, subs);
        Err(Error::EmbeddedTorrentDisabled)
    }
}

/// Running embedded-torrent session behind a loopback stream server.
#[cfg(feature = "embedded-torrent")]
pub struct EmbeddedSession {
    url: String,
    subtitle_path: Option<PathBuf>,
    #[cfg(feature = "frontend-api")]
    subtitle_lang: Option<String>,
    #[cfg(feature = "frontend-api")]
    subtitle_error: Option<String>,
    subtitle_pref: Option<SubtitlePref>,
    dir: PathBuf,
    keep: bool,
    cleaned_up: bool,
    handle: tokio::runtime::Handle,
    session: std::sync::Arc<librqbit::Session>,
    #[cfg(feature = "frontend-api")]
    torrent: std::sync::Arc<librqbit::ManagedTorrent>,
    server: Option<RangeServer>,
    vpn: VpnWatch,
    #[cfg_attr(
        not(any(feature = "frontend-api", test)),
        expect(
            dead_code,
            reason = "resolved VPN state is read by frontends through vpn_protection()"
        )
    )]
    vpn_protection: VpnProtection,
    runtime: Option<tokio::runtime::Runtime>,
}

#[cfg(feature = "embedded-torrent")]
impl EmbeddedSession {
    /// Loopback URL serving the selected video.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Local path of the selected subtitle, when available.
    #[must_use]
    #[cfg(any(feature = "frontend-api", test))]
    pub fn subtitle_path(&self) -> Option<&std::path::Path> {
        self.subtitle_path.as_deref()
    }

    /// Language tag of the selected subtitle, when known.
    #[must_use]
    #[cfg(feature = "frontend-api")]
    pub fn subtitle_lang(&self) -> Option<&str> {
        self.subtitle_lang.as_deref()
    }

    /// Error raised while loading the selected subtitle, if any.
    #[must_use]
    #[cfg(feature = "frontend-api")]
    pub fn subtitle_error(&self) -> Option<&str> {
        self.subtitle_error.as_deref()
    }

    /// Snapshot of live torrent transfer statistics.
    #[must_use]
    #[cfg(feature = "frontend-api")]
    #[expect(
        clippy::unnecessary_wraps,
        reason = "Option mirrors the no-engine stub's signature so call sites compile in both builds; engine sessions always return Some"
    )]
    pub fn live_stats(&self) -> Option<LiveTorrentStats> {
        let stats = self.torrent.stats();
        let live = stats.live.as_ref();
        Some(LiveTorrentStats {
            state: stats.state.to_string(),
            progress_bytes: stats.progress_bytes,
            total_bytes: stats.total_bytes,
            uploaded_bytes: stats.uploaded_bytes,
            finished: stats.finished,
            live_peers: live
                .map(|live| usize::try_from(live.snapshot.peer_stats.live).unwrap_or(usize::MAX)),
            down_mbps: live.map(|live| live.download_speed.mbps),
            up_mbps: live.map(|live| live.upload_speed.mbps),
        })
    }

    /// Recheck the VPN gate while the session is being served.
    ///
    /// Sessions resolved as [`VpnProtection::Unprotected`] return `Ok` without
    /// probing. Protected sessions fail closed when the VPN disappears.
    ///
    /// # Errors
    ///
    /// Returns [`crate::error::Error::TorrentVpnDown`] when the VPN interface
    /// disappeared, or [`crate::error::Error::TorrentVpnNotRouted`] when
    /// active routes stopped exiting through a matching up VPN interface.
    pub fn recheck_vpn(&self) -> Result<()> {
        self.vpn.recheck()
    }

    /// Resolved VPN protection for this session.
    #[must_use]
    #[cfg_attr(
        not(any(feature = "frontend-api", test)),
        expect(
            dead_code,
            reason = "getter exposes resolved VPN state to frontends and tests"
        )
    )]
    pub fn vpn_protection(&self) -> VpnProtection {
        self.vpn_protection.clone()
    }

    fn stop_server(&mut self) {
        if let Some(mut server) = self.server.take() {
            server.stop();
        }
    }

    fn finish_cleanup(&mut self) {
        self.stop_server();
        if !self.cleaned_up {
            self.cleaned_up = true;
            self.session.cancellation_token().cancel();
            remove_session_dir(&self.dir, self.keep);
        }
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }

    /// Stop the server and torrent session, then remove session files unless started with `keep`.
    pub fn close(mut self) {
        self.stop_server();
        if !self.cleaned_up {
            stop_torrent_session(&self.handle, &self.session);
            self.cleaned_up = true;
            remove_session_dir(&self.dir, self.keep);
        }
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

#[cfg(feature = "embedded-torrent")]
impl Drop for EmbeddedSession {
    fn drop(&mut self) {
        self.finish_cleanup();
    }
}

#[cfg(test)]
mod tests;

#[cfg(all(test, feature = "embedded-torrent", unix))]
mod subtitle_torrent_fixture;
