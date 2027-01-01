use std::fs;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use assert_cmd::Command;

pub(crate) fn playr() -> Command {
    Command::cargo_bin("playr").expect("playr binary is built for tests")
}

pub(crate) fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    script_file(dir, name, &format!("#!/bin/sh\n{body}\n"))
}

pub(crate) fn script_file(dir: &Path, name: &str, contents: &str) -> PathBuf {
    let path = dir.join(name);
    let mut writer = std::process::Command::new("/bin/sh")
        .args(["-c", "cat > \"$1\" && chmod 755 \"$1\"", "sh"])
        .arg(&path)
        .stdin(std::process::Stdio::piped())
        .spawn()
        .expect("spawn script writer");
    {
        let mut stdin = writer.stdin.take().expect("script writer stdin");
        stdin.write_all(contents.as_bytes()).expect("write script");
    }
    assert!(
        writer.wait().expect("wait script writer").success(),
        "script writer failed"
    );
    path
}

pub(crate) fn logging_player(dir: &Path) -> PathBuf {
    script(
        dir,
        "fake-player",
        "printf '%s\\n' \"$@\" >> \"$PLAYR_TEST_LOG\"\nexit 0",
    )
}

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

pub(crate) fn fake_catalog(_dir: &Path, search_json: &str, metadata_json: &str) -> String {
    fixture_server(vec![
        ("advancedsearch.php", search_json.to_string()),
        ("/metadata/", metadata_json.to_string()),
    ])
}

pub(crate) const TWO_MATCHES: &str = r#"{"response":{"numFound":2,"docs":[{"identifier":"sintel-trailer","title":"Sintel Trailer","downloads":900},{"identifier":"sintel","title":"Sintel","year":2010,"downloads":10}]}}"#;

pub(crate) const SINTEL_FILES: &str = r#"{"files":[{"name":"sintel-240.mp4","size":"100","height":"240"},{"name":"sintel-1080.mp4","size":"500","height":"1080"},{"name":"Sintel.en.srt","size":"1"}]}"#;

pub(crate) const ARCHIVE_BLOCKED_THEN_CLEAN: &str = r#"{"response":{"numFound":2,"docs":[{"identifier":"blocked","title":"Sintel","downloads":10},{"identifier":"clean","title":"Sintel","downloads":10}]}}"#;

pub(crate) const ARCHIVE_BLOCKED_ONLY: &str = r#"{"response":{"numFound":1,"docs":[{"identifier":"blocked","title":"Sintel","downloads":10}]}}"#;

pub(crate) fn fake_search_server(_dir: &Path, yts_json: &str) -> String {
    fixture_server(vec![
        ("list_movies", yts_json.to_string()),
        ("v2/search", "{}".to_string()),
        ("advancedsearch.php", TWO_MATCHES.to_string()),
        ("/metadata/", SINTEL_FILES.to_string()),
    ])
}

pub(crate) const YTS_SINTEL: &str = r#"{"status":"ok","data":{"movie_count":1,"movies":[{"title":"Sintel","title_english":"Sintel","title_long":"Sintel (2010)","year":2010,"torrents":[{"hash":"A779FA758F2229586EEBC2E5960EB32FE5659596","quality":"720p","seeds":39,"peers":8},{"hash":"B779FA758F2229586EEBC2E5960EB32FE5659596","quality":"1080p","seeds":120,"peers":9}]}]}}"#;

pub(crate) const YTS_MIXED_SIZE: &str = r#"{"status":"ok","data":{"movie_count":2,"movies":[{"title":"The Odyssey","title_english":"The Odyssey","title_long":"The Odyssey (2026)","year":2026,"torrents":[{"hash":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","quality":"2160p","seeds":999,"peers":100,"size_bytes":78300000000}]},{"title":"Sintel","title_english":"Sintel","title_long":"Sintel (2010)","year":2010,"torrents":[{"hash":"B779FA758F2229586EEBC2E5960EB32FE5659596","quality":"1080p","seeds":120,"peers":9,"size_bytes":1400000000}]}]}}"#;

