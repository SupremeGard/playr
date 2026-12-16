//! Pre-player setup and subtitle download for embedded sessions.
//!
//! Builds the librqbit session, waits for metadata, chooses and gates the
//! file/subtitle, and binds the localhost range server; see
//! [`start_embedded`].

use std::net::SocketAddr;
use std::path::PathBuf;

use tracing::debug;

use super::super::magnet::parse_magnet;
use super::super::pick::{choose_file, chosen_file_blocked, FileChoiceError, TorrentFile};
use super::super::range::{serve_connection, CHUNK_BYTES};
use super::super::subtitle;
use super::super::subtitle_pick::{
    derive_subtitle_pref, pick_from_ranked, prompt_for_subtitle_pick, serve_subtitle_index,
    SubtitleChoiceSource,
};
use super::super::vpn::ensure_vpn;
use super::{
    restrict_dir_perms, session_dir, EmbeddedSession, MagnetPlayOptions, MAX_SUBTITLE_BYTES,
    METADATA_TIMEOUT_SECS, SUBTITLE_TIMEOUT_SECS,
};
use crate::error::{Error, Result};
use crate::player::Player;

/// Pre-player setup shared by player and serve modes: pass the
/// self-enforced VPN gate (issue #16), optionally ensure the player
/// is installed (skipped in serve mode, where no player launches),
/// build the runtime/session, add the torrent, wait
/// for metadata, choose the file, (player mode only) resolve and
/// download the subtitle, then bind the range-server listener and
/// spawn its accept thread. Returns with the server live; the caller
/// owns what happens next and must eventually call
/// [`EmbeddedSession::close`].
#[cfg(feature = "embedded-torrent")]
#[expect(
    clippy::too_many_lines,
    reason = "one linear setup flow: session setup, metadata wait, file/subtitle choice, range server"
)]
#[allow(
    clippy::too_many_arguments,
    reason = "playback choices threaded from the CLI alongside the shared setup switches"
)]
pub(super) fn start_embedded(
    magnet: &str,
    infohash: &str,
    opts: &MagnetPlayOptions<'_>,
    include_subtitles: bool,
    player: Option<&Player>,
) -> Result<EmbeddedSession> {
    use std::io::IsTerminal as _;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    let MagnetPlayOptions {
        season,
        episode,
        file_hint,
        sub_lang,
        sub_pick,
        keep,
        initial_peers,
        disable_dht,
        vpn_iface,
        allow_no_vpn,
        ..
    } = *opts;

    // Self-enforced fail-closed VPN gate (issue #16): every play/serve
    // path funnels through here (`play_magnet` via `play_embedded`,
    // `serve_magnet` directly), so no caller can add a torrent with
    // the VPN down by forgetting its own pre-check. Production
    // callers already checked; this re-check is a cheap interface
    // read (name + up-state) and is load-bearing for future callers.
    ensure_vpn(vpn_iface, allow_no_vpn)?;

    if let Some(player) = player {
        player.ensure_installed()?;
    }

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| Error::TorrentFailed {
            detail: format!("could not start torrent runtime: {e}"),
        })?;
    let handle = runtime.handle().clone();
    let dir = session_dir(infohash);
    std::fs::create_dir_all(&dir).map_err(|source| Error::TempDir {
        path: dir.clone(),
        source,
    })?;
    restrict_dir_perms(&dir);

    let magnet = magnet.to_string();
    // The torrent's overall name (`dn=`) for the moderation gate,
    // extracted before the magnet string moves into the setup future.
    let torrent_name = parse_magnet(&magnet).ok().and_then(|parsed| parsed.name);
    let setup_dir = dir.clone();
    // The interactive TTY picker exists only for the external-player
    // path; GUI serve (`player` is `None` with subtitles included)
    // must never block on a terminal prompt nobody can answer.
    let allow_picker = player.is_some();
    let (session, torrent, chosen, subtitle_path, subtitle_pref, subtitle_lang, subtitle_error) =
        handle.block_on(async move {
        // Residual (issue #12): pinned librqbit 8.1.1 cannot bind
        // peer traffic to a named interface or local IP — its
        // `SessionOptions` has no interface/bind/listen-IP field
        // (only timeouts via `peer_opts`, `listen_port_range`, and a
        // SOCKS proxy), its listener binds 0.0.0.0 when a port range
        // is set (unset here), and outgoing peers use an unbound
        // `TcpStream::connect`. So no binding is faked here: the
        // startup up-check in `ensure_vpn` is the whole gate, with
        // no mid-stream re-check. Closing this needs upstream
        // binding support or a pin change.
        let session = librqbit::Session::new_with_opts(
            setup_dir.clone(),
            librqbit::SessionOptions {
                persistence: None,
                disable_dht_persistence: true,
                disable_dht,
                ..Default::default()
            },
        )
        .await
        .map_err(|e| Error::TorrentFailed {
            detail: format!("torrent session failed: {e:#}"),
        })?;
        let added = session
            .add_torrent(
                librqbit::AddTorrent::from_url(magnet),
                Some(librqbit::AddTorrentOptions {
                    output_folder: Some(setup_dir.to_string_lossy().into_owned()),
                    overwrite: true,
                    initial_peers: initial_peers.map(<[SocketAddr]>::to_vec),
                    ..Default::default()
                }),
            )
            .await
            .map_err(|e| {
                // add_torrent parses the magnet internally; a failure
                // here on a pre-validated link is an engine failure.
                Error::TorrentFailed {
                    detail: format!("could not add torrent: {e:#}"),
                }
            })?;
        let torrent = added.into_handle().ok_or_else(|| Error::TorrentFailed {
            detail: "torrent was not added as a managed torrent".to_string(),
        })?;
        match tokio::time::timeout(
            Duration::from_secs(METADATA_TIMEOUT_SECS),
            torrent.wait_until_initialized(),
        )
        .await
        {
            Ok(Ok(())) => {}
            Ok(Err(e)) => {
                return Err(Error::TorrentFailed {
                    detail: format!("torrent metadata failed: {e:#}"),
                });
            }
            Err(_) => return Err(Error::TorrentMetadataTimeout),
        }
        let (files, internal_name): (Vec<TorrentFile>, Option<String>) = torrent
            .with_metadata(|meta| {
                (
                    meta.file_infos
                        .iter()
                        .enumerate()
                        .map(|(id, info)| TorrentFile {
                            id,
                            name: info.relative_filename.to_string_lossy().into_owned(),
                            len: info.len,
                        })
                        .collect(),
                    // The torrent root name from the metadata `info`
                    // dict (`TorrentMetadata::name`, librqbit 8.1.1
                    // `torrent_state/mod.rs`): the internal name the
                    // `dn=`-only gate never saw (issue #14). Preferring
                    // this over `ManagedTorrent::name()` keeps it
                    // distinct from the magnet `dn=` fallback.
                    meta.name.clone(),
                )
            })
            .map_err(|e| Error::TorrentFailed {
                detail: format!("could not list torrent files: {e:#}"),
            })?;
        // Trackers as the post-init handle exposes them
        // (`ManagedTorrentShared::trackers`, via `shared()`).
        // Residual (issue #14): for a magnet-resolved torrent this
        // set is exactly the magnet's `tr=` trackers — librqbit
        // builds it from `magnet.trackers` and synthesises the
        // `.torrent` bytes from the info dict plus those trackers.
        // The original torrent file's `announce`/`announce-list`
        // live *outside* the info dict, which is all a BEP9
        // metadata exchange transfers, and `TorrentMetaV1Info`
        // carries no tracker fields, so no other tracker list is
        // exposed after `wait_until_initialized`; checking this set
        // is the sound available scope.
        let mut trackers: Vec<String> = torrent
            .shared()
            .trackers
            .iter()
            .map(std::string::ToString::to_string)
            .collect();
        trackers.sort();
        let index = choose_file(&files, season, episode, file_hint).map_err(|error| match error {
            FileChoiceError::HintNotFound => Error::TorrentFileNotFound {
                // Invariant: HintNotFound is only returned for Some(hint).
                hint: file_hint.unwrap_or_default().to_string(),
            },
            FileChoiceError::NoPlayableFile => Error::TorrentNoPlayableFile,
        })?;
        debug!(file = %files[index].name, bytes = files[index].len, "torrent file chosen");
        // Strict playback gate: the chosen file (and the torrent's
        // overall `dn=` name, its internal metadata root name, and
        // its trackers — issue #14) must pass the adult-content
        // filter before anything is served or handed to a player.
        // This is the last line of defense for magnet playback —
        // the caller treats the error as a failed copy and tries
        // the next hit. (Residual: this gate can only run here,
        // after the metadata fetch behind the startup VPN gate —
        // the post-contact nature is inherent to checking
        // metadata-derived inputs.)
        if chosen_file_blocked(
            &files[index].name,
            torrent_name.as_deref(),
            internal_name.as_deref(),
            &trackers,
            None,
        ) {
            return Err(Error::ModerationBlocked {
                detail: files[index].name.clone(),
            });
        }
        // Subtitles: resolved when the caller asks for them —
        // player mode always, GUI serve mode via
        // `serve_magnet_subtitled`, CLI serve mode never (no player
        // consumes a subtitle file there). Explicit --sub-pick wins,
        // then (external-player path only) the interactive TTY
        // picker, then the safety-gated automatic winner. Unlike the
        // download below this resolution is not best-effort: an
        // out-of-range --sub-pick is a usage error.
        let (subtitle, subtitle_pref, subtitle_lang) = if include_subtitles {
            let ranked =
                subtitle::ranked_subtitle_candidates(&files, &files[index].name, sub_lang);
            let (subtitle_index, source) = match sub_pick {
                Some(_) => (pick_from_ranked(&ranked, sub_pick)?, SubtitleChoiceSource::ExplicitPick),
                None if allow_picker && ranked.len() > 1 && std::io::stdin().is_terminal() => (
                    prompt_for_subtitle_pick(
                        &files,
                        &ranked,
                        subtitle::choose_subtitle(&files, &files[index].name, sub_lang),
                    ),
                    SubtitleChoiceSource::Picker,
                ),
                None => (
                    // Safety-gated automatic winner (also the GUI
                    // serve resolution: `serve_subtitle_index` with
                    // no pick): never the raw ranked head
                    // (manual-only tiers must not be silently
                    // attached).
                    serve_subtitle_index(&files, &files[index].name, sub_lang, sub_pick)?,
                    if sub_lang.is_some() {
                        SubtitleChoiceSource::SubLangOnly
                    } else {
                        SubtitleChoiceSource::Automatic
                    },
                ),
            };
            let subtitle_pref = derive_subtitle_pref(&files, subtitle_index, source, sub_lang);
            let subtitle_lang = subtitle_index
                .and_then(|sub_index| subtitle::subtitle_lang_tag(&files[sub_index].name));
            (
                subtitle_index.map(|sub_index| files[sub_index].clone()),
                subtitle_pref,
                subtitle_lang,
            )
        } else {
            (None, None, None)
        };
        // Subtitle gate (issue #14): the chosen subtitle is only
        // known after the resolution above (explicit pick / picker /
        // automatic winner), so it is checked here — the same gate
        // and error shape as the video file — before any download.
        // An explicit pick/picker choice of an adult-named subtitle
        // refuses playback rather than being handed to the player.
        if let Some(subtitle_file) = &subtitle {
            if chosen_file_blocked(
                &files[index].name,
                torrent_name.as_deref(),
                internal_name.as_deref(),
                &trackers,
                Some(&subtitle_file.name),
            ) {
                return Err(Error::ModerationBlocked {
                    detail: subtitle_file.name.clone(),
                });
            }
        }
        let chosen = files
            .into_iter()
            .nth(index)
            .ok_or_else(|| Error::TorrentFailed {
                detail: "chosen torrent file vanished from the file list".to_string(),
            })?;
        let (subtitle_path, subtitle_error) = match subtitle {
            Some(subtitle) => {
                debug!(file = %subtitle.name, bytes = subtitle.len, "torrent subtitle chosen");
                // Bounded: a piece-starved subtitle must not delay playback
                // forever; on timeout we simply play without it.
                match tokio::time::timeout(
                    Duration::from_secs(SUBTITLE_TIMEOUT_SECS),
                    download_subtitle(torrent.clone(), &subtitle, &setup_dir),
                )
                .await
                {
                    Ok(Some(path)) => (Some(path), None),
                    Ok(None) => (
                        None,
                        Some(format!(
                            "subtitle {} could not be downloaded; playing without it",
                            subtitle.name
                        )),
                    ),
                    Err(_) => {
                        debug!(file = %subtitle.name, secs = SUBTITLE_TIMEOUT_SECS, "subtitle download timed out; playing without it");
                        (
                            None,
                            Some(format!(
                                "subtitle {} timed out after {SUBTITLE_TIMEOUT_SECS}s; playing without it",
                                subtitle.name
                            )),
                        )
                    }
                }
            }
            None => (None, None),
        };
        Ok((
            session,
            torrent,
            chosen,
            subtitle_path,
            subtitle_pref,
            subtitle_lang,
            subtitle_error,
        ))
    })?;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(Error::Io)?;
    listener.set_nonblocking(true).map_err(Error::Io)?;
    let port = listener.local_addr().map_err(Error::Io)?.port();
    let filename = PathBuf::from(&chosen.name).file_name().map_or_else(
        || "media".to_string(),
        |name| name.to_string_lossy().into_owned(),
    );
    let url = format!(
        "http://127.0.0.1:{port}/{}",
        crate::search::percent_encode(&filename, false)
    );
    eprintln!("playr: streaming \"{filename}\" from the embedded torrent engine");

    let shutdown = Arc::new(AtomicBool::new(false));
    let server = {
        let shutdown = Arc::clone(&shutdown);
        let handle = handle.clone();
        let torrent = Arc::clone(&torrent);
        let file_id = chosen.id;
        let file_len = chosen.len;
        std::thread::spawn(move || {
            while !shutdown.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let handle = handle.clone();
                        let torrent = Arc::clone(&torrent);
                        std::thread::spawn(move || {
                            serve_connection(stream, &handle, &torrent, file_id, file_len);
                        });
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(50));
                    }
                    Err(e) => {
                        debug!(%e, "torrent range server accept failed");
                        break;
                    }
                }
            }
        })
    };

    Ok(EmbeddedSession {
        url,
        subtitle_path,
        subtitle_lang,
        subtitle_error,
        subtitle_pref,
        dir,
        keep,
        _runtime: runtime,
        handle,
        session,
        torrent,
        shutdown,
        server: Some(server),
    })
}

