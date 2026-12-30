use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use crate::embedded::magnet::parse_magnet;
use crate::embedded::pick::TorrentFile;
use crate::embedded::range::{RangeAuth, RangeServer, RangeServerConfig, ServedFile};
use crate::embedded::vpn::{VpnProtection, VpnWatch, resolve_vpn_protection};
use crate::error::{Error, Result};
use crate::history::SubtitlePref;
use crate::media_limit::MediaByteBudget;
use crate::player::Player;

use super::super::{
    EmbeddedSession, MagnetPlayOptions, restrict_dir_perms, session_dir, stop_torrent_session,
};
#[cfg(any(feature = "frontend-api", test))]
use super::download::DownloadSetupOptions;
#[cfg(test)]
use super::helpers::test_server_setup_failure;
use super::helpers::{await_metadata, cleanup_failed_setup, metadata_timeout};
use super::probe::{add_options, describe_probe, probe_torrent};
use super::selection::{SelectedMedia, select_media};
use super::subtitle::fetch_chosen_subtitle;
use crate::embedded::{
    TorrentDiscoveryConfig, persist_bound_listen_port, prepare_session_options, probe_magnet,
};

pub(super) struct SetupInput<'a> {
    pub(super) magnet: String,
    pub(super) setup_dir: PathBuf,
    pub(super) torrent_name: Option<String>,
    pub(super) metadata_deadline: Instant,
    pub(super) season: Option<u32>,
    pub(super) episode: Option<u32>,
    pub(super) file_hint: Option<&'a str>,
    pub(super) sub_lang: Option<&'a str>,
    pub(super) sub_pick: Option<usize>,
    pub(super) include_subtitles: bool,
    pub(super) allow_picker: bool,
    pub(super) initial_peers: Option<&'a [SocketAddr]>,
    pub(super) discovery: TorrentDiscoveryConfig,
    pub(super) probe_magnet: String,
    pub(super) download_limit_bps: Option<u32>,
    pub(super) upload_limit_bps: Option<u32>,
}

impl<'a> SetupInput<'a> {
    pub(super) fn new(
        magnet: &str,
        opts: &MagnetPlayOptions<'a>,
        setup_dir: PathBuf,
        include_subtitles: bool,
        allow_picker: bool,
    ) -> Self {
        let magnet = magnet.to_string();
        let torrent_name = parse_magnet(&magnet).ok().and_then(|parsed| parsed.name);
        let probe_magnet = probe_magnet(opts.discovery.mode(), &magnet);
        Self {
            magnet,
            probe_magnet,
            setup_dir,
            torrent_name,
            metadata_deadline: Instant::now() + metadata_timeout(),
            season: opts.season,
            episode: opts.episode,
            file_hint: opts.file_hint,
            sub_lang: opts.sub_lang,
            sub_pick: opts.sub_pick,
            include_subtitles,
            allow_picker,
            initial_peers: opts.initial_peers,
            discovery: opts.discovery.clone(),
            download_limit_bps: opts.download_limit_bps,
            upload_limit_bps: opts.upload_limit_bps,
        }
    }

    #[cfg(any(feature = "frontend-api", test))]
    pub(super) fn new_download(opts: &DownloadSetupOptions<'a>) -> Self {
        let magnet = opts.magnet.to_string();
        let torrent_name = parse_magnet(&magnet).ok().and_then(|parsed| parsed.name);
        let probe_magnet = probe_magnet(opts.discovery.mode(), &magnet);
        Self {
            magnet,
            probe_magnet,
            setup_dir: opts.output_dir.to_path_buf(),
            torrent_name,
            metadata_deadline: Instant::now() + metadata_timeout(),
            season: opts.season,
            episode: opts.episode,
            file_hint: opts.file_hint,
            sub_lang: None,
            sub_pick: None,
            include_subtitles: false,
            allow_picker: false,
            initial_peers: opts.initial_peers,
            discovery: opts.discovery.clone(),
            download_limit_bps: opts.download_limit_bps,
            upload_limit_bps: opts.upload_limit_bps,
        }
    }
}

pub(super) fn torrent_rate_limits(
    download_limit_bps: Option<u32>,
    upload_limit_bps: Option<u32>,
) -> librqbit::limits::LimitsConfig {
    librqbit::limits::LimitsConfig {
        download_bps: download_limit_bps.and_then(std::num::NonZeroU32::new),
        upload_bps: upload_limit_bps.and_then(std::num::NonZeroU32::new),
    }
}

