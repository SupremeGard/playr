//! Embedded torrent session lifecycle and playback/serve entry points.
//!
//! Owns session directories, options/outcomes, and the live session handle
//! shared by the player and serve paths. The pre-player setup flow lives in
//! the private `start` child module.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(feature = "embedded-torrent")]
use tracing::debug;

use super::vpn::VpnPolicy;
#[cfg(not(feature = "embedded-torrent"))]
use crate::error::Error;
use crate::error::Result;
use crate::history::SubtitlePref;
use crate::player::{Audio, Plan, PlayOptions, Player};

#[cfg(feature = "embedded-torrent")]
mod start;

#[cfg(feature = "embedded-torrent")]
use super::range::RangeServer;
#[cfg(feature = "embedded-torrent")]
use start::start_embedded;

/// Seconds to wait for a subtitle file before playing without it.
pub(crate) const SUBTITLE_TIMEOUT_SECS: u64 = 30;

/// Seconds to wait for torrent metadata (peers serving the info dict).
/// Matches the old external backend's rationale: a copy nobody seeds
/// any more must fail in bounded time so `find` can move to the next.
pub(crate) const METADATA_TIMEOUT_SECS: u64 = 120;

/// Largest subtitle downloaded for `--sub-file`, in bytes (16 MiB).
/// Real subtitle files are a few hundred KiB at most; anything bigger
/// is not a subtitle worth blocking playback on.
const MAX_SUBTITLE_BYTES: u64 = 16 * 1024 * 1024;

/// Process-wide sequence for torrent session dirs: every call claims
/// the next value (mirrors `artwork_service::TEMP_COUNTER`), so two
/// sessions for the same infohash never share a leaf.
static SESSION_DIR_COUNTER: AtomicUsize = AtomicUsize::new(0);

/// Pure leaf-name construction behind [`session_dir`]:
/// `<infohash>-<pid>-<nanos>-<seq>` (single leaf component).
fn session_leaf_name(infohash: &str, pid: u32, nanos: u128, seq: usize) -> String {
    format!("{infohash}-{pid}-{nanos}-{seq}")
}

/// Session directory for one torrent:
/// `<temp>/playr-torrent/<infohash>-<pid>-<nanos>-<seq>`.
///
/// The `<infohash>-<pid>-` shape keeps the validated infohash hex as
/// the leading component for debuggability (the magnet parser only
/// admits hex/base32 infohashes, so traversal risk is low), while the
/// pid+nanos+counter suffix makes the leaf unpredictable (issue #17,
/// audit §15): the former bare-infohash leaf was predictable on a
/// shared multi-user `/tmp`, where another local user could pre-plant
/// a symlink the session writes (`overwrite: true`) would follow. The
/// suffix pattern mirrors `remux_service::remux_output_path`. Cleanup
/// is unchanged: the returned path is held by the session/`start_embedded`
/// caller and removed on close unless `--keep`.
#[must_use]
pub(crate) fn session_dir(infohash: &str) -> PathBuf {
    let seq = SESSION_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    std::env::temp_dir()
        .join("playr-torrent")
        .join(session_leaf_name(infohash, std::process::id(), nanos, seq))
}

/// Best-effort `0700` on a just-created session leaf dir (Unix).
/// `create_dir_all` cannot set the mode atomically, so this runs right
/// after creation; with the unpredictable leaf name the pre-plant race
/// window is negligible. Assumes a sticky-bit `/tmp` as usual (other
/// users cannot delete/rename our entries; the mode stops them reading
/// inside). Non-Unix: no-op.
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

/// What a magnet play produced that the caller may persist: the
/// playback position reported by the player (for `--continue`
/// resume) and the remembered explicit subtitle preference derived
/// for this play (see [`super::subtitle_pick::derive_subtitle_pref`]), when the user's
/// choice is generalizable to later plays of the same title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EmbeddedOutcome {
    /// Playback position in seconds, when the player reported one.
    pub position_secs: Option<u64>,
    /// Explicit subtitle preference to remember, when this play made
    /// an explicit, generalizable choice; `None` records no new
    /// memory (the caller may still carry a remembered pref forward).
    pub subtitle_pref: Option<SubtitlePref>,
}

