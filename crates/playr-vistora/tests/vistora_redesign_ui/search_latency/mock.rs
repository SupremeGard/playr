use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::support::set_process_env;

pub(super) const KNABEN_ONE_HIT: &str = r#"{"hits":[{"title":"Latency Film 2020 1080p","hash":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA","magnetUrl":"magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&dn=Latency+Film","seeders":42,"tracker":"1337x"}]}"#;
pub(super) const KNABEN_EMPTY: &str = r#"{"hits":[]}"#;
pub(super) const YTS_EMPTY: &str = r#"{"status":"ok","data":{"movie_count":0}}"#;
pub(super) const WIKI_SEARCH: &str = r#"{"query":{"search":[{"title":"Placeholder"}]}}"#;
pub(super) const WIKI_NO_IMAGE: &str = r#"{"query":{"pages":{}}}"#;
pub(super) const NOT_JSON: &str = "not json";

pub(super) struct MockServer {
    pub(super) base: String,
    shared: Arc<Mutex<MockShared>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

#[derive(Default)]
struct MockShared {
    routes: Vec<(String, String)>,
    delays: Vec<(String, u64)>,
    counts: HashMap<String, usize>,
}

impl MockServer {
    pub(super) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock search server");
        listener
            .set_nonblocking(true)
            .expect("nonblocking mock search listener");
        let base = format!(
            "http://127.0.0.1:{}",
            listener.local_addr().expect("mock addr").port()
        );
        let shared = Arc::new(Mutex::new(MockShared::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_shared = Arc::clone(&shared);
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let shared = Arc::clone(&thread_shared);
                        std::thread::spawn(move || handle_request(&mut stream, &shared));
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base,
            shared,
            stop,
            handle: Some(handle),
        }
    }

    pub(super) fn reset(&self, routes: &[(&str, &str)], delays: &[(&str, u64)]) {
        let mut shared = self.shared.lock().expect("mock state lock");
        shared.routes = routes
            .iter()
            .map(|(needle, body)| ((*needle).to_string(), (*body).to_string()))
            .collect();
        shared.delays = delays
            .iter()
            .map(|(needle, millis)| ((*needle).to_string(), *millis))
            .collect();
        shared.counts.clear();
    }

    pub(super) fn count(&self, needle: &str) -> usize {
        self.shared
            .lock()
            .expect("mock state lock")
            .counts
            .get(needle)
            .copied()
            .unwrap_or(0)
    }
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn handle_request(stream: &mut std::net::TcpStream, shared: &Arc<Mutex<MockShared>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut head = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                head.extend_from_slice(&buf[..n]);
                if head.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
        }
    }
    let request = String::from_utf8_lossy(&head);
    let target = request.split_whitespace().nth(1).unwrap_or("/");
    let (status, body, delay) = {
        let mut state = shared.lock().expect("mock state lock");
        let matched = state
            .routes
            .iter()
            .find(|(needle, _)| target.contains(needle.as_str()))
            .map(|(needle, body)| (needle.clone(), body.clone()));
        match matched {
            Some((needle, body)) => {
                *state.counts.entry(needle.clone()).or_default() += 1;
                let delay = state
                    .delays
                    .iter()
                    .find(|(key, _)| *key == needle)
                    .map_or(0, |(_, millis)| *millis);
                drop(state);
                ("200 OK", body, delay)
            }
            None => ("404 Not Found", String::new(), 0),
        }
    };
    if delay > 0 {
        std::thread::sleep(Duration::from_millis(delay));
    }
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

pub(super) fn tmdb_page_json(prefix: &str) -> String {
    tmdb_page_json_count(prefix, 20)
}

pub(super) fn tmdb_page_json_count(prefix: &str, count: usize) -> String {
    let results: Vec<String> = (0..count)
        .map(|index| {
            format!(
                r#"{{"id":{},"title":"{prefix} {}","release_date":"2020-01-01","poster_path":"/poster{index}.jpg","vote_average":7.0}}"#,
                1000 + index,
                index
            )
        })
        .collect();
    format!(
        r#"{{"page":1,"total_pages":1,"results":[{}]}}"#,
        results.join(",")
    )
}

pub(super) fn set_search_env(base: &str) {
    set_process_env(
        "PLAYR_KNABEN_URL",
        Some(&format!("{base}/knaben/v2/search")),
    );
    set_process_env(
        "PLAYR_YTS_URL",
        Some(&format!("{base}/yts/list_movies.json")),
    );
    set_process_env(
        "PLAYR_ARCHIVE_API",
        Some(&format!("{base}/archive/advancedsearch.php")),
    );
    set_process_env(
        "PLAYR_ARCHIVE_METADATA",
        Some(&format!("{base}/archive/metadata")),
    );
    set_process_env("PLAYR_TMDB_API", Some(&format!("{base}/tmdb/3")));
    set_process_env(
        "PLAYR_WIKIPEDIA_API",
        Some(&format!("{base}/wiki/w/api.php")),
    );
}

pub(super) fn clear_search_env() {
    for key in [
        "PLAYR_KNABEN_URL",
        "PLAYR_YTS_URL",
        "PLAYR_ARCHIVE_API",
        "PLAYR_ARCHIVE_METADATA",
        "PLAYR_TMDB_API",
        "PLAYR_WIKIPEDIA_API",
        "PLAYR_TEST_ARTWORK_HOOK",
        "PLAYR_TEST_ARTWORK_DELAY_MS",
        "PLAYR_TEST_ENRICH_HOLD_FILE",
    ] {
        set_process_env(key, None);
    }
}
