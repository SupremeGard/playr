//! Shared harness for the CLI end-to-end tests: fake `yt-dlp`/player
//! scripts, loopback fixture servers, snapshot setup, and the small
//! builders every area module uses. Keep area-specific fixtures in
//! their area module; only cross-area helpers live here.

use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use assert_cmd::Command;

/// Command for the compiled `playr` binary under test.
pub(crate) fn playr() -> Command {
    Command::cargo_bin("playr").expect("playr binary is built for tests")
}

/// Write an executable shell script into `dir`.
pub(crate) fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\n{body}\n")).expect("write script");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).expect("chmod script");
    path
}

/// A player that appends its arguments to the file named by `PLAYR_TEST_LOG`.
pub(crate) fn logging_player(dir: &Path) -> PathBuf {
    script(
        dir,
        "fake-player",
        "printf '%s\\n' \"$@\" >> \"$PLAYR_TEST_LOG\"\nexit 0",
    )
}

/// Serve fixture responses on a loopback port: `(needle, body)` pairs
/// matched against the request path, first match wins; anything else is
/// a 404. Returns the base URL (e.g. `http://127.0.0.1:12345`). The
/// thread runs until the test process exits.
pub(crate) fn fixture_server(routes: Vec<(&'static str, String)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture server");
    let base = format!(
        "http://127.0.0.1:{}",
        listener.local_addr().expect("fixture addr").port()
    );
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut head: Vec<u8> = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        head.extend_from_slice(&buf[..n]);
                        if head.windows(4).any(|w| w == b"\r\n\r\n") || head.len() >= 16384 {
                            break;
                        }
                    }
                }
            }
            let text = String::from_utf8_lossy(&head);
            let path = text
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .unwrap_or("");
            let (status, body) = routes
                .iter()
                .find(|(needle, _)| path.contains(needle))
                .map_or(("404 Not Found", String::new()), |(_, body)| {
                    ("200 OK", body.clone())
                });
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    base
}

/// A fixture server answering catalog searches and metadata lookups.
/// Returns its base URL; tests point the engines at it via PLAYR_* env vars.
pub(crate) fn fake_catalog(_dir: &Path, search_json: &str, metadata_json: &str) -> String {
    fixture_server(vec![
        ("advancedsearch.php", search_json.to_string()),
        ("/metadata/", metadata_json.to_string()),
    ])
}

/// Internet Archive search fixture with two Sintel hits.
pub(crate) const TWO_MATCHES: &str = r#"{"response":{"numFound":2,"docs":[{"identifier":"sintel-trailer","title":"Sintel Trailer","downloads":900},{"identifier":"sintel","title":"Sintel","year":2010,"downloads":10}]}}"#;

/// Internet Archive metadata fixture listing Sintel files.
pub(crate) const SINTEL_FILES: &str = r#"{"files":[{"name":"sintel-240.mp4","size":"100","height":"240"},{"name":"sintel-1080.mp4","size":"500","height":"1080"},{"name":"Sintel.en.srt","size":"1"}]}"#;

/// A fixture server answering every search engine: Knaben, YTS by API,
/// 1337x by category-search listing plus detail page, and the archive
/// catalog. Returns its base URL.
pub(crate) fn fake_search_server(
    _dir: &Path,
    yts_json: &str,
    x1337_listing: &str,
    x1337_detail: &str,
) -> String {
    fixture_server(vec![
        ("/torrent/", x1337_detail.to_string()),
        ("category-search", x1337_listing.to_string()),
        ("list_movies", yts_json.to_string()),
        ("v2/search", "{}".to_string()),
        ("advancedsearch.php", TWO_MATCHES.to_string()),
        ("/metadata/", SINTEL_FILES.to_string()),
    ])
}

/// YTS listing fixture: one Sintel movie, two torrent variants.
pub(crate) const YTS_SINTEL: &str = r#"{"status":"ok","data":{"movie_count":1,"movies":[{"title":"Sintel","title_english":"Sintel","title_long":"Sintel (2010)","year":2010,"torrents":[{"hash":"A779FA758F2229586EEBC2E5960EB32FE5659596","quality":"720p","seeds":39,"peers":8},{"hash":"B779FA758F2229586EEBC2E5960EB32FE5659596","quality":"1080p","seeds":120,"peers":9}]}]}}"#;

/// YTS variants whose hashes are too short to be infohashes, so the
/// magnets built from them are invalid: the embedded engine rejects
/// them offline, which is how a dead copy surfaces without network.
pub(crate) const YTS_DEAD: &str = r#"{"status":"ok","data":{"movie_count":1,"movies":[{"title":"Sintel","title_english":"Sintel","title_long":"Sintel (2010)","year":2010,"torrents":[{"hash":"A779","quality":"720p","seeds":39,"peers":8},{"hash":"B779","quality":"1080p","seeds":120,"peers":9}]}]}}"#;

/// YTS listing fixture with no movies.
pub(crate) const YTS_EMPTY: &str = r#"{"status":"ok","data":{"movie_count":0}}"#;

/// 1337x category-search listing fixture for one Sintel torrent.
pub(crate) const X1337_LISTING: &str = r#"<table><tbody><tr><td class="coll-1 name"><a href="/torrent/111/Sintel-2010-1080p/">Sintel 2010 1080p BluRay x264</a></td><td class="coll-2 time">2024</td><td class="coll-3 seeds">1234</td><td class="coll-4 leeches">5</td><td class="coll-5 size">1.4 GB</td></tr></tbody></table>"#;