/// Play a magnet with the embedded engine and block until the player
/// exits. The caller has already validated the magnet; dry-run never
/// reaches here. The VPN gate is self-enforced in `start_embedded`
/// from `opts` (`vpn_iface`/`vpn_policy`), before any torrent is
/// added (issue #16) — a caller-side pre-check is welcome but not
/// load-bearing.
///
/// # Errors
///
/// Returns [`Error::EmbeddedTorrentDisabled`] without the
/// `embedded-torrent` feature, [`Error::TorrentVpnDown`] when no VPN
/// interface is up and the policy is `Required`,
/// [`Error::TorrentMetadataTimeout`] when
/// no peer serves the metadata in time, [`Error::TorrentNoPlayableFile`]
/// when the torrent carries no video file,
/// [`Error::TorrentFileNotFound`] when a `--torrent-file` hint matches
/// no video file, [`Error::SubtitlePickOutOfRange`] when a `--sub-pick`
/// number exceeds the subtitle candidates found, and
/// [`Error::TorrentFailed`] for session/stream failures; player
/// failures propagate unchanged.
#[allow(
    clippy::missing_const_for_fn,
    reason = "const-eligible only in the no-engine build, where it just returns the disabled error"
)]
pub(crate) fn play_magnet(
    player: &Player,
    magnet: &str,
    infohash: &str,
    opts: &MagnetPlayOptions<'_>,
) -> Result<EmbeddedOutcome> {
    #[cfg(feature = "embedded-torrent")]
    {
        play_embedded(player, magnet, infohash, opts)
    }
    #[cfg(not(feature = "embedded-torrent"))]
    {
        let _ = (player, magnet, infohash, opts);
        Err(Error::EmbeddedTorrentDisabled)
    }
}

/// Choices threaded from the CLI into [`serve_magnet`]. Subtitle
/// parameters are deliberately absent there: CLI serve mode never
/// downloads a subtitle (no player is launched to consume one), so
/// `--sub-lang` / `--sub-pick` have no effect there. The GUI's
/// integrated serve uses [`serve_magnet_subtitled`] instead, which
/// threads subtitle choices through [`ServeSubtitleOptions`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct MagnetServeOptions<'a> {
    /// Requested season, when picking a file from a pack.
    pub season: Option<u32>,
    /// Requested episode, when picking a file from a pack.
    pub episode: Option<u32>,
    /// `--torrent-file` hint, as in [`MagnetPlayOptions`].
    pub file_hint: Option<&'a str>,
    /// Keep the session directory after the serve wait ends.
    pub keep: bool,
    /// Exact VPN interface name (`--vpn-iface`) for the fail-closed
    /// VPN gate, as in [`MagnetPlayOptions`].
    pub vpn_iface: Option<&'a str>,
    /// VPN gate policy (`--allow-no-vpn`), as in
    /// [`MagnetPlayOptions`].
    pub vpn_policy: VpnPolicy,
}

/// A live embedded serve session: the localhost range server is
/// already accepting connections when this is returned, so the caller
/// may print [`ServedMagnet::url`] knowing the URL is live. Dropping
/// via [`ServedMagnet::close`] stops the server/session and purges the
/// session directory unless kept — the same cleanup the player path
/// runs when the player exits.
#[cfg(feature = "embedded-torrent")]
pub(crate) type ServedMagnet = EmbeddedSession;

/// Live torrent stats snapshot for diagnostics (issue #68), copied
/// out of librqbit's `TorrentStats` so no engine types leak to the
/// GUI layer. `live_peers`/`down_mbps`/`up_mbps` are `None` when
/// the torrent is not in the live state (initializing/paused/
/// error) — the counts are then honestly unknown, never zero-filled.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LiveTorrentStats {
    /// Engine state display (`live`, `paused`, `initializing`, …).
    pub state: String,
    /// Bytes downloaded-and-checked so far.
    pub progress_bytes: u64,
    /// Total torrent size in bytes (0 until metadata reports it).
    pub total_bytes: u64,
    /// Bytes uploaded to peers.
    pub uploaded_bytes: u64,
    /// All pieces present.
    pub finished: bool,
    /// Currently-live peers, when the engine reported them.
    pub live_peers: Option<usize>,
    /// Download speed estimate, when live (engine "mbps" field,
    /// displayed by librqbit as MiB/s — see its `Speed` Display).
    pub down_mbps: Option<f64>,
    /// Upload speed estimate, when live.
    pub up_mbps: Option<f64>,
}

