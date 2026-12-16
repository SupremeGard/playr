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

#[expect(
    clippy::too_many_arguments,
    reason = "loopback fixture case driver; a params struct would obscure the harness; shrink tracked by the size-budget.toml ratchet (scripts/size-budget.py)"
)]
fn run_case(
    player: &Player,
    magnet: &str,
    infohash: &str,
    seeder_addr: SocketAddr,
    sub_lang: Option<&str>,
    sub_pick: Option<usize>,
    log: &Path,
    snapshot: &Path,
) -> (Vec<String>, Option<String>, Option<SubtitlePref>) {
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
        sub_lang,
        sub_pick,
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

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the four sequential cases share one seeder and must not run in parallel (fixed session dir); shrink tracked by the size-budget.toml ratchet (scripts/size-budget.py)"
)]
fn loopback_torrent_subtitle_selection_hands_the_ranked_winner_to_the_player() {
    let root = tempfile::tempdir().expect("tempdir");
    let content_dir = root.path().join("content");
    std::fs::create_dir_all(&content_dir).expect("content dir");

    let untagged = marked("UNTAGGED-SUBTITLE-MARKER ", 96);
    let english = marked("ENGLISH-SUBTITLE-MARKER ", 64);
    let french = marked("FRENCH-SUBTITLE-MARKER ", 192);
    std::fs::write(content_dir.join("Movie.mkv"), vec![0x5a_u8; 8192]).expect("write video");
    std::fs::write(content_dir.join("Movie.srt"), &untagged).expect("write untagged sub");
    std::fs::write(content_dir.join("Movie.en.srt"), &english).expect("write en sub");
    std::fs::write(content_dir.join("Movie.fr.srt"), &french).expect("write fr sub");

    let player_dir = root.path().join("player");
    std::fs::create_dir_all(&player_dir).expect("player dir");
    let log = root.path().join("player-argv.log");
    let snapshot = root.path().join("handed-subtitle.srt");
    let player_path = write_fake_player(&player_dir, &log, &snapshot);
    let player = Player::parse(&player_path.to_string_lossy()).expect("parse fake player");

    // Seeder on its own multi-thread runtime, kept alive in
    // this thread for the whole test. The listen port is
    // probed concretely first: librqbit reports the requested
    // range port, so an ephemeral `0..1` range would yield 0.
    let seeder_runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("seeder runtime");
    let (seeder_session, _seeded, seeder_addr, magnet, infohash) = seeder_runtime.block_on(async {
        let created = librqbit::create_torrent(
            &content_dir,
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
            root.path().join("seeder-session"),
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

    // (a) No preference: exact-stem untagged `Movie.srt` is
    // the no-lang tier-1 winner.
    let (argv, handed, pref) = run_case(
        &player,
        &magnet,
        &infohash,
        seeder_addr,
        None,
        auto_pick,
        &log,
        &snapshot,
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
        &player,
        &magnet,
        &infohash,
        seeder_addr,
        Some("fr"),
        auto_pick,
        &log,
        &snapshot,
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
        &player,
        &magnet,
        &infohash,
        seeder_addr,
        None,
        Some(2),
        &log,
        &snapshot,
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
        &player,
        &magnet,
        &infohash,
        seeder_addr,
        None,
        Some(0),
        &log,
        &snapshot,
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

    remove_session_dirs(&infohash);
    seeder_runtime.block_on(async {
        seeder_session.stop().await;
    });
}
