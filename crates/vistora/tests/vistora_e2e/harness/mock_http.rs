use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

pub(crate) fn tmdb_page(page: u32, total_pages: u32, results: &[String]) -> String {
    format!(
        r#"{{"page":{page},"total_pages":{total_pages},"results":[{}]}}"#,
        results.join(",")
    )
}

pub(crate) fn tmdb_movie(
    id: i64,
    title: &str,
    year: i64,
    rating: f64,
    genre_ids: &[i64],
) -> String {
    let genres = genre_ids
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"id":{id},"adult":false,"title":"{title}","release_date":"{year}-01-01","overview":"Fixture synopsis.","poster_path":null,"vote_average":{rating},"genre_ids":[{genres}]}}"#
    )
}

pub(crate) fn tmdb_tv(id: i64, name: &str, year: i64, rating: f64, genre_ids: &[i64]) -> String {
    let genres = genre_ids
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(",");
    format!(
        r#"{{"id":{id},"adult":false,"name":"{name}","first_air_date":"{year}-01-01","overview":"Fixture synopsis.","poster_path":null,"vote_average":{rating},"genre_ids":[{genres}]}}"#
    )
}

pub(crate) fn knaben_page(titles: &[&str]) -> String {
    let rows: Vec<serde_json::Value> = titles
        .iter()
        .enumerate()
        .map(|(index, title)| {
            let hash = format!("{:040X}", index + 1);
            serde_json::json!({
                "title": title,
                "hash": hash,
                "magnetUrl": format!("magnet:?xt=urn:btih:{hash}&dn={title}"),
                "seeders": 42,
                "tracker": "1337x"
            })
        })
        .collect();
    serde_json::json!({ "hits": rows }).to_string()
}

struct Route {
    needle: String,
    body: String,
    delay_ms: u64,
}

#[derive(Default)]
struct Shared {
    routes: Vec<Route>,
    counts: HashMap<String, usize>,
}

pub(crate) struct MockServer {
    base: String,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl MockServer {
    pub(crate) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock server");
        listener
            .set_nonblocking(true)
            .expect("nonblocking mock listener");
        let base = format!(
            "http://127.0.0.1:{}",
            listener.local_addr().expect("mock server addr").port()
        );
        let shared = Arc::new(Mutex::new(Shared::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_shared = Arc::clone(&shared);
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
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

    pub(crate) fn base(&self) -> &str {
        &self.base
    }

    pub(crate) fn reset(&self) {
        let mut shared = self.shared.lock().expect("mock state lock");
        shared.routes.clear();
        shared.counts.clear();
    }

    pub(crate) fn route(&self, needle: &str, body: &str) {
        self.route_delayed(needle, body, 0);
    }

    pub(crate) fn route_delayed(&self, needle: &str, body: &str, delay_ms: u64) {
        let mut shared = self.shared.lock().expect("mock state lock");
        shared.routes.retain(|route| route.needle != needle);
        shared.routes.push(Route {
            needle: needle.to_string(),
            body: body.to_string(),
            delay_ms,
        });
    }

    pub(crate) fn reset_routes(&self, routes: &[(&str, &str)], delays: &[(&str, u64)]) {
        let mut shared = self.shared.lock().expect("mock state lock");
        shared.routes = routes
            .iter()
            .map(|&(needle, body)| Route {
                needle: needle.to_string(),
                body: body.to_string(),
                delay_ms: delays
                    .iter()
                    .find(|&&(key, _)| key == needle)
                    .map_or(0, |&(_, millis)| millis),
            })
            .collect();
        shared.counts.clear();
    }

    pub(crate) fn count(&self, needle: &str) -> usize {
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

fn handle_request(stream: &mut TcpStream, shared: &Arc<Mutex<Shared>>) {
    let target = read_request_target(stream);
    let matched = {
        let mut state = shared.lock().expect("mock state lock");
        let Some((needle, body, delay_ms)) = state
            .routes
            .iter()
            .find(|route| target.contains(route.needle.as_str()))
            .map(|route| (route.needle.clone(), route.body.clone(), route.delay_ms))
        else {
            return write_json_response(stream, "404 Not Found", "");
        };
        *state.counts.entry(needle).or_default() += 1;
        drop(state);
        (body, delay_ms)
    };
    if matched.1 > 0 {
        std::thread::sleep(Duration::from_millis(matched.1));
    }
    write_json_response(stream, "200 OK", &matched.0);
}

pub(crate) fn read_request_target(stream: &mut TcpStream) -> String {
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
    request.split_whitespace().nth(1).unwrap_or("/").to_string()
}

pub(crate) fn write_json_response(stream: &mut TcpStream, status: &str, body: &str) {
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}
