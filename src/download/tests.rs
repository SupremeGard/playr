use super::*;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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
            vpn_policy: VpnPolicy::AllowAbsent,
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
                assert!(
                    !expected.exists(),
                    "explicit user cancel must delete partial output"
                );
            } else {
                drop(handle);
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
        vpn_policy: VpnPolicy::AllowAbsent,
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
    use std::os::unix::fs::PermissionsExt as _;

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

    fn link_script(dir: &Path, tail: &str) -> String {
        let args = format!(
            r#"#!/bin/sh
template=""
selector=""
expect_o=0
expect_f=0
saw_newline=0
for arg in "$@"; do
  if [ "$expect_o" = 1 ]; then template="$arg"; expect_o=0; fi
  if [ "$expect_f" = 1 ]; then selector="$arg"; expect_f=0; fi
  if [ "$arg" = "-o" ]; then expect_o=1; fi
  if [ "$arg" = "-f" ]; then expect_f=1; fi
  if [ "$arg" = "--newline" ]; then saw_newline=1; fi
done
if [ "$saw_newline" != 1 ]; then echo "ERROR: missing --newline" >&2; exit 3; fi
dir="${{template%/*}}"
if [ "$dir" != "{}" ]; then echo "ERROR: output dir mismatch: $dir" >&2; exit 4; fi
"#,
            dir.display()
        );
        format!("{args}{tail}")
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
        let expected = output_dir.join("Movie.mp4");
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
        let expected = output_dir.join("Song.m4a");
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
