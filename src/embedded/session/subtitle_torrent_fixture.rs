//! Loopback end-to-end subtitle-selection fixture: a real
//! librqbit-seeded torrent (one tiny video plus three distinct
//! subtitle files) is fetched through [`super::play_embedded`]
//! with a fake player capturing `--sub-file`, so the assertions
//! compare the *contents* the player was handed, not just argv.
//!
//! This lives inside `mod tests` (not `tests/`) because it needs
//! the crate-private `play_embedded`/`MagnetPlayOptions`. All four
//! cases run sequentially in one test purely to share one seeder
//! and fake player; each case's session directory is unique
//! (`session_dir(infohash)` appends pid/nanos/counter, issue #17),
//! so cases no longer collide there.
use super::*;
use std::io::IsTerminal as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0")
        .expect("bind to probe a free port")
        .local_addr()
        .expect("probe listener addr")
        .port()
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
    // Named `fake-player`: ending in neither `mpv` nor `vlc`,
    // so Player adds no capture/resume arguments of its own.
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
    std::fs::write(&path, script).expect("write fake player");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .expect("chmod fake player");
    path
}

/// Remove every session dir for `infohash` under
/// `<temp>/playr-torrent/` (leaves are `<infohash>-<unique>`,
/// since issue #17's unpredictable naming).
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

/// Shared loopback test harness bundled so [`run_case`] stays within
/// the argument budget.
struct LoopbackCase<'a> {
    player: &'a Player,
    magnet: &'a str,
    infohash: &'a str,
    seeder_addr: SocketAddr,
    log: &'a Path,
    snapshot: &'a Path,
}

/// Per-case subtitle request bundled so [`run_case`] stays within the
/// argument budget.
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
    // Start each case from a clean slate for this infohash
    // (the fetcher runs with keep=true, so its unique session
    // dir persists until swept here / at fixture end).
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
        // Loopback only, by construction: the only peer is
        // the seeder and DHT is off, and the magnet carries
        // no tracker (`tr=`) parameters.
        initial_peers: Some(&initial_peers),
        disable_dht: true,
        // Loopback only, as with `disable_dht` above: the
        // engine now self-enforces the VPN gate (issue #16),
        // and this fixture has no VPN by construction.
        vpn_iface: None,
        vpn_policy: VpnPolicy::AllowAbsent,
    };
    let outcome = play_embedded(player, magnet, infohash, &opts).expect("loopback playback");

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

/// Loopback seeder kept alive for the whole fixture test.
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

/// Write the fixture's tiny video and three distinct subtitle files.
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

/// Start the loopback seeder on its own multi-thread runtime, kept
/// alive in this thread for the whole test. The listen port is probed
/// concretely first: librqbit reports the requested range port, so an
/// ephemeral `0..1` range would yield 0.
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
        // output_folder is the content dir itself:
        // librqbit joins output_folder/relative_filename
        // with no torrent-name prefix, so a wrong folder
        // would hash empty placeholders instead of pieces.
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
        // No `tr=` trackers: the seeder is the only peer.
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

    // Prompt hazard: with no `--sub-pick` and >1 candidate the
    // production path prompts on stdin when it is a TTY.
    // Under `cargo test` in CI/harness runs stdin is not a
    // TTY, so `None` exercises the automatic path. If stdin
    // *is* a TTY (interactive run), `Some(1)` is equivalent:
    // it picks ranked[0], the automatic winner / prompt
    // default, without waiting for input.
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
    // (a) No preference: exact-stem untagged `Movie.srt` is
    // the no-lang tier-1 winner.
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
    // No explicit choice (automatic, or the TTY-guarded
    // explicit pick 1 of the untagged winner): no memory.
    assert_eq!(pref, None, "case (a) must record no subtitle pref");

    // (b) `--sub-lang fr`: per the tier table in
    // `subtitle::ranked_subtitle_candidates`, tier 2 (exact
    // stem, untagged) outranks tier 3 (stem-key + requested
    // `fr` tag), so the untagged `Movie.srt` still wins over
    // `Movie.fr.srt` — contrary to the naive expectation.
    // This pins the documented behaviour; do not "fix" it here.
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
    // `--sub-lang fr` with no pick records the requested
    // language even though the untagged file won. (On a TTY
    // `auto_pick` substitutes an explicit pick 1 for the
    // prompt, which instead records the untagged choice:
    // no memory.)
    let expected_pref_b = if auto_pick.is_some() {
        None
    } else {
        Some(SubtitlePref::Lang("fr".to_string()))
    };
    assert_eq!(pref, expected_pref_b, "case (b) recorded pref");

    // (c) `--sub-pick 2`: ranked without a language is
    // [untagged, fr (larger), en], so position 2 is fr.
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

    // (d) `--sub-pick 0`: no subtitle at all.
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
    // Distinct single-file content gives this fixture its own infohash,
    // so its session-dir sweeps cannot race the subtitle fixture above.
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
        disable_dht: true,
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
