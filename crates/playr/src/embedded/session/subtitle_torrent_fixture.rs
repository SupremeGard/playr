use super::*;
use std::io::IsTerminal as _;
use std::path::Path;

fn write_executable_script(path: &Path, body: &str) {
    use std::io::Write as _;

    let mut writer = std::process::Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .expect("spawn script writer");
    {
        let mut stdin = writer.stdin.take().expect("script writer stdin");
        stdin
            .write_all(body.as_bytes())
            .expect("write fixture script");
    }
    assert!(
        writer.wait().expect("wait script writer").success(),
        "script writer failed"
    );
}

fn marked(marker: &str, len: usize) -> String {
    let mut text = marker.to_string();
    while text.len() < len {
        text.push_str(marker);
    }
    text.truncate(len);
    text
}

fn write_fake_player(dir: &Path, log: &Path, snapshot: &Path) -> PathBuf {
    let path = dir.join("fake-player");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$@\" >> '{}'\n\
         prev=''\n\
         for arg in \"$@\"; do\n\
         \x20 if [ \"$prev\" = '--sub-file' ]; then cp \"$arg\" '{}'; fi\n\
         \x20 prev=\"$arg\"\n\
         done\nexit 0\n",
        log.display(),
        snapshot.display()
    );
    write_executable_script(&path, &script);
    path
}

fn remove_session_dirs(infohash: &str) {
    let root = std::env::temp_dir().join("playr-torrent");
    let prefix = format!("{infohash}-");
    if let Ok(entries) = std::fs::read_dir(&root) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name == infohash || name.starts_with(&prefix) {
                let _ = std::fs::remove_dir_all(entry.path());
            }
        }
    }
}

struct LoopbackCase<'a> {
    player: &'a Player,
    magnet: &'a str,
    infohash: &'a str,
    seeder_addr: SocketAddr,
    log: &'a Path,
    snapshot: &'a Path,
}

struct SubtitleRequest<'a> {
    sub_lang: Option<&'a str>,
    sub_pick: Option<usize>,
}

fn run_case(
    harness: &LoopbackCase<'_>,
    request: &SubtitleRequest<'_>,
) -> (Vec<String>, Option<String>, Option<SubtitlePref>) {
    let LoopbackCase {
        player,
        magnet,
        infohash,
        seeder_addr,
        log,
        snapshot,
    } = harness;
    let infohash = *infohash;
    let magnet = *magnet;
    let seeder_addr = *seeder_addr;
    remove_session_dirs(infohash);
    let _ = std::fs::remove_file(log);
    let _ = std::fs::remove_file(snapshot);

    let initial_peers = [seeder_addr];
    let opts = MagnetPlayOptions {
        player_args: &[],
        audio: crate::player::Audio::WithVideo,
        season: None,
        episode: None,
        file_hint: None,
        sub_lang: request.sub_lang,
        sub_pick: request.sub_pick,
        keep: true,
        start_secs: None,
        initial_peers: Some(&initial_peers),
        discovery: crate::embedded::TorrentDiscoveryConfig::local(),
        download_limit_bps: None,
        upload_limit_bps: None,
        vpn_iface: None,
        vpn_policy: VpnPolicy::AllowAbsent,
    };
    let outcome = play_magnet(player, magnet, infohash, &opts).expect("loopback playback");

    let argv: Vec<String> = std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .map(ToOwned::to_owned)
        .collect();
    let handed = snapshot
        .exists()
        .then(|| std::fs::read_to_string(snapshot).expect("read snapshot subtitle"));
    (argv, handed, outcome.subtitle_pref)
}

struct SeederHarness {
    runtime: tokio::runtime::Runtime,
    session: std::sync::Arc<librqbit::Session>,
    _seeded: std::sync::Arc<librqbit::ManagedTorrent>,
    addr: SocketAddr,
    magnet: String,
    infohash: String,
}

impl SeederHarness {
    fn stop(&self) {
        remove_session_dirs(&self.infohash);
        self.runtime.block_on(async {
            self.session.stop().await;
        });
    }
}

