use std::time::{Duration, Instant};

use super::helpers::file_choice_error;
use super::setup::{ensure_preflight, torrent_rate_limits};
use super::{TestMetadataTimeout, start_embedded};
use crate::embedded::pick::FileChoiceError;
use crate::embedded::session::{
    GUI_STREAM_DOWNLOAD_LIMIT_BPS, GUI_STREAM_UPLOAD_LIMIT_BPS, MagnetPlayOptions,
};
use crate::embedded::{VpnPolicy, VpnProtection};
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
        discovery: crate::embedded::TorrentDiscoveryConfig::local(),
        download_limit_bps: None,
        upload_limit_bps: None,
        vpn_iface: None,
        vpn_policy: VpnPolicy::AllowNoVpn,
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

#[test]
fn metadata_poll_uses_injected_clock_and_cancel_precedence() {
    use super::helpers::{METADATA_POLL_INTERVAL, MetadataPoll, metadata_poll};

    let now = Instant::now();
    let deadline = now + Duration::from_secs(300);
    assert_eq!(
        metadata_poll(now, deadline, false),
        MetadataPoll::Wait(METADATA_POLL_INTERVAL)
    );
    assert_eq!(
        metadata_poll(
            deadline
                .checked_sub(Duration::from_millis(5))
                .expect("deadline minus 5ms"),
            deadline,
            false,
        ),
        MetadataPoll::Wait(Duration::from_millis(5))
    );
    assert_eq!(
        metadata_poll(deadline, deadline, false),
        MetadataPoll::TimedOut
    );
    assert_eq!(
        metadata_poll(deadline + Duration::from_secs(1), deadline, false),
        MetadataPoll::TimedOut
    );
    assert_eq!(metadata_poll(now, deadline, true), MetadataPoll::Cancelled);
    assert_eq!(
        metadata_poll(deadline, deadline, true),
        MetadataPoll::Cancelled
    );
    assert_eq!(crate::embedded::session::METADATA_TIMEOUT_SECS, 300);
}