/// Serve-mode stub without the engine (see [`serve_magnet`]).
#[cfg(not(feature = "embedded-torrent"))]
pub(crate) struct ServedMagnet {
    url: String,
}

#[cfg(not(feature = "embedded-torrent"))]
impl ServedMagnet {
    /// The (never constructed) serve URL.
    #[must_use]
    pub(crate) fn url(&self) -> &str {
        &self.url
    }

    /// No-op cleanup for the stub.
    pub(crate) fn close(self) {
        drop(self);
    }

    /// The stub never downloads a subtitle.
    #[must_use]
    pub(crate) const fn subtitle_path(&self) -> Option<&std::path::Path> {
        let _ = self;
        None
    }

    /// The stub never resolves a subtitle language.
    #[must_use]
    pub(crate) const fn subtitle_lang(&self) -> Option<&str> {
        let _ = self;
        None
    }

    /// The stub never records a subtitle load error.
    #[must_use]
    pub(crate) const fn subtitle_error(&self) -> Option<&str> {
        let _ = self;
        None
    }

    /// The stub has no engine, hence no live stats (issue #68).
    #[must_use]
    pub(crate) const fn live_stats(&self) -> Option<LiveTorrentStats> {
        let _ = self;
        None
    }
}

/// Start the embedded engine for a magnet and serve the chosen file
/// over localhost *without* launching a player and *without*
/// downloading subtitles. The caller has already validated the magnet;
/// dry-run never reaches here. The VPN gate is self-enforced in
/// `start_embedded` from `opts` (issue #16). Nothing is
/// printed by this function beyond the usual stderr streaming line:
/// the caller owns the stdout line protocol and the signal wait, and
/// must call [`ServedMagnet::close`] when the wait ends.
///
/// # Errors
///
/// Same failures as [`play_magnet`] minus player/subtitle-pick errors
/// (serve mode resolves no subtitle, so `--sub-pick` cannot be out of
/// range there).
#[allow(
    clippy::missing_const_for_fn,
    reason = "const-eligible only in the no-engine build, where it just returns the disabled error"
)]
pub(crate) fn serve_magnet(
    magnet: &str,
    infohash: &str,
    opts: &MagnetServeOptions<'_>,
) -> Result<ServedMagnet> {
    #[cfg(feature = "embedded-torrent")]
    {
        let play_opts = MagnetPlayOptions {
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
            disable_dht: false,
            vpn_iface: opts.vpn_iface,
            vpn_policy: opts.vpn_policy,
        };
        start_embedded(magnet, infohash, &play_opts, false, None)
    }
    #[cfg(not(feature = "embedded-torrent"))]
    {
        let _ = (magnet, infohash, opts);
        Err(Error::EmbeddedTorrentDisabled)
    }
}

/// Subtitle choices for [`serve_magnet_subtitled`] (GUI integrated
/// playback): when `include_subtitles` is set, the serve session
/// resolves and downloads a subtitle exactly like player mode —
/// subject to the same issue-#14 subtitle-name moderation gate —
/// and exposes it via [`EmbeddedSession::subtitle_path`]. CLI
/// `--serve` never sets this (see [`serve_magnet`]).
#[derive(Debug, Clone, Copy)]
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the VISTORA GUI serve path constructs this; CLI builds never call it"
    )
)]
pub(crate) struct ServeSubtitleOptions<'a> {
    /// Resolve and download a subtitle for the served file.
    pub include_subtitles: bool,
    /// Preferred subtitle language (`--sub-lang` equivalent), when given.
    pub sub_lang: Option<&'a str>,
    /// Explicit subtitle choice (`--sub-pick` equivalent): ranked
    /// 1-based position, or `0` for explicitly none; `None` (the GUI
    /// case) uses the safety-gated automatic winner.
    pub sub_pick: Option<usize>,
}

