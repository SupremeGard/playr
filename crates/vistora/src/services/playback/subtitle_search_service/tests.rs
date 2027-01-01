use std::collections::HashMap;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use super::*;

#[derive(Clone)]
struct MockResponse {
    status: u16,
    reason: &'static str,
    content_type: &'static str,
    body: Vec<u8>,
    delay: Duration,
}

impl MockResponse {
    fn json(status: u16, reason: &'static str, body: &str) -> Self {
        Self {
            status,
            reason,
            content_type: "application/json",
            body: body.as_bytes().to_vec(),
            delay: Duration::ZERO,
        }
    }

    fn bytes(body: impl Into<Vec<u8>>) -> Self {
        Self {
            status: 200,
            reason: "OK",
            content_type: "application/octet-stream",
            body: body.into(),
            delay: Duration::ZERO,
        }
    }

    fn delayed(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
}

#[derive(Clone)]
struct Route {
    method: String,
    needle: String,
    response: MockResponse,
}

#[derive(Clone, Debug)]
struct RecordedRequest {
    method: String,
    target: String,
    headers: HashMap<String, String>,
    body: String,
}

impl RecordedRequest {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }
}

struct MockState {
    routes: Vec<Route>,
    requests: Vec<RecordedRequest>,
}

struct MockServer {
    base: String,
    state: Arc<Mutex<MockState>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockServer {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        listener
            .set_nonblocking(true)
            .expect("nonblocking mock listener");
        let base = format!(
            "http://127.0.0.1:{}",
            listener.local_addr().expect("mock addr").port()
        );
        let state = Arc::new(Mutex::new(MockState {
            routes: Vec::new(),
            requests: Vec::new(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_state = Arc::clone(&state);
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let state = Arc::clone(&thread_state);
                        std::thread::spawn(move || handle_connection(&mut stream, &state));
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
            state,
            stop,
            handle: Some(handle),
        }
    }

    fn base(&self) -> &str {
        &self.base
    }

    fn route(&self, method: &str, needle: &str, response: MockResponse) {
        let mut state = self.state.lock().expect("mock state lock");
        state
            .routes
            .retain(|route| !(route.method == method && route.needle == needle));
        state.routes.push(Route {
            method: method.to_string(),
            needle: needle.to_string(),
            response,
        });
    }

    fn requests(&self) -> Vec<RecordedRequest> {
        self.state.lock().expect("mock state lock").requests.clone()
    }

    fn count(&self) -> usize {
        self.state.lock().expect("mock state lock").requests.len()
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

fn read_request(
    stream: &mut TcpStream,
) -> Option<(String, String, HashMap<String, String>, String)> {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let mut head = Vec::new();
    let mut buf = [0_u8; 4096];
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
    let split = head.windows(4).position(|window| window == b"\r\n\r\n")?;
    let head_text = String::from_utf8_lossy(&head[..split]);
    let mut lines = head_text.split("\r\n");
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }
    let length = headers
        .get("content-length")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = head[split + 4..].to_vec();
    while body.len() < length {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => body.extend_from_slice(&buf[..n]),
        }
    }
    body.truncate(length);
    Some((
        method,
        target,
        headers,
        String::from_utf8_lossy(&body).into_owned(),
    ))
}

fn handle_connection(stream: &mut TcpStream, state: &Arc<Mutex<MockState>>) {
    let Some((method, target, headers, body)) = read_request(stream) else {
        return;
    };
    let recorded = RecordedRequest {
        method: method.clone(),
        target: target.clone(),
        headers,
        body,
    };
    let response = {
        let mut locked = state.lock().expect("mock state lock");
        locked.requests.push(recorded);
        locked
            .routes
            .iter()
            .find(|route| route.method == method && target.contains(route.needle.as_str()))
            .map(|route| route.response.clone())
    };
    let Some(response) = response else {
        let _ = write!(
            stream,
            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        return;
    };
    if !response.delay.is_zero() {
        std::thread::sleep(response.delay);
    }
    let head = format!(
        "HTTP/1.1 {} {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        response.status,
        response.reason,
        response.content_type,
        response.body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&response.body);
    let _ = stream.flush();
}

fn write_pattern_file(path: &Path, total_size: usize) {
    let mut data = vec![0_u8; total_size];
    for (index, byte) in data.iter_mut().enumerate() {
        if index < 64 * 1024 {
            *byte = 1;
        } else if index >= total_size - 64 * 1024 {
            *byte = 2;
        } else {
            *byte = 0xAA;
        }
    }
    std::fs::write(path, data).expect("write hash fixture");
}

#[test]
fn opensubtitles_hash_matches_fixture_vectors() {
    assert_eq!(
        opensubtitles_hash_chunks(128 * 1024, &[], &[]),
        "0000000000020000"
    );
    assert_eq!(
        opensubtitles_hash_chunks(
            128 * 1024,
            &[1, 0, 0, 0, 0, 0, 0, 0],
            &[2, 0, 0, 0, 0, 0, 0, 0]
        ),
        "0000000000020003"
    );
    assert_eq!(
        opensubtitles_hash_chunks(128 * 1024, &[8, 7, 6, 5, 4, 3, 2, 1], &[]),
        "0102030405080708",
        "64-bit words are summed little-endian"
    );
    let first = vec![1_u8; 64 * 1024];
    let last = vec![2_u8; 64 * 1024];
    assert_eq!(
        opensubtitles_hash_chunks(128 * 1024, &first, &last),
        "6060606060626000"
    );
    let all_ff = vec![0xFF_u8; 64 * 1024];
    assert_eq!(
        opensubtitles_hash_chunks(256 * 1024, &all_ff, &all_ff),
        "000000000003c000"
    );
    assert_eq!(
        opensubtitles_hash_chunks(128 * 1024, &[0xFF; 7], &[]),
        "0000000000020000",
        "partial trailing words are ignored"
    );
}

#[test]
fn opensubtitles_hash_file_reads_first_and_last_chunks() {
    let dir = tempfile::tempdir().expect("tempdir");
    let video = dir.path().join("fixture.mp4");
    write_pattern_file(&video, 160 * 1024);
    assert_eq!(
        opensubtitles_hash_file(&video).expect("hash fixture"),
        "606060606062e000"
    );
    assert_eq!(
        local_media_hash(video.to_str()).as_deref(),
        Some("606060606062e000")
    );
    assert_eq!(local_media_hash(None), None);
    assert_eq!(local_media_hash(Some("https://example.com/film.mp4")), None);

    let small = dir.path().join("small.mp4");
    std::fs::write(&small, b"tiny").expect("write small fixture");
    assert_eq!(
        opensubtitles_hash_file(&small),
        Err(SubtitleSearchError::HashFileTooSmall)
    );
    assert!(matches!(
        opensubtitles_hash_file(&dir.path().join("missing.mp4")),
        Err(SubtitleSearchError::HashIo(_))
    ));
}

#[test]
fn search_request_validates_and_builds_encoded_query() {
    let request =
        SubtitleSearchRequest::new("  Amélie & Co  ", Some("pt-BR"), Some("0123456789ABCDEF"))
            .expect("valid request");
    assert_eq!(request.query, "Amélie & Co");
    assert_eq!(request.language.as_deref(), Some("pt"));
    assert_eq!(request.movie_hash.as_deref(), Some("0123456789abcdef"));
    assert_eq!(
        build_search_url("https://api.opensubtitles.com/", &request),
        "https://api.opensubtitles.com/api/v1/subtitles?query=Am%C3%A9lie%20%26%20Co&languages=pt&moviehash=0123456789abcdef"
    );
    let minimal = SubtitleSearchRequest::new("Film", None, None).expect("minimal request");
    assert_eq!(
        build_search_url("http://127.0.0.1:9", &minimal),
        "http://127.0.0.1:9/api/v1/subtitles?query=Film"
    );
    assert_eq!(
        SubtitleSearchRequest::new("   ", Some("en"), None),
        Err(SubtitleSearchError::EmptyQuery)
    );
    assert_eq!(
        SubtitleSearchRequest::new(&"x".repeat(201), None, None),
        Err(SubtitleSearchError::QueryTooLong)
    );
    assert_eq!(
        SubtitleSearchRequest::new("Film", Some("klingon"), None),
        Err(SubtitleSearchError::InvalidLanguage("klingon".to_string()))
    );
    assert_eq!(
        SubtitleSearchRequest::new("Film", Some("English"), None)
            .expect("language alias")
            .language
            .as_deref(),
        Some("en")
    );
    assert!(
        SubtitleSearchRequest::new("Film", None, Some("not-a-hash"))
            .expect("invalid hash is ignored")
            .movie_hash
            .is_none()
    );
}

#[test]
fn env_overrides_base_url_and_key_without_persisting() {
    assert_eq!(
        resolve_base_url_with(None, None),
        "https://api.opensubtitles.com"
    );
    assert_eq!(
        resolve_base_url_with(None, Some(" http://127.0.0.1:7777/ ")),
        "http://127.0.0.1:7777"
    );
    assert_eq!(
        resolve_base_url_with(Some("http://override"), Some("http://env")),
        "http://override"
    );
    assert_eq!(
        resolve_api_key_with(Some("configured"), Some("env-key")).as_deref(),
        Some("env-key")
    );
    assert_eq!(
        resolve_api_key_with(Some("configured"), Some("  ")).as_deref(),
        Some("configured")
    );
    assert_eq!(resolve_api_key_with(Some("   "), None), None);
}

#[test]
fn search_response_parsing_reads_results_and_exact_match_flag() {
    let body = serde_json::json!({
        "total_count": 2,
        "data": [
            {
                "attributes": {
                    "language": "en",
                    "download_count": 42,
                    "hearing_impaired": true,
                    "from_trusted": true,
                    "moviehash_match": true,
                    "files": [{ "file_id": 101, "file_name": "Movie.2020.en.srt" }]
                }
            },
            {
                "attributes": {
                    "language": "French",
                    "download_count": "7",
                    "files": [{ "file_id": "202", "file_name": "Movie.2020.fr.ass" }]
                }
            }
        ]
    });
    let results = parse_search_response(&body.to_string()).expect("parse results");
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].file_id, 101);
    assert_eq!(results[0].file_name, "Movie.2020.en.srt");
    assert_eq!(results[0].language, "en");
    assert_eq!(results[0].format, "SRT");
    assert_eq!(results[0].download_count, 42);
    assert!(results[0].hearing_impaired);
    assert!(results[0].from_trusted);
    assert!(results[0].exact_match);
    assert_eq!(results[1].file_id, 202);
    assert_eq!(results[1].language, "french");
    assert_eq!(results[1].format, "ASS");
    assert_eq!(results[1].download_count, 7);
    assert!(!results[1].exact_match);

    for bad in [
        "not json",
        r#"{"data": {}}"#,
        r#"{"other": []}"#,
        r#"{"data": [{"attributes": {}}]}"#,
    ] {
        assert!(
            matches!(
                parse_search_response(bad),
                Err(SubtitleSearchError::MalformedResponse(_))
            ),
            "{bad}"
        );
    }
    assert_eq!(
        parse_search_response(r#"{"data": []}"#),
        Err(SubtitleSearchError::NoResults)
    );
}

#[test]
fn download_response_parsing_validates_links() {
    let base = "http://127.0.0.1:7788";
    let ticket = parse_download_response(
        base,
        r#"{"link": "http://127.0.0.1:7788/cdn/film.srt", "file_name": "Film.en.srt"}"#,
    )
    .expect("download ticket");
    assert_eq!(ticket.link, "http://127.0.0.1:7788/cdn/film.srt");
    assert_eq!(ticket.file_name.as_deref(), Some("Film.en.srt"));
    let relative = parse_download_response(base, r#"{"link": "/cdn/film.srt"}"#)
        .expect("relative link uses base origin");
    assert_eq!(relative.link, "http://127.0.0.1:7788/cdn/film.srt");
    for bad in [
        "not json",
        r#"{"file_name": "x.srt"}"#,
        r#"{"link": "file:///etc/passwd"}"#,
        r#"{"link": "https://"}"#,
    ] {
        assert!(
            matches!(
                parse_download_response(base, bad),
                Err(SubtitleSearchError::MalformedResponse(_))
            ),
            "{bad}"
        );
    }
}

#[test]
fn safe_file_names_strip_paths_and_unsupported_extensions() {
    assert_eq!(safe_subtitle_file_name("../../etc/passwd"), "passwd.srt");
    assert_eq!(
        safe_subtitle_file_name("C:\\temp\\..\\Movie.2020.en.SRT"),
        "Movie.2020.en.srt"
    );
    assert_eq!(
        safe_subtitle_file_name("Movie.2020.en.ass"),
        "Movie.2020.en.ass"
    );
    assert_eq!(safe_subtitle_file_name("Movie.en.sup"), "Movie.en.sup");
    assert_eq!(safe_subtitle_file_name("evil.sh"), "evil.sh.srt");
    assert_eq!(safe_subtitle_file_name(""), "subtitle.srt");
    assert_eq!(safe_subtitle_file_name(".."), "subtitle.srt");
    assert_eq!(safe_subtitle_file_name("CON.srt"), "subtitle-CON.srt");
    let long = safe_subtitle_file_name(&format!("{}.srt", "a".repeat(500)));
    assert!(
        Path::new(&long)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("srt")),
        "{long}"
    );
    assert_eq!(long.len(), 96 + 4);
    assert!(!long.contains('/') && !long.contains('\\'));
}

#[test]
fn downloaded_subtitles_use_collision_free_owner_only_files_and_size_caps() {
    let dir = tempfile::tempdir().expect("tempdir");
    let existing = dir.path().join("Movie.en.srt");
    std::fs::write(&existing, b"existing").expect("write existing");

    let first = write_downloaded_subtitle(dir.path(), "Movie.en.srt", b"first").expect("write 1");
    assert_eq!(first, dir.path().join("Movie.en-1.srt"));
    assert_eq!(std::fs::read(&first).expect("read first"), b"first");

    let second = write_downloaded_subtitle(dir.path(), "Movie.en.srt", b"second").expect("write 2");
    assert_eq!(second, dir.path().join("Movie.en-2.srt"));
    assert_eq!(std::fs::read(&second).expect("read second"), b"second");
    let third = write_downloaded_subtitle(dir.path(), "Movie.en.srt", b"third").expect("write 3");
    assert_eq!(third, dir.path().join("Movie.en-3.srt"));
    assert_eq!(std::fs::read(&third).expect("read third"), b"third");
    assert_eq!(
        std::fs::read(&existing).expect("existing intact"),
        b"existing"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&second)
            .expect("metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
    }

    let escaped = write_downloaded_subtitle(dir.path(), "../../outside.srt", b"safe")
        .expect("path traversal is sanitized");
    assert_eq!(escaped.parent(), Some(dir.path()));
    assert_eq!(
        escaped.file_name().and_then(|name| name.to_str()),
        Some("outside.srt")
    );

    let too_big =
        vec![0_u8; usize::try_from(MAX_SUBTITLE_FILE_BYTES).expect("limit fits usize") + 1];
    assert_eq!(
        write_downloaded_subtitle(dir.path(), "big.srt", &too_big),
        Err(SubtitleSearchError::FileTooLarge(MAX_SUBTITLE_FILE_BYTES))
    );
    assert_eq!(
        write_downloaded_subtitle(dir.path(), "empty.srt", &[]),
        Err(SubtitleSearchError::EmptyFile)
    );
    assert!(!dir.path().join("big.srt").exists());
}

#[test]
fn missing_key_and_status_errors_map_to_clean_messages() {
    let client =
        SubtitleSearchClient::with_parts("http://127.0.0.1:9", "  ", Duration::from_secs(1));
    let request = SubtitleSearchRequest::new("Film", None, None).expect("request");
    let cancel = AtomicBool::new(false);
    assert_eq!(
        client.search(&request, &cancel),
        Err(SubtitleSearchError::MissingApiKey)
    );
    assert_eq!(
        SubtitleSearchError::MissingApiKey.to_string(),
        "Add an OpenSubtitles API key in Settings or set PLAYR_VISTORA_OPENSUBTITLES_KEY to search online."
    );

    for (status, expected) in [
        (401, SubtitleSearchError::Unauthorized),
        (403, SubtitleSearchError::Forbidden),
        (500, SubtitleSearchError::Http(500)),
    ] {
        let server = MockServer::start();
        server.route(
            "GET",
            "/api/v1/subtitles",
            MockResponse::json(status, "Error", ""),
        );
        let client =
            SubtitleSearchClient::with_parts(server.base(), "test-key", Duration::from_secs(2));
        assert_eq!(client.search(&request, &cancel), Err(expected));
    }
    assert!(
        SubtitleSearchError::Unauthorized
            .to_string()
            .contains("401")
    );
    assert!(SubtitleSearchError::Forbidden.to_string().contains("403"));
}

#[test]
fn timeout_and_malformed_and_no_results_map_cleanly() {
    let request = SubtitleSearchRequest::new("Film", None, None).expect("request");
    let cancel = AtomicBool::new(false);

    let slow = MockServer::start();
    slow.route(
        "GET",
        "/api/v1/subtitles",
        MockResponse::json(200, "OK", r#"{"data": []}"#).delayed(Duration::from_millis(350)),
    );
    let client = SubtitleSearchClient::with_parts(slow.base(), "key", Duration::from_millis(80));
    assert_eq!(
        client.search(&request, &cancel),
        Err(SubtitleSearchError::Timeout)
    );
    assert!(
        SubtitleSearchError::Timeout
            .to_string()
            .contains("timed out")
    );

    let server = MockServer::start();
    server.route(
        "GET",
        "/api/v1/subtitles",
        MockResponse::json(200, "OK", "not json"),
    );
    let client = SubtitleSearchClient::with_parts(server.base(), "key", Duration::from_secs(2));
    assert!(matches!(
        client.search(&request, &cancel),
        Err(SubtitleSearchError::MalformedResponse(_))
    ));
    server.route(
        "GET",
        "/api/v1/subtitles",
        MockResponse::json(200, "OK", r#"{"data": []}"#),
    );
    assert_eq!(
        client.search(&request, &cancel),
        Err(SubtitleSearchError::NoResults)
    );

    let pre_cancelled = AtomicBool::new(true);
    assert_eq!(
        client.search(&request, &pre_cancelled),
        Err(SubtitleSearchError::Cancelled)
    );
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one end-to-end test checks search, request headers, download, file write, and cancel"
)]
fn mock_server_end_to_end_search_download_and_write() {
    let server = MockServer::start();
    let base = server.base().to_string();
    let search_body = serde_json::json!({
        "data": [
            {
                "attributes": {
                    "language": "en",
                    "download_count": 12,
                    "moviehash_match": true,
                    "files": [{ "file_id": 101, "file_name": "Movie.2020.en.srt" }]
                }
            },
            {
                "attributes": {
                    "language": "fr",
                    "download_count": 3,
                    "files": [{ "file_id": 202, "file_name": "Movie.2020.fr.srt" }]
                }
            }
        ]
    });
    server.route(
        "GET",
        "/api/v1/subtitles",
        MockResponse::json(200, "OK", &search_body.to_string()),
    );
    server.route(
        "POST",
        "/api/v1/download",
        MockResponse::json(
            200,
            "OK",
            &serde_json::json!({
                "link": format!("{base}/cdn/Movie.2020.en.srt"),
                "file_name": "Movie.2020.en.srt",
            })
            .to_string(),
        ),
    );
    let subtitle_bytes = b"1\n00:00:01,000 --> 00:00:02,000\nHello from the mock\n";
    server.route(
        "GET",
        "/cdn/Movie.2020.en.srt",
        MockResponse::bytes(subtitle_bytes.to_vec()),
    );

    let client = SubtitleSearchClient::with_parts(&base, "test-key", Duration::from_secs(2));
    let request = SubtitleSearchRequest::new("Amélie", Some("French"), Some("0123456789abcdef"))
        .expect("request");
    let cancel = AtomicBool::new(false);
    let results = client.search(&request, &cancel).expect("search succeeds");
    assert_eq!(results.len(), 2);
    assert!(results[0].exact_match);
    assert!(!results[1].exact_match);

    let dir = tempfile::tempdir().expect("tempdir");
    let downloaded = client
        .download_to_directory(&results[0], dir.path(), &cancel)
        .expect("download succeeds");
    assert_eq!(downloaded.file_name, "Movie.2020.en.srt");
    assert_eq!(downloaded.path, dir.path().join("Movie.2020.en.srt"));
    assert_eq!(
        std::fs::read(&downloaded.path).expect("read downloaded subtitle"),
        subtitle_bytes
    );

    let requests = server.requests();
    assert_eq!(requests.len(), 3, "{requests:?}");
    assert_eq!(requests[0].method, "GET");
    assert_eq!(
        requests[0].target,
        "/api/v1/subtitles?query=Am%C3%A9lie&languages=fr&moviehash=0123456789abcdef"
    );
    assert_eq!(requests[0].header("api-key"), Some("test-key"));
    assert!(
        requests[0]
            .header("user-agent")
            .is_some_and(|value| value.starts_with("Vistora/"))
    );
    assert_eq!(requests[0].header("accept"), Some("application/json"));

    assert_eq!(requests[1].method, "POST");
    assert_eq!(requests[1].target, "/api/v1/download");
    assert_eq!(requests[1].header("api-key"), Some("test-key"));
    assert_eq!(requests[1].header("content-type"), Some("application/json"));
    let body: serde_json::Value =
        serde_json::from_str(&requests[1].body).expect("download body is JSON");
    assert_eq!(body["file_id"], 101);

    assert_eq!(requests[2].method, "GET");
    assert_eq!(requests[2].target, "/cdn/Movie.2020.en.srt");
    assert!(
        requests[2].header("user-agent").is_some(),
        "download fetch sends User-Agent"
    );
    assert_eq!(
        requests[2].header("api-key"),
        None,
        "API key is not leaked to the download host"
    );

    cancel.store(true, Ordering::Relaxed);
    assert_eq!(
        client.search(&request, &cancel),
        Err(SubtitleSearchError::Cancelled)
    );
    assert_eq!(server.count(), 3, "cancelled search makes no request");
}

#[test]
fn download_errors_map_status_size_and_empty_body() {
    let result = SubtitleSearchResult {
        file_id: 7,
        file_name: "film.srt".to_string(),
        language: "en".to_string(),
        format: "SRT".to_string(),
        download_count: 0,
        hearing_impaired: false,
        from_trusted: false,
        exact_match: false,
    };
    let cancel = AtomicBool::new(false);
    let dir = tempfile::tempdir().expect("tempdir");

    let server = MockServer::start();
    let base = server.base().to_string();
    server.route(
        "POST",
        "/api/v1/download",
        MockResponse::json(401, "Unauthorized", ""),
    );
    let client = SubtitleSearchClient::with_parts(&base, "key", Duration::from_secs(2));
    assert_eq!(
        client.download_to_directory(&result, dir.path(), &cancel),
        Err(SubtitleSearchError::Unauthorized)
    );

    server.route(
        "POST",
        "/api/v1/download",
        MockResponse::json(
            200,
            "OK",
            &serde_json::json!({ "link": format!("{base}/cdn/empty.srt") }).to_string(),
        ),
    );
    server.route("GET", "/cdn/empty.srt", MockResponse::bytes(Vec::new()));
    assert_eq!(
        client.download_to_directory(&result, dir.path(), &cancel),
        Err(SubtitleSearchError::EmptyFile)
    );

    server.route(
        "POST",
        "/api/v1/download",
        MockResponse::json(
            200,
            "OK",
            &serde_json::json!({ "link": format!("{base}/cdn/big.srt") }).to_string(),
        ),
    );
    server.route(
        "GET",
        "/cdn/big.srt",
        MockResponse::bytes(vec![
            b'x';
            usize::try_from(MAX_SUBTITLE_FILE_BYTES)
                .expect("limit fits usize")
                + 1
        ]),
    );
    assert_eq!(
        client.download_to_directory(&result, dir.path(), &cancel),
        Err(SubtitleSearchError::FileTooLarge(MAX_SUBTITLE_FILE_BYTES))
    );
    assert!(!dir.path().join("film.srt").exists());
}
