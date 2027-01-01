use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::services::{MediaKind, MediaRef, settings_service};
use playr::backend::embedded::{DiscoveryMode, TorrentDiscoveryConfig, VpnPolicy, VpnProtection};

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct PlayRequest {
    pub target: String,
    pub title: String,
    pub quality_cap: Option<u32>,
    pub player: Option<String>,
    pub subtitle_lang: Option<String>,
    pub ytdlp_bin: Option<String>,
    pub vpn_iface: Option<String>,
    pub vpn_policy: VpnPolicy,
    pub start_position_secs: Option<f64>,
    pub profile: Option<String>,
}

impl PlayRequest {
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
            vpn_policy: VpnPolicy::Required,
            start_position_secs: None,
            profile: None,
        }
    }
}

#[must_use]
#[expect(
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PlaybackOutcome {
    Finished,
    PlayerMissing(String),
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PlaybackEvent {
    Finished {
        title: String,
        outcome: PlaybackOutcome,
    },
}

#[must_use]
pub(crate) fn tv_episode_coordinates(media: &MediaRef) -> (Option<u32>, Option<u32>) {
    if !matches!(
        media.kind,
        MediaKind::Series | MediaKind::Season | MediaKind::Episode
    ) {
        return (None, None);
    }
    let Some(label) = media.episode_label.as_deref() else {
        return (None, None);
    };
    let trimmed = label.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() < 2 || !matches!(bytes[0], b'S' | b's') {
        return (None, None);
    }
    let mut index = 1;
    let season_start = index;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
    }
    let season_len = index - season_start;
    if !(1..=2).contains(&season_len) {
        return (None, None);
    }
    let Ok(season) = trimmed[season_start..index].parse::<u32>() else {
        return (None, None);
    };
    if season > 99 {
        return (None, None);
    }
    if index == bytes.len() {
        return if matches!(media.kind, MediaKind::Episode) {
            (None, None)
        } else {
            (Some(season), None)
        };
    }
    if !matches!(bytes[index], b'E' | b'e') {
        return (None, None);
    }
    index += 1;
    let episode_start = index;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
    }
    let episode_len = index - episode_start;
    if !(1..=3).contains(&episode_len) || index != bytes.len() {
        return (None, None);
    }
    let Ok(episode) = trimmed[episode_start..index].parse::<u32>() else {
        return (None, None);
    };
    if episode > 999 {
        return (None, None);
    }
    (Some(season), Some(episode))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ServeTitleRequest {
    pub target: String,
    pub title: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub quality_cap: Option<u32>,
    pub vpn_iface: Option<String>,
    pub vpn_policy: VpnPolicy,
    pub allow_adult: bool,
    pub include_subtitles: bool,
    pub subtitle_lang: Option<String>,
    pub subtitle_pick: Option<usize>,
    pub preferred_magnet: Option<String>,
    pub discovery: TorrentDiscoveryConfig,
}

impl ServeTitleRequest {
    #[must_use]
    pub fn new(target: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            target: target.into(),
            title: title.into(),
            season: None,
            episode: None,
            quality_cap: None,
            vpn_iface: None,
            vpn_policy: VpnPolicy::Required,
            allow_adult: false,
            include_subtitles: false,
            subtitle_lang: None,
            subtitle_pick: None,
            preferred_magnet: None,
            discovery: settings_service::effective_torrent_discovery_config(
                None,
                DiscoveryMode::Public,
            ),
        }
    }
}

fn clean_title_candidate(raw: &str) -> Option<(String, Option<u32>, Option<u32>)> {
    if raw.trim().is_empty() || playr::backend::media::is_magnet(raw) {
        return None;
    }
    let (query, season, episode) = playr::backend::release::query_episode(raw);
    (!query.trim().is_empty()).then_some((query, season, episode))
}