/// Download one subtitle file in full, via a fresh managed-torrent
/// stream (as in [`serve_connection`]), to `dir/subtitle.<ext>`.
/// Capped at [`MAX_SUBTITLE_BYTES`]; every failure is `debug!`-logged
/// and yields `None` so playback continues without subtitles.
#[cfg(feature = "embedded-torrent")]
async fn download_subtitle(
    // `stream()` takes the `Arc` by value, like `serve_connection`.
    torrent: std::sync::Arc<librqbit::ManagedTorrent>,
    subtitle: &TorrentFile,
    dir: &std::path::Path,
) -> Option<PathBuf> {
    use tokio::io::AsyncReadExt as _;

    if subtitle.len > MAX_SUBTITLE_BYTES {
        debug!(
            file = %subtitle.name,
            bytes = subtitle.len,
            cap = MAX_SUBTITLE_BYTES,
            "subtitle exceeds size cap; playing without it"
        );
        return None;
    }
    let mut stream = match torrent.stream(subtitle.id) {
        Ok(stream) => stream,
        Err(error) => {
            debug!(%error, file = %subtitle.name, "could not open subtitle stream; playing without it");
            return None;
        }
    };
    let mut bytes: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; CHUNK_BYTES];
    loop {
        // Stop one byte past the cap so an oversized/misreported
        // stream is detected rather than trusted.
        let budget = (MAX_SUBTITLE_BYTES + 1).saturating_sub(bytes.len() as u64);
        if budget == 0 {
            break;
        }
        let want = usize::try_from(budget.min(chunk.len() as u64)).unwrap_or(chunk.len());
        match stream.read(&mut chunk[..want]).await {
            Ok(0) => break,
            Ok(n) => bytes.extend_from_slice(&chunk[..n]),
            Err(error) => {
                debug!(%error, file = %subtitle.name, "subtitle download failed; playing without it");
                return None;
            }
        }
    }
    if bytes.len() as u64 > MAX_SUBTITLE_BYTES {
        debug!(
            file = %subtitle.name,
            bytes = bytes.len(),
            cap = MAX_SUBTITLE_BYTES,
            "subtitle exceeds size cap; playing without it"
        );
        return None;
    }
    let path = dir.join(format!(
        "subtitle.{}",
        subtitle::subtitle_extension(&subtitle.name)
    ));
    match tokio::fs::write(&path, &bytes).await {
        Ok(()) => {
            debug!(path = %path.display(), bytes = bytes.len(), "subtitle downloaded");
            Some(path)
        }
        Err(error) => {
            debug!(%error, path = %path.display(), "could not write subtitle; playing without it");
            None
        }
    }
}