/// Serve-mode counterpart of [`serve_magnet`] for the GUI's
/// integrated player: identical session setup, but when
/// `subs.include_subtitles` holds the chosen subtitle is resolved
/// (explicit pick, then the safety-gated automatic winner — never
/// the TTY picker, which has no GUI surface), moderation-gated by
/// name like player mode, downloaded into the session directory,
/// and exposed on the returned session. Conversion to WebVTT is the
/// caller's job (the GUI service layer); a download failure leaves
/// `subtitle_path` `None` with `subtitle_error` set, and serving
/// continues without subtitles.
///
/// # Errors
///
/// Same failures as [`serve_magnet`], plus
/// [`Error::SubtitlePickOutOfRange`] for an explicit out-of-range pick.
#[allow(
    clippy::missing_const_for_fn,
    reason = "const-eligible only in the no-engine build, where it just returns the disabled error"
)]
#[cfg_attr(
    not(feature = "vistora"),
    allow(
        dead_code,
        reason = "only the VISTORA GUI serve path calls this; CLI --serve keeps the subtitle-free serve_magnet"
    )
)]
pub(crate) fn serve_magnet_subtitled(
    magnet: &str,
    infohash: &str,
    opts: &MagnetServeOptions<'_>,
    subs: &ServeSubtitleOptions<'_>,
) -> Result<ServedMagnet> {
    #[cfg(feature = "embedded-torrent")]
    {
        let play_opts = MagnetPlayOptions {
            player_args: &[],
            audio: Audio::WithVideo,
            season: opts.season,
            episode: opts.episode,
            file_hint: opts.file_hint,
            sub_lang: subs.sub_lang,
            sub_pick: subs.sub_pick,
            keep: opts.keep,
            start_secs: None,
            initial_peers: None,
            disable_dht: false,
            vpn_iface: opts.vpn_iface,
            vpn_policy: opts.vpn_policy,
        };
        start_embedded(magnet, infohash, &play_opts, subs.include_subtitles, None)
    }
    #[cfg(not(feature = "embedded-torrent"))]
    {
        let _ = (magnet, infohash, opts, subs);
        Err(Error::EmbeddedTorrentDisabled)
    }
}

/// Playback choices threaded from the CLI into [`play_magnet`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct MagnetPlayOptions<'a> {
    /// Extra arguments appended to the player command.
    pub player_args: &'a [String],
    /// Play only the audio track.
    pub audio: Audio,
    /// Requested season, when picking a file from a pack.
    pub season: Option<u32>,
    /// Requested episode, when picking a file from a pack.
    pub episode: Option<u32>,
    /// `--torrent-file` hint: play the largest video whose path
    /// contains this text (case-insensitive); beats episode/largest.
    pub file_hint: Option<&'a str>,
    /// Preferred subtitle language (`--sub-lang`), when given.
    pub sub_lang: Option<&'a str>,
    /// Explicit subtitle choice (`--sub-pick`): a 1-based position
    /// into the ranked subtitle candidates, or `0` for no subtitle,
    /// when given.
    pub sub_pick: Option<usize>,
    /// Keep the session directory after playback.
    pub keep: bool,
    /// Resume position in seconds, when continuing a previous viewing.
    pub start_secs: Option<u64>,
    /// Seed peers for the torrent, when given (tests/loopback only).
    ///
    /// Production passes `None`; tests use this to point the fetcher
    /// at a loopback seeder instead of peer discovery.
    pub initial_peers: Option<&'a [SocketAddr]>,
    /// Disable DHT peer discovery (tests/loopback only).
    ///
    /// Production passes `false`; tests set this to guarantee no
    /// external traffic.
    pub disable_dht: bool,
    /// Exact VPN interface name (`--vpn-iface`) for the fail-closed
    /// VPN gate enforced in `start_embedded` (issue #16); `None`
    /// accepts any usual tunnel/desktop-VPN interface.
    pub vpn_iface: Option<&'a str>,
    /// VPN gate policy (`--allow-no-vpn`).
    ///
    /// Production maps the CLI flag at the boundary (the GUI never
    /// bypasses); loopback tests set [`VpnPolicy::AllowAbsent`]
    /// explicitly, mirroring `disable_dht`.
    pub vpn_policy: VpnPolicy,
}

