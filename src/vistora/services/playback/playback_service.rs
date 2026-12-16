//! Playback: the only path to a player is `crate::run` on a dedicated
//! thread, so yt-dlp resolution, the embedded torrent engine and its
//! fail-closed VPN gate, mpv position capture and history recording behave
//! exactly as they do from the terminal. Never call the player or the
//! embedded engine from GPUI code directly — with two exceptions:
//! [`serve_magnet`]/[`serve_title`] start the engine without a player
//! on its own thread, which keeps the session there and hands GPUI
//! only the served URL, an optional converted WebVTT subtitle path
//! (when the request asked for subtitles; CLI `--serve` still never
//! resolves one), and a [`ServeCloseHandle`].
//!
//! For GUI plays the UI settings are authoritative over the
//! `PLAYR_SUB_LANG`, `PLAYR_SUB_PICK` and `PLAYR_YTDLP` environment
//! variables: an absent UI choice means “unset”, not “fall back to the
//! environment”. CLI plays are unchanged and still honour those
//! variables. See [`play`] for how the leakage is prevented.

use std::thread;

use crate::cli::Cli;
use crate::embedded::VpnPolicy;

use super::super::playback_decision::{assess, CompatStatus};

/// A typed playback request leaving the UI.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PlayRequest {
    /// What `run()` should play: a path, URL, magnet or plain title.
    pub target: String,
    /// Display title for status/history messaging.
    pub title: String,
    /// Optional quality cap in vertical pixels.
    pub quality_cap: Option<u32>,
    /// Optional player command (`--player`; may embed args, e.g. `mpv --fs`).
    pub player: Option<String>,
    /// Optional subtitle language (`--sub-lang`, torrent plays).
    pub subtitle_lang: Option<String>,
    /// Optional yt-dlp binary (`--ytdlp-bin`, always set explicitly so
    /// `PLAYR_YTDLP` cannot override the UI choice; `None` sets the bare
    /// `"yt-dlp"`, keeping the managed-copy fallback in
    /// `tools::resolve_ytdlp_bin`).
    pub ytdlp_bin: Option<String>,
    /// Optional exact VPN interface name (`--vpn-iface`) for magnet
    /// plays; desktop VPN adapters usually need this since their names
    /// rarely match the `tun*`/`wg*` defaults.
    pub vpn_iface: Option<String>,
    /// Optional resume position in seconds, forwarded to known players
    /// as a trailing player arg (`--start-time=` for VLC, `--start=` for
    /// mpv; see [`start_args`]). `None` (the default) plays from the
    /// beginning, as do non-finite or `<= 1.0` values.
    pub start_position_secs: Option<f64>,
    /// GUI-supplied profile carrier (issue #85 S8): `Some("")` =
    /// GUI default profile, `Some(slug)` = named profile, `None` =
    /// core env resolution (headless/tests).
    pub profile: Option<String>,
}

impl PlayRequest {
    /// A request with no quality cap or player overrides.
    #[must_use]
    pub fn new(target: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            target: target.into(),
            title: title.into(),
            quality_cap: None,
            player: None,
            subtitle_lang: None,
            ytdlp_bin: None,
            vpn_iface: None,
            start_position_secs: None,
            profile: None,
        }
    }
}

/// Trailing player args resuming `player` at `secs`, or empty when no
/// resume arg should be sent. Pure.
///
/// VLC (`--start-time=<secs>`) and mpv (`--start=<secs>`) are recognised
/// by a case-insensitive substring sniff of the whole player command
/// (so `mpv --fs` and a Windows path such as `C:\VideoLAN\vlc.exe`
/// both match; VLC wins if both substrings appear). Unknown players
/// get nothing — safer than guessing an arg that could break an
/// arbitrary wrapper. Non-finite positions and positions `<= 1.0`
/// (effectively the beginning) also get nothing; fractional seconds
/// truncate, matching the whole-second args both players accept.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "secs is finite and > 1.0 here; whole-second resume args truncate fractions by design"
)]
pub(crate) fn start_args(player: &str, secs: f64) -> Vec<String> {
    if !secs.is_finite() || secs <= 1.0 {
        return Vec::new();
    }
    let secs = secs as u64;
    let lower = player.to_ascii_lowercase();
    if lower.contains("vlc") {
        vec![format!("--start-time={secs}")]
    } else if lower.contains("mpv") {
        vec![format!("--start={secs}")]
    } else {
        Vec::new()
    }
}

/// Typed playback lifecycle events the shell can surface (toast/status).
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(
    dead_code,
    reason = "Started/title payloads are retained for status surfacing; no in-crate reader since issue #104"
)]
pub(crate) enum PlaybackEvent {
    /// Playback was handed to the backend thread.
    Started {
        /// Title that was requested.
        title: String,
    },
    /// The backend thread finished (player exited or failed).
    Finished {
        /// Title that was requested.
        title: String,
        /// Human-readable outcome (`Ok` or the backend error).
        outcome: String,
    },
}