pub(super) struct SetupArtifacts {
    session: Arc<librqbit::Session>,
    torrent: Arc<librqbit::ManagedTorrent>,
    chosen: TorrentFile,
    subtitle_path: Option<PathBuf>,
    subtitle_pref: Option<SubtitlePref>,
    #[cfg(feature = "frontend-api")]
    subtitle_lang: Option<String>,
    #[cfg(feature = "frontend-api")]
    subtitle_error: Option<String>,
}

pub(super) struct StartResources {
    pub(super) runtime: tokio::runtime::Runtime,
    pub(super) handle: tokio::runtime::Handle,
    pub(super) dir: PathBuf,
    pub(super) keep: bool,
    pub(super) vpn: VpnWatch,
    pub(super) vpn_protection: VpnProtection,
}

pub(super) fn ensure_preflight(
    opts: &MagnetPlayOptions<'_>,
    player: Option<&Player>,
) -> Result<VpnProtection> {
    let protection = resolve_vpn_protection(opts.vpn_iface, opts.vpn_policy)?;

    if let Some(player) = player {
        player.ensure_installed()?;
    }
    Ok(protection)
}

pub(super) fn create_runtime_and_dir(
    infohash: &str,
) -> Result<(tokio::runtime::Runtime, tokio::runtime::Handle, PathBuf)> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| Error::TorrentFailed {
            detail: format!("could not start torrent runtime: {e}"),
        })?;
    let handle = runtime.handle().clone();
    let dir = session_dir(infohash);
    std::fs::create_dir_all(&dir).map_err(|source| Error::Directory {
        path: dir.clone(),
        source,
    })?;
    restrict_dir_perms(&dir);
    Ok((runtime, handle, dir))
}

pub(super) async fn setup_session(input: SetupInput<'_>) -> Result<SetupArtifacts> {
    let session = create_engine_session(&input.setup_dir, &input.discovery, &input.magnet).await?;
    let probe = probe_torrent(&session, &input).await?;
    let description = describe_probe(&input, &probe)?;
    let media = select_media(&input, description)?;
    ensure_disk_space(&input.setup_dir, &media)?;
    let torrent = add_selected_torrent(&session, &input, probe, &media).await?;
    let SelectedMedia {
        chosen,
        subtitle,
        subtitle_pref,
    } = media;
    #[cfg(feature = "frontend-api")]
    let subtitle_lang = subtitle
        .as_ref()
        .and_then(|file| crate::embedded::subtitle::subtitle_lang_tag(&file.name));
    #[cfg(feature = "frontend-api")]
    let (subtitle_path, subtitle_error) =
        fetch_chosen_subtitle(Arc::clone(&torrent), subtitle, &input.setup_dir).await;
    #[cfg(not(feature = "frontend-api"))]
    let subtitle_path = fetch_chosen_subtitle(Arc::clone(&torrent), subtitle, &input.setup_dir)
        .await
        .0;
    Ok(SetupArtifacts {
        session,
        torrent,
        chosen,
        subtitle_path,
        subtitle_pref,
        #[cfg(feature = "frontend-api")]
        subtitle_lang,
        #[cfg(feature = "frontend-api")]
        subtitle_error,
    })
}

pub(super) fn ensure_disk_space(setup_dir: &Path, media: &SelectedMedia) -> Result<()> {
    let subtitle_len = media.subtitle.as_ref().map_or(0, |subtitle| subtitle.len);
    let required = crate::disk_space::required_bytes(media.chosen.len, subtitle_len);
    crate::disk_space::ensure_space_for(setup_dir, required)
}

pub(super) async fn create_engine_session(
    setup_dir: &Path,
    discovery: &TorrentDiscoveryConfig,
    magnet: &str,
) -> Result<Arc<librqbit::Session>> {
    let (options, port_path) = prepare_session_options(discovery, magnet);
    let session = librqbit::Session::new_with_opts(setup_dir.to_path_buf(), options)
        .await
        .map_err(|e| Error::TorrentFailed {
            detail: format!("torrent session failed: {e:#}"),
        })?;
    persist_bound_listen_port(port_path.as_deref(), &session);
    tracing::info!(
        mode = discovery.mode().as_str(),
        listen = ?session.listen_addr(),
        "embedded torrent discovery configuration"
    );
    Ok(session)
}

