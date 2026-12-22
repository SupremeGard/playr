use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

pub(super) const REPORTED_RELEASE: &str =
    "The O.C. Season 01 S01 (1080p WEB-DL x265 HEVC EAC3 Dolby Digital Plus) NoGroup";
pub(super) const LONG_RELEASE: &str = "The Extraordinarily Long Television Show Title That Keeps Going Season 01 S01 (1080p WEB-DL x265 HEVC EAC3) NoGroup";
pub(super) const CLEAN_REPORTED_TITLE: &str = "The O.C.";
pub(super) const CLEAN_LONG_TITLE: &str =
    "The Extraordinarily Long Television Show Title That Keeps Going";

pub(super) struct MockTvMaze {
    pub(super) base: String,
    queries: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockTvMaze {
    pub(super) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock TVMaze server");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let base = format!(
            "http://127.0.0.1:{}",
            listener.local_addr().expect("mock server addr").port()
        );
        let queries = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_queries = Arc::clone(&queries);
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        handle_request(&mut stream, &thread_queries);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Self {
            base,
            queries,
            stop,
            handle: Some(handle),
        }
    }

    fn queries(&self) -> Vec<String> {
        self.queries.lock().expect("mock queries lock").clone()
    }
}

impl Drop for MockTvMaze {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn percent_decode_query(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' if index + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).unwrap_or("");
                if let Ok(value) = u8::from_str_radix(hex, 16) {
                    out.push(value);
                    index += 3;
                } else {
                    out.push(bytes[index]);
                    index += 1;
                }
            }
            b'+' => {
                out.push(b' ');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn response_for_path(path: &str, queries: &Mutex<Vec<String>>) -> (&'static str, &'static str) {
    let Some(query) = path.strip_prefix("/search/shows?q=") else {
        if path == "/shows/1/episodes" {
            return (
                "200 OK",
                r#"[{"season":1,"number":1,"name":"Premiere","image":null,"runtime":44,"airdate":"2003-08-05"},{"season":1,"number":2,"name":"The Model Home","image":null,"runtime":44,"airdate":"2003-08-12"}]"#,
            );
        }
        return ("404 Not Found", "[]");
    };
    let decoded = percent_decode_query(query);
    queries
        .lock()
        .expect("mock queries lock")
        .push(decoded.clone());
    if decoded.eq_ignore_ascii_case(CLEAN_REPORTED_TITLE) {
        (
            "200 OK",
            r#"[{"score":1.0,"show":{"id":1,"name":"The O.C.","image":null}}]"#,
        )
    } else {
        ("200 OK", "[]")
    }
}

fn handle_request(stream: &mut std::net::TcpStream, queries: &Mutex<Vec<String>>) {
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
    let path = request.split_whitespace().nth(1).unwrap_or("/");
    let (status, body) = response_for_path(path, queries);
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}

pub(super) fn assert_clean_mock_queries(mock: &MockTvMaze) {
    let queries = mock.queries();
    assert!(
        queries.iter().any(|query| query == CLEAN_REPORTED_TITLE),
        "Details/TVMaze lookup used the clean display title; queries={queries:?}"
    );
    for query in &queries {
        for raw_fragment in ["Season", "NoGroup", "WEB-DL", "1080p"] {
            assert!(
                !query.contains(raw_fragment),
                "metadata lookup must not send raw release fragment {raw_fragment:?}: {query:?}"
            );
        }
    }
}
