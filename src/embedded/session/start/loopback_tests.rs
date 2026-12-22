use std::io::{Read as _, Write as _};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use super::{TestServerSetupFailure, start_embedded};
use crate::embedded::VpnPolicy;
use crate::embedded::session::MagnetPlayOptions;
use crate::error::Error;
use crate::media_limit::TestRemoteVideoLimit;

const PIECE_LENGTH: u32 = 16 * 1024;

static LOOPBACK_TEST_LOCK: Mutex<()> = Mutex::new(());

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .expect("bind to probe a free port")
        .local_addr()
        .expect("probe listener addr")
        .port()
}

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
            )
            .await
            .expect("create torrent");
            let torrent_bytes = created.as_bytes().expect("torrent bytes");
            let infohash = created.info_hash().as_string();
            let port = free_port();
            let session = librqbit::Session::new_with_opts(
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
            let addr = SocketAddr::from((
                [127, 0, 0, 1],
                session.tcp_listen_port().expect("seeder listen port"),
            ));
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

const fn loopback_options(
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
        disable_dht: true,
        download_limit_bps: None,
        upload_limit_bps: None,
        vpn_iface: None,
        vpn_policy: VpnPolicy::AllowAbsent,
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