#[test]
fn local_mode_dead_magnet_with_public_tracker_times_out_without_state_files() {
    use crate::embedded::{DiscoveryMode, TorrentDiscoveryConfig};

    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let infohash = format!("{:08x}{:032x}", std::process::id(), nanos);
    let magnet = format!(
        "magnet:?xt=urn:btih:{infohash}&tr=udp%3A%2F%2Ftracker.example.invalid%3A1337%2Fannounce"
    );
    let state = tempfile::tempdir().expect("state dir");
    let dead_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind dead peer");
    dead_listener
        .set_nonblocking(true)
        .expect("nonblocking dead peer");
    let dead_peer = dead_listener.local_addr().expect("dead peer addr");
    let stop_peer = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stop_thread = std::sync::Arc::clone(&stop_peer);
    let peer_thread = std::thread::spawn(move || {
        let mut open = Vec::new();
        while !stop_thread.load(std::sync::atomic::Ordering::Relaxed) {
            match dead_listener.accept() {
                Ok((stream, _)) => open.push(stream),
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
        drop(open);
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
        discovery: TorrentDiscoveryConfig::for_mode(
            DiscoveryMode::Local,
            Some(state.path().to_path_buf()),
        ),
        download_limit_bps: None,
        upload_limit_bps: None,
        vpn_iface: None,
        vpn_policy: VpnPolicy::AllowNoVpn,
    };
    let started = Instant::now();
    let timeout = TestMetadataTimeout::set(120);
    let result = start_embedded(&magnet, &infohash, &options, false, None);
    drop(timeout);
    stop_peer.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = peer_thread.join();
    let error = match result {
        Err(error) => error,
        Ok(session) => {
            session.close();
            panic!("local dead magnet must time out, got a session");
        }
    };
    assert!(
        matches!(error, Error::TorrentMetadataTimeout),
        "expected TorrentMetadataTimeout, got {error:?}"
    );
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "local metadata timeout took {:?}",
        started.elapsed()
    );
    assert_eq!(
        std::fs::read_dir(state.path()).expect("read state").count(),
        0,
        "local mode must not write DHT or listen-port state"
    );
    assert!(!state.path().join("dht.json").exists());
    assert!(!state.path().join("torrent-network.json").exists());
}

fn preflight_options(policy: VpnPolicy) -> MagnetPlayOptions<'static> {
    MagnetPlayOptions {
        player_args: &[],
        audio: crate::player::Audio::WithVideo,
        season: None,
        episode: None,
        file_hint: None,
        sub_lang: None,
        sub_pick: None,
        keep: false,
        start_secs: None,
        initial_peers: None,
        discovery: crate::embedded::TorrentDiscoveryConfig::local(),
        download_limit_bps: None,
        upload_limit_bps: None,
        vpn_iface: Some("tun0"),
        vpn_policy: policy,
    }
}

#[test]
fn required_policy_blocks_playback_preflight_without_vpn_and_on_probe_failure() {
    let disconnected = crate::embedded::TestVpnGate::disconnected();
    let error = ensure_preflight(&preflight_options(VpnPolicy::Required), None)
        .expect_err("Required must refuse playback without a VPN");
    assert!(
        matches!(error, Error::TorrentVpnDown { ref wanted } if wanted == "tun0"),
        "{error:?}"
    );
    drop(disconnected);

    let probe_failure = crate::embedded::TestVpnGate::connected();
    probe_failure.set_probe_failure();
    let error = ensure_preflight(&preflight_options(VpnPolicy::Required), None)
        .expect_err("Required must fail closed on probe failure");
    assert!(
        matches!(error, Error::TorrentVpnNotRouted { ref detail } if detail.contains("probe failure")),
        "{error:?}"
    );
    drop(probe_failure);
}

#[test]
fn required_start_embedded_blocks_playback_without_vpn_before_engine_setup() {
    let gate = crate::embedded::TestVpnGate::disconnected();
    let magnet = "magnet:?xt=urn:btih:0000000000000000000000000000000000000000";
    let error = match start_embedded(
        magnet,
        "0000000000000000000000000000000000000000",
        &preflight_options(VpnPolicy::Required),
        false,
        None,
    ) {
        Err(error) => error,
        Ok(session) => {
            session.close();
            panic!("Required must block playback before engine setup");
        }
    };
    assert!(
        matches!(error, Error::TorrentVpnDown { ref wanted } if wanted == "tun0"),
        "{error:?}"
    );
    drop(gate);
}

#[test]
fn allow_no_vpn_preflight_resolves_unprotected_or_protected_once() {
    let disconnected = crate::embedded::TestVpnGate::disconnected();
    assert_eq!(
        ensure_preflight(&preflight_options(VpnPolicy::AllowNoVpn), None)
            .expect("AllowNoVpn starts without a VPN"),
        VpnProtection::Unprotected
    );
    drop(disconnected);

    let probe_failure = crate::embedded::TestVpnGate::probe_failure();
    assert_eq!(
        ensure_preflight(&preflight_options(VpnPolicy::AllowNoVpn), None)
            .expect("AllowNoVpn resolves probe failure as unprotected"),
        VpnProtection::Unprotected
    );
    drop(probe_failure);

    let connected = crate::embedded::TestVpnGate::connected();
    assert_eq!(
        ensure_preflight(&preflight_options(VpnPolicy::AllowNoVpn), None)
            .expect("AllowNoVpn uses a detected VPN"),
        VpnProtection::Protected {
            interface: "tun0".to_string()
        }
    );
    drop(connected);
}

#[test]
fn probe_magnet_public_appends_fallback_and_local_strips_public_trackers() {
    use super::setup::SetupInput;
    use crate::embedded::{DiscoveryMode, TorrentDiscoveryConfig};
    use crate::torrent::trackers::magnet_trackers;

    let magnet = "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Movie&t%72=udp%3A%2F%2Ftracker.example.com%3A1337%2Fannounce&%74%72=http%3A%2F%2F127.0.0.1%3A8080%2Fannounce";
    let public_opts = MagnetPlayOptions {
        player_args: &[],
        audio: crate::player::Audio::WithVideo,
        season: None,
        episode: None,
        file_hint: None,
        sub_lang: None,
        sub_pick: None,
        keep: false,
        start_secs: None,
        initial_peers: None,
        discovery: TorrentDiscoveryConfig::public_in("/tmp/playr-test-state"),
        download_limit_bps: None,
        upload_limit_bps: None,
        vpn_iface: None,
        vpn_policy: VpnPolicy::AllowNoVpn,
    };
    let public_input = SetupInput::new(
        magnet,
        &public_opts,
        std::path::PathBuf::from("/tmp/out"),
        false,
        false,
    );
    let public_trackers = magnet_trackers(&public_input.probe_magnet);
    assert!(
        public_trackers
            .iter()
            .any(|tracker| tracker == "udp://tracker.example.com:1337/announce")
    );
    for fallback in crate::torrent::trackers::fallback_trackers() {
        assert!(
            public_trackers.iter().any(|tracker| tracker == fallback),
            "public probe missing fallback {fallback}: {public_trackers:?}"
        );
    }

    let local_opts = MagnetPlayOptions {
        discovery: TorrentDiscoveryConfig::for_mode(DiscoveryMode::Local, None),
        ..public_opts
    };
    let local_input = SetupInput::new(
        magnet,
        &local_opts,
        std::path::PathBuf::from("/tmp/out"),
        false,
        false,
    );
    assert_eq!(
        magnet_trackers(&local_input.probe_magnet),
        vec!["http://127.0.0.1:8080/announce"]
    );
    assert!(
        !local_input.probe_magnet.contains("tracker.example.com"),
        "{}",
        local_input.probe_magnet
    );
}
