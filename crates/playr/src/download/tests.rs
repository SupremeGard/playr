use super::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[cfg(feature = "embedded-torrent")]
#[test]
fn delta_bps_converts_byte_deltas_to_whole_bytes_per_second() {
    assert_eq!(delta_bps(0, Duration::from_secs(1)), 0);
    assert_eq!(delta_bps(0, Duration::ZERO), 0);
    assert_eq!(delta_bps(1_000, Duration::from_secs(1)), 1_000);
    assert_eq!(delta_bps(3, Duration::from_secs(2)), 1);
    assert_eq!(delta_bps(1_500, Duration::from_millis(500)), 3_000);
    assert_eq!(delta_bps(1, Duration::ZERO), 1_000_000_000);
    assert_eq!(delta_bps(u64::MAX, Duration::from_nanos(1)), u64::MAX);
}

fn wait_for_progress(
    mut progress: impl FnMut() -> DownloadProgress,
    timeout: Duration,
    done: impl Fn(&DownloadProgress) -> bool,
) -> (DownloadProgress, Vec<DownloadProgress>) {
    let deadline = Instant::now() + timeout;
    let mut snapshots = Vec::new();
    let mut last: Option<DownloadProgress> = None;
    loop {
        let current = progress();
        if last.as_ref() != Some(&current) {
            snapshots.push(current.clone());
            last = Some(current.clone());
        }
        if done(&current) {
            return (current, snapshots);
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for progress; last={current:?}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(feature = "embedded-torrent")]
fn collect_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.is_file() {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

#[cfg(feature = "embedded-torrent")]
mod torrent_tests {
    use super::*;
    use std::collections::HashSet;
    use std::io::{Read as _, Write as _};
    use std::net::{SocketAddr, TcpListener};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use crate::embedded::{DiscoveryMode, TorrentDiscoveryConfig};
    use crate::error::Error;

    const PIECE_LENGTH: u32 = 16 * 1024;

    struct Seeder {
        runtime: tokio::runtime::Runtime,
        session: Arc<librqbit::Session>,
        _seeded: Arc<librqbit::ManagedTorrent>,
        addr: SocketAddr,
        magnet: String,
    }

    impl Seeder {
        fn start(root: &Path, source: &Path) -> Self {
            Self::start_with_trackers(root, source, &[])
        }

        fn start_with_trackers(root: &Path, source: &Path, trackers: &[String]) -> Self {
            let output_folder = if source.is_dir() {
                source.to_path_buf()
            } else {
                source.parent().expect("source parent").to_path_buf()
            };
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("seeder runtime");
            let (session, seeded, addr, magnet) = runtime.block_on(async {
                let created = librqbit::create_torrent(
                    source,
                    librqbit::CreateTorrentOptions {
                        piece_length: Some(PIECE_LENGTH),
                        trackers: trackers.to_vec(),
                        ..Default::default()
                    },
                    &librqbit::spawn_utils::BlockingSpawner::new(1),
                )
                .await
                .expect("create torrent");
                let torrent_bytes = created.as_bytes().expect("torrent bytes");
                let infohash = created.info_hash().as_string();
                let session = librqbit::Session::new_with_opts(
                    root.join("seeder-session"),
                    librqbit::SessionOptions {
                        dht: None,
                        disable_trackers: trackers.is_empty(),
                        disable_local_service_discovery: true,
                        ipv4_only: true,
                        listen: Some(librqbit::ListenerOptions {
                            mode: librqbit::ListenerMode::TcpOnly,
                            listen_addr: SocketAddr::from(([0, 0, 0, 0], 0)),
                            ipv4_only: true,
                            ..Default::default()
                        }),
                        ..Default::default()
                    },
                )
                .await
                .expect("seeder session");
                let handle = session
                    .add_torrent(
                        librqbit::AddTorrent::TorrentFileBytes(torrent_bytes),
                        Some(librqbit::AddTorrentOptions {
                            output_folder: Some(output_folder.to_string_lossy().into_owned()),
                            overwrite: true,
                            ..Default::default()
                        }),
                    )
                    .await
                    .expect("seed torrent")
                    .into_handle()
                    .expect("seed handle");
                handle
                    .wait_until_initialized()
                    .await
                    .expect("seeder initialized");
                let bound = session.listen_addr().expect("seeder listen addr");
                let addr = SocketAddr::from(([127, 0, 0, 1], bound.port()));
                let magnet = format!("magnet:?xt=urn:btih:{infohash}");
                (session, handle, addr, magnet)
            });
            Self {
                runtime,
                session,
                _seeded: seeded,
                addr,
                magnet,
            }
        }

        fn stop(&self) {
            self.runtime.block_on(async {
                self.session.stop().await;
            });
        }
    }

    fn download_options(output_dir: &Path) -> TorrentDownloadOptions<'_> {
        TorrentDownloadOptions {
            output_dir,
            season: None,
            episode: None,
            file_hint: None,
            initial_peers: None,
            discovery: TorrentDiscoveryConfig::local(),
            vpn_iface: None,
            vpn_policy: VpnPolicy::AllowNoVpn,
            download_limit_bps: None,
            upload_limit_bps: None,
        }
    }

    #[test]
    fn torrent_download_completes_multi_file_layout_and_skips_unselected_files() {
        let root = tempfile::tempdir().expect("tempdir");
        let content = root.path().join("content");
        let season_dir = content.join("Show").join("Season 1");
        std::fs::create_dir_all(&season_dir).expect("season dir");
        let video = vec![0x5a_u8; 32 * 1024];
        std::fs::write(season_dir.join("Show.S01E01.mkv"), &video).expect("write video");
        std::fs::write(season_dir.join("Show.S01E01.en.srt"), "subtitle").expect("write sub");
        std::fs::write(season_dir.join("Show.S01E02.mkv"), vec![0x33_u8; 24 * 1024])
            .expect("write other episode");

        let seeder = Seeder::start(root.path(), &content);
        let output_dir = root.path().join("download");
        let options = TorrentDownloadOptions {
            output_dir: &output_dir,
            season: Some(1),
            episode: Some(1),
            initial_peers: Some(std::slice::from_ref(&seeder.addr)),
            ..download_options(&output_dir)
        };
        let handle: TorrentDownloadHandle =
            start_torrent_download(&seeder.magnet, &options).expect("start download");
        let (progress, _) = wait_for_progress(
            || handle.progress(),
            Duration::from_secs(10),
            |progress| {
                matches!(
                    progress.state,
                    DownloadState::Completed | DownloadState::Failed | DownloadState::Cancelled
                )
            },
        );
        assert_eq!(progress.state, DownloadState::Completed, "{progress:?}");
        let expected = output_dir.join("Show/Season 1/Show.S01E01.mkv");
        assert_eq!(progress.file_path.as_deref(), Some(expected.as_path()));
        assert!(
            expected.is_file(),
            "expected video file at {}",
            expected.display()
        );
        assert_eq!(std::fs::read(&expected).expect("read video"), video);
        assert!(
            progress.total_bytes >= video.len() as u64,
            "selected piece total must cover the video: {progress:?}"
        );
        assert_eq!(progress.progress_bytes, progress.total_bytes);
        assert_eq!(
            collect_files(&output_dir),
            vec![expected],
            "only the selected video may remain in the output directory"
        );
        seeder.stop();
    }

    #[test]
    fn torrent_download_completes_single_file_layout() {
        let root = tempfile::tempdir().expect("tempdir");
        let source_dir = root.path().join("seed");
        std::fs::create_dir_all(&source_dir).expect("seed dir");
        let source_file = source_dir.join("Movie.mkv");
        let video = vec![0x6b_u8; 24 * 1024];
        std::fs::write(&source_file, &video).expect("write video");

        let seeder = Seeder::start(root.path(), &source_file);
        let output_dir = root.path().join("download");
        let options = TorrentDownloadOptions {
            initial_peers: Some(std::slice::from_ref(&seeder.addr)),
            ..download_options(&output_dir)
        };
        let handle = start_torrent_download(&seeder.magnet, &options).expect("start download");
        let (progress, _) = wait_for_progress(
            || handle.progress(),
            Duration::from_secs(10),
            |progress| {
                matches!(
                    progress.state,
                    DownloadState::Completed | DownloadState::Failed | DownloadState::Cancelled
                )
            },
        );
        assert_eq!(progress.state, DownloadState::Completed, "{progress:?}");
        let expected = output_dir.join("Movie.mkv");
        assert_eq!(progress.file_path.as_deref(), Some(expected.as_path()));
        assert_eq!(progress.file_index, Some(0));
        assert_eq!(progress.file_len, Some(video.len() as u64));
        assert_eq!(std::fs::read(&expected).expect("read video"), video);
        assert_eq!(collect_files(&output_dir), vec![expected]);
        seeder.stop();
    }

    #[test]
    fn torrent_download_pauses_and_resumes() {
        let root = tempfile::tempdir().expect("tempdir");
        let source_dir = root.path().join("seed");
        std::fs::create_dir_all(&source_dir).expect("seed dir");
        let source_file = source_dir.join("Paused.mkv");
        let video = vec![0x42_u8; 64 * 1024];
        std::fs::write(&source_file, &video).expect("write video");

        let seeder = Seeder::start(root.path(), &source_file);
        let output_dir = root.path().join("download");
        let options = TorrentDownloadOptions {
            output_dir: &output_dir,
            download_limit_bps: Some(32 * 1024),
            initial_peers: Some(std::slice::from_ref(&seeder.addr)),
            ..download_options(&output_dir)
        };
        let handle = start_torrent_download(&seeder.magnet, &options).expect("start download");
        wait_for_progress(
            || handle.progress(),
            Duration::from_secs(5),
            |progress| progress.state == DownloadState::Downloading && progress.progress_bytes > 0,
        );
        handle.pause();
        let (paused, _) = wait_for_progress(
            || handle.progress(),
            Duration::from_secs(5),
            |progress| progress.state == DownloadState::Paused,
        );
        assert!(paused.progress_bytes > 0, "{paused:?}");
        std::thread::sleep(Duration::from_millis(200));
        let still_paused = handle.progress();
        assert_eq!(still_paused.state, DownloadState::Paused);
        assert_eq!(
            still_paused.progress_bytes, paused.progress_bytes,
            "paused torrent must stop transferring bytes"
        );
        handle.resume();
        let (progress, _) = wait_for_progress(
            || handle.progress(),
            Duration::from_secs(15),
            |progress| {
                matches!(
                    progress.state,
                    DownloadState::Completed | DownloadState::Failed | DownloadState::Cancelled
                )
            },
        );
        assert_eq!(progress.state, DownloadState::Completed, "{progress:?}");
        let expected = output_dir.join("Paused.mkv");
        assert_eq!(std::fs::read(&expected).expect("read video"), video);
        seeder.stop();
    }

    #[test]
    fn torrent_download_stop_preserving_files_marks_stopped_and_preserves_partial() {
        let root = tempfile::tempdir().expect("tempdir");
        let source_dir = root.path().join("seed");
        std::fs::create_dir_all(&source_dir).expect("seed dir");
        let source_file = source_dir.join("Stopped.mkv");
        let video = vec![0x42_u8; 128 * 1024];
        std::fs::write(&source_file, &video).expect("write video");

        let seeder = Seeder::start(root.path(), &source_file);
        let output_dir = root.path().join("download");
        let options = TorrentDownloadOptions {
            output_dir: &output_dir,
            download_limit_bps: Some(16 * 1024),
            initial_peers: Some(std::slice::from_ref(&seeder.addr)),
            ..download_options(&output_dir)
        };
        let handle = start_torrent_download(&seeder.magnet, &options).expect("start download");
        wait_for_progress(
            || handle.progress(),
            Duration::from_secs(5),
            |progress| progress.state == DownloadState::Downloading && progress.progress_bytes > 0,
        );
        handle.stop_preserving_files();
        let progress = handle.progress();
        assert_eq!(progress.state, DownloadState::Stopped, "{progress:?}");
        assert_eq!(progress.download_bps, 0);
        assert_eq!(progress.upload_bps, 0);
        assert_eq!(progress.peers, None);
        assert_eq!(progress.error, None);
        let expected = output_dir.join("Stopped.mkv");
        assert!(
            expected.is_file(),
            "stopped download preserves partial file"
        );
        assert!(
            std::fs::metadata(&expected)
                .expect("partial metadata")
                .len()
                > 0
        );
        seeder.stop();
    }

    #[test]
    fn mark_stopped_sets_terminal_state_and_clears_active_flags() {
        let shared = DownloadShared::new();
        shared.set_seed_after_complete(true);
        shared.request_stop_seeding();
        shared.set_paused(true);
        shared.update_while_active(|progress| {
            progress.state = DownloadState::Seeding;
            progress.download_bps = 99;
            progress.upload_bps = 77;
            progress.peers = Some(3);
            progress.error = Some("stale".to_string());
        });
        shared.mark_stopped();
        let progress = shared.snapshot();
        assert_eq!(progress.state, DownloadState::Stopped);
        assert_eq!(progress.download_bps, 0);
        assert_eq!(progress.upload_bps, 0);
        assert_eq!(progress.peers, None);
        assert_eq!(progress.error, None);
        assert!(!shared.seed_after_complete());
        assert!(!shared.stop_seeding_requested());
        assert!(!shared.pause_requested());
    }

    #[test]
    fn torrent_download_cancel_removes_partial_files_and_marks_cancelled() {
        let root = tempfile::tempdir().expect("tempdir");
        let source_dir = root.path().join("seed");
        std::fs::create_dir_all(&source_dir).expect("seed dir");
        let source_file = source_dir.join("Cancelled.mkv");
        let video = vec![0x21_u8; 128 * 1024];
        std::fs::write(&source_file, &video).expect("write video");

        let seeder = Seeder::start(root.path(), &source_file);
        let output_dir = root.path().join("download");
        let options = TorrentDownloadOptions {
            output_dir: &output_dir,
            download_limit_bps: Some(32 * 1024),
            initial_peers: Some(std::slice::from_ref(&seeder.addr)),
            ..download_options(&output_dir)
        };
        let handle = start_torrent_download(&seeder.magnet, &options).expect("start download");
        wait_for_progress(
            || handle.progress(),
            Duration::from_secs(5),
            |progress| progress.state == DownloadState::Downloading && progress.progress_bytes > 0,
        );
        handle.cancel();
        let progress = handle.progress();
        assert_eq!(progress.state, DownloadState::Cancelled, "{progress:?}");
        assert!(!output_dir.join("Cancelled.mkv").exists());
        assert!(output_dir.is_dir(), "caller output directory must remain");
        assert!(
            collect_files(&output_dir).is_empty(),
            "cancel must remove partial torrent files"
        );
        seeder.stop();
    }

    #[test]
    fn torrent_download_cancel_during_resolving_is_prompt() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("download");
        let listener = TcpListener::bind("127.0.0.1:0").expect("blocked peer listener");
        let addr = listener.local_addr().expect("blocked peer addr");
        let magnet = "magnet:?xt=urn:btih:0000000000000000000000000000000000000000";
        let options = TorrentDownloadOptions {
            initial_peers: Some(std::slice::from_ref(&addr)),
            ..download_options(&output_dir)
        };
        let handle = start_torrent_download(magnet, &options).expect("start download");
        assert_eq!(handle.progress().state, DownloadState::Resolving);
        std::thread::sleep(Duration::from_millis(100));
        let started = Instant::now();
        handle.cancel();
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_secs(4),
            "cancel while resolving took {elapsed:?}"
        );
        assert_eq!(handle.progress().state, DownloadState::Cancelled);
        drop(listener);
    }

    struct LocalTracker {
        addr: SocketAddr,
        peers: Arc<std::sync::Mutex<HashSet<SocketAddr>>>,
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl LocalTracker {
        fn start() -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").expect("tracker bind");
            listener.set_nonblocking(true).expect("nonblocking tracker");
            let addr = listener.local_addr().expect("tracker addr");
            let peers: Arc<std::sync::Mutex<HashSet<SocketAddr>>> =
                Arc::new(std::sync::Mutex::new(HashSet::new()));
            let stop = Arc::new(AtomicBool::new(false));
            let peers_thread = Arc::clone(&peers);
            let stop_thread = Arc::clone(&stop);
            let thread = std::thread::Builder::new()
                .name("playr-test-tracker".to_string())
                .spawn(move || {
                    while !stop_thread.load(Ordering::Relaxed) {
                        match listener.accept() {
                            Ok((mut stream, _)) => {
                                let _ = stream
                                    .set_read_timeout(Some(Duration::from_millis(500)));
                                let mut buf = [0u8; 8192];
                                let Ok(read) = stream.read(&mut buf) else {
                                    continue;
                                };
                                let request = String::from_utf8_lossy(&buf[..read]);
                                let Some(target) =
                                    request.lines().next().and_then(|line| line.split_whitespace().nth(1))
                                else {
                                    continue;
                                };
                                let Some(query) = target.split_once('?').map(|(_, query)| query)
                                else {
                                    continue;
                                };
                                for pair in query.split('&') {
                                    let Some((key, value)) = pair.split_once('=') else {
                                        continue;
                                    };
                                    if key != "port" {
                                        continue;
                                    }
                                    let Ok(port) = value.parse::<u16>() else {
                                        continue;
                                    };
                                    if port != 0 {
                                        peers_thread
                                            .lock()
                                            .expect("tracker peers")
                                            .insert(SocketAddr::from(([127, 0, 0, 1], port)));
                                    }
                                }
                                let mut compact = Vec::new();
                                {
                                    let mut ordered: Vec<_> = peers_thread
                                        .lock()
                                        .expect("tracker peers")
                                        .iter()
                                        .copied()
                                        .collect();
                                    ordered.sort();
                                    for peer in ordered {
                                        if let SocketAddr::V4(v4) = peer {
                                            compact.extend_from_slice(&v4.ip().octets());
                                            compact.extend_from_slice(&v4.port().to_be_bytes());
                                        }
                                    }
                                }
                                let mut body = Vec::new();
                                body.extend_from_slice(b"d8:intervali1e5:peers");
                                body.extend_from_slice(compact.len().to_string().as_bytes());
                                body.push(b':');
                                body.extend_from_slice(&compact);
                                body.push(b'e');
                                let head = format!(
                                    "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                                    body.len()
                                );
                                let _ = stream.write_all(head.as_bytes());
                                let _ = stream.write_all(&body);
                                let _ = stream.flush();
                                let _ = stream.shutdown(std::net::Shutdown::Both);
                            }
                            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                                std::thread::sleep(Duration::from_millis(5));
                            }
                            Err(_) => break,
                        }
                    }
                })
                .expect("spawn tracker");
            Self {
                addr,
                peers,
                stop,
                thread: Some(thread),
            }
        }

        fn url(&self) -> String {
            format!("http://{}/announce", self.addr)
        }

        fn wait_for_port(&self, port: u16, timeout: Duration) -> bool {
            let peer = SocketAddr::from(([127, 0, 0, 1], port));
            let deadline = Instant::now() + timeout;
            while Instant::now() < deadline {
                if self.peers.lock().expect("tracker peers").contains(&peer) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            false
        }
    }

    impl Drop for LocalTracker {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    #[test]
    fn stop_and_cancel_during_initialize_have_distinct_partial_cleanup() {
        let root = tempfile::tempdir().expect("tempdir");
        let source_dir = root.path().join("seed");
        std::fs::create_dir_all(&source_dir).expect("seed dir");
        let source_file = source_dir.join("Movie.mkv");
        std::fs::write(&source_file, vec![0x44_u8; 64 * 1024]).expect("write video");
        let seeder = Seeder::start(root.path(), &source_file);

        for (label, cancel) in [("stop", false), ("cancel", true)] {
            let output_dir = root.path().join(format!("download-{label}"));
            std::fs::create_dir_all(&output_dir).expect("output dir");
            let expected = output_dir.join("Movie.mkv");
            let partial = vec![0x11_u8; 512];
            std::fs::write(&expected, &partial).expect("seed partial output");

            let (entered_tx, entered_rx) = std::sync::mpsc::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            crate::embedded::download_test_hook::set(&output_dir, move || {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
            });
            let options = TorrentDownloadOptions {
                output_dir: &output_dir,
                initial_peers: Some(std::slice::from_ref(&seeder.addr)),
                ..download_options(&output_dir)
            };
            let handle = start_torrent_download(&seeder.magnet, &options).expect("start download");
            entered_rx
                .recv_timeout(Duration::from_secs(10))
                .expect("download must reach torrent initialization hook");
            if cancel {
                handle.request_cancel_for_test();
            } else {
                handle.request_stop_for_test();
            }
            release_tx.send(()).expect("release initialization hook");
            if cancel {
                handle.cancel();
                assert_eq!(handle.progress().state, DownloadState::Cancelled);
                assert!(
                    !expected.exists(),
                    "explicit user cancel must delete partial output"
                );
            } else {
                handle.stop_preserving_files();
                assert_eq!(handle.progress().state, DownloadState::Stopped);
                let preserved = std::fs::read(&expected).expect("preserved partial output");
                assert!(
                    preserved.starts_with(&partial),
                    "stop/drop must preserve partial output for resume/recheck"
                );
            }
        }
        seeder.stop();
    }

    #[test]
    fn local_mode_downloads_via_loopback_tracker_and_seeder() {
        let root = tempfile::tempdir().expect("tempdir");
        let source_dir = root.path().join("seed");
        std::fs::create_dir_all(&source_dir).expect("seed dir");
        let source_file = source_dir.join("Tracked.mkv");
        let video = vec![0x56_u8; 48 * 1024];
        std::fs::write(&source_file, &video).expect("write video");

        let tracker = LocalTracker::start();
        let seeder = Seeder::start_with_trackers(root.path(), &source_file, &[tracker.url()]);
        assert!(
            tracker.wait_for_port(seeder.addr.port(), Duration::from_secs(5)),
            "seeder must announce to the loopback tracker"
        );
        let output_dir = root.path().join("downloaded");
        let state_dir = root.path().join("state");
        let magnet = format!(
            "{}&tr={}",
            seeder.magnet,
            crate::search::percent_encode(&tracker.url(), false)
        );
        let options = TorrentDownloadOptions {
            output_dir: &output_dir,
            discovery: TorrentDiscoveryConfig::for_mode(
                DiscoveryMode::Local,
                Some(state_dir.clone()),
            ),
            initial_peers: None,
            ..download_options(&output_dir)
        };
        let handle = start_torrent_download(&magnet, &options).expect("start tracker download");
        let (progress, _) = wait_for_progress(
            || handle.progress(),
            Duration::from_secs(20),
            |progress| {
                matches!(
                    progress.state,
                    DownloadState::Completed | DownloadState::Failed | DownloadState::Cancelled
                )
            },
        );
        assert_eq!(progress.state, DownloadState::Completed, "{progress:?}");
        let expected = output_dir.join("Tracked.mkv");
        assert_eq!(progress.file_path.as_deref(), Some(expected.as_path()));
        assert_eq!(progress.file_index, Some(0));
        assert_eq!(progress.file_len, Some(video.len() as u64));
        assert_eq!(std::fs::read(&expected).expect("read video"), video);
        assert_eq!(collect_files(&output_dir), vec![expected]);
        assert!(
            !state_dir.exists()
                || std::fs::read_dir(&state_dir)
                    .expect("state")
                    .next()
                    .is_none(),
            "local tracker mode must not write DHT or listen-port state"
        );
        drop(handle);
        seeder.stop();
        drop(tracker);
    }

    #[test]
    fn torrent_download_drop_preserves_partial_data_and_resume_rechecks() {
        use crate::embedded::{DiscoveryMode, TorrentDiscoveryConfig};

        let root = tempfile::tempdir().expect("tempdir");
        let source_dir = root.path().join("seed");
        std::fs::create_dir_all(&source_dir).expect("seed dir");
        let source_file = source_dir.join("Resumed.mkv");
        let video = vec![0x37_u8; 192 * 1024];
        std::fs::write(&source_file, &video).expect("write video");

        let seeder = Seeder::start(root.path(), &source_file);
        let output_dir = root.path().join("download");
        let state_dir = root.path().join("state");
        let discovery =
            TorrentDiscoveryConfig::for_mode(DiscoveryMode::Local, Some(state_dir.clone()));
        let options = TorrentDownloadOptions {
            output_dir: &output_dir,
            discovery,
            download_limit_bps: Some(24 * 1024),
            initial_peers: Some(std::slice::from_ref(&seeder.addr)),
            ..download_options(&output_dir)
        };
        let handle = start_torrent_download(&seeder.magnet, &options).expect("start download");
        wait_for_progress(
            || handle.progress(),
            Duration::from_secs(10),
            |progress| progress.state == DownloadState::Downloading && progress.progress_bytes > 0,
        );
        let before_drop = handle.progress();
        assert!(
            before_drop.progress_bytes < u64::try_from(video.len()).expect("video len"),
            "drop must happen mid-transfer: {before_drop:?}"
        );
        let expected = output_dir.join("Resumed.mkv");
        assert!(
            expected.is_file(),
            "partial output file should exist before drop"
        );
        drop(handle);
        assert!(
            expected.is_file(),
            "dropping a handle must preserve partial data for resume"
        );
        assert!(
            !state_dir.exists()
                || std::fs::read_dir(&state_dir)
                    .expect("state")
                    .next()
                    .is_none(),
            "local mode must not create state files"
        );

        let resume_options = TorrentDownloadOptions {
            output_dir: &output_dir,
            download_limit_bps: None,
            ..options
        };
        let resumed =
            start_torrent_download(&seeder.magnet, &resume_options).expect("restart download");
        let (progress, _) = wait_for_progress(
            || resumed.progress(),
            Duration::from_secs(15),
            |progress| {
                matches!(
                    progress.state,
                    DownloadState::Completed | DownloadState::Failed | DownloadState::Cancelled
                )
            },
        );
        assert_eq!(progress.state, DownloadState::Completed, "{progress:?}");
        assert_eq!(std::fs::read(&expected).expect("read video"), video);
        assert_eq!(collect_files(&output_dir), vec![expected.clone()]);
        resumed.cancel();
        seeder.stop();
    }

    #[test]
    fn verified_completion_gating_rejects_missing_truncated_and_unreported_files() {
        use super::super::torrent::completion_error;
        use super::super::verified_file_len;

        let root = tempfile::tempdir().expect("tempdir");
        let path = root.path().join("Movie.mkv");
        assert_eq!(verified_file_len(&path, Some(10)), None);
        assert!(
            completion_error(&path, 10, None)
                .is_some_and(|error| error.contains("could not inspect")),
            "missing file is rejected"
        );
        std::fs::write(&path, vec![0x11_u8; 10]).expect("write file");
        assert_eq!(verified_file_len(&path, Some(10)), Some(10));
        assert_eq!(verified_file_len(&path, Some(11)), None);
        assert_eq!(completion_error(&path, 10, Some(10)), None);
        assert!(
            completion_error(&path, 10, None).is_none(),
            "filesystem length verifies when progress metadata is absent"
        );
        std::fs::write(&path, vec![0x11_u8; 4]).expect("truncate file");
        assert_eq!(verified_file_len(&path, Some(10)), None);
        assert!(
            completion_error(&path, 10, Some(4))
                .is_some_and(|error| error.contains("reported 4 of 10")),
            "torrent progress below file length is rejected"
        );
        assert!(
            completion_error(&path, 10, None)
                .is_some_and(|error| error.contains("expected 10 bytes, found 4")),
            "filesystem length mismatch is rejected"
        );
        let dir_path = root.path().join("dir");
        std::fs::create_dir(&dir_path).expect("dir");
        assert_eq!(verified_file_len(&dir_path, None), None);
        assert!(completion_error(&dir_path, 10, None).is_some());
    }

    #[test]
    fn torrent_download_rejects_invalid_magnet_synchronously() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("download");
        let options = download_options(&output_dir);
        let Err(error) = start_torrent_download("magnet:?xt=urn:btih:deadbeef", &options) else {
            panic!("invalid magnet must fail synchronously");
        };
        assert!(matches!(error, Error::InvalidMagnet { .. }), "{error:?}");
        assert!(!output_dir.exists());
    }

    fn share_start_options() -> ShareStartOptions<'static> {
        ShareStartOptions {
            discovery: TorrentDiscoveryConfig::local(),
            vpn_iface: None,
            vpn_policy: VpnPolicy::AllowNoVpn,
            initial_peers: None,
            download_limit_bps: None,
            upload_limit_bps: None,
        }
    }

    fn wait_for_share(
        handle: &TorrentShareHandle,
        timeout: Duration,
        done: impl Fn(&ShareProgress) -> bool,
    ) -> ShareProgress {
        let deadline = Instant::now() + timeout;
        loop {
            let progress = handle.progress();
            if done(&progress) {
                return progress;
            }
            assert!(
                Instant::now() < deadline,
                "timed out waiting for share progress; last={progress:?}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn wait_for_share_listen_addr(handle: &TorrentShareHandle) -> SocketAddr {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(addr) = handle.listen_addr() {
                return addr;
            }
            assert!(
                Instant::now() < deadline,
                "share did not bind a listen port"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn shared_file_downloads_verified_over_local_peer_and_keeps_source_unmodified() {
        let root = tempfile::tempdir().expect("tempdir");
        let share_dir = root.path().join("share");
        std::fs::create_dir_all(&share_dir).expect("share dir");
        let video = vec![0x5a_u8; 96 * 1024];
        let source = share_dir.join("Shared.Movie.mkv");
        std::fs::write(&source, &video).expect("write source");
        let before = collect_files(&share_dir);
        let plan = build_share_plan(
            &source,
            &ShareOptions {
                piece_length: Some(16 * 1024),
                trackers: Vec::new(),
            },
        )
        .expect("share plan");
        let handle = start_share(&plan, &share_start_options()).expect("start share");
        let addr = wait_for_share_listen_addr(&handle);
        let seeding = wait_for_share(&handle, Duration::from_secs(10), |progress| {
            progress.state == ShareState::Seeding
        });
        assert_eq!(seeding.verified_bytes, video.len() as u64);
        assert_eq!(handle.magnet(), plan.magnet());

        let output_dir = root.path().join("download");
        let options = TorrentDownloadOptions {
            output_dir: &output_dir,
            initial_peers: Some(std::slice::from_ref(&addr)),
            ..download_options(&output_dir)
        };
        let download = start_torrent_download(plan.magnet(), &options).expect("download shared");
        let (progress, _) = wait_for_progress(
            || download.progress(),
            Duration::from_secs(15),
            |progress| {
                matches!(
                    progress.state,
                    DownloadState::Completed | DownloadState::Failed | DownloadState::Cancelled
                )
            },
        );
        assert_eq!(progress.state, DownloadState::Completed, "{progress:?}");
        let expected = output_dir.join("Shared.Movie.mkv");
        assert_eq!(progress.file_path.as_deref(), Some(expected.as_path()));
        assert_eq!(std::fs::read(&expected).expect("read downloaded"), video);
        assert_eq!(
            collect_files(&share_dir),
            before,
            "sharing must not write metadata or temp files into the source folder"
        );
        assert_eq!(
            std::fs::read(&source).expect("source intact"),
            video,
            "sharing must not modify source media"
        );

        let stored = download
            .torrent_bytes()
            .expect("completed download retains torrent bytes");
        let summary = validate_torrent_bytes(&stored).expect("validate stored torrent");
        assert_eq!(summary.info_hash(), plan.info_hash());
        let export_dir = root.path().join("exports");
        std::fs::create_dir_all(&export_dir).expect("exports dir");
        let export_path = export_dir.join("shared.torrent");
        export_torrent_bytes(&export_path, &stored).expect("export torrent");
        assert_eq!(
            validate_torrent_bytes(&std::fs::read(&export_path).expect("reload"))
                .expect("valid exported torrent")
                .info_hash(),
            plan.info_hash()
        );
        assert!(
            matches!(
                export_torrent_bytes(&export_path, &stored),
                Err(ExportError::AlreadyExists(_))
            ),
            "export must refuse overwrite"
        );
        assert!(
            torr_upload_visible(&handle),
            "seeder should report uploaded bytes after serving the download"
        );
        handle.stop();
        let stopped = handle.progress();
        assert_eq!(stopped.state, ShareState::Stopped);
        assert_eq!(std::fs::read(&source).expect("source intact"), video);
    }

    fn torr_upload_visible(handle: &TorrentShareHandle) -> bool {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            let progress = handle.progress();
            if progress.uploaded_bytes > 0 {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn shared_folder_pauses_and_resumes_seeding_without_touching_source() {
        let root = tempfile::tempdir().expect("tempdir");
        let folder = root.path().join("Show");
        let season = folder.join("Season 1");
        std::fs::create_dir_all(&season).expect("dirs");
        std::fs::write(season.join("Show.S01E01.mkv"), vec![0x33_u8; 48 * 1024])
            .expect("write video");
        std::fs::write(season.join("Show.S01E01.srt"), "subtitle").expect("write subtitle");
        let before = collect_files(&folder);
        let plan = build_share_plan(
            &folder,
            &ShareOptions {
                piece_length: Some(16 * 1024),
                trackers: Vec::new(),
            },
        )
        .expect("folder plan");
        let handle = start_share(&plan, &share_start_options()).expect("start folder share");
        wait_for_share(&handle, Duration::from_secs(10), |progress| {
            progress.state == ShareState::Seeding
        });
        handle.pause();
        wait_for_share(&handle, Duration::from_secs(5), |progress| {
            progress.state == ShareState::Paused
        });
        handle.resume();
        wait_for_share(&handle, Duration::from_secs(5), |progress| {
            progress.state == ShareState::Seeding
        });
        assert_eq!(collect_files(&folder), before);
        handle.stop();
        assert_eq!(handle.progress().state, ShareState::Stopped);
        assert_eq!(collect_files(&folder), before);
    }

    #[test]
    fn tampered_source_fails_verification_before_announce() {
        let root = tempfile::tempdir().expect("tempdir");
        let share_dir = root.path().join("share");
        std::fs::create_dir_all(&share_dir).expect("share dir");
        let video = vec![0x77_u8; 32 * 1024];
        let source = share_dir.join("Tampered.Movie.mkv");
        std::fs::write(&source, &video).expect("write source");
        let plan = build_share_plan(
            &source,
            &ShareOptions {
                piece_length: Some(16 * 1024),
                trackers: Vec::new(),
            },
        )
        .expect("plan");
        let mut tampered = video.clone();
        tampered[0] ^= 0xff;
        std::fs::write(&source, &tampered).expect("tamper source");
        let handle = start_share(&plan, &share_start_options()).expect("start share");
        let failed = wait_for_share(&handle, Duration::from_secs(10), |progress| {
            matches!(progress.state, ShareState::Failed | ShareState::Seeding)
        });
        assert_eq!(failed.state, ShareState::Failed, "{failed:?}");
        assert!(
            failed
                .error
                .as_deref()
                .is_some_and(|error| error.contains("did not verify")),
            "tampered source must fail before announce: {failed:?}"
        );
        assert_eq!(
            collect_files(&share_dir),
            vec![source.clone()],
            "verification must not add files to the source folder"
        );
        assert_eq!(std::fs::read(&source).expect("source"), tampered);
        handle.stop();
    }

    #[test]
    fn stored_torrent_seed_reloads_and_serves_a_verified_download() {
        let root = tempfile::tempdir().expect("tempdir");
        let share_dir = root.path().join("share");
        std::fs::create_dir_all(&share_dir).expect("share dir");
        let video = vec![0x29_u8; 64 * 1024];
        let source = share_dir.join("Reload.Movie.mkv");
        std::fs::write(&source, &video).expect("write source");
        let plan = build_share_plan(
            &source,
            &ShareOptions {
                piece_length: Some(16 * 1024),
                trackers: Vec::new(),
            },
        )
        .expect("plan");
        let first_seed = start_share(&plan, &share_start_options()).expect("start share");
        let first_addr = wait_for_share_listen_addr(&first_seed);
        wait_for_share(&first_seed, Duration::from_secs(10), |progress| {
            progress.state == ShareState::Seeding
        });
        let first_output = root.path().join("first-download");
        let first_options = TorrentDownloadOptions {
            output_dir: &first_output,
            initial_peers: Some(std::slice::from_ref(&first_addr)),
            ..download_options(&first_output)
        };
        let first_download =
            start_torrent_download(plan.magnet(), &first_options).expect("first download");
        let (completed, _) = wait_for_progress(
            || first_download.progress(),
            Duration::from_secs(15),
            |progress| progress.state == DownloadState::Completed,
        );
        assert_eq!(completed.state, DownloadState::Completed, "{completed:?}");
        let stored = first_download
            .torrent_bytes()
            .expect("download stored torrent bytes");
        first_seed.stop();

        let stored_seed = start_torrent_seed(&stored, &first_output, &share_start_options())
            .expect("start stored seed");
        let stored_addr = wait_for_share_listen_addr(&stored_seed);
        let seeding = wait_for_share(&stored_seed, Duration::from_secs(10), |progress| {
            progress.state == ShareState::Seeding
        });
        assert_eq!(seeding.verified_bytes, video.len() as u64);

        let second_output = root.path().join("second-download");
        let second_options = TorrentDownloadOptions {
            output_dir: &second_output,
            initial_peers: Some(std::slice::from_ref(&stored_addr)),
            ..download_options(&second_output)
        };
        let second_download =
            start_torrent_download(stored_seed.magnet(), &second_options).expect("second download");
        let (second_completed, _) = wait_for_progress(
            || second_download.progress(),
            Duration::from_secs(15),
            |progress| progress.state == DownloadState::Completed,
        );
        assert_eq!(
            second_completed.state,
            DownloadState::Completed,
            "{second_completed:?}"
        );
        assert_eq!(
            std::fs::read(second_output.join("Reload.Movie.mkv")).expect("read second"),
            video
        );
        stored_seed.stop();
    }

    #[test]
    fn live_limit_change_unblocks_throttled_download() {
        let root = tempfile::tempdir().expect("tempdir");
        let share_dir = root.path().join("share");
        std::fs::create_dir_all(&share_dir).expect("share dir");
        let video = vec![0x44_u8; 192 * 1024];
        let source = share_dir.join("Limit.Movie.mkv");
        std::fs::write(&source, &video).expect("write source");
        let plan = build_share_plan(
            &source,
            &ShareOptions {
                piece_length: Some(16 * 1024),
                trackers: Vec::new(),
            },
        )
        .expect("plan");
        let handle = start_share(&plan, &share_start_options()).expect("start share");
        let addr = wait_for_share_listen_addr(&handle);
        wait_for_share(&handle, Duration::from_secs(10), |progress| {
            progress.state == ShareState::Seeding
        });

        let output_dir = root.path().join("download");
        let options = TorrentDownloadOptions {
            output_dir: &output_dir,
            download_limit_bps: Some(32 * 1024),
            initial_peers: Some(std::slice::from_ref(&addr)),
            ..download_options(&output_dir)
        };
        let download = start_torrent_download(plan.magnet(), &options).expect("download");
        wait_for_progress(
            || download.progress(),
            Duration::from_secs(10),
            |progress| progress.state == DownloadState::Downloading && progress.progress_bytes > 0,
        );
        let started = Instant::now();
        download.set_limits(Some(1024 * 1024), None);
        let (progress, _) = wait_for_progress(
            || download.progress(),
            Duration::from_secs(8),
            |progress| {
                matches!(
                    progress.state,
                    DownloadState::Completed | DownloadState::Failed | DownloadState::Cancelled
                )
            },
        );
        assert_eq!(progress.state, DownloadState::Completed, "{progress:?}");
        assert!(
            started.elapsed() < Duration::from_secs(7),
            "raising the live download limit should finish the throttled transfer quickly, took {:?}",
            started.elapsed()
        );
        assert_eq!(
            std::fs::read(output_dir.join("Limit.Movie.mkv")).expect("read"),
            video
        );
        handle.stop();
    }

    #[test]
    fn completed_download_seeds_only_when_enabled_and_stops_cleanly() {
        let root = tempfile::tempdir().expect("tempdir");
        let share_dir = root.path().join("share");
        std::fs::create_dir_all(&share_dir).expect("share dir");
        let video = vec![0x66_u8; 32 * 1024];
        let source = share_dir.join("Seedable.Movie.mkv");
        std::fs::write(&source, &video).expect("write source");
        let plan = build_share_plan(
            &source,
            &ShareOptions {
                piece_length: Some(16 * 1024),
                trackers: Vec::new(),
            },
        )
        .expect("plan");
        let handle = start_share(&plan, &share_start_options()).expect("start share");
        let addr = wait_for_share_listen_addr(&handle);
        wait_for_share(&handle, Duration::from_secs(10), |progress| {
            progress.state == ShareState::Seeding
        });
        let output_dir = root.path().join("download");
        let options = TorrentDownloadOptions {
            output_dir: &output_dir,
            initial_peers: Some(std::slice::from_ref(&addr)),
            ..download_options(&output_dir)
        };
        let download = start_torrent_download(plan.magnet(), &options).expect("download");
        download.set_seed_after_complete(true);
        let (seeding, _) = wait_for_progress(
            || download.progress(),
            Duration::from_secs(10),
            |progress| progress.state == DownloadState::Seeding,
        );
        assert_eq!(
            seeding.file_path.as_deref(),
            Some(output_dir.join("Seedable.Movie.mkv").as_path())
        );
        download.pause();
        wait_for_progress(
            || download.progress(),
            Duration::from_secs(5),
            |progress| progress.state == DownloadState::Paused,
        );
        download.resume();
        wait_for_progress(
            || download.progress(),
            Duration::from_secs(5),
            |progress| progress.state == DownloadState::Seeding,
        );
        download.stop_seeding();
        let (completed, _) = wait_for_progress(
            || download.progress(),
            Duration::from_secs(5),
            |progress| progress.state == DownloadState::Completed,
        );
        assert_eq!(
            completed.file_path.as_deref(),
            Some(output_dir.join("Seedable.Movie.mkv").as_path())
        );
        assert!(output_dir.join("Seedable.Movie.mkv").is_file());
        handle.stop();
    }

    fn share_session_dirs(infohash: &str) -> Vec<PathBuf> {
        let root = std::env::temp_dir().join(crate::temp_names::TORRENT_TEMP_SUBDIR);
        let prefix = format!("{infohash}-");
        let Ok(entries) = std::fs::read_dir(&root) else {
            return Vec::new();
        };
        let mut dirs: Vec<PathBuf> = entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name == infohash || name.starts_with(&prefix))
            })
            .collect();
        dirs.sort();
        dirs
    }

    fn vpn_share_plan(root: &Path, file_name: &str) -> (PathBuf, SharePlan, Vec<u8>) {
        let share_dir = root.join("share");
        std::fs::create_dir_all(&share_dir).expect("share dir");
        let video = vec![0x7b_u8; 32 * 1024];
        let source = share_dir.join(file_name);
        std::fs::write(&source, &video).expect("write source");
        let plan = build_share_plan(
            &source,
            &ShareOptions {
                piece_length: Some(PIECE_LENGTH),
                trackers: Vec::new(),
            },
        )
        .expect("share plan");
        for dir in share_session_dirs(plan.info_hash()) {
            let _ = std::fs::remove_dir_all(dir);
        }
        (source, plan, video)
    }

    #[test]
    #[expect(
        clippy::significant_drop_tightening,
        reason = "the guard holds the serialized VPN gate override for the whole test"
    )]
    fn seeding_fails_and_stops_when_vpn_drops_after_start() {
        let root = tempfile::tempdir().expect("tempdir");
        let (source, plan, video) = vpn_share_plan(root.path(), "VpnRecheck.Required.mkv");
        let vpn_gate = crate::embedded::TestVpnGate::connected();
        let options = ShareStartOptions {
            vpn_iface: Some("tun0"),
            vpn_policy: VpnPolicy::Required,
            ..share_start_options()
        };
        let handle = start_share(&plan, &options).expect("start share");
        assert_eq!(
            handle.vpn_protection(),
            VpnProtection::Protected {
                interface: "tun0".to_string()
            }
        );
        let addr = wait_for_share_listen_addr(&handle);
        wait_for_share(&handle, Duration::from_secs(10), |progress| {
            progress.state == ShareState::Seeding
        });
        assert!(
            !share_session_dirs(plan.info_hash()).is_empty(),
            "active share must keep its session directory before VPN loss"
        );
        vpn_gate.set_disconnected();
        let failed = wait_for_share(&handle, Duration::from_secs(6), |progress| {
            progress.state == ShareState::Failed
        });
        let error = failed.error.as_deref().unwrap_or_default();
        assert!(
            error.contains("VPN gate failed"),
            "share failure must report the VPN gate: {failed:?}"
        );
        assert!(
            error.contains("VPN not detected"),
            "share failure must report a missing VPN: {failed:?}"
        );
        handle.stop();
        let stopped = handle.progress();
        assert_eq!(stopped.state, ShareState::Failed, "{stopped:?}");
        assert!(
            share_session_dirs(plan.info_hash()).is_empty(),
            "VPN failure cleanup must remove the share session directory"
        );
        assert!(
            std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(250)).is_err(),
            "VPN failure must close the share torrent session listener"
        );
        assert_eq!(std::fs::read(&source).expect("source intact"), video);
    }

    #[test]
    #[expect(
        clippy::significant_drop_tightening,
        reason = "the guard holds the serialized VPN gate override for the whole test"
    )]
    fn allow_no_vpn_with_detected_vpn_stops_seeding_on_disconnect() {
        let root = tempfile::tempdir().expect("tempdir");
        let (source, plan, video) = vpn_share_plan(root.path(), "VpnRecheck.Allowed.mkv");
        let vpn_gate = crate::embedded::TestVpnGate::connected();
        let options = ShareStartOptions {
            vpn_iface: Some("tun0"),
            vpn_policy: VpnPolicy::AllowNoVpn,
            ..share_start_options()
        };
        let handle = start_share(&plan, &options).expect("start share");
        assert_eq!(
            handle.vpn_protection(),
            VpnProtection::Protected {
                interface: "tun0".to_string()
            }
        );
        wait_for_share(&handle, Duration::from_secs(10), |progress| {
            progress.state == ShareState::Seeding
        });
        vpn_gate.set_disconnected();
        let failed = wait_for_share(&handle, Duration::from_secs(6), |progress| {
            progress.state == ShareState::Failed
        });
        let error = failed.error.as_deref().unwrap_or_default();
        assert!(
            error.contains("VPN gate failed") && error.contains("VPN not detected"),
            "AllowNoVpn with a detected VPN must stop on loss: {failed:?}"
        );
        handle.stop();
        assert_eq!(std::fs::read(&source).expect("source intact"), video);
    }

    #[test]
    #[expect(
        clippy::significant_drop_tightening,
        reason = "the guard holds the serialized VPN gate override for the whole test"
    )]
    fn allow_no_vpn_without_vpn_starts_unprotected_and_keeps_seeding() {
        let root = tempfile::tempdir().expect("tempdir");
        let (source, plan, video) = vpn_share_plan(root.path(), "VpnRecheck.Unprotected.mkv");
        let vpn_gate = crate::embedded::TestVpnGate::disconnected();
        let options = ShareStartOptions {
            vpn_iface: Some("tun0"),
            vpn_policy: VpnPolicy::AllowNoVpn,
            ..share_start_options()
        };
        let handle = start_share(&plan, &options).expect("start share");
        assert_eq!(handle.vpn_protection(), VpnProtection::Unprotected);
        wait_for_share(&handle, Duration::from_secs(10), |progress| {
            progress.state == ShareState::Seeding
        });
        vpn_gate.set_connected();
        std::thread::sleep(
            crate::embedded::SERVED_VPN_RECHECK_INTERVAL + Duration::from_millis(500),
        );
        let still_seeding = handle.progress();
        assert_eq!(
            still_seeding.state,
            ShareState::Seeding,
            "{still_seeding:?}"
        );
        assert!(still_seeding.error.is_none(), "{still_seeding:?}");
        assert_eq!(handle.vpn_protection(), VpnProtection::Unprotected);
        handle.stop();
        assert_eq!(handle.progress().state, ShareState::Stopped);
        assert_eq!(std::fs::read(&source).expect("source intact"), video);
    }

    #[test]
    fn required_policy_blocks_share_and_seed_start_without_vpn() {
        let root = tempfile::tempdir().expect("tempdir");
        let (_source, plan, _video) = vpn_share_plan(root.path(), "VpnRequired.Blocked.mkv");
        let vpn_gate = crate::embedded::TestVpnGate::disconnected();
        let options = ShareStartOptions {
            vpn_iface: Some("tun0"),
            vpn_policy: VpnPolicy::Required,
            ..share_start_options()
        };
        let share_error = start_share(&plan, &options)
            .err()
            .expect("Required must block share start without a VPN");
        assert!(
            matches!(
                share_error,
                ShareError::Engine(ref detail)
                    if detail.contains("VPN gate failed")
                        && detail.contains("VPN not detected")
            ),
            "{share_error:?}"
        );
        let seed_error = start_torrent_seed(plan.torrent_bytes(), plan.output_folder(), &options)
            .err()
            .expect("Required must block seed start without a VPN");
        assert!(
            matches!(
                seed_error,
                ShareError::Engine(ref detail)
                    if detail.contains("VPN gate failed")
                        && detail.contains("VPN not detected")
            ),
            "{seed_error:?}"
        );
        drop(vpn_gate);
    }

    #[test]
    fn required_policy_blocks_share_and_seed_start_on_probe_failure() {
        let root = tempfile::tempdir().expect("tempdir");
        let (_source, plan, _video) = vpn_share_plan(root.path(), "VpnProbeFailure.Blocked.mkv");
        let vpn_gate = crate::embedded::TestVpnGate::probe_failure();
        let options = ShareStartOptions {
            vpn_iface: Some("tun0"),
            vpn_policy: VpnPolicy::Required,
            ..share_start_options()
        };
        let error = start_share(&plan, &options)
            .err()
            .expect("Required must fail closed on share probe failure");
        assert!(
            matches!(
                error,
                ShareError::Engine(ref detail)
                    if detail.contains("VPN gate failed")
                        && detail.contains("VPN not detected")
            ),
            "{error:?}"
        );
        let seed_error = start_torrent_seed(plan.torrent_bytes(), plan.output_folder(), &options)
            .err()
            .expect("Required must fail closed on seed probe failure");
        assert!(
            matches!(
                seed_error,
                ShareError::Engine(ref detail)
                    if detail.contains("VPN gate failed")
                        && detail.contains("VPN not detected")
            ),
            "{seed_error:?}"
        );
        drop(vpn_gate);
    }

    #[test]
    #[expect(
        clippy::significant_drop_tightening,
        reason = "the guard holds the serialized VPN gate override for the whole test"
    )]
    fn allow_no_vpn_with_detected_vpn_stops_stored_seed_on_disconnect() {
        let root = tempfile::tempdir().expect("tempdir");
        let (source, plan, video) = vpn_share_plan(root.path(), "VpnSeed.Allowed.mkv");
        let vpn_gate = crate::embedded::TestVpnGate::connected();
        let options = ShareStartOptions {
            vpn_iface: Some("tun0"),
            vpn_policy: VpnPolicy::AllowNoVpn,
            ..share_start_options()
        };
        let handle = start_torrent_seed(plan.torrent_bytes(), plan.output_folder(), &options)
            .expect("start stored seed");
        assert_eq!(
            handle.vpn_protection(),
            VpnProtection::Protected {
                interface: "tun0".to_string()
            }
        );
        wait_for_share(&handle, Duration::from_secs(10), |progress| {
            progress.state == ShareState::Seeding
        });
        vpn_gate.set_disconnected();
        let failed = wait_for_share(&handle, Duration::from_secs(6), |progress| {
            progress.state == ShareState::Failed
        });
        let error = failed.error.as_deref().unwrap_or_default();
        assert!(
            error.contains("VPN gate failed") && error.contains("VPN not detected"),
            "AllowNoVpn detected seed must stop on VPN loss: {failed:?}"
        );
        handle.stop();
        assert_eq!(std::fs::read(&source).expect("source intact"), video);
    }

    #[test]
    fn required_policy_blocks_download_start_without_vpn_and_on_probe_failure() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("blocked-download");
        let magnet = "magnet:?xt=urn:btih:0000000000000000000000000000000000000000";
        let options = TorrentDownloadOptions {
            output_dir: &output_dir,
            vpn_iface: Some("tun0"),
            vpn_policy: VpnPolicy::Required,
            ..download_options(&output_dir)
        };
        let disconnected = crate::embedded::TestVpnGate::disconnected();
        let error = start_torrent_download(magnet, &options)
            .err()
            .expect("Required must block download without a VPN");
        assert!(
            matches!(error, Error::TorrentVpnDown { ref wanted } if wanted == "tun0"),
            "{error:?}"
        );
        assert!(
            !output_dir.exists(),
            "blocked start must not create output dir"
        );
        drop(disconnected);

        let probe_failure = crate::embedded::TestVpnGate::probe_failure();
        let error = start_torrent_download(magnet, &options)
            .err()
            .expect("Required must fail closed on probe failure");
        assert!(
            matches!(error, Error::TorrentVpnNotRouted { .. }),
            "{error:?}"
        );
        assert!(
            !output_dir.exists(),
            "blocked start must not create output dir"
        );
        drop(probe_failure);
    }

    #[test]
    #[expect(
        clippy::significant_drop_tightening,
        reason = "the guard holds the serialized VPN gate override for the whole test"
    )]
    fn allow_no_vpn_without_vpn_download_starts_unprotected_and_completes() {
        let root = tempfile::tempdir().expect("tempdir");
        let source_dir = root.path().join("seed");
        std::fs::create_dir_all(&source_dir).expect("seed dir");
        let source_file = source_dir.join("Unprotected.mkv");
        let video = vec![0x51_u8; 24 * 1024];
        std::fs::write(&source_file, &video).expect("write video");
        let seeder = Seeder::start(root.path(), &source_file);
        let output_dir = root.path().join("download");
        let vpn_gate = crate::embedded::TestVpnGate::disconnected();
        let options = TorrentDownloadOptions {
            output_dir: &output_dir,
            initial_peers: Some(std::slice::from_ref(&seeder.addr)),
            vpn_iface: Some("tun0"),
            vpn_policy: VpnPolicy::AllowNoVpn,
            ..download_options(&output_dir)
        };
        let handle = start_torrent_download(&seeder.magnet, &options).expect("start download");
        assert_eq!(handle.vpn_protection(), VpnProtection::Unprotected);
        vpn_gate.set_connected();
        let (progress, _) = wait_for_progress(
            || handle.progress(),
            Duration::from_secs(10),
            |progress| {
                matches!(
                    progress.state,
                    DownloadState::Completed | DownloadState::Failed
                )
            },
        );
        assert_eq!(progress.state, DownloadState::Completed, "{progress:?}");
        assert_eq!(handle.vpn_protection(), VpnProtection::Unprotected);
        assert_eq!(
            std::fs::read(output_dir.join("Unprotected.mkv")).expect("read video"),
            video
        );
        seeder.stop();
    }

    #[test]
    #[expect(
        clippy::significant_drop_tightening,
        reason = "the guard holds the serialized VPN gate override for the whole test"
    )]
    fn allow_no_vpn_with_detected_vpn_download_stops_on_vpn_loss() {
        let root = tempfile::tempdir().expect("tempdir");
        let source_dir = root.path().join("seed");
        std::fs::create_dir_all(&source_dir).expect("seed dir");
        let source_file = source_dir.join("Detected.mkv");
        let video = vec![0x62_u8; 96 * 1024];
        std::fs::write(&source_file, &video).expect("write video");
        let seeder = Seeder::start(root.path(), &source_file);
        let output_dir = root.path().join("download");
        let vpn_gate = crate::embedded::TestVpnGate::connected();
        let options = TorrentDownloadOptions {
            output_dir: &output_dir,
            initial_peers: Some(std::slice::from_ref(&seeder.addr)),
            vpn_iface: Some("tun0"),
            vpn_policy: VpnPolicy::AllowNoVpn,
            download_limit_bps: Some(16 * 1024),
            ..download_options(&output_dir)
        };
        let handle = start_torrent_download(&seeder.magnet, &options).expect("start download");
        assert_eq!(
            handle.vpn_protection(),
            VpnProtection::Protected {
                interface: "tun0".to_string()
            }
        );
        wait_for_progress(
            || handle.progress(),
            Duration::from_secs(5),
            |progress| progress.state == DownloadState::Downloading && progress.progress_bytes > 0,
        );
        vpn_gate.set_disconnected();
        let (failed, _) = wait_for_progress(
            || handle.progress(),
            Duration::from_secs(6),
            |progress| {
                matches!(
                    progress.state,
                    DownloadState::Failed | DownloadState::Completed
                )
            },
        );
        assert_eq!(failed.state, DownloadState::Failed, "{failed:?}");
        assert!(
            failed
                .error
                .as_deref()
                .is_some_and(|error| error.contains("VPN not detected")),
            "VPN loss must stop the download: {failed:?}"
        );
        seeder.stop();
    }

    #[test]
    #[expect(
        clippy::significant_drop_tightening,
        reason = "the guard holds the serialized VPN gate override for the whole test"
    )]
    fn vpn_loss_during_download_setup_fails_before_monitor() {
        let root = tempfile::tempdir().expect("tempdir");
        let source_dir = root.path().join("seed");
        std::fs::create_dir_all(&source_dir).expect("seed dir");
        let source_file = source_dir.join("VpnSetupDrop.mkv");
        let video = vec![0x6d_u8; 128 * 1024];
        std::fs::write(&source_file, &video).expect("write video");
        let seeder = Seeder::start(root.path(), &source_file);
        let infohash = crate::embedded::parse_magnet(&seeder.magnet)
            .expect("parse magnet")
            .infohash;
        for dir in share_session_dirs(&infohash) {
            let _ = std::fs::remove_dir_all(dir);
        }
        let vpn_gate = crate::embedded::TestVpnGate::connected();
        for (policy, label) in [
            (VpnPolicy::Required, "required"),
            (VpnPolicy::AllowNoVpn, "allow-no-vpn"),
        ] {
            vpn_gate.set_connected();
            let output_dir = root.path().join(format!("download-{label}"));
            let (entered_tx, entered_rx) = std::sync::mpsc::channel();
            let (release_tx, release_rx) = std::sync::mpsc::channel();
            crate::embedded::download_test_hook::set(&output_dir, move || {
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
            });
            let options = TorrentDownloadOptions {
                output_dir: &output_dir,
                initial_peers: Some(std::slice::from_ref(&seeder.addr)),
                vpn_iface: Some("tun0"),
                vpn_policy: policy,
                download_limit_bps: Some(16 * 1024),
                ..download_options(&output_dir)
            };
            let handle = start_torrent_download(&seeder.magnet, &options).expect("start download");
            entered_rx
                .recv_timeout(Duration::from_secs(10))
                .expect("download must reach torrent initialization hook");
            vpn_gate.set_disconnected();
            release_tx.send(()).expect("release initialization hook");
            let (progress, snapshots) = wait_for_progress(
                || handle.progress(),
                Duration::from_secs(10),
                |progress| {
                    matches!(
                        progress.state,
                        DownloadState::Failed | DownloadState::Completed | DownloadState::Cancelled
                    )
                },
            );
            drop(handle);
            assert_eq!(progress.state, DownloadState::Failed, "{progress:?}");
            assert!(
                progress
                    .error
                    .as_deref()
                    .is_some_and(|error| error.contains("VPN not detected")),
                "VPN loss during setup must fail with a VPN error: {progress:?}"
            );
            assert!(
                snapshots.iter().all(|snapshot| !matches!(
                    snapshot.state,
                    DownloadState::Downloading | DownloadState::Seeding | DownloadState::Completed
                )),
                "VPN loss during setup must fail before monitor states: {snapshots:?}"
            );
            assert!(
                share_session_dirs(&infohash).is_empty(),
                "VPN loss during setup must remove session dirs: {:?}",
                share_session_dirs(&infohash)
            );
            let output = output_dir.join("VpnSetupDrop.mkv");
            if let Ok(bytes) = std::fs::read(&output) {
                assert_ne!(
                    bytes, video,
                    "VPN loss during setup must not leave a completed output file"
                );
            }
        }
        seeder.stop();
    }
}