/// A typed serve request leaving the UI: start the embedded engine for
/// a magnet and serve the chosen file locally, without launching a
/// player (see [`serve_magnet`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ServeRequest {
    /// The magnet link to serve.
    pub target: String,
    /// Display title for status/history messaging.
    pub title: String,
    /// Optional exact VPN interface name (`--vpn-iface`) for the
    /// fail-closed VPN gate, as in [`PlayRequest::vpn_iface`].
    pub vpn_iface: Option<String>,
    /// VPN gate policy (`--allow-no-vpn`). The UI never bypasses;
    /// it exists for headless probes/tests.
    pub vpn_policy: VpnPolicy,
    /// Resolve and download a torrent subtitle for the integrated
    /// player (converted to WebVTT before reporting). The GUI sets
    /// this; CLI `--serve` never does.
    pub include_subtitles: bool,
    /// Preferred subtitle language (the `subtitle_lang` setting),
    /// threaded to the gated automatic choice; `None` means no
    /// language preference.
    pub subtitle_lang: Option<String>,
    /// Explicit ranked subtitle pick; the GUI never sets one (the
    /// integrated player has no picker), so it stays `None`.
    pub subtitle_pick: Option<usize>,
}

impl ServeRequest {
    /// A request with no VPN interface override and no subtitles.
    #[must_use]
    pub fn new(target: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            target: target.into(),
            title: title.into(),
            vpn_iface: None,
            vpn_policy: VpnPolicy::Required,
            include_subtitles: false,
            subtitle_lang: None,
            subtitle_pick: None,
        }
    }
}

/// Typed resolve-then-serve request leaving the UI: search a bare
/// title like `run::find`, then serve the first workable match
/// without launching a player (see [`serve_title`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ServeTitleRequest {
    /// The bare title (or episode query) to resolve.
    pub target: String,
    /// Display title for status/history messaging.
    pub title: String,
    /// Optional quality cap in vertical pixels.
    pub quality_cap: Option<u32>,
    /// Optional exact VPN interface name (`--vpn-iface`) for the
    /// fail-closed VPN gate, as in [`PlayRequest::vpn_iface`].
    pub vpn_iface: Option<String>,
    /// VPN gate policy (`--allow-no-vpn`). The UI never bypasses;
    /// it exists for headless probes/tests.
    pub vpn_policy: VpnPolicy,
    /// Request to disable the safe (adult) filter for this resolution
    /// (`--allow-adult`); it only takes effect under the admin env
    /// override (see `crate::moderation::effective_allow_adult`),
    /// never from a user setting alone.
    pub allow_adult: bool,
    /// Resolve a subtitle for the chosen torrent hit when one is
    /// served (see [`ServeRequest::include_subtitles`]); direct
    /// (non-torrent) hits carry no subtitle track.
    pub include_subtitles: bool,
    /// Preferred subtitle language, as [`ServeRequest::subtitle_lang`].
    pub subtitle_lang: Option<String>,
    /// Explicit ranked subtitle pick; the GUI never sets one.
    pub subtitle_pick: Option<usize>,
}

impl ServeTitleRequest {
    /// A request with no quality cap, VPN override, or subtitles.
    #[must_use]
    pub fn new(target: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            target: target.into(),
            title: title.into(),
            quality_cap: None,
            vpn_iface: None,
            vpn_policy: VpnPolicy::Required,
            allow_adult: false,
            include_subtitles: false,
            subtitle_lang: None,
            subtitle_pick: None,
        }
    }
}

/// Handle to the serve thread's embedded session. Dropping the handle
/// without calling [`ServeCloseHandle::close`] also shuts the session
/// down: the sender drop makes the serve thread's `recv()` return, and
/// it closes the session before exiting.
#[derive(Debug)]
pub(crate) struct ServeCloseHandle {
    /// Signals the serve thread to close the session; `None` once
    /// [`ServeCloseHandle::close`] has taken it.
    tx: Option<std::sync::mpsc::Sender<()>>,
}

impl ServeCloseHandle {
    /// A no-op handle for an in-memory/direct URL with no session to
    /// close.
    #[must_use]
    pub const fn none() -> Self {
        Self { tx: None }
    }

    /// Signal the serve thread to close the session. Consumes `self`;
    /// dropping the handle without calling this has the same effect.
    pub fn close(mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(());
        }
    }
}

/// Shared live-stats cell for a served torrent session (issue
/// #68): the serve thread refreshes it from the engine's real
/// `TorrentStats` while it holds the session; the shell reads a
/// snapshot for diagnostics. `None` inside the cell means the
/// engine reported no stats yet; `None` for the whole cell means
/// the play is not torrent-served (direct/archive hit).
#[allow(
    private_interfaces,
    reason = "vistora services are crate-internal (the vistora module itself is pub(crate)); the cell type stays crate-visible like ServedMagnet"
)]
pub(crate) type LiveStatsCell =
    std::sync::Arc<std::sync::Mutex<Option<crate::embedded::LiveTorrentStats>>>;

