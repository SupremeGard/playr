use std::path::Path;

#[cfg(all(test, feature = "vistora-tests"))]
use super::test_support::{BlockingOp, START_INTERCEPTED, observe, observe_start};
use super::{
    LinkDownloadHandle, LinkDownloadOptions, SharePlan, TorrentDiscoveryConfig,
    TorrentDownloadHandle, TorrentDownloadOptions, VpnPolicy, VpnProtection, cleanup_empty_folder,
    ensure_download_folder, limit_option,
};
use playr::backend::download::{ShareStartOptions, start_share, start_torrent_seed};

#[derive(Debug, Clone)]
pub(crate) struct TorrentStartRequest<'a> {
    pub(crate) magnet: &'a str,
    pub(crate) output_dir: &'a Path,
    pub(crate) season: Option<u32>,
    pub(crate) episode: Option<u32>,
    pub(crate) file_hint: Option<&'a str>,
    pub(crate) vpn_iface: Option<&'a str>,
    pub(crate) vpn_policy: VpnPolicy,
    pub(crate) discovery: TorrentDiscoveryConfig,
    pub(crate) download_limit_bps: Option<u32>,
    pub(crate) upload_limit_bps: Option<u32>,
    pub(crate) seed_after_complete: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct LinkStartRequest<'a> {
    pub(crate) url: &'a str,
    pub(crate) output_dir: &'a Path,
    pub(crate) quality_cap: Option<u32>,
    pub(crate) audio_only: bool,
    pub(crate) ytdlp_bin: Option<&'a str>,
    pub(crate) allow_adult: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct ShareStartRequest<'a> {
    pub(crate) plan: &'a SharePlan,
    pub(crate) discovery: TorrentDiscoveryConfig,
    pub(crate) vpn_iface: Option<&'a str>,
    pub(crate) vpn_policy: VpnPolicy,
    pub(crate) download_limit_bps: u32,
    pub(crate) upload_limit_bps: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct SeedStartRequest<'a> {
    pub(crate) torrent_bytes: &'a [u8],
    pub(crate) output_dir: &'a Path,
    pub(crate) discovery: TorrentDiscoveryConfig,
    pub(crate) vpn_iface: Option<&'a str>,
    pub(crate) vpn_policy: VpnPolicy,
    pub(crate) download_limit_bps: u32,
    pub(crate) upload_limit_bps: u32,
}

#[must_use]
pub(crate) const fn seed_after_complete_allowed(
    requested: bool,
    protection: &VpnProtection,
) -> bool {
    requested && matches!(protection, VpnProtection::Protected { .. })
}

pub(crate) fn torrent_download_options<'a>(
    request: &TorrentStartRequest<'a>,
) -> TorrentDownloadOptions<'a> {
    TorrentDownloadOptions {
        output_dir: request.output_dir,
        season: request.season,
        episode: request.episode,
        file_hint: request.file_hint,
        initial_peers: None,
        discovery: request.discovery.clone(),
        vpn_iface: request.vpn_iface,
        vpn_policy: request.vpn_policy,
        download_limit_bps: request.download_limit_bps,
        upload_limit_bps: request.upload_limit_bps,
    }
}

pub(crate) fn start_torrent(
    request: &TorrentStartRequest<'_>,
) -> std::result::Result<TorrentDownloadHandle, String> {
    #[cfg(all(test, feature = "vistora-tests"))]
    if observe_start(
        BlockingOp::StartTorrent,
        &request.output_dir.to_string_lossy(),
        request.vpn_policy,
    ) {
        return Err(START_INTERCEPTED.to_string());
    }
    ensure_download_folder(request.output_dir)?;
    let options = torrent_download_options(request);
    match playr::backend::download::start_torrent_download(request.magnet, &options) {
        Ok(handle) => {
            let keep_seeding =
                seed_after_complete_allowed(request.seed_after_complete, &handle.vpn_protection());
            handle.set_seed_after_complete(keep_seeding);
            Ok(handle)
        }
        Err(error) => {
            cleanup_empty_folder(request.output_dir);
            Err(error.to_string())
        }
    }
}

pub(crate) fn start_link(
    request: &LinkStartRequest<'_>,
) -> std::result::Result<LinkDownloadHandle, String> {
    #[cfg(all(test, feature = "vistora-tests"))]
    observe(BlockingOp::StartLink, &request.output_dir.to_string_lossy());
    ensure_download_folder(request.output_dir)?;
    let options = LinkDownloadOptions {
        output_dir: request.output_dir,
        quality_cap: request.quality_cap,
        audio_only: request.audio_only,
        ytdlp_bin: request.ytdlp_bin,
        allow_adult: request.allow_adult,
    };
    match playr::backend::download::start_link_download(request.url, &options) {
        Ok(handle) => Ok(handle),
        Err(error) => {
            cleanup_empty_folder(request.output_dir);
            Err(error.to_string())
        }
    }
}

pub(crate) fn share_start_options<'a>(request: &ShareStartRequest<'a>) -> ShareStartOptions<'a> {
    ShareStartOptions {
        discovery: request.discovery.clone(),
        vpn_iface: request.vpn_iface,
        vpn_policy: request.vpn_policy,
        initial_peers: None,
        download_limit_bps: limit_option(request.download_limit_bps),
        upload_limit_bps: limit_option(request.upload_limit_bps),
    }
}

pub(crate) fn seed_start_options<'a>(request: &SeedStartRequest<'a>) -> ShareStartOptions<'a> {
    ShareStartOptions {
        discovery: request.discovery.clone(),
        vpn_iface: request.vpn_iface,
        vpn_policy: request.vpn_policy,
        initial_peers: None,
        download_limit_bps: limit_option(request.download_limit_bps),
        upload_limit_bps: limit_option(request.upload_limit_bps),
    }
}

pub(crate) fn start_share_plan(
    request: &ShareStartRequest<'_>,
) -> std::result::Result<playr::backend::download::TorrentShareHandle, String> {
    #[cfg(all(test, feature = "vistora-tests"))]
    if observe_start(
        BlockingOp::StartShare,
        &request.plan.source().to_string_lossy(),
        request.vpn_policy,
    ) {
        return Err(START_INTERCEPTED.to_string());
    }
    let options = share_start_options(request);
    start_share(request.plan, &options).map_err(|error| error.to_string())
}

pub(crate) fn start_stored_seed(
    request: &SeedStartRequest<'_>,
) -> std::result::Result<playr::backend::download::TorrentShareHandle, String> {
    #[cfg(all(test, feature = "vistora-tests"))]
    if observe_start(
        BlockingOp::StartStoredSeed,
        &request.output_dir.to_string_lossy(),
        request.vpn_policy,
    ) {
        return Err(START_INTERCEPTED.to_string());
    }
    let options = seed_start_options(request);
    start_torrent_seed(request.torrent_bytes, request.output_dir, &options)
        .map_err(|error| error.to_string())
}