/// 1337x detail-page fixture carrying the Sintel magnet link.
pub(crate) const X1337_DETAIL: &str = r#"<div class="detail magnet"><a href="magnet:?xt=urn:btih:CCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCCC&amp;dn=Sintel+2010">Magnet Download</a></div>"#;

/// Knaben search fixture with two Breaking Bad episode hits.
pub(crate) const KNABEN_BREAKING_BAD: &str = r#"{"hits":[{"title":"Breaking Bad S01E02 1080p WEBRip","hash":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","magnetUrl":"magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&dn=Breaking+Bad","seeders":42,"date":"2013-11-02T10:00:00+00:00"},{"title":"Breaking Bad S01E03 720p","hash":"BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB","magnetUrl":null,"seeders":7}]}"#;

/// `TVMaze` show-search fixture matching Breaking Bad.
pub(crate) const TVMAZE_SHOW: &str =
    r#"[{"score":0.9,"show":{"id":1396,"name":"Breaking Bad","premiered":"2008-01-20"}}]"#;

/// `TVMaze` episode fixture for Breaking Bad season 1.
pub(crate) const TVMAZE_EPISODES: &str = r#"[{"id":1,"name":"Pilot","season":1,"number":1},{"id":2,"name":"Cat's in the Bag…","season":1,"number":2},{"id":3,"name":"…And the Bag's in the River","season":1,"number":3}]"#;

/// A fixture server where Knaben answers and YTS/1337x have nothing.
pub(crate) fn knaben_server(_dir: &Path) -> String {
    fixture_server(vec![
        ("v2/search", KNABEN_BREAKING_BAD.to_string()),
        ("list_movies", YTS_EMPTY.to_string()),
        ("category-search", String::new()),
        ("advancedsearch.php", TWO_MATCHES.to_string()),
        ("/metadata/", SINTEL_FILES.to_string()),
        ("/search/shows", TVMAZE_SHOW.to_string()),
        ("/episodes", TVMAZE_EPISODES.to_string()),
    ])
}

/// Seed `$XDG_STATE_HOME/playr/history.json` under `state` and return it.
pub(crate) fn seed_history(state: &Path, body: &str) -> PathBuf {
    let history_dir = state.join("playr");
    fs::create_dir_all(&history_dir).expect("state dir");
    let path = history_dir.join("history.json");
    fs::write(&path, body).expect("seed history");
    path
}

/// Seeded history fixture: four entries, two with resume positions.
pub(crate) const SEEDED_HISTORY: &str = r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":100},{"title":"Dark","kind":"episode","season":1,"episode":2,"played_at":300,"position_secs":3723},{"title":"Other Film","kind":"movie","played_at":200,"position_secs":60},{"title":"Tie Show","kind":"episode","season":2,"episode":1,"played_at":200}]}"#;

/// Locate a real executable by name on this test process's PATH.
pub(crate) fn find_on_path(name: &str) -> PathBuf {
    std::env::var_os("PATH")
        .expect("PATH set")
        .to_string_lossy()
        .split(':')
        .map(|dir| Path::new(dir).join(name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| panic!("{name} not found on PATH"))
}

/// Serve fixed bytes for every request on a loopback port. The shared
/// `fixture_server` routes carry `String` bodies, which cannot hold a
/// binary `.tar.xz` (UTF-8 lossy conversion would corrupt it), so the
/// ffmpeg archive e2e uses this dedicated binary-serving loop instead
/// of refactoring every fixture route to `Vec<u8>`.
pub(crate) fn binary_server(bytes: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind binary server");
    let base = format!(
        "http://127.0.0.1:{}",
        listener.local_addr().expect("binary server addr").port()
    );
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut head: Vec<u8> = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        head.extend_from_slice(&buf[..n]);
                        if head.windows(4).any(|w| w == b"\r\n\r\n") || head.len() >= 16384 {
                            break;
                        }
                    }
                }
            }
            let mut response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            )
            .into_bytes();
            response.extend_from_slice(&bytes);
            let _ = stream.write_all(&response);
        }
    });
    base
}

/// Run `playr` and return its stdout as text (snapshot helper).
pub(crate) fn stdout_of(playr: &mut Command) -> String {
    let output = playr.assert().success().get_output().clone();
    String::from_utf8(output.stdout).expect("stdout is UTF-8")
}

/// Assert `contents` against a snapshot kept at its pre-split
/// path (`tests/snapshots/cli__<name>.snap`).
///
/// Moving the snapshot tests into area submodules would
/// otherwise change both the snapshot directory (now
/// `tests/cli/snapshots/`) and the module-prefixed file
/// name, silently orphaning the checked-in snapshots.
/// Pinning the path and the full `cli__<name>` file name
/// here keeps the snapshot files byte-identical and
/// `INSTA_UPDATE=no` still fails on drift.
pub(crate) fn assert_cli_snapshot(name: &str, contents: &str) {
    let mut settings = insta::Settings::clone_current();
    settings.set_snapshot_path("../snapshots");
    settings.set_prepend_module_to_snapshot(false);
    settings.bind(|| insta::assert_snapshot!(name, contents));
}