/// Outcome of a [`serve_magnet`] request, reported through its callback.
#[derive(Debug)]
#[allow(
    private_interfaces,
    reason = "see LiveStatsCell: vistora services are crate-internal despite the pub chain"
)]
#[allow(
    dead_code,
    reason = "title payloads are asserted by unit tests and retained for diagnostics; no production reader since issue #104"
)]
pub(crate) enum ServeOutcome {
    /// The engine is serving the file at `url`; keep `close` alive for
    /// as long as the URL should stay live, then close or drop it.
    Serving {
        /// Title that was requested.
        title: String,
        /// Localhost URL the chosen file is being served from.
        url: String,
        /// Converted WebVTT subtitle beside the downloaded subtitle
        /// inside the serve session directory, when the request asked
        /// for subtitles and conversion succeeded. Lives exactly as
        /// long as `close` keeps the session alive.
        subtitle_path: Option<std::path::PathBuf>,
        /// Language tag of the chosen subtitle, when tagged.
        subtitle_lang: Option<String>,
        /// Why subtitles are unavailable when the request asked for
        /// them but none landed (download/conversion failure);
        /// `None` when a track is present or none was requested or
        /// the torrent simply carried no confirmed subtitle.
        subtitle_error: Option<String>,
        /// Closes the session when called or dropped.
        close: ServeCloseHandle,
        /// Live torrent stats cell (issue #68): refreshed by the
        /// serve thread from the engine while the session lives;
        /// `None` for non-torrent (direct) hits.
        live_stats: Option<LiveStatsCell>,
    },
    /// Every workable hit served a file the embedded player cannot
    /// play (external-only/unknown container, e.g. `.mkv`); the
    /// session has already been closed. `url` is the first such
    /// served/direct URL, kept for diagnostics — it is not live.
    /// The shell shows its not-embeddable player state (with an
    /// explicit external-player button) instead of silently
    /// launching an external player. Only [`serve_title`] reports
    /// this; a directly requested magnet ([`serve_magnet`]) still
    /// reports [`ServeOutcome::Serving`] and the shell decides.
    ExternalOnly {
        /// Title that was requested.
        title: String,
        /// First non-embeddable URL that was served (now closed).
        url: String,
    },
    /// Starting the serve session failed (bad magnet, VPN gate, or the
    /// engine itself, e.g. a `--no-default-features` build).
    Failed {
        /// Title that was requested.
        title: String,
        /// Human-readable backend error.
        error: String,
    },
}

/// Build the [`Cli`] for a GUI play directly from `request`, field by
/// field (clap defaults for every field the request does not carry).
///
/// UI settings are authoritative by construction: with no parsing,
/// ambient `PLAYR_*` variables cannot leak into GUI plays — `sub_pick`
/// is always `None` (the UI has no sub-pick setting) and `vpn_iface` /
/// `sub_lang` come from the request only. The resume position rides as
/// trailing `player_args` via [`start_args`] (empty when no resume
/// applies), which `crate::run` forwards verbatim to the player.
#[must_use]
fn cli_for_request(request: &PlayRequest) -> Cli {
    Cli {
        command: None,
        target: Some(request.target.clone()),
        player: request.player.clone().unwrap_or_else(|| "vlc".to_string()),
        quality: request.quality_cap.and_then(crate::media::Height::new),
        season: None,
        episode: None,
        next: false,
        continue_playback: false,
        audio: false,
        download: false,
        to: None,
        print_url: false,
        serve: false,
        list_formats: false,
        pipe: false,
        no_ytdlp: false,
        no_search: false,
        no_library: false,
        no_torrent: false,
        allow_adult: false,
        library: Vec::new(),
        keep: false,
        dry_run: false,
        verbose: 0,
        ytdlp_args: Vec::new(),
        cookies: None,
        ytdlp_bin: request
            .ytdlp_bin
            .clone()
            .unwrap_or_else(|| "yt-dlp".to_string()),
        vpn_iface: request.vpn_iface.clone(),
        allow_no_vpn: false,
        torrent_file: None,
        sub_lang: request.subtitle_lang.clone(),
        sub_pick: None,
        player_args: request.start_position_secs.map_or_else(Vec::new, |secs| {
            start_args(request.player.as_deref().unwrap_or("vlc"), secs)
        }),
        profile: request.profile.clone(),
    }
}

/// Start playback on a dedicated thread. Returns immediately; completion is
/// reported through `on_done` (called on that thread — marshal back to GPUI
/// via the caller's channel/weak entity).
///
/// UI settings are authoritative by construction: [`cli_for_request`]
/// builds the [`Cli`] directly with every field explicit (`sub_pick`
/// always `None`, `vpn_iface`/`sub_lang` from the request only), so no
/// parsing happens and ambient `PLAYR_*` environment variables cannot
/// leak into GUI plays through parsing. CLI plays are unchanged and
/// still go through real parsing in `main`.
pub(crate) fn play(request: PlayRequest, on_done: impl FnOnce(PlaybackEvent) + Send + 'static) {
    thread::spawn(move || {
        let title = request.title.clone();
        let cli = cli_for_request(&request);
        let outcome = match crate::run(&cli) {
            Ok(()) => "Finished".to_string(),
            Err(error) => error.to_string(),
        };
        on_done(PlaybackEvent::Finished { title, outcome });
    });
}