/// A started embedded session: torrent added, file chosen, range
/// server thread accepting on `url`. Shared by the player path (which
/// hands `url` to the player and then closes) and serve mode (which
/// prints `url`, waits for a signal, then closes). The runtime is
/// multi-threaded and its workers are independent of the caller's
/// thread, so a caller blocking on a signal pipe (or on the player
/// child) never starves the session; connection threads bridge back
/// via the cloned handle exactly as before.
#[cfg(feature = "embedded-torrent")]
pub(crate) struct EmbeddedSession {
    url: String,
    subtitle_path: Option<PathBuf>,
    /// Language tag of the chosen subtitle file, when it carries one
    /// (serve/GUI mode labels the embedded `<track>` with it).
    #[cfg_attr(
        not(feature = "vistora"),
        allow(
            dead_code,
            reason = "read only by the VISTORA GUI serve path (via the accessors below)"
        )
    )]
    subtitle_lang: Option<String>,
    /// Why a resolved subtitle did not land on disk (download
    /// failure/timeout), when one was chosen; `None` when no subtitle
    /// was chosen or it downloaded. Playback continues regardless.
    #[cfg_attr(
        not(feature = "vistora"),
        allow(
            dead_code,
            reason = "read only by the VISTORA GUI serve path (via the accessors below)"
        )
    )]
    subtitle_error: Option<String>,
    /// Remembered explicit subtitle preference for this play,
    /// derived at resolution time (player mode only; `None` in serve
    /// mode, on an automatic choice, or for a tagless explicit pick).
    subtitle_pref: Option<SubtitlePref>,
    dir: PathBuf,
    keep: bool,
    handle: tokio::runtime::Handle,
    session: std::sync::Arc<librqbit::Session>,
    /// The managed torrent, retained for live diagnostics stats
    /// (issue #68): `stats()` is a cheap in-memory snapshot.
    torrent: std::sync::Arc<librqbit::ManagedTorrent>,
    /// Range-server accept loop and tracked connection workers (issue
    /// #121); stopping it joins every worker before session teardown.
    server: Option<RangeServer>,
    /// Owned (never read) so the runtime lives exactly as long as the
    /// session; workers keep running while the caller blocks elsewhere.
    /// Declared last so it drops last, as the local in the original
    /// player flow did (session first, runtime after).
    _runtime: tokio::runtime::Runtime,
}

#[cfg(feature = "embedded-torrent")]
impl EmbeddedSession {
    /// The localhost URL the range server is live on.
    #[must_use]
    pub(crate) fn url(&self) -> &str {
        &self.url
    }