pub(crate) const YTS_DEAD: &str = r#"{"status":"ok","data":{"movie_count":1,"movies":[{"title":"Sintel","title_english":"Sintel","title_long":"Sintel (2010)","year":2010,"torrents":[{"hash":"A779","quality":"720p","seeds":39,"peers":8},{"hash":"B779","quality":"1080p","seeds":120,"peers":9}]}]}}"#;

pub(crate) const YTS_EMPTY: &str = r#"{"status":"ok","data":{"movie_count":0}}"#;

pub(crate) fn archive_fallback_server(_dir: &Path, archive_search: &str) -> String {
    fixture_server(vec![
        ("v2/search", "{}".to_string()),
        ("list_movies", YTS_DEAD.to_string()),
        ("advancedsearch.php", archive_search.to_string()),
        (
            "/metadata/blocked",
            r#"{"files":[{"name":"sintel-porn-1080.mp4","size":"500","height":"1080"}]}"#
                .to_string(),
        ),
        ("/metadata/clean", SINTEL_FILES.to_string()),
    ])
}

pub(crate) const KNABEN_BREAKING_BAD: &str = r#"{"hits":[{"title":"Breaking Bad S01E02 1080p WEBRip","hash":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","magnetUrl":"magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&dn=Breaking+Bad","seeders":42,"date":"2013-11-02T10:00:00+00:00"},{"title":"Breaking Bad S01E03 720p","hash":"BBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBBB","magnetUrl":null,"seeders":7}]}"#;

pub(crate) const TVMAZE_SHOW: &str =
    r#"[{"score":0.9,"show":{"id":1396,"name":"Breaking Bad","premiered":"2008-01-20"}}]"#;

pub(crate) const TVMAZE_EPISODES: &str = r#"[{"id":1,"name":"Pilot","season":1,"number":1},{"id":2,"name":"Cat's in the Bag…","season":1,"number":2},{"id":3,"name":"…And the Bag's in the River","season":1,"number":3}]"#;

pub(crate) fn knaben_server(_dir: &Path) -> String {
    fixture_server(vec![
        ("v2/search", KNABEN_BREAKING_BAD.to_string()),
        ("list_movies", YTS_EMPTY.to_string()),
        ("advancedsearch.php", TWO_MATCHES.to_string()),
        ("/metadata/", SINTEL_FILES.to_string()),
        ("/search/shows", TVMAZE_SHOW.to_string()),
        ("/episodes", TVMAZE_EPISODES.to_string()),
    ])
}

pub(crate) fn seed_history(state: &Path, body: &str) -> PathBuf {
    let history_dir = state.join("playr");
    fs::create_dir_all(&history_dir).expect("state dir");
    let path = history_dir.join("history.json");
    fs::write(&path, body).expect("seed history");
    path
}

pub(crate) const SEEDED_HISTORY: &str = r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":100},{"title":"Dark","kind":"episode","season":1,"episode":2,"played_at":300,"position_secs":3723},{"title":"Other Film","kind":"movie","played_at":200,"position_secs":60},{"title":"Tie Show","kind":"episode","season":2,"episode":1,"played_at":200}]}"#;

pub(crate) fn find_on_path(name: &str) -> PathBuf {
    std::env::var_os("PATH")
        .expect("PATH set")
        .to_string_lossy()
        .split(':')
        .map(|dir| Path::new(dir).join(name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| panic!("{name} not found on PATH"))
}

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

pub(crate) fn stdout_of(playr: &mut Command) -> String {
    let output = playr.assert().success().get_output().clone();
    String::from_utf8(output.stdout).expect("stdout is UTF-8")
}

pub(crate) fn playr_temp_dirs(root: &Path) -> Vec<String> {
    fs::read_dir(root)
        .expect("read temp root")
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("playr-"))
        .collect()
}

pub(crate) fn assert_cli_snapshot(name: &str, contents: &str) {
    let mut settings = insta::Settings::clone_current();
    settings.set_snapshot_path("../snapshots");
    settings.set_prepend_module_to_snapshot(false);
    settings.bind(|| insta::assert_snapshot!(name, contents));
}