/// Start serving a magnet's chosen file over localhost without launching
/// a player on a dedicated thread. Subtitles are resolved only when
/// the request sets `include_subtitles` (the GUI integrated path);
/// the plain serve stays subtitle-free like CLI `--serve`. A chosen
/// subtitle is converted to WebVTT here, on the serve thread, inside
/// the session directory; a conversion failure is reported in the
/// outcome's `subtitle_error` and serving continues without it.
/// Returns immediately; the outcome is reported through `on_done`
/// (called on that thread — marshal back to GPUI via the caller's
/// channel/weak entity).
///
/// The session and its runtime stay on the serve thread for their whole
/// lifetime: the caller receives only the served URL and a
/// [`ServeCloseHandle`], and the thread closes the session when that
/// handle is closed or dropped. The VPN gate is fail-closed unless
/// the request opts in with `VpnPolicy::AllowAbsent`, matching the external
/// magnet path (the UI never opts in).
pub(crate) fn serve_magnet(
    request: ServeRequest,
    on_done: impl FnOnce(ServeOutcome) + Send + 'static,
) {
    thread::spawn(move || {
        let title = request.title.clone();
        let mut vpn_checked = false;
        let subtitles = crate::embedded::ServeSubtitleOptions {
            include_subtitles: request.include_subtitles,
            sub_lang: request.subtitle_lang.as_deref(),
            sub_pick: request.subtitle_pick,
        };
        match start_served_magnet(
            &request.target,
            request.vpn_iface.as_deref(),
            request.vpn_policy,
            None,
            None,
            &subtitles,
            &mut vpn_checked,
        ) {
            // No next hit exists for a directly requested magnet, so
            // `Retry` (engine start failure) reports `Failed` at once.
            Err(ServeAttemptError::Fatal(error) | ServeAttemptError::Retry(error)) => {
                on_done(ServeOutcome::Failed { title, error });
            }
            Ok(served) => hold_served(title, served, on_done),
        }
    });
}

/// Why starting one magnet failed: `Fatal` (VPN gate) cannot work for
/// any other copy; `Retry` may work for the next hit.
enum ServeAttemptError {
    Fatal(String),
    Retry(String),
}

/// Parse a magnet, pass the fail-closed VPN gate (once per serve,
/// tracked by `vpn_checked`), and start serving it. The gate fields
/// are also plumbed into the embedded options, so the engine
/// self-enforces the same gate at its entry point (issue #16).
fn start_served_magnet(
    magnet: &str,
    vpn_iface: Option<&str>,
    vpn_policy: VpnPolicy,
    season: Option<u32>,
    episode: Option<u32>,
    subtitles: &crate::embedded::ServeSubtitleOptions<'_>,
    vpn_checked: &mut bool,
) -> Result<crate::embedded::ServedMagnet, ServeAttemptError> {
    let parsed = crate::embedded::parse_magnet(magnet)
        .map_err(|error| ServeAttemptError::Retry(error.to_string()))?;
    if !*vpn_checked {
        crate::embedded::ensure_vpn(vpn_iface, vpn_policy)
            .map_err(|error| ServeAttemptError::Fatal(error.to_string()))?;
        *vpn_checked = true;
    }
    crate::embedded::serve_magnet_subtitled(
        magnet,
        &parsed.infohash,
        &crate::embedded::MagnetServeOptions {
            season,
            episode,
            file_hint: None,
            keep: false,
            vpn_iface,
            vpn_policy,
        },
        subtitles,
    )
    .map_err(|error| match error {
        // The engine self-enforces the gate (issue #16); a VPN drop
        // between hits (where the once-per-session pre-check above is
        // skipped) must keep the fatal semantics, not retry per hit.
        crate::error::Error::TorrentVpnDown { .. } => ServeAttemptError::Fatal(error.to_string()),
        error => ServeAttemptError::Retry(error.to_string()),
    })
}

/// The subtitle outcome for a live session: convert the downloaded
/// subtitle to WebVTT beside it (inside the session directory, so
/// cleanup stays session-owned). Conversion failure never fails
/// serving: it yields no track plus a `subtitle_error` the shell can
/// surface while playback continues without subtitles. Pure apart
/// from the conversion itself, so the mapping is table-testable.
fn served_subtitle_outcome(
    served: &crate::embedded::ServedMagnet,
) -> (Option<std::path::PathBuf>, Option<String>, Option<String>) {
    let lang = served.subtitle_lang().map(ToOwned::to_owned);
    match served.subtitle_path() {
        Some(path) => match super::super::subtitle_service::convert_file_to_webvtt(path) {
            Ok(vtt) => (Some(vtt), lang, None),
            Err(error) => {
                tracing::warn!("subtitle conversion failed for {}: {error}", path.display());
                (
                    None,
                    lang,
                    Some(format!("{error}; playing without subtitles")),
                )
            }
        },
        None => (None, lang, served.subtitle_error().map(ToOwned::to_owned)),
    }
}