fn selected_file_ids(media: &SelectedMedia) -> Vec<usize> {
    let mut ids = vec![media.chosen.id];
    if let Some(subtitle) = &media.subtitle {
        ids.push(subtitle.id);
    }
    ids.sort_unstable();
    ids.dedup();
    ids
}

async fn add_selected_torrent(
    session: &Arc<librqbit::Session>,
    input: &SetupInput<'_>,
    probe: librqbit::ListOnlyResponse,
    media: &SelectedMedia,
) -> Result<Arc<librqbit::ManagedTorrent>> {
    let added = await_metadata(
        input.metadata_deadline,
        session.add_torrent(
            librqbit::AddTorrent::from_bytes(probe.torrent_bytes),
            Some(librqbit::AddTorrentOptions {
                only_files: Some(selected_file_ids(media)),
                ..add_options(input)
            }),
        ),
        |e| Error::TorrentFailed {
            detail: format!("could not add torrent: {e:#}"),
        },
    )
    .await?;
    let torrent = added.into_handle().ok_or_else(|| Error::TorrentFailed {
        detail: "torrent was not added as a managed torrent".to_string(),
    })?;
    await_metadata(
        input.metadata_deadline,
        torrent.wait_until_initialized(),
        |e| Error::TorrentFailed {
            detail: format!("torrent metadata failed: {e:#}"),
        },
    )
    .await?;
    Ok(torrent)
}

pub(super) fn start_server_and_session(
    resources: StartResources,
    artifacts: SetupArtifacts,
) -> Result<EmbeddedSession> {
    let StartResources {
        runtime,
        handle,
        dir,
        keep,
        vpn,
        vpn_protection,
    } = resources;
    #[cfg(feature = "frontend-api")]
    let SetupArtifacts {
        session,
        torrent,
        chosen,
        subtitle_path,
        subtitle_pref,
        subtitle_lang,
        subtitle_error,
    } = artifacts;
    #[cfg(not(feature = "frontend-api"))]
    let SetupArtifacts {
        session,
        torrent,
        chosen,
        subtitle_path,
        subtitle_pref,
    } = artifacts;
    let (url, server) = match start_range_server(&handle, &torrent, &chosen) {
        Ok(started) => started,
        Err(error) => {
            drop(torrent);
            stop_torrent_session(&handle, &session);
            drop(session);
            return Err(cleanup_failed_setup(runtime, handle, &dir, keep, error));
        }
    };

    Ok(EmbeddedSession {
        url,
        subtitle_path,
        #[cfg(feature = "frontend-api")]
        subtitle_lang,
        #[cfg(feature = "frontend-api")]
        subtitle_error,
        subtitle_pref,
        dir,
        keep,
        cleaned_up: false,
        runtime: Some(runtime),
        handle,
        session,
        #[cfg(feature = "frontend-api")]
        torrent,
        server: Some(server),
        vpn,
        vpn_protection,
    })
}

fn start_range_server(
    handle: &tokio::runtime::Handle,
    torrent: &Arc<librqbit::ManagedTorrent>,
    chosen: &TorrentFile,
) -> Result<(String, RangeServer)> {
    #[cfg(test)]
    if test_server_setup_failure() {
        return Err(Error::Io(std::io::Error::other(
            "injected range server setup failure",
        )));
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(Error::Io)?;
    let port = listener.local_addr().map_err(Error::Io)?.port();
    let filename = PathBuf::from(&chosen.name).file_name().map_or_else(
        || "media".to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let auth = RangeAuth::for_loopback_port(port)?;
    let url = auth.url(&filename);
    let limit = crate::media_limit::remote_video_limit();
    let budget = Arc::new(MediaByteBudget::new(limit));
    eprintln!("playr: streaming \"{filename}\" from the embedded torrent engine");
    let server = RangeServer::spawn(
        listener,
        RangeServerConfig {
            handle: handle.clone(),
            torrent: Arc::clone(torrent),
            file: ServedFile::new(chosen.id, chosen.len),
            auth: Arc::new(auth),
            budget,
        },
    )
    .map_err(Error::Io)?;
    Ok((url, server))
}
