use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{TestServerSetupFailure, start_embedded};
use crate::embedded::session::MagnetPlayOptions;
use crate::embedded::{VpnPolicy, VpnProtection};
use crate::error::Error;
use crate::media_limit::TestRemoteVideoLimit;

const PIECE_LENGTH: u32 = 16 * 1024;

static LOOPBACK_TEST_LOCK: Mutex<()> = Mutex::new(());

fn unique_marker(label: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    format!("{label}-{}-{nanos}-", std::process::id())
}

fn marked_bytes(marker: &str, len: usize) -> Vec<u8> {
    let pattern = marker.as_bytes();
    let mut bytes = Vec::with_capacity(len);
    while bytes.len() < len {
        let remaining = len - bytes.len();
        let take = remaining.min(pattern.len());
        bytes.extend_from_slice(&pattern[..take]);
    }
    bytes
}

fn marked_text(marker: &str, len: usize) -> String {
    String::from_utf8(marked_bytes(marker, len)).expect("ASCII marker text")
}

struct Seeder {
    runtime: tokio::runtime::Runtime,
    session: Arc<librqbit::Session>,
    _seeded: Arc<librqbit::ManagedTorrent>,
    addr: SocketAddr,
    magnet: String,
    infohash: String,
}

impl Seeder {
    fn start(root: &Path, content_dir: &Path) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("seeder runtime");
        let (session, seeded, addr, magnet, infohash) = runtime.block_on(async {
            let created = librqbit::create_torrent(
                content_dir,
                librqbit::CreateTorrentOptions {
                    piece_length: Some(PIECE_LENGTH),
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
                    disable_trackers: true,
                    disable_local_service_discovery: true,
                    ipv4_only: true,
                    listen: Some(librqbit::ListenerOptions {
                        mode: librqbit::ListenerMode::TcpOnly,
                        listen_addr: SocketAddr::from(([127, 0, 0, 1], 0)),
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
                        output_folder: Some(content_dir.to_string_lossy().into_owned()),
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
            let addr = session.listen_addr().expect("seeder listen addr");
            let magnet = format!("magnet:?xt=urn:btih:{infohash}");
            (session, handle, addr, magnet, infohash)
        });
        Self {
            runtime,
            session,
            _seeded: seeded,
            addr,
            magnet,
            infohash,
        }
    }

    fn stop(&self) {
        self.runtime.block_on(async {
            self.session.stop().await;
        });
    }
}

fn session_dirs(infohash: &str) -> Vec<PathBuf> {
    let root = std::env::temp_dir().join("playr-torrent");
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

fn remove_session_dirs(infohash: &str) {
    for dir in session_dirs(infohash) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

fn loopback_options(
    initial_peers: Option<&[SocketAddr]>,
    season: Option<u32>,
    episode: Option<u32>,
    keep: bool,
) -> MagnetPlayOptions<'_> {
    MagnetPlayOptions {
        player_args: &[],
        audio: crate::player::Audio::WithVideo,
        season,
        episode,
        file_hint: None,
        sub_lang: None,
        sub_pick: None,
        keep,
        start_secs: None,
        initial_peers,
        discovery: crate::embedded::TorrentDiscoveryConfig::local(),
        download_limit_bps: None,
        upload_limit_bps: None,
        vpn_iface: None,
        vpn_policy: VpnPolicy::AllowNoVpn,
    }
}

fn range_request(url: &str, method: &str, range: Option<&str>) -> (String, Vec<u8>) {
    let rest = url.strip_prefix("http://").expect("http url");
    let (authority, path) = rest.split_once('/').expect("url path");
    let path = format!("/{path}");
    let mut stream = TcpStream::connect(authority).expect("connect range server");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("set range read deadline");
    let range_line = range.map_or_else(String::new, |value| format!("Range: {value}\r\n"));
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: {authority}\r\n{range_line}Connection: close\r\n\r\n"
    );
    stream
        .write_all(request.as_bytes())
        .expect("write range request");
    let mut response = Vec::new();
    stream
        .read_to_end(&mut response)
        .expect("read range response");
    let head_end = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("response head terminator")
        + 4;
    let head = String::from_utf8_lossy(&response[..head_end]).into_owned();
    (head, response[head_end..].to_vec())
}

fn fetch_full_via_range(url: &str, len: usize) -> Vec<u8> {
    let range = format!("bytes=0-{}", len.saturating_sub(1));
    let (head, body) = range_request(url, "GET", Some(&range));
    assert!(
        head.starts_with("HTTP/1.1 206 Partial Content\r\n"),
        "{head}"
    );
    assert!(
        head.contains(&format!("Content-Length: {len}\r\n")),
        "{head}"
    );
    assert_eq!(body.len(), len, "range body length");
    body
}

#[test]
fn loopback_oversized_video_is_rejected_before_live_add_with_empty_session_dir() {
    let _serial = LOOPBACK_TEST_LOCK.lock().expect("loopback test lock");
    let root = tempfile::tempdir().expect("tempdir");
    let content_dir = root.path().join("content");
    std::fs::create_dir_all(&content_dir).expect("content dir");
    let video = marked_bytes(&unique_marker("OVERSIZED-VIDEO"), 8 * 1024);
    std::fs::write(content_dir.join("Movie.mkv"), &video).expect("write video");

    let seeder = Seeder::start(root.path(), &content_dir);
    remove_session_dirs(&seeder.infohash);
    let initial_peers = [seeder.addr];
    let options = loopback_options(Some(&initial_peers), None, None, true);
    let cap = TestRemoteVideoLimit::set(4 * 1024);
    let result = start_embedded(&seeder.magnet, &seeder.infohash, &options, false, None);
    drop(cap);

    let error = match result {
        Err(error) => error,
        Ok(session) => {
            let dir = session.dir.clone();
            session.close();
            let _ = std::fs::remove_dir_all(dir);
            panic!("oversized video must fail with RemoteVideoTooLarge");
        }
    };
    match &error {
        Error::RemoteVideoTooLarge {
            file,
            bytes,
            limit_bytes,
        } => {
            assert_eq!(file, "Movie.mkv");
            assert_eq!(*bytes, u64::try_from(video.len()).expect("video len"));
            assert_eq!(*limit_bytes, 4 * 1024);
        }
        other => panic!("expected RemoteVideoTooLarge, got {other:?}"),
    }
    assert!(!error.is_usage());

    let dirs = session_dirs(&seeder.infohash);
    assert_eq!(dirs.len(), 1, "expected one kept session dir, got {dirs:?}");
    let entries: Vec<_> = std::fs::read_dir(&dirs[0])
        .expect("read kept session dir")
        .map(|entry| entry.expect("dir entry").file_name())
        .collect();
    assert!(
        entries.is_empty(),
        "rejected probe must not create payload/storage entries: {entries:?}"
    );
    let _ = std::fs::remove_dir_all(&dirs[0]);
    seeder.stop();
}

#[test]
fn loopback_under_cap_flow_probes_live_adds_and_serves_selected_video() {
    let _serial = LOOPBACK_TEST_LOCK.lock().expect("loopback test lock");
    let root = tempfile::tempdir().expect("tempdir");
    let content_dir = root.path().join("content");
    std::fs::create_dir_all(&content_dir).expect("content dir");
    let video = marked_bytes(&unique_marker("UNDER-CAP-VIDEO"), 8 * 1024);
    std::fs::write(content_dir.join("Movie.mkv"), &video).expect("write video");

    let seeder = Seeder::start(root.path(), &content_dir);
    remove_session_dirs(&seeder.infohash);
    let initial_peers = [seeder.addr];
    let options = loopback_options(Some(&initial_peers), None, None, false);
    let cap = TestRemoteVideoLimit::set(u64::try_from(video.len()).expect("video len"));
    let result = start_embedded(&seeder.magnet, &seeder.infohash, &options, false, None);
    drop(cap);
    let session = result.expect("under-cap loopback session");
    let dir = session.dir.clone();

    let served = fetch_full_via_range(session.url(), video.len());
    assert_eq!(served, video, "served bytes must match the seeded video");

    session.close();
    assert!(
        !dir.exists(),
        "keep = false close must purge the session dir"
    );
    seeder.stop();
}

#[test]
fn loopback_pack_live_add_restricts_downloads_to_chosen_episode_and_subtitle() {
    let _serial = LOOPBACK_TEST_LOCK.lock().expect("loopback test lock");
    let root = tempfile::tempdir().expect("tempdir");
    let content_dir = root.path().join("content");
    std::fs::create_dir_all(&content_dir).expect("content dir");
    let piece = usize::try_from(PIECE_LENGTH).expect("piece length");
    let chosen_video = marked_bytes(&unique_marker("CHOSEN-EPISODE"), piece * 2);
    let subtitle_text = marked_text(&unique_marker("CHOSEN-SUBTITLE"), piece);
    let unselected_video = marked_bytes(&unique_marker("UNSELECTED-EPISODE"), piece * 3);
    std::fs::write(content_dir.join("Show.S01E01.mkv"), &chosen_video).expect("write chosen");
    std::fs::write(content_dir.join("Show.S01E01.en.srt"), &subtitle_text).expect("write subtitle");
    std::fs::write(content_dir.join("Show.S01E02.mkv"), &unselected_video)
        .expect("write unselected");

    let seeder = Seeder::start(root.path(), &content_dir);
    remove_session_dirs(&seeder.infohash);
    let initial_peers = [seeder.addr];
    let options = loopback_options(Some(&initial_peers), Some(1), Some(1), true);
    let session = start_embedded(&seeder.magnet, &seeder.infohash, &options, true, None)
        .expect("pack loopback session");
    let dir = session.dir.clone();

    let subtitle_path = session
        .subtitle_path()
        .expect("chosen subtitle should download")
        .to_path_buf();
    assert_eq!(
        std::fs::read(&subtitle_path).expect("read downloaded subtitle"),
        subtitle_text.as_bytes()
    );

    let served = fetch_full_via_range(session.url(), chosen_video.len());
    assert_eq!(served, chosen_video);

    let unselected_on_disk = dir.join("Show.S01E02.mkv");
    let unselected_len = std::fs::metadata(&unselected_on_disk)
        .expect("unselected placeholder metadata")
        .len();
    assert_eq!(
        unselected_len, 0,
        "unselected episode must stay an empty placeholder, not be downloaded"
    );
    let selected_len = std::fs::metadata(dir.join("Show.S01E01.mkv"))
        .expect("selected video metadata")
        .len();
    assert_eq!(
        selected_len,
        u64::try_from(chosen_video.len()).expect("chosen len")
    );

    session.close();
    let _ = std::fs::remove_dir_all(&dir);
    seeder.stop();
}

#[test]
fn loopback_drop_without_close_cleans_session_dir_unless_kept() {
    let _serial = LOOPBACK_TEST_LOCK.lock().expect("loopback test lock");
    let root = tempfile::tempdir().expect("tempdir");
    let content_dir = root.path().join("content");
    std::fs::create_dir_all(&content_dir).expect("content dir");
    let video = marked_bytes(&unique_marker("DROP-CLEANUP-VIDEO"), 8 * 1024);
    std::fs::write(content_dir.join("Movie.mkv"), &video).expect("write video");

    let seeder = Seeder::start(root.path(), &content_dir);
    remove_session_dirs(&seeder.infohash);
    let initial_peers = [seeder.addr];

    let dropped_options = loopback_options(Some(&initial_peers), None, None, false);
    let dropped = start_embedded(
        &seeder.magnet,
        &seeder.infohash,
        &dropped_options,
        false,
        None,
    )
    .expect("droppable loopback session");
    let dropped_dir = dropped.dir.clone();
    assert!(dropped_dir.is_dir(), "session dir must exist before drop");
    drop(dropped);
    assert!(
        !dropped_dir.exists(),
        "dropping keep = false session must purge its dir"
    );
    assert!(
        session_dirs(&seeder.infohash).is_empty(),
        "no session dir prefix may remain after drop"
    );

    let kept_options = loopback_options(Some(&initial_peers), None, None, true);
    let kept = start_embedded(&seeder.magnet, &seeder.infohash, &kept_options, false, None)
        .expect("kept droppable loopback session");
    let kept_dir = kept.dir.clone();
    drop(kept);
    assert!(
        kept_dir.is_dir(),
        "dropping keep = true session must retain its dir"
    );
    std::fs::remove_dir_all(&kept_dir).expect("remove kept session dir");

    let closed_options = loopback_options(Some(&initial_peers), None, None, false);
    let closed = start_embedded(
        &seeder.magnet,
        &seeder.infohash,
        &closed_options,
        false,
        None,
    )
    .expect("explicitly closed loopback session");
    let closed_dir = closed.dir.clone();
    closed.close();
    assert!(
        !closed_dir.exists(),
        "close must purge session dir and Drop afterward must be idempotent"
    );
    seeder.stop();
}

#[test]
fn loopback_close_inside_tokio_runtime_stops_session_and_removes_dir() {
    let _serial = LOOPBACK_TEST_LOCK.lock().expect("loopback test lock");
    let root = tempfile::tempdir().expect("tempdir");
    let content_dir = root.path().join("content");
    std::fs::create_dir_all(&content_dir).expect("content dir");
    let video = marked_bytes(&unique_marker("RUNTIME-CLOSE-VIDEO"), 8 * 1024);
    std::fs::write(content_dir.join("Movie.mkv"), &video).expect("write video");

    let seeder = Seeder::start(root.path(), &content_dir);
    remove_session_dirs(&seeder.infohash);
    let initial_peers = [seeder.addr];
    let options = loopback_options(Some(&initial_peers), None, None, false);
    let closed = start_embedded(&seeder.magnet, &seeder.infohash, &options, false, None)
        .expect("loopback session closed from a tokio runtime");
    let closed_dir = closed.dir.clone();
    let token = closed.session.cancellation_token().clone();
    assert!(closed_dir.is_dir(), "session dir must exist before close");
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("test tokio runtime");
    runtime.block_on(async move {
        closed.close();
    });
    assert!(
        token.is_cancelled(),
        "close must cancel the torrent session"
    );
    assert!(
        !closed_dir.exists(),
        "close inside a tokio runtime must stop the session and purge its dir"
    );
    seeder.stop();
}

#[test]
fn loopback_server_setup_failure_cleans_session_dir_unless_kept() {
    let _serial = LOOPBACK_TEST_LOCK.lock().expect("loopback test lock");
    let root = tempfile::tempdir().expect("tempdir");
    let content_dir = root.path().join("content");
    std::fs::create_dir_all(&content_dir).expect("content dir");
    let video = marked_bytes(&unique_marker("SERVER-FAIL-VIDEO"), 8 * 1024);
    std::fs::write(content_dir.join("Movie.mkv"), &video).expect("write video");

    let seeder = Seeder::start(root.path(), &content_dir);
    remove_session_dirs(&seeder.infohash);
    let initial_peers = [seeder.addr];

    let failed_options = loopback_options(Some(&initial_peers), None, None, false);
    let failure = TestServerSetupFailure::set();
    let failed = start_embedded(
        &seeder.magnet,
        &seeder.infohash,
        &failed_options,
        false,
        None,
    );
    drop(failure);
    match failed {
        Err(error) => assert!(
            matches!(error, Error::Io(_)),
            "expected injected Io error, got {error:?}"
        ),
        Ok(session) => {
            let dir = session.dir.clone();
            session.close();
            let _ = std::fs::remove_dir_all(dir);
            panic!("injected server setup failure must fail");
        }
    }
    assert!(
        session_dirs(&seeder.infohash).is_empty(),
        "failed server setup must clean its session dir unless keep"
    );

    let kept_options = loopback_options(Some(&initial_peers), None, None, true);
    let failure = TestServerSetupFailure::set();
    let kept = start_embedded(&seeder.magnet, &seeder.infohash, &kept_options, false, None);
    drop(failure);
    match kept {
        Err(error) => assert!(
            matches!(error, Error::Io(_)),
            "expected injected Io error, got {error:?}"
        ),
        Ok(session) => {
            let dir = session.dir.clone();
            session.close();
            let _ = std::fs::remove_dir_all(dir);
            panic!("injected server setup failure must fail with keep");
        }
    }
    let kept_dirs = session_dirs(&seeder.infohash);
    assert_eq!(
        kept_dirs.len(),
        1,
        "keep = true must retain the failed session dir: {kept_dirs:?}"
    );
    std::fs::remove_dir_all(&kept_dirs[0]).expect("remove kept failed dir");
    seeder.stop();
}

#[test]
fn loopback_range_budget_serves_boundary_once_and_refuses_further_payload() {
    let _serial = LOOPBACK_TEST_LOCK.lock().expect("loopback test lock");
    let root = tempfile::tempdir().expect("tempdir");
    let content_dir = root.path().join("content");
    std::fs::create_dir_all(&content_dir).expect("content dir");
    let video = marked_bytes(&unique_marker("BUDGET-BOUNDARY"), 8 * 1024);
    std::fs::write(content_dir.join("Movie.mkv"), &video).expect("write video");

    let seeder = Seeder::start(root.path(), &content_dir);
    remove_session_dirs(&seeder.infohash);
    let initial_peers = [seeder.addr];
    let options = loopback_options(Some(&initial_peers), None, None, false);
    let cap = TestRemoteVideoLimit::set(u64::try_from(video.len()).expect("video len"));
    let result = start_embedded(&seeder.magnet, &seeder.infohash, &options, false, None);
    drop(cap);
    let session = result.expect("budget boundary loopback session");

    let (head, body) = range_request(session.url(), "HEAD", None);
    assert!(head.starts_with("HTTP/1.1 200 OK\r\n"), "{head}");
    assert!(
        head.contains(&format!("Content-Length: {}\r\n", video.len())),
        "{head}"
    );
    assert!(body.is_empty(), "HEAD must not send a body");

    let invalid_range = format!("bytes={}-", video.len() + 1);
    let (head, body) = range_request(session.url(), "GET", Some(&invalid_range));
    assert!(
        head.starts_with("HTTP/1.1 416 Range Not Satisfiable\r\n"),
        "{head}"
    );
    assert!(
        head.contains(&format!("Content-Range: bytes */{}\r\n", video.len())),
        "{head}"
    );
    assert!(body.is_empty(), "416 must not send a body");

    let served = fetch_full_via_range(session.url(), video.len());
    assert_eq!(
        served, video,
        "exact-cap transfer must deliver the full file"
    );

    let (head, body) = range_request(session.url(), "GET", None);
    assert!(
        head.starts_with("HTTP/1.1 503 Service Unavailable\r\n"),
        "{head}"
    );
    assert!(body.is_empty(), "exhausted full GET must not send a body");

    let (head, body) = range_request(session.url(), "GET", Some("bytes=0-0"));
    assert!(
        head.starts_with("HTTP/1.1 503 Service Unavailable\r\n"),
        "{head}"
    );
    assert!(
        body.is_empty(),
        "exhausted partial GET must not send a body"
    );

    let (head, body) = range_request(session.url(), "HEAD", Some("bytes=0-9"));
    assert!(
        head.starts_with("HTTP/1.1 206 Partial Content\r\n"),
        "{head}"
    );
    assert!(head.contains("Content-Length: 10\r\n"), "{head}");
    assert!(body.is_empty(), "HEAD after exhaustion must cost nothing");

    let (head, body) = range_request(session.url(), "GET", Some(&invalid_range));
    assert!(
        head.starts_with("HTTP/1.1 416 Range Not Satisfiable\r\n"),
        "{head}"
    );
    assert!(body.is_empty(), "416 after exhaustion must cost nothing");

    session.close();
    seeder.stop();
}

#[test]
fn loopback_range_budget_is_shared_across_partial_suffix_and_overlapping_requests() {
    let _serial = LOOPBACK_TEST_LOCK.lock().expect("loopback test lock");
    let root = tempfile::tempdir().expect("tempdir");
    let content_dir = root.path().join("content");
    std::fs::create_dir_all(&content_dir).expect("content dir");
    let video = marked_bytes(&unique_marker("BUDGET-SHARED"), 8 * 1024);
    std::fs::write(content_dir.join("Movie.mkv"), &video).expect("write video");

    let seeder = Seeder::start(root.path(), &content_dir);
    remove_session_dirs(&seeder.infohash);
    let initial_peers = [seeder.addr];
    let options = loopback_options(Some(&initial_peers), None, None, false);
    let cap = TestRemoteVideoLimit::set(u64::try_from(video.len()).expect("video len"));
    let result = start_embedded(&seeder.magnet, &seeder.infohash, &options, false, None);
    drop(cap);
    let session = result.expect("shared budget loopback session");

    let (head, body) = range_request(session.url(), "GET", Some("bytes=0-2047"));
    assert!(
        head.starts_with("HTTP/1.1 206 Partial Content\r\n"),
        "{head}"
    );
    assert_eq!(body.as_slice(), &video[..2048]);

    let (head, body) = range_request(session.url(), "GET", Some("bytes=-1024"));
    assert!(
        head.starts_with("HTTP/1.1 206 Partial Content\r\n"),
        "{head}"
    );
    assert_eq!(body.as_slice(), &video[video.len() - 1024..]);

    let (head, body) = range_request(
        session.url(),
        "GET",
        Some(&format!("bytes=1024-{}", video.len() - 1)),
    );
    assert!(
        head.starts_with("HTTP/1.1 206 Partial Content\r\n"),
        "{head}"
    );
    assert!(
        head.contains(&format!("Content-Length: {}\r\n", video.len() - 1024)),
        "{head}"
    );
    assert_eq!(body.as_slice(), &video[1024..1024 + 5120]);
    assert_eq!(body.len(), 5120, "remaining budget must truncate the body");

    let (head, body) = range_request(session.url(), "GET", Some("bytes=0-0"));
    assert!(
        head.starts_with("HTTP/1.1 503 Service Unavailable\r\n"),
        "{head}"
    );
    assert!(
        body.is_empty(),
        "exhausted partial request must send no body"
    );

    session.close();
    seeder.stop();
}

#[test]
fn loopback_range_budget_caps_concurrent_connections() {
    let _serial = LOOPBACK_TEST_LOCK.lock().expect("loopback test lock");
    let root = tempfile::tempdir().expect("tempdir");
    let content_dir = root.path().join("content");
    std::fs::create_dir_all(&content_dir).expect("content dir");
    let video = marked_bytes(&unique_marker("BUDGET-CONCURRENT"), 2 * 64 * 1024);
    std::fs::write(content_dir.join("Movie.mkv"), &video).expect("write video");

    let seeder = Seeder::start(root.path(), &content_dir);
    remove_session_dirs(&seeder.infohash);
    let initial_peers = [seeder.addr];
    let options = loopback_options(Some(&initial_peers), None, None, false);
    let cap = TestRemoteVideoLimit::set(u64::try_from(video.len()).expect("video len"));
    let result = start_embedded(&seeder.magnet, &seeder.infohash, &options, false, None);
    drop(cap);
    let session = result.expect("concurrent budget loopback session");

    let url = session.url().to_string();
    let barrier = Arc::new(std::sync::Barrier::new(4));
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let url = url.clone();
            let barrier = Arc::clone(&barrier);
            std::thread::spawn(move || {
                barrier.wait();
                range_request(&url, "GET", None)
            })
        })
        .collect();
    let mut served = 0usize;
    for handle in handles {
        let (head, body) = handle.join().expect("range client thread");
        assert!(
            head.starts_with("HTTP/1.1 200 OK\r\n")
                || head.starts_with("HTTP/1.1 503 Service Unavailable\r\n"),
            "{head}"
        );
        assert!(video.starts_with(&body), "served body must be a prefix");
        served += body.len();
    }
    assert_eq!(
        served,
        video.len(),
        "concurrent requests must share one cap"
    );

    session.close();
    seeder.stop();
}

struct PeerTracker {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl PeerTracker {
    fn start(peer: SocketAddr) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("tracker bind");
        listener.set_nonblocking(true).expect("nonblocking tracker");
        let addr = listener.local_addr().expect("tracker addr");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let thread = std::thread::Builder::new()
            .name("playr-test-peer-tracker".to_string())
            .spawn(move || {
                let SocketAddr::V4(peer_v4) = peer else {
                    return;
                };
                let mut compact = Vec::with_capacity(6);
                compact.extend_from_slice(&peer_v4.ip().octets());
                compact.extend_from_slice(&peer_v4.port().to_be_bytes());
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
                while !stop_thread.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                            let mut buf = [0u8; 2048];
                            let _ = stream.read(&mut buf);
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
            .expect("spawn peer tracker");
        Self {
            addr,
            stop,
            thread: Some(thread),
        }
    }

    fn url(&self) -> String {
        format!("http://{}/announce", self.addr)
    }
}

impl Drop for PeerTracker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[test]
fn loopback_metadata_resolves_via_local_tracker_and_streams() {
    let _serial = LOOPBACK_TEST_LOCK.lock().expect("loopback test lock");
    let root = tempfile::tempdir().expect("tempdir");
    let content_dir = root.path().join("content");
    std::fs::create_dir_all(&content_dir).expect("content dir");
    let video = marked_bytes(&unique_marker("TRACKED-STREAM-VIDEO"), 8 * 1024);
    std::fs::write(content_dir.join("Tracked.Movie.mkv"), &video).expect("write video");

    let seeder = Seeder::start(root.path(), &content_dir);
    remove_session_dirs(&seeder.infohash);
    let tracker = PeerTracker::start(seeder.addr);
    let magnet = format!(
        "{}&tr={}",
        seeder.magnet,
        crate::search::percent_encode(&tracker.url(), false)
    );
    let options = loopback_options(None, None, None, true);
    let cap = TestRemoteVideoLimit::set(u64::try_from(video.len()).expect("video len"));
    let session = start_embedded(&magnet, &seeder.infohash, &options, false, None)
        .expect("tracker-backed loopback session");
    drop(cap);
    let dir = session.dir.clone();
    let served = fetch_full_via_range(session.url(), video.len());
    assert_eq!(
        served, video,
        "tracker-resolved stream bytes must match seed"
    );
    session.close();
    let _ = std::fs::remove_dir_all(&dir);
    drop(tracker);
    seeder.stop();
}

#[cfg(unix)]
fn write_player_script(dir: &Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;

    let path = dir.join("fake-player");
    std::fs::write(&path, body).expect("write fake player");
    let mut permissions = std::fs::metadata(&path)
        .expect("fake player metadata")
        .permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(&path, permissions).expect("chmod fake player");
    path
}

#[cfg(unix)]
fn wait_for_player_start(log: &Path, pid_file: &Path) {
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    loop {
        let log_ready = std::fs::read_to_string(log).is_ok_and(|text| {
            text.lines()
                .any(|line| line.starts_with("http://127.0.0.1:"))
        });
        let pid_ready = std::fs::read_to_string(pid_file).is_ok_and(|text| !text.trim().is_empty());
        if log_ready && pid_ready {
            return;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for fake player to start"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(unix)]
fn process_alive(pid: u32) -> bool {
    let pid = pid.to_string();
    std::process::Command::new("kill")
        .args(["-0", &pid])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(unix)]
fn loopback_listener_and_pid(log: &Path, pid_file: &Path) -> (SocketAddr, u32) {
    let argv = std::fs::read_to_string(log).expect("read fake player argv");
    let url = argv
        .lines()
        .rev()
        .find(|line| line.starts_with("http://127.0.0.1:"))
        .expect("player argv must contain loopback URL");
    let authority = url
        .strip_prefix("http://")
        .expect("http loopback url")
        .split('/')
        .next()
        .expect("loopback authority");
    let listener: SocketAddr = authority.parse().expect("parse loopback listener addr");
    let pid: u32 = std::fs::read_to_string(pid_file)
        .expect("read fake player pid")
        .trim()
        .parse()
        .expect("parse fake player pid");
    (listener, pid)
}

#[cfg(unix)]
struct PlaybackRun {
    result: crate::error::Result<crate::embedded::EmbeddedOutcome>,
    elapsed: Duration,
    session_dir: PathBuf,
    leftover_dirs: Vec<PathBuf>,
    listener_closed: bool,
    player_alive: bool,
}

#[cfg(unix)]
fn run_vpn_playback(
    player: &crate::player::Player,
    seeder: &Seeder,
    options: &MagnetPlayOptions<'_>,
    log: &Path,
    pid_file: &Path,
    vpn_gate: &crate::embedded::TestVpnGate,
) -> PlaybackRun {
    let (tx, rx) = std::sync::mpsc::channel();
    let vpn_thread = vpn_gate.thread();
    std::thread::scope(|scope| {
        let magnet = seeder.magnet.as_str();
        let infohash = seeder.infohash.as_str();
        let tx_thread = tx.clone();
        scope.spawn(move || {
            vpn_thread.enter();
            let result = crate::embedded::play_magnet(player, magnet, infohash, options);
            let _ = tx_thread.send(result);
        });
        wait_for_player_start(log, pid_file);
        let dirs = session_dirs(&seeder.infohash);
        assert_eq!(
            dirs.len(),
            1,
            "playing session dir must exist before VPN loss: {dirs:?}"
        );
        let session_dir = dirs[0].clone();
        let (listener, pid) = loopback_listener_and_pid(log, pid_file);

        vpn_gate.set_disconnected();
        let disconnected_at = std::time::Instant::now();
        let result = rx
            .recv_timeout(Duration::from_secs(7))
            .expect("play_magnet must return after VPN loss");
        let elapsed = disconnected_at.elapsed();
        let leftover_dirs = session_dirs(&seeder.infohash);
        let listener_closed =
            TcpStream::connect_timeout(&listener, Duration::from_millis(250)).is_err();
        let player_alive = process_alive(pid);
        PlaybackRun {
            result,
            elapsed,
            session_dir,
            leftover_dirs,
            listener_closed,
            player_alive,
        }
    })
}

#[cfg(unix)]
#[test]
fn play_magnet_rechecks_vpn_and_stops_playback_when_gate_drops() {
    let _serial = LOOPBACK_TEST_LOCK.lock().expect("loopback test lock");
    let root = tempfile::tempdir().expect("tempdir");
    let content_dir = root.path().join("content");
    std::fs::create_dir_all(&content_dir).expect("content dir");
    let video = marked_bytes(&unique_marker("VPN-PLAYBACK-VIDEO"), 8 * 1024);
    std::fs::write(content_dir.join("Movie.mkv"), &video).expect("write video");
    let seeder = Seeder::start(root.path(), &content_dir);
    remove_session_dirs(&seeder.infohash);

    let player_dir = root.path().join("player");
    std::fs::create_dir_all(&player_dir).expect("player dir");
    let log = root.path().join("player-argv.log");
    let pid_file = root.path().join("player.pid");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\nprintf '%s\\n' \"$$\" > '{}'\nexec sleep 5\n",
        log.display(),
        pid_file.display()
    );
    let player_path = write_player_script(&player_dir, &script);
    let player = crate::player::Player::parse(&player_path.to_string_lossy()).expect("fake player");

    let vpn_gate = crate::embedded::TestVpnGate::connected();
    let initial_peers = [seeder.addr];
    let mut options = loopback_options(Some(&initial_peers), None, None, false);
    options.vpn_iface = Some("tun0");
    options.vpn_policy = VpnPolicy::Required;

    let run = run_vpn_playback(&player, &seeder, &options, &log, &pid_file, &vpn_gate);
    drop(vpn_gate);
    seeder.stop();

    let error = match run.result {
        Ok(outcome) => panic!(
            "VPN loss during playback must fail play_magnet, got Ok({outcome:?}) after {:?}",
            run.elapsed
        ),
        Err(error) => error,
    };
    assert!(
        matches!(error, Error::TorrentVpnDown { ref wanted } if wanted == "tun0"),
        "expected TorrentVpnDown for pinned tun0, got {error:?}"
    );
    assert_eq!(
        error.exit_code(),
        std::process::ExitCode::from(crate::EXIT_USAGE)
    );
    assert!(
        run.elapsed < Duration::from_secs(4),
        "VPN loss must stop playback promptly, took {:?}",
        run.elapsed
    );
    assert!(
        !run.session_dir.exists(),
        "VPN loss must clean the session dir {}",
        run.session_dir.display()
    );
    assert!(
        run.leftover_dirs.is_empty(),
        "VPN loss left session dirs: {:?}",
        run.leftover_dirs
    );
    assert!(
        run.listener_closed,
        "VPN loss must close the loopback range server listener"
    );
    assert!(
        !run.player_alive,
        "VPN loss must terminate the fake player process"
    );
}

#[cfg(unix)]
#[test]
fn play_magnet_allow_no_vpn_with_detected_vpn_stops_playback_on_loss() {
    let _serial = LOOPBACK_TEST_LOCK.lock().expect("loopback test lock");
    let root = tempfile::tempdir().expect("tempdir");
    let content_dir = root.path().join("content");
    std::fs::create_dir_all(&content_dir).expect("content dir");
    let video = marked_bytes(&unique_marker("VPN-ALLOW-NO-VPN-DETECTED-VIDEO"), 8 * 1024);
    std::fs::write(content_dir.join("Movie.mkv"), &video).expect("write video");
    let seeder = Seeder::start(root.path(), &content_dir);
    remove_session_dirs(&seeder.infohash);

    let player_dir = root.path().join("player");
    std::fs::create_dir_all(&player_dir).expect("player dir");
    let log = root.path().join("player-argv.log");
    let pid_file = root.path().join("player.pid");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\nprintf '%s\\n' \"$$\" > '{}'\nexec sleep 5\n",
        log.display(),
        pid_file.display()
    );
    let player_path = write_player_script(&player_dir, &script);
    let player = crate::player::Player::parse(&player_path.to_string_lossy()).expect("fake player");

    let vpn_gate = crate::embedded::TestVpnGate::connected();
    let initial_peers = [seeder.addr];
    let mut options = loopback_options(Some(&initial_peers), None, None, false);
    options.vpn_iface = Some("tun0");
    options.vpn_policy = VpnPolicy::AllowNoVpn;

    let run = run_vpn_playback(&player, &seeder, &options, &log, &pid_file, &vpn_gate);
    drop(vpn_gate);
    seeder.stop();

    let error = match run.result {
        Ok(outcome) => panic!(
            "VPN loss must stop an AllowNoVpn session that started with a detected VPN, got Ok({outcome:?}) after {:?}",
            run.elapsed
        ),
        Err(error) => error,
    };
    assert!(
        matches!(error, Error::TorrentVpnDown { ref wanted } if wanted == "tun0"),
        "expected TorrentVpnDown for pinned tun0, got {error:?}"
    );
    assert!(
        run.elapsed < Duration::from_secs(4),
        "VPN loss must stop playback promptly, took {:?}",
        run.elapsed
    );
    assert!(
        !run.session_dir.exists(),
        "VPN loss must clean the session dir {}",
        run.session_dir.display()
    );
    assert!(
        run.leftover_dirs.is_empty(),
        "VPN loss left session dirs: {:?}",
        run.leftover_dirs
    );
    assert!(
        run.listener_closed,
        "VPN loss must close the loopback range server listener"
    );
    assert!(
        !run.player_alive,
        "VPN loss must terminate the fake player process"
    );
}

#[cfg(unix)]
#[test]
fn play_magnet_allow_no_vpn_without_vpn_starts_and_keeps_playing() {
    let _serial = LOOPBACK_TEST_LOCK.lock().expect("loopback test lock");
    let root = tempfile::tempdir().expect("tempdir");
    let content_dir = root.path().join("content");
    std::fs::create_dir_all(&content_dir).expect("content dir");
    let video = marked_bytes(
        &unique_marker("VPN-ALLOW-NO-VPN-UNPROTECTED-VIDEO"),
        8 * 1024,
    );
    std::fs::write(content_dir.join("Movie.mkv"), &video).expect("write video");
    let seeder = Seeder::start(root.path(), &content_dir);
    remove_session_dirs(&seeder.infohash);

    let player_dir = root.path().join("player");
    std::fs::create_dir_all(&player_dir).expect("player dir");
    let log = root.path().join("player-argv.log");
    let pid_file = root.path().join("player.pid");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\nprintf '%s\\n' \"$$\" > '{}'\nexec sleep 3\n",
        log.display(),
        pid_file.display()
    );
    let player_path = write_player_script(&player_dir, &script);
    let player = crate::player::Player::parse(&player_path.to_string_lossy()).expect("fake player");

    let vpn_gate = crate::embedded::TestVpnGate::disconnected();
    let initial_peers = [seeder.addr];
    let mut options = loopback_options(Some(&initial_peers), None, None, false);
    options.vpn_iface = Some("tun0");
    options.vpn_policy = VpnPolicy::AllowNoVpn;

    let run = run_vpn_playback(&player, &seeder, &options, &log, &pid_file, &vpn_gate);
    drop(vpn_gate);
    seeder.stop();

    assert!(
        run.elapsed >= crate::embedded::SERVED_VPN_RECHECK_INTERVAL,
        "playback must outlast a VPN recheck interval, took {:?}",
        run.elapsed
    );
    let outcome = run
        .result
        .expect("an unprotected session must keep playing after starting without a VPN");
    assert_eq!(outcome.position_secs, None);
    assert!(outcome.subtitle_pref.is_none());
    assert!(
        !run.session_dir.exists(),
        "cleanup must remove the session dir {}",
        run.session_dir.display()
    );
    assert!(
        run.leftover_dirs.is_empty(),
        "playback left session dirs: {:?}",
        run.leftover_dirs
    );
    assert!(
        run.listener_closed,
        "playback exit must close the loopback range server listener"
    );
    assert!(
        !run.player_alive,
        "fake player must have exited before play_magnet returned"
    );
}

#[test]
#[expect(
    clippy::significant_drop_tightening,
    reason = "the guard holds the serialized VPN gate override for the whole test"
)]
fn embedded_session_reports_resolved_vpn_protection_and_rechecks_only_protected() {
    let _serial = LOOPBACK_TEST_LOCK.lock().expect("loopback test lock");
    let root = tempfile::tempdir().expect("tempdir");
    let content_dir = root.path().join("content");
    std::fs::create_dir_all(&content_dir).expect("content dir");
    let video = marked_bytes(&unique_marker("VPN-PROTECTION-GETTER"), 8 * 1024);
    std::fs::write(content_dir.join("Movie.mkv"), &video).expect("write video");
    let seeder = Seeder::start(root.path(), &content_dir);
    remove_session_dirs(&seeder.infohash);
    let initial_peers = [seeder.addr];
    let mut options = loopback_options(Some(&initial_peers), None, None, false);
    options.vpn_iface = Some("tun0");
    options.vpn_policy = VpnPolicy::AllowNoVpn;

    let protected_gate = crate::embedded::TestVpnGate::connected();
    let session = start_embedded(&seeder.magnet, &seeder.infohash, &options, false, None)
        .expect("AllowNoVpn with detected VPN starts protected");
    assert_eq!(
        session.vpn_protection(),
        VpnProtection::Protected {
            interface: "tun0".to_string()
        }
    );
    session.recheck_vpn().expect("detected VPN passes recheck");
    protected_gate.set_disconnected();
    assert!(
        matches!(
            session.recheck_vpn(),
            Err(Error::TorrentVpnDown { ref wanted }) if wanted == "tun0"
        ),
        "detected VPN loss must fail the protected session recheck"
    );
    session.close();
    drop(protected_gate);

    let unprotected_gate = crate::embedded::TestVpnGate::disconnected();
    let session = start_embedded(&seeder.magnet, &seeder.infohash, &options, false, None)
        .expect("AllowNoVpn without a detected VPN starts unprotected");
    assert_eq!(session.vpn_protection(), VpnProtection::Unprotected);
    unprotected_gate.set_connected();
    session
        .recheck_vpn()
        .expect("unprotected session never upgrades or fails on recheck");
    assert_eq!(
        session.vpn_protection(),
        VpnProtection::Unprotected,
        "unprotected sessions do not recheck or upgrade"
    );
    session.close();
    seeder.stop();
}