/// Report a live session, then keep it here until the handle closes.
fn hold_served<F: FnOnce(ServeOutcome) + Send>(
    title: String,
    served: crate::embedded::ServedMagnet,
    on_done: F,
) {
    let url = served.url().to_owned();
    let (subtitle_path, subtitle_lang, subtitle_error) = served_subtitle_outcome(&served);
    // Live stats cell (issue #68): seeded now, refreshed below from
    // this thread (the session's owner) while we wait for close.
    let live_stats: LiveStatsCell = std::sync::Arc::new(std::sync::Mutex::new(served.live_stats()));
    let (close_tx, close_rx) = std::sync::mpsc::channel();
    on_done(ServeOutcome::Serving {
        title,
        url,
        subtitle_path,
        subtitle_lang,
        subtitle_error,
        close: ServeCloseHandle { tx: Some(close_tx) },
        live_stats: Some(std::sync::Arc::clone(&live_stats)),
    });
    // A dropped handle disconnects the channel, so this returns either
    // way; then close the session here, on the thread that started it.
    // The timeout doubles as the stats-refresh tick (issue #68):
    // a cheap in-memory snapshot every 2 s on this otherwise-idle
    // thread — no extra task, no unbounded polling elsewhere.
    loop {
        match close_rx.recv_timeout(std::time::Duration::from_secs(2)) {
            Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                let mut cell = live_stats
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *cell = served.live_stats();
            }
        }
    }
    served.close();
}

/// Resolve a bare title over the catalog engines (mirroring that many
/// hits as `run::find`), then serve the first workable match without
/// launching a player on a dedicated thread: magnet hits go through
/// the embedded engine, direct hits are handed over as-is. The
/// session and its runtime stay on this thread for their whole
/// lifetime, as in [`serve_magnet`].
///
/// A hit whose served/direct URL is not embeddable (its unprobed
/// [`CompatStatus`] is not
/// `Unchecked`, e.g. an `.mkv`) does not stop the search: its session is
/// closed, it is remembered as a fallback candidate, and the next
/// hit is tried (torrent hits first, then archive hits). Only when
/// every hit is external-only/unknown is
/// [`ServeOutcome::ExternalOnly`] reported; embeddable hits behave
/// exactly as before. Magnet-served files are deliberately not
/// remuxed here — a later hit that serves an embeddable file (or an
/// honest not-embeddable result) is preferred over rewrap tricks on
/// a partially-streamed torrent file.
#[allow(
    clippy::too_many_lines,
    reason = "one linear resolve-then-serve pipeline over torrent hits with an archive fallback"
)]
pub(crate) fn serve_title(
    request: ServeTitleRequest,
    on_done: impl FnOnce(ServeOutcome) + Send + 'static,
) {
    thread::spawn(move || {
        let title = request.title.clone();
        let (query, season, episode) = crate::release::query_episode(&request.target);
        let quality = request.quality_cap.and_then(crate::media::Height::new);
        let context = crate::engine::SearchContext {
            quality,
            limit: 10,
            season,
            episode,
            // Only counts under the admin env override, never alone.
            allow_adult: crate::moderation::effective_allow_adult(request.allow_adult),
        };
        let mut vpn_checked = false;
        let mut last_error: Option<String> = None;
        let mut fallback_url: Option<String> = None;
        let subtitles = crate::embedded::ServeSubtitleOptions {
            include_subtitles: request.include_subtitles,
            sub_lang: request.subtitle_lang.as_deref(),
            sub_pick: request.subtitle_pick,
        };

        let mut hits = crate::engine::search_torrent_group(&context, &query);
        let had_torrent_hits = !hits.is_empty();
        if hits.is_empty() {
            hits = match crate::engine::search_archive(&context, &query) {
                Ok(hits) => hits,
                Err(error) => {
                    on_done(ServeOutcome::Failed {
                        title,
                        error: error.to_string(),
                    });
                    return;
                }
            };
        }
        if season.is_some() {
            // Stable partition: requested-episode hits first.
            hits.sort_by_key(|hit| {
                u8::from(
                    !(hit.season == season
                        && episode.is_none_or(|episode| hit.episode == Some(episode))),
                )
            });
        }
        match try_hits(
            &hits,
            quality,
            season,
            episode,
            request.vpn_iface.as_deref(),
            request.vpn_policy,
            context.allow_adult,
            &subtitles,
            &mut vpn_checked,
            &mut fallback_url,
            &mut last_error,
        ) {
            Some(AcceptedHit::Served(served)) => {
                hold_served(title, *served, on_done);
                return;
            }
            Some(AcceptedHit::Direct(url)) => {
                on_done(ServeOutcome::Serving {
                    title,
                    url,
                    // Direct hits are not torrent-served: no subtitle.
                    subtitle_path: None,
                    subtitle_lang: None,
                    subtitle_error: None,
                    close: ServeCloseHandle::none(),
                    live_stats: None,
                });
                return;
            }
            Some(AcceptedHit::Fatal(error)) => {
                on_done(ServeOutcome::Failed { title, error });
                return;
            }
            None => {}
        }

        if had_torrent_hits {
            if let Ok(archive_hits) = crate::engine::search_archive(&context, &query) {
                match try_hits(
                    &archive_hits,
                    quality,
                    season,
                    episode,
                    request.vpn_iface.as_deref(),
                    request.vpn_policy,
                    context.allow_adult,
                    &subtitles,
                    &mut vpn_checked,
                    &mut fallback_url,
                    &mut last_error,
                ) {
                    Some(AcceptedHit::Served(served)) => {
                        hold_served(title, *served, on_done);
                        return;
                    }
                    Some(AcceptedHit::Direct(url)) => {
                        on_done(ServeOutcome::Serving {
                            title,
                            url,
                            subtitle_path: None,
                            subtitle_lang: None,
                            subtitle_error: None,
                            close: ServeCloseHandle::none(),
                            live_stats: None,
                        });
                        return;
                    }
                    Some(AcceptedHit::Fatal(error)) => {
                        on_done(ServeOutcome::Failed { title, error });
                        return;
                    }
                    None => {}
                }
            }
        }

        on_done(final_serve_outcome(title, fallback_url, last_error, &query));
    });
}

