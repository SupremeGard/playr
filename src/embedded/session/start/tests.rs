use std::time::{Duration, Instant};

use super::helpers::file_choice_error;
use super::setup::torrent_rate_limits;
use super::{TestMetadataTimeout, start_embedded};
use crate::embedded::VpnPolicy;
use crate::embedded::pick::FileChoiceError;
use crate::embedded::session::{
    GUI_STREAM_DOWNLOAD_LIMIT_BPS, GUI_STREAM_UPLOAD_LIMIT_BPS, MagnetPlayOptions,
};
use crate::error::Error;
use crate::media_limit::{MAX_REMOTE_VIDEO_BYTES, TestRemoteVideoLimit};

#[test]
fn torrent_rate_limits_map_gui_caps_and_ignore_zero() {
    let gui = torrent_rate_limits(
        Some(GUI_STREAM_DOWNLOAD_LIMIT_BPS),
        Some(GUI_STREAM_UPLOAD_LIMIT_BPS),
    );
    assert_eq!(
        gui.download_bps.map(std::num::NonZeroU32::get),
        Some(GUI_STREAM_DOWNLOAD_LIMIT_BPS)
    );
    assert_eq!(
        gui.upload_bps.map(std::num::NonZeroU32::get),
        Some(GUI_STREAM_UPLOAD_LIMIT_BPS)
    );
    let zero = torrent_rate_limits(Some(0), Some(0));
    assert!(zero.download_bps.is_none() && zero.upload_bps.is_none());
    let unlimited = torrent_rate_limits(None, None);
    assert!(unlimited.download_bps.is_none() && unlimited.upload_bps.is_none());
}

#[test]
fn too_large_file_choice_maps_to_structured_remote_video_error() {
    let error = file_choice_error(
        FileChoiceError::TooLarge {
            name: "Movie.mkv".to_string(),
            bytes: 2_000,
        },
        None,
        None,
        None,
    );
    match &error {
        Error::RemoteVideoTooLarge {
            file,
            bytes,
            limit_bytes,
        } => {
            assert_eq!(file, "Movie.mkv");
            assert_eq!(*bytes, 2_000);
            assert_eq!(*limit_bytes, MAX_REMOTE_VIDEO_BYTES);
        }
        other => panic!("expected RemoteVideoTooLarge, got {other:?}"),
    }
    assert!(!error.is_usage());
    assert_eq!(error.exit_code(), std::process::ExitCode::from(1));

    let cap = TestRemoteVideoLimit::set(1_000);
    let error = file_choice_error(
        FileChoiceError::TooLarge {
            name: "Movie.mkv".to_string(),
            bytes: 2_000,
        },
        None,
        None,
        None,
    );
    drop(cap);
    assert!(
        matches!(
            error,
            Error::RemoteVideoTooLarge {
                limit_bytes: 1_000,
                ..
            }
        ),
        "{error:?}"
    );
}

#[test]
fn dead_magnet_metadata_wait_times_out_bounded_and_cleans_session_dir() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let infohash = format!("{:08x}{:032x}", std::process::id(), nanos);
    let magnet = format!("magnet:?xt=urn:btih:{infohash}");
    let dead_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind ephemeral port");
    dead_listener
        .set_nonblocking(true)
        .expect("nonblocking peer listener");
    let dead_peer = dead_listener.local_addr().expect("ephemeral addr");
    let stop_peer = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_peer_thread = std::sync::Arc::clone(&stop_peer);
    let peer_thread = std::thread::spawn(move || {
        let mut open_connections = Vec::new();
        while !stop_peer_thread.load(std::sync::atomic::Ordering::Relaxed) {
            match dead_listener.accept() {
                Ok((stream, _)) => open_connections.push(stream),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
        drop(open_connections);
    });
    let initial_peers = [dead_peer];
    let options = MagnetPlayOptions {
        player_args: &[],
        audio: crate::player::Audio::WithVideo,
        season: None,
        episode: None,
        file_hint: None,
        sub_lang: None,
        sub_pick: None,
        keep: false,
        start_secs: None,
        initial_peers: Some(&initial_peers),
        disable_dht: true,
        download_limit_bps: None,
        upload_limit_bps: None,
        vpn_iface: None,
        vpn_policy: VpnPolicy::AllowAbsent,
    };
    let started = Instant::now();
    let short_timeout = TestMetadataTimeout::set(150);
    let result = start_embedded(&magnet, &infohash, &options, false, None);
    drop(short_timeout);
    stop_peer.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = peer_thread.join();
    let error = match result {
        Err(error) => error,
        Ok(session) => {
            session.close();
            panic!("dead magnet must fail with TorrentMetadataTimeout, got a session");
        }
    };
    assert!(
        matches!(error, Error::TorrentMetadataTimeout),
        "dead magnet must fail with TorrentMetadataTimeout, got: {error}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "metadata timeout must be bounded, took {:?}",
        started.elapsed()
    );
    let root = std::env::temp_dir().join("playr-torrent");
    let leftovers: Vec<_> = std::fs::read_dir(&root).map_or_default(|entries| {
        entries
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(&infohash))
            .collect()
    });
    assert!(
        leftovers.is_empty(),
        "timed-out metadata setup must clean its session dir: {leftovers:?}"
    );
}