#[cfg(not(feature = "embedded-torrent"))]
#[test]
fn torrent_download_is_disabled_without_embedded_feature() {
    let root = tempfile::tempdir().expect("tempdir");
    let output_dir = root.path().join("download");
    let options = TorrentDownloadOptions {
        output_dir: &output_dir,
        season: None,
        episode: None,
        file_hint: None,
        initial_peers: None,
        discovery: crate::embedded::TorrentDiscoveryConfig::local(),
        vpn_iface: None,
        vpn_policy: VpnPolicy::AllowNoVpn,
        download_limit_bps: None,
        upload_limit_bps: None,
    };
    let Err(error) = start_torrent_download(
        "magnet:?xt=urn:btih:0000000000000000000000000000000000000000",
        &options,
    ) else {
        panic!("torrent downloads must be disabled without embedded-torrent");
    };
    assert!(
        matches!(error, crate::error::Error::EmbeddedTorrentDisabled),
        "{error:?}"
    );
}

#[cfg(unix)]
mod link_tests {
    use super::*;
    use std::ffi::OsString;
    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::MutexGuard;

    struct AdminEnvGuard {
        _lock: MutexGuard<'static, ()>,
        previous: Option<OsString>,
    }

    impl AdminEnvGuard {
        #[expect(
            unsafe_code,
            reason = "edition 2024 makes env::set_var/remove_var unsafe; the shared moderation admin env lock serializes PLAYR_MODERATION_ADMIN mutation"
        )]
        fn new(enable: bool) -> Self {
            let lock = crate::moderation::lock_moderation_admin_env();
            let previous = std::env::var_os("PLAYR_MODERATION_ADMIN");
            // SAFETY: `lock` moves into the guard and holds the shared moderation admin env lock for the whole mutation window.
            unsafe {
                if enable {
                    std::env::set_var("PLAYR_MODERATION_ADMIN", "1");
                } else {
                    std::env::remove_var("PLAYR_MODERATION_ADMIN");
                }
            }
            Self {
                _lock: lock,
                previous,
            }
        }
    }

    impl Drop for AdminEnvGuard {
        #[expect(
            unsafe_code,
            reason = "edition 2024 makes env::set_var/remove_var unsafe; the shared moderation admin env lock serializes PLAYR_MODERATION_ADMIN mutation"
        )]
        fn drop(&mut self) {
            // SAFETY: the guard still holds the shared moderation admin env lock until after this restore.
            unsafe {
                if let Some(value) = &self.previous {
                    std::env::set_var("PLAYR_MODERATION_ADMIN", value);
                } else {
                    std::env::remove_var("PLAYR_MODERATION_ADMIN");
                }
            }
        }
    }

    fn write_fake_ytdlp(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("fake-yt-dlp");
        std::fs::write(&path, body).expect("write fake yt-dlp");
        let mut permissions = std::fs::metadata(&path)
            .expect("script metadata")
            .permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).expect("chmod fake yt-dlp");
        path
    }

    fn canonical_output_dir(dir: &Path) -> PathBuf {
        if let Ok(canonical) = std::fs::canonicalize(dir) {
            return canonical;
        }
        match (dir.parent(), dir.file_name()) {
            (Some(parent), Some(name)) => std::fs::canonicalize(parent)
                .map_or_else(|_| dir.to_path_buf(), |parent| parent.join(name)),
            _ => dir.to_path_buf(),
        }
    }

    fn link_script_with_probe(dir: &Path, probe: &str, tail: &str) -> String {
        let canonical_dir = canonical_output_dir(dir);
        let args = format!(
            r#"#!/bin/sh
template=""
selector=""
expect_o=0
expect_f=0
saw_newline=0
saw_probe=0
for arg in "$@"; do
  if [ "$expect_o" = 1 ]; then template="$arg"; expect_o=0; fi
  if [ "$expect_f" = 1 ]; then selector="$arg"; expect_f=0; fi
  if [ "$arg" = "-o" ]; then expect_o=1; fi
  if [ "$arg" = "-f" ]; then expect_f=1; fi
  if [ "$arg" = "--newline" ]; then saw_newline=1; fi
  if [ "$arg" = "-g" ]; then saw_probe=1; fi
done
if [ "$saw_probe" = 1 ]; then
{probe}
  exit 0
fi
if [ "$saw_newline" != 1 ]; then echo "ERROR: missing --newline" >&2; exit 3; fi
dir="${{template%/*}}"
if [ "$dir" != "{}" ]; then echo "ERROR: output dir mismatch: $dir" >&2; exit 4; fi
"#,
            canonical_dir.display()
        );
        format!("{args}{tail}")
    }

    fn link_script(dir: &Path, tail: &str) -> String {
        link_script_with_probe(
            dir,
            "  printf 'title:Sintel 2010\\nhttps://cdn.example.com/films/Sintel.mp4\\n'\n",
            tail,
        )
    }

    fn link_options<'a>(output_dir: &'a Path, bin: &'a Path) -> LinkDownloadOptions<'a> {
        link_options_with_allow(output_dir, bin, false)
    }

    fn link_options_with_allow<'a>(
        output_dir: &'a Path,
        bin: &'a Path,
        allow_adult: bool,
    ) -> LinkDownloadOptions<'a> {
        LinkDownloadOptions {
            output_dir,
            quality_cap: None,
            audio_only: false,
            ytdlp_bin: Some(bin.to_str().expect("bin path")),
            allow_adult,
        }
    }

    fn wait_terminal(handle: &LinkDownloadHandle) -> DownloadProgress {
        let (done, _) = wait_for_progress(
            || handle.progress(),
            Duration::from_secs(10),
            |progress| {
                matches!(
                    progress.state,
                    DownloadState::Completed | DownloadState::Failed | DownloadState::Cancelled
                )
            },
        );
        done
    }

    #[test]
    fn link_probe_failure_blocks_download_without_starting_command() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let marker = root.path().join("download-ran");
        let script = link_script_with_probe(
            &output_dir,
            "  echo 'ERROR: probe failed' >&2\n  exit 1\n",
            &format!(
                "touch '{}'\nout=\"$dir/Movie.mp4\"\nprintf 'payload' > \"$out\"\nprintf '%s\\n' \"$out\"\n",
                marker.display()
            ),
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = link_options(&output_dir, &bin);
        let handle = start_link_download("https://example.com/watch?v=1", &options)
            .expect("start link download");
        let done = wait_terminal(&handle);
        assert_eq!(done.state, DownloadState::Failed, "{done:?}");
        assert!(
            done.error
                .as_deref()
                .is_some_and(|error| error.contains("probe")),
            "probe failure must be reported: {done:?}"
        );
        assert!(
            !marker.exists(),
            "download command must not start after probe failure"
        );
    }

    #[test]
    fn link_adult_resolved_url_blocks_download() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let marker = root.path().join("download-ran");
        let script = link_script_with_probe(
            &output_dir,
            "  printf 'title:Clean Title\\nhttps://cdn.example.com/media/porn/clip.mp4\\n'\n",
            &format!(
                "touch '{}'\nout=\"$dir/Movie.mp4\"\nprintf 'payload' > \"$out\"\nprintf '%s\\n' \"$out\"\n",
                marker.display()
            ),
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = link_options(&output_dir, &bin);
        let handle = start_link_download("https://example.com/watch?v=1", &options)
            .expect("start link download");
        let done = wait_terminal(&handle);
        assert_eq!(done.state, DownloadState::Failed, "{done:?}");
        assert!(
            done.error
                .as_deref()
                .is_some_and(|error| error.contains("blocked")),
            "adult resolved URL must be blocked by moderation: {done:?}"
        );
        assert!(
            !marker.exists(),
            "download command must not start when the resolved URL is adult"
        );
    }

    #[test]
    fn link_adult_resolved_title_blocks_download() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let marker = root.path().join("download-ran");
        let script = link_script_with_probe(
            &output_dir,
            "  printf 'title:Hot.Porn.Stars.XXX.2023\\nhttps://cdn.example.com/films/Sintel.mp4\\n'\n",
            &format!(
                "touch '{}'\nout=\"$dir/Movie.mp4\"\nprintf 'payload' > \"$out\"\nprintf '%s\\n' \"$out\"\n",
                marker.display()
            ),
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = link_options(&output_dir, &bin);
        let handle = start_link_download("https://example.com/watch?v=1", &options)
            .expect("start link download");
        let done = wait_terminal(&handle);
        assert_eq!(done.state, DownloadState::Failed, "{done:?}");
        assert!(
            done.error
                .as_deref()
                .is_some_and(|error| error.contains("blocked")),
            "adult resolved title must be blocked by moderation: {done:?}"
        );
        assert!(
            !marker.exists(),
            "download command must not start when the resolved title is adult"
        );
    }

    #[test]
    fn link_uncertain_title_blocks_download() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let marker = root.path().join("download-ran");
        let script = link_script_with_probe(
            &output_dir,
            "  printf 'title:---\\nhttps://cdn.example.com/films/Sintel.mp4\\n'\n",
            &format!(
                "touch '{}'\nout=\"$dir/Movie.mp4\"\nprintf 'payload' > \"$out\"\nprintf '%s\\n' \"$out\"\n",
                marker.display()
            ),
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = link_options(&output_dir, &bin);
        let handle = start_link_download("https://example.com/watch?v=1", &options)
            .expect("start link download");
        let done = wait_terminal(&handle);
        assert_eq!(done.state, DownloadState::Failed, "{done:?}");
        assert!(
            done.error
                .as_deref()
                .is_some_and(|error| error.contains("blocked")),
            "uncertain nonblank title must fail closed: {done:?}"
        );
        assert!(!marker.exists(), "download must not start");
    }

    #[test]
    fn link_blank_title_allows_download() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let script = link_script_with_probe(
            &output_dir,
            "  printf 'title:\\nhttps://cdn.example.com/films/Sintel.mp4\\n'\n",
            "out=\"$dir/Movie.mp4\"\nprintf 'payload' > \"$out\"\nprintf '%s\\n' \"$out\"\n",
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = link_options(&output_dir, &bin);
        let handle = start_link_download("https://example.com/watch?v=1", &options)
            .expect("start link download");
        let done = wait_terminal(&handle);
        assert_eq!(done.state, DownloadState::Completed, "{done:?}");
        assert_eq!(
            std::fs::read(output_dir.join("Movie.mp4")).expect("read output"),
            b"payload"
        );
    }

    #[test]
    fn link_probe_uses_download_selector() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let selector_file = root.path().join("probe-selector");
        let script = link_script_with_probe(
            &output_dir,
            &format!(
                "  printf '%s' \"$selector\" > '{}'\n  printf 'title:Sintel 2010\\nhttps://cdn.example.com/films/Sintel.mp4\\n'\n",
                selector_file.display()
            ),
            "out=\"$dir/Movie.mp4\"\nprintf 'payload' > \"$out\"\nprintf '%s\\n' \"$out\"\n",
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let mut options = link_options(&output_dir, &bin);
        options.quality_cap = Some(720);
        let handle = start_link_download("https://example.com/watch?v=1", &options)
            .expect("start link download");
        let done = wait_terminal(&handle);
        assert_eq!(done.state, DownloadState::Completed, "{done:?}");
        assert_eq!(
            std::fs::read_to_string(&selector_file).expect("probe selector file"),
            "bv*[height<=720]+ba/b[height<=720]"
        );
    }

    #[test]
    fn link_probe_failure_blocks_even_with_both_allow_keys() {
        let _env = AdminEnvGuard::new(true);
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let marker = root.path().join("download-ran");
        let script = link_script_with_probe(
            &output_dir,
            "  echo 'ERROR: probe failed' >&2\n  exit 1\n",
            &format!(
                "touch '{}'\nout=\"$dir/Movie.mp4\"\nprintf 'payload' > \"$out\"\nprintf '%s\\n' \"$out\"\n",
                marker.display()
            ),
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = link_options_with_allow(&output_dir, &bin, true);
        let handle = start_link_download("https://example.com/watch?v=1", &options)
            .expect("start link download");
        let done = wait_terminal(&handle);
        assert_eq!(done.state, DownloadState::Failed, "{done:?}");
        assert!(
            !marker.exists(),
            "probe failure must block download even with both allow keys"
        );
    }

    #[test]
    fn link_two_key_allow_adult_controls_resolved_moderation() {
        for (allow_adult, admin) in [(false, false), (true, false), (false, true), (true, true)] {
            let _admin = AdminEnvGuard::new(admin);
            let root = tempfile::tempdir().expect("tempdir");
            let output_dir = root.path().join("out");
            let script = link_script_with_probe(
                &output_dir,
                "  printf 'title:Clean Title\\nhttps://cdn.example.com/media/porn/clip.mp4\\n'\n",
                "out=\"$dir/Movie.mp4\"\nprintf 'payload' > \"$out\"\nprintf '%s\\n' \"$out\"\n",
            );
            let bin = write_fake_ytdlp(root.path(), &script);
            let options = link_options_with_allow(&output_dir, &bin, allow_adult);
            let handle = start_link_download("https://example.com/watch?v=1", &options)
                .expect("start link download");
            let done = wait_terminal(&handle);
            let expected = if allow_adult && admin {
                DownloadState::Completed
            } else {
                DownloadState::Failed
            };
            assert_eq!(
                done.state, expected,
                "allow_adult={allow_adult} admin={admin}: {done:?}"
            );
            if expected == DownloadState::Completed {
                assert_eq!(
                    std::fs::read(output_dir.join("Movie.mp4")).expect("read output"),
                    b"payload"
                );
            } else {
                assert!(!output_dir.join("Movie.mp4").exists(), "{done:?}");
            }
        }
    }

    #[test]
    fn link_output_outside_output_dir_rejected() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let outside = root.path().join("outside.mp4");
        std::fs::write(&outside, b"outside").expect("write outside file");
        let script = link_script(
            &output_dir,
            &format!("printf '%s\\n' '{}'\n", outside.display()),
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = link_options(&output_dir, &bin);
        let handle = start_link_download("https://example.com/watch?v=1", &options)
            .expect("start link download");
        let done = wait_terminal(&handle);
        assert_eq!(done.state, DownloadState::Failed, "{done:?}");
        assert!(done.file_path.is_none(), "{done:?}");
        assert_eq!(
            std::fs::read(&outside).expect("outside file remains"),
            b"outside"
        );
    }

    #[test]
    fn link_relative_output_resolves_inside_output_dir() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let script = link_script(
            &output_dir,
            "mkdir -p \"$dir/nested\"\nout=\"$dir/nested/Movie.mp4\"\nprintf 'payload' > \"$out\"\nprintf '%s\\n' 'nested/Movie.mp4'\n",
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = link_options(&output_dir, &bin);
        let handle = start_link_download("https://example.com/watch?v=1", &options)
            .expect("start link download");
        let done = wait_terminal(&handle);
        assert_eq!(done.state, DownloadState::Completed, "{done:?}");
        let expected = std::fs::canonicalize(&output_dir)
            .expect("canonical output dir")
            .join("nested/Movie.mp4");
        assert_eq!(done.file_path.as_deref(), Some(expected.as_path()));
        assert_eq!(
            std::fs::read(&expected).expect("read nested output"),
            b"payload"
        );
    }

    #[test]
    fn link_cwd_relative_output_rejected() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let cwd_file = tempfile::NamedTempFile::new_in(".").expect("cwd temp file");
        let relative = cwd_file
            .path()
            .file_name()
            .expect("cwd file name")
            .to_string_lossy()
            .into_owned();
        let script = link_script(&output_dir, &format!("printf '%s\\n' '{relative}'\n"));
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = link_options(&output_dir, &bin);
        let handle = start_link_download("https://example.com/watch?v=1", &options)
            .expect("start link download");
        let done = wait_terminal(&handle);
        assert_eq!(done.state, DownloadState::Failed, "{done:?}");
        assert!(done.file_path.is_none(), "{done:?}");
    }

    #[test]
    fn link_parent_traversal_output_rejected() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let outside = root.path().join("escape.mp4");
        std::fs::write(&outside, b"escape").expect("write escape file");
        let script = link_script(&output_dir, "printf '%s\\n' '../escape.mp4'\n");
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = link_options(&output_dir, &bin);
        let handle = start_link_download("https://example.com/watch?v=1", &options)
            .expect("start link download");
        let done = wait_terminal(&handle);
        assert_eq!(done.state, DownloadState::Failed, "{done:?}");
        assert_eq!(
            std::fs::read(&outside).expect("escape file remains"),
            b"escape"
        );
    }

    #[test]
    fn link_symlink_output_rejected() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let script = link_script(
            &output_dir,
            "out=\"$dir/Movie.mp4\"\nprintf 'payload' > \"$dir/real.mp4\"\nln -s \"$dir/real.mp4\" \"$out\"\nprintf '%s\\n' \"$out\"\n",
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = link_options(&output_dir, &bin);
        let handle = start_link_download("https://example.com/watch?v=1", &options)
            .expect("start link download");
        let done = wait_terminal(&handle);
        assert_eq!(done.state, DownloadState::Failed, "{done:?}");
        assert_eq!(
            std::fs::read(output_dir.join("real.mp4")).expect("symlink target remains"),
            b"payload"
        );
    }

    #[test]
    fn link_symlink_parent_escape_rejected() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let outside_dir = root.path().join("outside");
        std::fs::create_dir_all(&outside_dir).expect("outside dir");
        std::fs::write(outside_dir.join("Movie.mp4"), b"outside").expect("outside file");
        let script = link_script(
            &output_dir,
            &format!(
                "ln -s '{}' \"$dir/linked\"\nprintf '%s\\n' \"$dir/linked/Movie.mp4\"\n",
                outside_dir.display()
            ),
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = link_options(&output_dir, &bin);
        let handle = start_link_download("https://example.com/watch?v=1", &options)
            .expect("start link download");
        let done = wait_terminal(&handle);
        assert_eq!(done.state, DownloadState::Failed, "{done:?}");
        assert_eq!(
            std::fs::read(outside_dir.join("Movie.mp4")).expect("outside file remains"),
            b"outside"
        );
    }

    #[test]
    fn link_directory_output_rejected() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let script = link_script(&output_dir, "printf '%s\\n' \"$dir\"\n");
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = link_options(&output_dir, &bin);
        let handle = start_link_download("https://example.com/watch?v=1", &options)
            .expect("start link download");
        let done = wait_terminal(&handle);
        assert_eq!(done.state, DownloadState::Failed, "{done:?}");
        assert!(
            done.error
                .as_deref()
                .is_some_and(|error| error.contains("regular file")),
            "directory output must be rejected as not a regular file: {done:?}"
        );
    }

    #[test]
    fn link_output_filename_moderation_removes_file() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let script = link_script(
            &output_dir,
            "out=\"$dir/Hot.Porn.Stars.XXX.2023.mp4\"\nprintf 'payload' > \"$out\"\nprintf '%s\\n' \"$out\"\n",
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = link_options(&output_dir, &bin);
        let handle = start_link_download("https://example.com/watch?v=1", &options)
            .expect("start link download");
        let done = wait_terminal(&handle);
        assert_eq!(done.state, DownloadState::Failed, "{done:?}");
        assert!(
            done.error
                .as_deref()
                .is_some_and(|error| error.contains("blocked")),
            "adult output filename must be blocked: {done:?}"
        );
        assert!(
            !output_dir.join("Hot.Porn.Stars.XXX.2023.mp4").exists(),
            "rejected output must be removed after containment checks"
        );
    }

    #[test]
    fn link_output_parent_directory_name_not_moderated() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("porn-out");
        let script = link_script(
            &output_dir,
            "out=\"$dir/Movie.mp4\"\nprintf 'payload' > \"$out\"\nprintf '%s\\n' \"$out\"\n",
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = link_options(&output_dir, &bin);
        let handle = start_link_download("https://example.com/watch?v=1", &options)
            .expect("start link download");
        let done = wait_terminal(&handle);
        assert_eq!(done.state, DownloadState::Completed, "{done:?}");
        assert_eq!(
            std::fs::read(output_dir.join("Movie.mp4")).expect("read output"),
            b"payload"
        );
    }

    #[test]
    fn link_cancel_during_hanging_probe_returns_promptly() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let probe_started = root.path().join("probe-started");
        let download_ran = root.path().join("download-ran");
        let script = link_script_with_probe(
            &output_dir,
            &format!("  touch '{}'\n  exec sleep 30\n", probe_started.display()),
            &format!(
                "touch '{}'\nout=\"$dir/Movie.mp4\"\nprintf 'payload' > \"$out\"\nprintf '%s\\n' \"$out\"\n",
                download_ran.display()
            ),
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = link_options(&output_dir, &bin);
        let handle = start_link_download("https://example.com/watch?v=1", &options)
            .expect("start link download");
        let deadline = Instant::now() + Duration::from_secs(3);
        while !probe_started.exists() {
            let progress = handle.progress();
            assert!(
                !matches!(
                    progress.state,
                    DownloadState::Completed | DownloadState::Failed | DownloadState::Cancelled
                ),
                "download ran without a probe: {progress:?}"
            );
            assert!(
                Instant::now() < deadline,
                "probe did not start; progress={progress:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        let started = Instant::now();
        handle.cancel();
        let elapsed = started.elapsed();
        assert!(
            elapsed < Duration::from_secs(2),
            "cancel during probe took {elapsed:?}"
        );
        assert_eq!(handle.progress().state, DownloadState::Cancelled);
        assert!(
            !download_ran.exists(),
            "download must not start after cancel during probe"
        );
    }

    #[test]
    fn link_cancel_while_completion_paused_stays_cancelled() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        std::fs::create_dir_all(&output_dir).expect("output dir");
        let hook_dir = std::fs::canonicalize(&output_dir).expect("canonical output dir");
        let script = link_script(
            &output_dir,
            "out=\"$dir/Movie.mp4\"\nprintf 'payload' > \"$out\"\nprintf '%s\\n' \"$out\"\n",
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = link_options(&output_dir, &bin);
        let (entered_tx, entered_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        super::super::link::finish_test_hook::set(&hook_dir, move || {
            let _ = entered_tx.send(());
            let _ = release_rx.recv();
        });
        let handle = start_link_download("https://example.com/watch?v=1", &options)
            .expect("start link download");
        entered_rx
            .recv_timeout(Duration::from_secs(10))
            .expect("worker must reach pre-completion hook");
        handle.request_cancel_for_test();
        release_tx.send(()).expect("release pre-completion hook");
        handle.cancel();
        assert_eq!(
            handle.progress().state,
            DownloadState::Cancelled,
            "cancel requested before completion must win"
        );
    }

    #[test]
    fn link_download_reports_progress_and_completes() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let script = link_script(
            &output_dir,
            r#"if [ "$selector" != "bv*[height<=720]+ba/b[height<=720]" ]; then
  echo "ERROR: unexpected selector: $selector" >&2
  exit 5
fi
out="$dir/Movie.mp4"
printf '[download]  10.0%% of 1.00MiB at 128.00KiB/s ETA 00:07\r' >&2
sleep 0.1
printf '[download]  50.0%% of 1.00MiB at 256.00KiB/s ETA 00:02\n' >&2
sleep 0.25
printf 'fake-link-payload' > "$out"
printf '[download] 100%% of 1.00MiB in 00:01\n' >&2
printf '%s\n' "$out"
"#,
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = LinkDownloadOptions {
            output_dir: &output_dir,
            quality_cap: Some(720),
            audio_only: false,
            ytdlp_bin: Some(bin.to_str().expect("bin path")),
            allow_adult: false,
        };
        let handle: LinkDownloadHandle =
            start_link_download("https://example.com/watch?v=1", &options)
                .expect("start link download");
        let (completed, snapshots) = wait_for_progress(
            || handle.progress(),
            Duration::from_secs(10),
            |progress| {
                matches!(
                    progress.state,
                    DownloadState::Completed | DownloadState::Failed | DownloadState::Cancelled
                )
            },
        );
        assert_eq!(completed.state, DownloadState::Completed, "{completed:?}");
        let expected = std::fs::canonicalize(&output_dir)
            .expect("canonical output dir")
            .join("Movie.mp4");
        assert_eq!(completed.file_path.as_deref(), Some(expected.as_path()));
        assert_eq!(
            std::fs::read(&expected).expect("read output"),
            b"fake-link-payload"
        );
        assert!(
            snapshots.iter().any(|progress| {
                progress.state == DownloadState::Downloading
                    && progress.progress_bytes == 512 * 1024
                    && progress.total_bytes == 1024 * 1024
                    && progress.download_bps == 256 * 1024
            }),
            "missing Downloading snapshot: {snapshots:?}"
        );
    }

    #[test]
    fn link_download_honors_audio_only_selector() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let script = link_script(
            &output_dir,
            r#"if [ "$selector" != "ba/b" ]; then
  echo "ERROR: unexpected selector: $selector" >&2
  exit 5
fi
out="$dir/Song.m4a"
printf 'audio' > "$out"
printf '%s\n' "$out"
"#,
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = LinkDownloadOptions {
            output_dir: &output_dir,
            quality_cap: Some(1080),
            audio_only: true,
            ytdlp_bin: Some(bin.to_str().expect("bin path")),
            allow_adult: false,
        };
        let handle = start_link_download("https://example.com/watch?v=2", &options)
            .expect("start audio download");
        let (completed, _) = wait_for_progress(
            || handle.progress(),
            Duration::from_secs(10),
            |progress| {
                matches!(
                    progress.state,
                    DownloadState::Completed | DownloadState::Failed
                )
            },
        );
        assert_eq!(completed.state, DownloadState::Completed, "{completed:?}");
        let expected = std::fs::canonicalize(&output_dir)
            .expect("canonical output dir")
            .join("Song.m4a");
        assert_eq!(completed.file_path.as_deref(), Some(expected.as_path()));
        assert_eq!(std::fs::read(&expected).expect("read audio"), b"audio");
    }

    #[test]
    fn link_download_cancel_kills_child_promptly() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let script = link_script(
            &output_dir,
            r"printf '[download]  10.0%% of 100.0MiB at 1.00MiB/s ETA 00:10\n' >&2
exec sleep 30
",
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = LinkDownloadOptions {
            output_dir: &output_dir,
            quality_cap: None,
            audio_only: false,
            ytdlp_bin: Some(bin.to_str().expect("bin path")),
            allow_adult: false,
        };
        let handle = start_link_download("https://example.com/watch?v=3", &options)
            .expect("start link download");
        wait_for_progress(
            || handle.progress(),
            Duration::from_secs(5),
            |progress| progress.state == DownloadState::Downloading,
        );
        let started = Instant::now();
        handle.cancel();
        let elapsed = started.elapsed();
        assert!(elapsed < Duration::from_secs(2), "cancel took {elapsed:?}");
        assert_eq!(handle.progress().state, DownloadState::Cancelled);
    }

    #[test]
    fn link_download_failure_keeps_partial_file_and_reports_error() {
        let root = tempfile::tempdir().expect("tempdir");
        let output_dir = root.path().join("out");
        let script = link_script(
            &output_dir,
            r#"out="$dir/Movie.mp4"
printf 'partial' > "$out"
printf 'ERROR: HTTP Error 403: Forbidden\n' >&2
exit 1
"#,
        );
        let bin = write_fake_ytdlp(root.path(), &script);
        let options = LinkDownloadOptions {
            output_dir: &output_dir,
            quality_cap: None,
            audio_only: false,
            ytdlp_bin: Some(bin.to_str().expect("bin path")),
            allow_adult: false,
        };
        let handle = start_link_download("https://example.com/watch?v=4", &options)
            .expect("start link download");
        let (failed, _) = wait_for_progress(
            || handle.progress(),
            Duration::from_secs(10),
            |progress| {
                matches!(
                    progress.state,
                    DownloadState::Failed | DownloadState::Completed
                )
            },
        );
        assert_eq!(failed.state, DownloadState::Failed, "{failed:?}");
        assert!(failed.file_path.is_none());
        let error = failed.error.as_deref().expect("failure error");
        assert!(error.contains("403"), "error: {error}");
        assert_eq!(
            std::fs::read(output_dir.join("Movie.mp4")).expect("partial file kept"),
            b"partial"
        );
    }
}