/// Whether a served/direct URL from one hit should be played now or
/// deferred while later hits are tried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ServedDisposition {
    /// Embeddable container: serve it exactly as before.
    Direct,
    /// Not embeddable (external-only, remux-candidate or unknown):
    /// remember as fallback and try the next hit.
    Defer,
}

/// Decide from the URL alone (via [`assess`], unprobed) whether to
/// accept this hit immediately. Pure. An unprobed served/direct URL
/// is [`CompatStatus::Unchecked`] — accepted for integrated playback
/// exactly as a lexical `Direct` plan was before, minus any claim
/// that its codecs are verified.
fn served_disposition(url: &str) -> ServedDisposition {
    match assess(url, None).compat {
        CompatStatus::Unchecked | CompatStatus::Embeddable => ServedDisposition::Direct,
        CompatStatus::Remuxable | CompatStatus::ExternalOnly | CompatStatus::Unknown => {
            ServedDisposition::Defer
        }
    }
}

/// Remember the first deferred URL as the fallback candidate; later
/// deferred URLs do not replace it. Pure.
fn remember_fallback(slot: &mut Option<String>, url: &str) {
    if slot.is_none() {
        *slot = Some(url.to_string());
    }
}

/// Final [`serve_title`] outcome once every hit has been tried: a
/// remembered fallback wins over the last error, so the shell can
/// show its not-embeddable state instead of a plain failure. Pure.
fn final_serve_outcome(
    title: String,
    fallback_url: Option<String>,
    last_error: Option<String>,
    query: &str,
) -> ServeOutcome {
    match fallback_url {
        Some(url) => ServeOutcome::ExternalOnly { title, url },
        None => ServeOutcome::Failed {
            title,
            error: last_error.unwrap_or_else(|| format!("no match for \"{query}\"")),
        },
    }
}

/// A hit accepted by [`try_hits`]: serve/play it now, or stop on a
/// fatal error. `None` from `try_hits` means every hit was deferred
/// or failed recoverably.
enum AcceptedHit {
    /// The hit's magnet is being served embeddably.
    Served(Box<crate::embedded::ServedMagnet>),
    /// The hit resolved to an embeddable direct URL.
    Direct(String),
    /// Nothing further can work (VPN gate down).
    Fatal(String),
}

/// Try `hits` in order: accept the first embeddable served/direct
/// hit, defer non-embeddable ones (closing served sessions and
/// remembering the first URL in `fallback_url`), record recoverable
/// failures in `last_error`, and stop on a fatal error.
#[allow(
    clippy::too_many_arguments,
    reason = "mirrors try_hit parameters plus fallback/error accumulators"
)]
fn try_hits(
    hits: &[crate::search::Hit],
    quality: Option<crate::media::Height>,
    season: Option<u32>,
    episode: Option<u32>,
    vpn_iface: Option<&str>,
    vpn_policy: VpnPolicy,
    allow_adult: bool,
    subtitles: &crate::embedded::ServeSubtitleOptions<'_>,
    vpn_checked: &mut bool,
    fallback_url: &mut Option<String>,
    last_error: &mut Option<String>,
) -> Option<AcceptedHit> {
    for hit in hits {
        match try_hit(
            hit,
            quality,
            season,
            episode,
            vpn_iface,
            vpn_policy,
            allow_adult,
            subtitles,
            vpn_checked,
        ) {
            HitOutcome::Served(served) => {
                let url = served.url().to_owned();
                match served_disposition(&url) {
                    ServedDisposition::Direct => return Some(AcceptedHit::Served(served)),
                    ServedDisposition::Defer => {
                        remember_fallback(fallback_url, &url);
                        (*served).close();
                    }
                }
            }
            HitOutcome::Direct(url) => match served_disposition(&url) {
                ServedDisposition::Direct => return Some(AcceptedHit::Direct(url)),
                ServedDisposition::Defer => remember_fallback(fallback_url, &url),
            },
            HitOutcome::Next(error) => *last_error = Some(error),
            HitOutcome::Fatal(error) => return Some(AcceptedHit::Fatal(error)),
        }
    }
    None
}

/// Outcome of trying one catalog hit in [`serve_title`].
enum HitOutcome {
    /// The hit's magnet is being served.
    Served(Box<crate::embedded::ServedMagnet>),
    /// The hit resolved to a direct (non-magnet) URL.
    Direct(String),
    /// This copy failed; try the next hit.
    Next(String),
    /// Nothing further can work (VPN gate down).
    Fatal(String),
}

