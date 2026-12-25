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
    use std::net::{SocketAddr, TcpListener};
    use std::sync::Arc;

    use super::super::torrent::TestInitialPeers;
    use crate::error::Error;

    const PIECE_LENGTH: u32 = 16 * 1024;

    fn free_port() -> u16 {
        TcpListener::bind("127.0.0.1:0")
            .expect("bind probe port")
            .local_addr()
            .expect("probe addr")
            .port()
    }

    struct Seeder {
        runtime: tokio::runtime::Runtime,
        session: Arc<librqbit::Session>,
        _seeded: Arc<librqbit::ManagedTorrent>,
        addr: SocketAddr,
        magnet: String,
    }

    impl Seeder {
        fn start(root: &Path, source: &Path) -> Self {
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
                        ..Default::default()
                    },
                )
                .await
                .expect("create torrent");
                let torrent_bytes = created.as_bytes().expect("torrent bytes");
                let infohash = created.info_hash().as_string();
                let mut session = None;
                for _ in 0..16 {
                    let port = free_port();
                    if let Ok(opened) = librqbit::Session::new_with_opts(
                        root.join("seeder-session"),
                        librqbit::SessionOptions {
                            persistence: None,
                            disable_dht: true,
                            disable_dht_persistence: true,
                            listen_port_range: Some(port..port.saturating_add(1)),
                            enable_upnp_port_forwarding: false,
                            ..Default::default()
                        },
                    )
                    .await
                    {
                        session = Some(opened);
                        break;
                    }
                }
                let session = session.expect("seeder session could bind a free port");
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
                let addr = SocketAddr::from((
                    [127, 0, 0, 1],
                    session.tcp_listen_port().expect("seeder listen port"),
                ));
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
        let _hook = TestInitialPeers::set(vec![seeder.addr], true);
        let options = TorrentDownloadOptions {
            output_dir: &output_dir,
            season: Some(1),
            episode: Some(1),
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
        let _hook = TestInitialPeers::set(vec![seeder.addr], true);
        let options = download_options(&output_dir);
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
        let _hook = TestInitialPeers::set(vec![seeder.addr], true);
        let options = TorrentDownloadOptions {
            output_dir: &output_dir,
            download_limit_bps: Some(32 * 1024),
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
        let _hook = TestInitialPeers::set(vec![seeder.addr], true);
        let options = TorrentDownloadOptions {
            output_dir: &output_dir,
            download_limit_bps: Some(32 * 1024),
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
        let _hook = TestInitialPeers::set(vec![addr], true);
        let magnet = "magnet:?xt=urn:btih:0000000000000000000000000000000000000000";
        let options = download_options(&output_dir);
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