#[must_use]
pub(crate) fn serve_title_request_for_media(media: &MediaRef) -> ServeTitleRequest {
    let magnet = media
        .play_target
        .as_deref()
        .filter(|target| playr::backend::media::is_magnet(target))
        .map(ToString::to_string);
    let dn_candidate = magnet
        .as_deref()
        .and_then(|magnet| playr::backend::embedded::parse_magnet(magnet).ok())
        .and_then(|parsed| parsed.name)
        .as_deref()
        .and_then(clean_title_candidate);
    let title_candidate = clean_title_candidate(&media.title);
    let target_candidate = if magnet.is_some() {
        None
    } else {
        media.play_target.as_deref().and_then(clean_title_candidate)
    };
    let chosen = if magnet.is_some() {
        title_candidate.or(dn_candidate)
    } else {
        target_candidate.or(title_candidate)
    };
    let (query, parsed_season, parsed_episode) =
        chosen.unwrap_or_else(|| (String::new(), None, None));
    let display_title = query.clone();
    let (season, episode) = tv_episode_coordinates(media);
    let mut request = ServeTitleRequest::new(query, display_title);
    request.season = season.or(parsed_season);
    request.episode = episode.or(parsed_episode);
    request.preferred_magnet = magnet;
    request
}

pub(super) fn serve_title_query(request: &ServeTitleRequest) -> (String, Option<u32>, Option<u32>) {
    let chosen =
        clean_title_candidate(&request.target).or_else(|| clean_title_candidate(&request.title));
    let (query, parsed_season, parsed_episode) =
        chosen.unwrap_or_else(|| (String::new(), None, None));
    (
        query,
        request.season.or(parsed_season),
        request.episode.or(parsed_episode),
    )
}

#[derive(Debug, Clone, Default)]
pub(crate) struct ServeCancel {
    cancelled: Arc<AtomicBool>,
}

impl ServeCancel {
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    #[must_use]
    pub(crate) fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub(super) fn flag(&self) -> &AtomicBool {
        self.cancelled.as_ref()
    }
}

#[derive(Debug)]
pub(crate) struct ServeCloseHandle {
    pub(super) tx: Option<std::sync::mpsc::Sender<()>>,
}

impl ServeCloseHandle {
    #[must_use]
    pub const fn none() -> Self {
        Self { tx: None }
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn tracked_for_test() -> (Self, std::sync::mpsc::Receiver<()>) {
        let (tx, rx) = std::sync::mpsc::channel();
        (Self { tx: Some(tx) }, rx)
    }

    pub fn close(mut self) {
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(());
        }
    }
}

pub(crate) type LiveStatsCell =
    std::sync::Arc<std::sync::Mutex<Option<playr::backend::embedded::LiveTorrentStats>>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ServeFailureKind {
    VpnDown,
    NoMatch,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ServeFailure {
    pub(crate) kind: ServeFailureKind,
    pub(crate) error: String,
}

impl ServeFailure {
    pub(crate) fn vpn_down(error: impl Into<String>) -> Self {
        Self {
            kind: ServeFailureKind::VpnDown,
            error: error.into(),
        }
    }

    pub(crate) fn no_match(error: impl Into<String>) -> Self {
        Self {
            kind: ServeFailureKind::NoMatch,
            error: error.into(),
        }
    }

    pub(crate) fn other(error: impl Into<String>) -> Self {
        Self {
            kind: ServeFailureKind::Other,
            error: error.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ServeRoute {
    Direct,
    Remux,
}

#[derive(Debug)]
pub(crate) enum ServeOutcome {
    Serving {
        url: String,
        route: ServeRoute,
        subtitle_path: Option<std::path::PathBuf>,
        subtitle_lang: Option<String>,
        subtitle_error: Option<String>,
        vpn_protection: Option<VpnProtection>,
        close: ServeCloseHandle,
        live_stats: Option<LiveStatsCell>,
    },
    ExternalOnly {
        url: String,
    },
    TooLarge {
        error: String,
    },
    Failed {
        failure: ServeFailure,
    },
}