/// Resolve one hit: serve its magnet, hand over its direct URL, or
/// move on to the next hit / stop on a fatal error. A direct
/// (non-magnet) hit must pass [`crate::moderation::check_hit`] first
/// unless `allow_adult` (already admin-gated by the caller) holds:
/// blocked and uncertain verdicts skip to the next hit. Magnet hits
/// are gated by the engine filter and the embedded chosen-file gate,
/// so no extra check happens here; the VPN fatal semantics are
/// untouched.
#[allow(
    clippy::too_many_arguments,
    reason = "mirrors try_hits parameters plus the admin-gated allow_adult flag"
)]
fn try_hit(
    hit: &crate::search::Hit,
    quality: Option<crate::media::Height>,
    season: Option<u32>,
    episode: Option<u32>,
    vpn_iface: Option<&str>,
    vpn_policy: VpnPolicy,
    allow_adult: bool,
    subtitles: &crate::embedded::ServeSubtitleOptions<'_>,
    vpn_checked: &mut bool,
) -> HitOutcome {
    use crate::moderation::Verdict;

    let source = match crate::search::best_source(hit, quality) {
        Ok(source) => source,
        Err(error) => return HitOutcome::Next(error.to_string()),
    };
    if !crate::media::is_magnet(&source.url)
        && !allow_adult
        && crate::moderation::check_hit(hit) != Verdict::Allow
    {
        return HitOutcome::Next(format!(
            "blocked by adult-content filter: \"{}\"",
            hit.title
        ));
    }
    // Chosen-hit source log (which website/engine supplies playback):
    // mirrors the CLI `matched` line so Vistora runs show the same
    // provenance in the terminal log.
    tracing::info!("watching from {}", hit.source_log_line(&source));
    if crate::media::is_magnet(&source.url) {
        match start_served_magnet(
            &source.url,
            vpn_iface,
            vpn_policy,
            season,
            episode,
            subtitles,
            vpn_checked,
        ) {
            Ok(served) => HitOutcome::Served(Box::new(served)),
            Err(ServeAttemptError::Retry(error)) => HitOutcome::Next(error),
            Err(ServeAttemptError::Fatal(error)) => HitOutcome::Fatal(error),
        }
    } else {
        HitOutcome::Direct(source.url)
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser as _;

    use super::{
        cli_for_request, final_serve_outcome, remember_fallback, served_disposition, start_args,
        PlayRequest, ServeOutcome, ServedDisposition,
    };
    use crate::cli::Cli;

    #[test]
    fn served_disposition_accepts_only_direct_plans() {
        for url in [
            "http://127.0.0.1:3347/Sintel.mp4",
            "https://cdn.example.com/film.webm",
            "https://cdn.example.com/live.m3u8",
        ] {
            assert_eq!(
                served_disposition(url),
                ServedDisposition::Direct,
                "url: {url}"
            );
        }
        for url in [
            // External-only and remux-candidate served files defer to
            // the next hit.
            "http://127.0.0.1:3347/Sintel.mkv",
            "http://127.0.0.1:3347/Sintel.avi",
            "https://cdn.example.com/film.mkv",
            // Unknown direct targets defer too.
            "https://www.youtube.com/watch?v=abc123",
            "https://cdn.example.com/stream/12345",
        ] {
            assert_eq!(
                served_disposition(url),
                ServedDisposition::Defer,
                "url: {url}"
            );
        }
    }

    #[test]
    fn remember_fallback_keeps_the_first_url() {
        let mut slot: Option<String> = None;
        remember_fallback(&mut slot, "http://127.0.0.1:1/first.mkv");
        remember_fallback(&mut slot, "http://127.0.0.1:2/second.mkv");
        assert_eq!(slot.as_deref(), Some("http://127.0.0.1:1/first.mkv"));
    }

    #[test]
    fn final_outcome_prefers_external_only_fallback_over_error() {
        let outcome = final_serve_outcome(
            "Sintel".to_string(),
            Some("http://127.0.0.1:3347/Sintel.mkv".to_string()),
            Some("boom".to_string()),
            "sintel",
        );
        match outcome {
            ServeOutcome::ExternalOnly { title, url } => {
                assert_eq!(title, "Sintel");
                assert_eq!(url, "http://127.0.0.1:3347/Sintel.mkv");
            }
            other => panic!("expected ExternalOnly, got {other:?}"),
        }

        let outcome = final_serve_outcome(
            "Sintel".to_string(),
            None,
            Some("boom".to_string()),
            "sintel",
        );
        match outcome {
            ServeOutcome::Failed { title, error } => {
                assert_eq!(title, "Sintel");
                assert_eq!(error, "boom");
            }
            other => panic!("expected Failed, got {other:?}"),
        }

        let outcome = final_serve_outcome("Sintel".to_string(), None, None, "sintel");
        match outcome {
            ServeOutcome::Failed { error, .. } => {
                assert_eq!(error, "no match for \"sintel\"");
            }
            other => panic!("expected Failed, got {other:?}"),
        }
    }

    #[test]
    fn serve_requests_default_to_no_subtitles() {
        let request = super::ServeRequest::new("magnet:?xt=urn:btih:abc", "Sintel");
        assert!(!request.include_subtitles);
        assert_eq!(request.subtitle_lang, None);
        assert_eq!(request.subtitle_pick, None);
        let title_request = super::ServeTitleRequest::new("Sintel", "Sintel");
        assert!(!title_request.include_subtitles);
        assert_eq!(title_request.subtitle_lang, None);
        assert_eq!(title_request.subtitle_pick, None);
    }

    #[test]
    fn start_args_by_player() {
        assert_eq!(start_args("vlc", 3723.0), ["--start-time=3723"]);
        assert_eq!(
            start_args(r"C:\VideoLAN\VLC\vlc.exe", 3723.0),
            ["--start-time=3723"]
        );
        assert_eq!(start_args("VLC", 90.0), ["--start-time=90"]);
        assert_eq!(start_args("mpv --fs", 3723.0), ["--start=3723"]);
        assert_eq!(start_args("mpv", 3723.9), ["--start=3723"]);
        assert_eq!(start_args("totem", 3723.0).len(), 0);
    }

    #[test]
    fn start_args_rejects_beginning_and_non_finite_positions() {
        for secs in [
            0.0,
            0.5,
            1.0,
            -5.0,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            assert!(start_args("vlc", secs).is_empty(), "vlc {secs}");
            assert!(start_args("mpv", secs).is_empty(), "mpv {secs}");
        }
    }

    #[test]
    fn start_args_parse_via_cli_into_player_args() {
        // The exact argv shape `play()` builds for a VLC resume: the
        // `--start-time=` arg after `--` must land in `Cli::player_args`
        // (which `run` forwards to the player), not in `target`.
        let cli = Cli::try_parse_from([
            "playr",
            "--ytdlp-bin",
            "yt-dlp",
            "https://example.com/a.mp4",
            "--",
            "--start-time=3723",
        ])
        .expect("argv parses");
        assert_eq!(cli.target.as_deref(), Some("https://example.com/a.mp4"));
        assert_eq!(cli.player_args, ["--start-time=3723"]);

        let cli = Cli::try_parse_from([
            "playr",
            "--player",
            "mpv --fs",
            "https://example.com/a.mp4",
            "--",
            "--start=3723",
        ])
        .expect("argv parses");
        assert_eq!(cli.player, "mpv --fs");
        assert_eq!(cli.player_args, ["--start=3723"]);

        // Unknown player: `play()` emits no `--` at all, so nothing is
        // captured as trailing player args.
        let cli = Cli::try_parse_from(["playr", "--player", "totem", "https://example.com/a.mp4"])
            .expect("argv parses");
        assert_eq!(cli.player_args.len(), 0);
    }

    #[test]
    fn cli_for_request_defaults_unset_request_fields() {
        let request = PlayRequest::new("https://example.com/a.mp4", "Example");
        let cli = cli_for_request(&request);
        assert!(cli.command.is_none());
        assert_eq!(cli.target.as_deref(), Some("https://example.com/a.mp4"));
        assert_eq!(cli.player, "vlc");
        assert_eq!(cli.quality, None);
        assert_eq!(cli.ytdlp_bin, "yt-dlp");
        assert_eq!(cli.sub_lang, None);
        assert_eq!(cli.sub_pick, None);
        assert_eq!(cli.vpn_iface, None);
        assert_eq!(cli.player_args.len(), 0);
        assert_eq!(cli.profile, None);
    }

    #[test]
    fn cli_for_request_passes_explicit_fields_through() {
        let mut request = PlayRequest::new("magnet:?xt=urn:btih:abc", "Sintel");
        request.player = Some("mpv".to_string());
        request.quality_cap = Some(720);
        request.subtitle_lang = Some("en".to_string());
        request.vpn_iface = Some("wg0".to_string());
        request.ytdlp_bin = Some("/x/yt-dlp".to_string());
        request.profile = Some("alice".to_string());
        let cli = cli_for_request(&request);
        assert_eq!(cli.target.as_deref(), Some("magnet:?xt=urn:btih:abc"));
        assert_eq!(cli.player, "mpv");
        assert_eq!(cli.quality, crate::media::Height::new(720));
        assert_eq!(cli.sub_lang.as_deref(), Some("en"));
        assert_eq!(cli.vpn_iface.as_deref(), Some("wg0"));
        assert_eq!(cli.ytdlp_bin, "/x/yt-dlp");
        assert_eq!(cli.sub_pick, None);
        assert_eq!(cli.profile.as_deref(), Some("alice"));
    }

    #[test]
    fn cli_for_request_resumes_via_start_args() {
        let mut request = PlayRequest::new("https://example.com/a.mp4", "Example");
        request.start_position_secs = Some(3723.0);
        assert_eq!(
            cli_for_request(&request).player_args,
            start_args("vlc", 3723.0)
        );
        request.player = Some("mpv".to_string());
        assert_eq!(
            cli_for_request(&request).player_args,
            start_args("mpv", 3723.0)
        );
    }
}