    /// Downloaded subtitle file in the session directory, when one
    /// was resolved and downloaded (serve/GUI mode consumes this;
    /// player mode hands it to the external player).
    #[must_use]
    #[cfg_attr(
        not(feature = "vistora"),
        allow(
            dead_code,
            reason = "player mode reads the field directly; only the VISTORA GUI serve path calls this accessor"
        )
    )]
    pub(crate) fn subtitle_path(&self) -> Option<&std::path::Path> {
        self.subtitle_path.as_deref()
    }

    /// Language tag of the chosen subtitle, when tagged.
    #[must_use]
    #[cfg_attr(
        not(feature = "vistora"),
        allow(
            dead_code,
            reason = "only the VISTORA GUI serve path calls this accessor"
        )
    )]
    pub(crate) fn subtitle_lang(&self) -> Option<&str> {
        self.subtitle_lang.as_deref()
    }

    /// Why a chosen subtitle is unavailable, when it is.
    #[must_use]
    #[cfg_attr(
        not(feature = "vistora"),
        allow(
            dead_code,
            reason = "only the VISTORA GUI serve path calls this accessor"
        )
    )]
    pub(crate) fn subtitle_error(&self) -> Option<&str> {
        self.subtitle_error.as_deref()
    }

    /// Live torrent stats snapshot (issue #68): a cheap lock-and-copy
    /// of librqbit's `TorrentStats`, mapped onto [`LiveTorrentStats`].
    #[must_use]
    #[cfg_attr(
        not(feature = "vistora"),
        allow(
            dead_code,
            reason = "only the VISTORA GUI diagnostics path calls this accessor"
        )
    )]
    #[expect(
        clippy::unnecessary_wraps,
        reason = "Option mirrors the no-engine stub's signature so call sites compile in both builds; a None cell means not-yet-reported"
    )]
    pub(crate) fn live_stats(&self) -> Option<LiveTorrentStats> {
        let stats = self.torrent.stats();
        let live = stats.live.as_ref();
        Some(LiveTorrentStats {
            state: stats.state.to_string(),
            progress_bytes: stats.progress_bytes,
            total_bytes: stats.total_bytes,
            uploaded_bytes: stats.uploaded_bytes,
            finished: stats.finished,
            live_peers: live.map(|live| live.snapshot.peer_stats.live),
            down_mbps: live.map(|live| live.download_speed.mbps),
            up_mbps: live.map(|live| live.upload_speed.mbps),
        })
    }

    fn stop_server(&mut self) {
        if let Some(mut server) = self.server.take() {
            server.stop();
        }
    }

    /// Stop the range server and its workers, stop the session, then
    /// purge the session directory unless kept — identical to the
    /// cleanup the player path ran on player exit.
    pub(crate) fn close(mut self) {
        self.stop_server();
        let handle = self.handle.clone();
        let session = &self.session;
        handle.block_on(async move {
            session.stop().await;
        });
        if !self.keep
            && let Err(error) = std::fs::remove_dir_all(&self.dir)
        {
            debug!(path = %self.dir.display(), %error, "could not remove torrent session directory");
        }
    }
}

#[cfg(feature = "embedded-torrent")]
impl Drop for EmbeddedSession {
    fn drop(&mut self) {
        self.stop_server();
    }
}

/// Player path: start the session (resolving subtitles), hand the URL
/// to the player, then close. Behaviour is unchanged by the extraction
/// into [`start_embedded`]: same ensure-installed ordering, same
/// subtitle resolution/download, same server, same cleanup.
#[cfg(feature = "embedded-torrent")]
fn play_embedded(
    player: &Player,
    magnet: &str,
    infohash: &str,
    opts: &MagnetPlayOptions<'_>,
) -> Result<EmbeddedOutcome> {
    let started = start_embedded(magnet, infohash, opts, true, Some(player))?;
    // Capture the pref before `close()` consumes the session.
    let subtitle_pref = started.subtitle_pref.clone();
    let ipc_socket = Player::default_ipc_socket_path();
    let result = player.play_from(PlayOptions {
        target: &started.url,
        extra: opts.player_args,
        audio: opts.audio,
        plan: Plan::Execute,
        subtitle: started.subtitle_path.as_deref(),
        start_secs: opts.start_secs,
        ipc_socket: Some(&ipc_socket),
    });
    started.close();
    result.map(|position_secs| EmbeddedOutcome {
        position_secs,
        subtitle_pref,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_dir_is_unique_per_call_and_keeps_infohash_prefix() {
        let infohash = "a779fa758f2229586eebc2e5960eb32fe5659596";
        let first = session_dir(infohash);
        let second = session_dir(infohash);
        assert_ne!(first, second);
        for dir in [&first, &second] {
            assert_eq!(
                dir.parent().and_then(|p| p.file_name()),
                Some(std::ffi::OsStr::new("playr-torrent"))
            );
            let leaf = dir
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            assert!(
                leaf.starts_with(&format!("{infohash}-{}-", std::process::id())),
                "{leaf}"
            );
        }
        assert_eq!(
            session_leaf_name(infohash, 7, 42, 3),
            format!("{infohash}-7-42-3")
        );
    }
}

#[cfg(all(test, feature = "embedded-torrent", unix))]
mod subtitle_torrent_fixture;