fn seed_content(root: &Path) -> (PathBuf, String, String, String) {
    let content_dir = root.join("content");
    std::fs::create_dir_all(&content_dir).expect("content dir");
    let untagged = marked("UNTAGGED-SUBTITLE-MARKER ", 96);
    let english = marked("ENGLISH-SUBTITLE-MARKER ", 64);
    let french = marked("FRENCH-SUBTITLE-MARKER ", 192);
    std::fs::write(content_dir.join("Movie.mkv"), vec![0x5a_u8; 8192]).expect("write video");
    std::fs::write(content_dir.join("Movie.srt"), &untagged).expect("write untagged sub");
    std::fs::write(content_dir.join("Movie.en.srt"), &english).expect("write en sub");
    std::fs::write(content_dir.join("Movie.fr.srt"), &french).expect("write fr sub");
    (content_dir, untagged, english, french)
}

fn start_seeder(root: &Path, content_dir: &Path) -> SeederHarness {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("seeder runtime");
    let (session, seeded, addr, magnet, infohash) = runtime.block_on(async {
        let created = librqbit::create_torrent(
            content_dir,
            librqbit::CreateTorrentOptions {
                piece_length: Some(16_384),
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
    SeederHarness {
        runtime,
        session,
        _seeded: seeded,
        addr,
        magnet,
        infohash,
    }
}

#[test]
fn loopback_torrent_subtitle_selection_hands_the_ranked_winner_to_the_player() {
    let root = tempfile::tempdir().expect("tempdir");
    let (content_dir, untagged, _english, french) = seed_content(root.path());

    let player_dir = root.path().join("player");
    std::fs::create_dir_all(&player_dir).expect("player dir");
    let log = root.path().join("player-argv.log");
    let snapshot = root.path().join("handed-subtitle.srt");
    let player_path = write_fake_player(&player_dir, &log, &snapshot);
    let player = Player::parse(&player_path.to_string_lossy()).expect("parse fake player");

    let seeder = start_seeder(root.path(), &content_dir);

    let auto_pick = if std::io::stdin().is_terminal() {
        Some(1)
    } else {
        None
    };

    let harness = LoopbackCase {
        player: &player,
        magnet: &seeder.magnet,
        infohash: &seeder.infohash,
        seeder_addr: seeder.addr,
        log: &log,
        snapshot: &snapshot,
    };
    let (argv, handed, pref) = run_case(
        &harness,
        &SubtitleRequest {
            sub_lang: None,
            sub_pick: auto_pick,
        },
    );
    assert!(
        argv.iter().any(|arg| arg == "--sub-file"),
        "case (a) argv: {argv:?}"
    );
    assert_eq!(
        handed.as_deref(),
        Some(untagged.as_str()),
        "case (a) no preference should hand the untagged Movie.srt to the player"
    );
    assert_eq!(pref, None, "case (a) must record no subtitle pref");

    let (argv, handed, pref) = run_case(
        &harness,
        &SubtitleRequest {
            sub_lang: Some("fr"),
            sub_pick: auto_pick,
        },
    );
    assert!(
        argv.iter().any(|arg| arg == "--sub-file"),
        "case (b) argv: {argv:?}"
    );
    assert_eq!(
        handed.as_deref(),
        Some(untagged.as_str()),
        "case (b) tier 2 (untagged exact) beats tier 3 (fr tag): untagged Movie.srt expected"
    );
    let expected_pref_b = if auto_pick.is_some() {
        None
    } else {
        Some(SubtitlePref::Lang("fr".to_string()))
    };
    assert_eq!(pref, expected_pref_b, "case (b) recorded pref");

    let (argv, handed, pref) = run_case(
        &harness,
        &SubtitleRequest {
            sub_lang: None,
            sub_pick: Some(2),
        },
    );
    assert!(
        argv.iter().any(|arg| arg == "--sub-file"),
        "case (c) argv: {argv:?}"
    );
    assert_eq!(
        handed.as_deref(),
        Some(french.as_str()),
        "case (c) pick 2 should hand Movie.fr.srt to the player"
    );
    assert_eq!(
        pref,
        Some(SubtitlePref::Lang("fr".to_string())),
        "case (c) pick 2 must remember the fr tag"
    );

    let (argv, handed, pref) = run_case(
        &harness,
        &SubtitleRequest {
            sub_lang: None,
            sub_pick: Some(0),
        },
    );
    assert!(
        !argv.iter().any(|arg| arg == "--sub-file"),
        "case (d) argv must carry no --sub-file: {argv:?}"
    );
    assert_eq!(handed, None, "case (d) player must receive no subtitle");
    assert_eq!(
        pref,
        Some(SubtitlePref::None),
        "case (d) pick 0 must remember the no-subtitles pref"
    );

    seeder.stop();
}

#[test]
fn loopback_range_server_requires_token_serves_ranges_and_close_stops_workers() {
    use std::io::{Read as _, Write as _};
    use std::net::TcpStream;
    use std::time::{Duration, Instant};

    let root = tempfile::tempdir().expect("tempdir");
    let content_dir = root.path().join("range-content");
    std::fs::create_dir_all(&content_dir).expect("range content dir");
    std::fs::write(content_dir.join("Movie.mkv"), vec![0x5a_u8; 4096]).expect("write range video");
    let seeder = start_seeder(root.path(), &content_dir);
    remove_session_dirs(&seeder.infohash);

    let initial_peers = [seeder.addr];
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
        vpn_policy: VpnPolicy::AllowAbsent,
    };
    let session = start_embedded(&seeder.magnet, &seeder.infohash, &options, false, None)
        .expect("serve loopback session");
    let url = session.url().to_string();
    let dir = session.dir.clone();
    let rest = url.strip_prefix("http://").expect("http url");
    let (authority, path) = rest.split_once('/').expect("url path");
    let path = format!("/{path}");

    let mut stream = TcpStream::connect(authority).expect("connect range server");
    stream
        .write_all(
            format!(
                "GET {path} HTTP/1.1\r\nHost: {authority}\r\nRange: bytes=10-19\r\nConnection: close\r\n\r\n"
            )
            .as_bytes(),
        )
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
    let head = String::from_utf8_lossy(&response[..head_end]);
    assert!(
        head.starts_with("HTTP/1.1 206 Partial Content\r\n"),
        "{head}"
    );
    assert!(head.contains("Content-Length: 10\r\n"), "{head}");
    assert_eq!(&response[head_end..], &[0x5a_u8; 10]);

    let mut unauthorized = TcpStream::connect(authority).expect("connect unauthorized");
    unauthorized
        .write_all(
            format!("GET /Movie.mkv HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .expect("write unauthorized request");
    let mut denied = Vec::new();
    unauthorized
        .read_to_end(&mut denied)
        .expect("read denied response");
    assert!(
        denied.starts_with(b"HTTP/1.1 404 Not Found\r\n"),
        "unauthenticated request must be refused: {}",
        String::from_utf8_lossy(&denied)
    );
    assert!(!denied.windows(4).any(|window| window == b"ZZZZ"));

    let mut stalled = TcpStream::connect(authority).expect("connect stalled");
    stalled
        .write_all(format!("GET {path} HTTP/1.1\r\nHost: {authority}\r\n").as_bytes())
        .expect("write partial head");
    std::thread::sleep(Duration::from_millis(50));

    let started = Instant::now();
    session.close();
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "close should cancel and join stalled worker promptly"
    );
    assert!(!dir.exists(), "close should purge the session dir");
    let raw_addr: std::net::SocketAddr = authority.parse().expect("authority addr");
    assert!(
        TcpStream::connect_timeout(&raw_addr, Duration::from_millis(200)).is_err(),
        "listener must be gone after close"
    );
    seeder.stop();
}
