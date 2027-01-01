use playr::backend::embedded::{TorrentDiscoveryConfig, VpnPolicy};

use super::requests::{LiveStatsCell, ServeCloseHandle, ServeFailure, ServeOutcome, ServeRoute};

pub(super) enum ServeAttemptError {
    Fatal(ServeFailure),
    TooLarge(String),
    Retry(String),
}

pub(super) struct MagnetServeOptions<'a> {
    pub(super) vpn_iface: Option<&'a str>,
    pub(super) vpn_policy: VpnPolicy,
    pub(super) season: Option<u32>,
    pub(super) episode: Option<u32>,
    pub(super) subtitles: &'a playr::backend::embedded::ServeSubtitleOptions<'a>,
    pub(super) discovery: TorrentDiscoveryConfig,
}

pub(super) fn start_served_magnet(
    magnet: &str,
    options: &MagnetServeOptions<'_>,
) -> Result<playr::backend::embedded::ServedMagnet, ServeAttemptError> {
    let parsed = playr::backend::embedded::parse_magnet(magnet)
        .map_err(|error| ServeAttemptError::Retry(error.to_string()))?;
    playr::backend::embedded::serve_magnet_subtitled(
        magnet,
        &parsed.infohash,
        &playr::backend::embedded::MagnetServeOptions {
            season: options.season,
            episode: options.episode,
            file_hint: None,
            keep: false,
            vpn_iface: options.vpn_iface,
            vpn_policy: options.vpn_policy,
            discovery: options.discovery.clone(),
        },
        options.subtitles,
    )
    .map_err(classify_serve_error)
}

pub(super) fn classify_serve_error(error: playr::backend::error::Error) -> ServeAttemptError {
    match error {
        playr::backend::error::Error::TorrentVpnDown { .. } => {
            ServeAttemptError::Fatal(ServeFailure::vpn_down("no matching VPN interface is up"))
        }
        playr::backend::error::Error::TorrentVpnNotRouted { detail } => {
            ServeAttemptError::Fatal(ServeFailure::vpn_down(detail))
        }
        playr::backend::error::Error::RemoteVideoTooLarge { .. } => {
            ServeAttemptError::TooLarge(error.to_string())
        }
        other => ServeAttemptError::Retry(other.to_string()),
    }
}

fn served_subtitle_outcome(
    served: &playr::backend::embedded::ServedMagnet,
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

pub(super) fn hold_served<F: FnOnce(ServeOutcome) + Send>(
    served: playr::backend::embedded::ServedMagnet,
    route: ServeRoute,
    on_done: F,
) {
    let url = served.url().to_owned();
    let (subtitle_path, subtitle_lang, subtitle_error) = served_subtitle_outcome(&served);
    let vpn_protection = Some(served.vpn_protection());
    let live_stats: LiveStatsCell = std::sync::Arc::new(std::sync::Mutex::new(served.live_stats()));
    let (close_tx, close_rx) = std::sync::mpsc::channel();
    on_done(ServeOutcome::Serving {
        url,
        route,
        subtitle_path,
        subtitle_lang,
        subtitle_error,
        vpn_protection,
        close: ServeCloseHandle { tx: Some(close_tx) },
        live_stats: Some(std::sync::Arc::clone(&live_stats)),
    });
    let recheck = playr::backend::embedded::wait_served_vpn(
        playr::backend::embedded::SERVED_VPN_RECHECK_INTERVAL,
        |interval| match close_rx.recv_timeout(interval) {
            Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => true,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                let mut cell = live_stats
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                *cell = served.live_stats();
                false
            }
        },
        || served.recheck_vpn(),
    );
    if let Err(error) = recheck {
        tracing::warn!(%error, "VPN interface went away while serving; closing session");
    }
    served.close();
}
