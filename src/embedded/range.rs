//! Localhost HTTP range server helpers for embedded torrent playback.
//!
//! Parses single-range `Range:` headers and request heads, and serves the
//! chosen torrent file over a loopback TCP connection with the exact
//! `200`/`206`/`416`/HEAD responses the player expects.

use std::io::Write as _;
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[cfg(feature = "embedded-torrent")]
use std::net::{Shutdown, SocketAddr, TcpListener};
#[cfg(feature = "embedded-torrent")]
use std::sync::atomic::{AtomicU64, AtomicUsize};
#[cfg(feature = "embedded-torrent")]
use std::sync::{Arc, Mutex};

#[cfg(feature = "embedded-torrent")]
use tracing::debug;

use crate::error::{Error, Result};

/// Longest HTTP request head the range server will read, in bytes.
const MAX_HEAD_BYTES: usize = 8192;
/// Streaming chunk size between the torrent engine and the player socket.
pub(super) const CHUNK_BYTES: usize = 64 * 1024;
/// Entropy bytes behind a per-session capability token (256 bits).
const CAPABILITY_BYTES: usize = 32;
/// Hard cap on concurrent range-server connection workers.
#[cfg(feature = "embedded-torrent")]
const MAX_CONCURRENT_CONNECTIONS: usize = 12;
/// Overall deadline for receiving a complete HTTP request head.
const HEAD_READ_TIMEOUT: Duration = Duration::from_secs(5);
/// Socket write timeout applied to accepted range-server connections.
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum wait for one read/seek slice before re-checking shutdown.
const SHUTDOWN_POLL_INTERVAL: Duration = Duration::from_millis(250);
/// Bound on the loopback connect that wakes the accept loop on shutdown.
#[cfg(feature = "embedded-torrent")]
const WAKE_CONNECT_TIMEOUT: Duration = Duration::from_millis(500);

/// Per-session loopback capability: the URL path token handed only to
/// the player and the exact `Host` authority the server answers for.
#[derive(Debug, Clone)]
pub(crate) struct RangeAuth {
    token: String,
    host: String,
}

impl RangeAuth {
    /// Generate a fresh capability for a listener bound on
    /// `127.0.0.1:port` using the OS CSPRNG (issue #110).
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] when the OS random source fails.
    pub(crate) fn for_loopback_port(port: u16) -> Result<Self> {
        let mut bytes = [0u8; CAPABILITY_BYTES];
        getrandom::fill(&mut bytes).map_err(|error| Error::Io(std::io::Error::other(error)))?;
        let token = bytes.iter().fold(
            String::with_capacity(CAPABILITY_BYTES * 2),
            |mut token, byte| {
                use std::fmt::Write as _;
                let _ = write!(token, "{byte:02x}");
                token
            },
        );
        Ok(Self::with_token(port, token))
    }

    fn with_token(port: u16, token: String) -> Self {
        Self {
            token,
            host: format!("127.0.0.1:{port}"),
        }
    }

    /// The player-facing capability URL for `filename`.
    #[must_use]
    pub(crate) fn url(&self, filename: &str) -> String {
        format!(
            "http://{}/s/{}/{}",
            self.host,
            self.token,
            crate::search::percent_encode(filename, false)
        )
    }

    /// Authorize a parsed request: `Host` must match the bound loopback
    /// authority and the target must carry this session's exact token
    /// (constant-time comparison). Returns the rejection status line.
    pub(crate) fn authorize(&self, request: &RequestHead) -> std::result::Result<(), &'static str> {
        match request.host.as_deref() {
            Some(host) if host.eq_ignore_ascii_case(&self.host) => {}
            _ => return Err("403 Forbidden"),
        }
        let path = request.target.split(['?', '#']).next().unwrap_or_default();
        let candidate = path
            .strip_prefix("/s/")
            .and_then(|rest| rest.split('/').next())
            .unwrap_or_default();
        if constant_time_eq(candidate.as_bytes(), self.token.as_bytes()) {
            Ok(())
        } else {
            Err("404 Not Found")
        }
    }
}

/// Compare two byte strings without data-dependent early exit.
fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter()
        .zip(right)
        .fold(0u8, |diff, (a, b)| diff | (a ^ b))
        == 0
}

/// Outcome of parsing one `Range:` header against a file length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ByteRange {
    /// No (or unusable) range: serve the whole file with `200`.
    Full,
    /// Inclusive `start..=end` slice: serve with `206`.
    Partial { start: u64, end: u64 },
    /// Range outside the file or malformed: answer `416`.
    Invalid,
}

/// Parse a single-range `bytes=` header. Suffix ranges (`bytes=-N`)
/// mean the last `N` bytes; open ranges run to the end of the file.
#[must_use]
pub(crate) fn parse_range(header: Option<&str>, len: u64) -> ByteRange {
    let Some(header) = header else {
        return ByteRange::Full;
    };
    let Some(spec) = header.trim().strip_prefix("bytes=") else {
        return ByteRange::Invalid;
    };
    if spec.contains(',') {
        return ByteRange::Invalid;
    }
    let Some((start_text, end_text)) = spec.split_once('-') else {
        return ByteRange::Invalid;
    };
    let (start_text, end_text) = (start_text.trim(), end_text.trim());
    if start_text.is_empty() {
        // Suffix range: the last N bytes.
        let Ok(suffix) = end_text.parse::<u64>() else {
            return ByteRange::Invalid;
        };
        if suffix == 0 || len == 0 {
            return ByteRange::Invalid;
        }
        let start = len.saturating_sub(suffix);
        return ByteRange::Partial {
            start,
            end: len - 1,
        };
    }
    let Ok(start) = start_text.parse::<u64>() else {
        return ByteRange::Invalid;
    };
    if start >= len {
        return ByteRange::Invalid;
    }
    if end_text.is_empty() {
        return ByteRange::Partial {
            start,
            end: len - 1,
        };
    }
    let Ok(end) = end_text.parse::<u64>() else {
        return ByteRange::Invalid;
    };
    if end < start {
        return ByteRange::Invalid;
    }
    ByteRange::Partial {
        start,
        end: end.min(len - 1),
    }
}

/// Parsed pieces of one HTTP request head needed by the range server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RequestHead {
    pub(crate) method: String,
    pub(crate) target: String,
    pub(crate) host: Option<String>,
    pub(crate) range: Option<String>,
}

/// Extract method, request target, `Host`, and `Range` from an HTTP
/// request head. Conflicting duplicate `Host` headers make the head
/// malformed (`None`).
#[must_use]
pub(crate) fn parse_request_head(head: &str) -> Option<RequestHead> {
    let mut lines = head.lines();
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let mut host: Option<String> = None;
    let mut range = None;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        let value = value.trim();
        if name.eq_ignore_ascii_case("host") {
            if let Some(previous) = &host
                && !previous.eq_ignore_ascii_case(value)
            {
                return None;
            }
            host = Some(value.to_string());
        } else if name.eq_ignore_ascii_case("range") {
            range = Some(value.to_string());
        }
    }
    Some(RequestHead {
        method,
        target,
        host,
        range,
    })
}

/// The chosen file's streaming identity within the torrent.
#[derive(Debug, Clone, Copy)]
pub(super) struct ServedFile {
    pub(super) id: usize,
    pub(super) len: u64,
}

impl ServedFile {
    pub(super) const fn new(id: usize, len: u64) -> Self {
        Self { id, len }
    }
}

fn configure_stream(
    stream: &TcpStream,
    read_timeout: Duration,
    write_timeout: Duration,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(read_timeout))?;
    stream.set_write_timeout(Some(write_timeout))?;
    Ok(())
}

fn read_request_head(
    stream: &mut TcpStream,
    shutdown: &AtomicBool,
    timeout: Duration,
) -> Option<String> {
    use std::io::Read as _;

    let deadline = Instant::now() + timeout;
    let mut head = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        if shutdown.load(Ordering::Acquire) {
            return None;
        }
        if head.len() >= MAX_HEAD_BYTES || head.ends_with(b"\r\n\r\n") {
            break;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return None;
        }
        let slice = remaining.min(SHUTDOWN_POLL_INTERVAL);
        if stream.set_read_timeout(Some(slice)).is_err() {
            return None;
        }
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => head.extend_from_slice(&chunk[..n]),
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                if Instant::now() >= deadline {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
    Some(String::from_utf8_lossy(&head).into_owned())
}

fn respond_status(stream: &mut TcpStream, status: &str) {
    let response = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    let _ = stream.write_all(response.as_bytes());
}

fn range_not_satisfiable_response(file_len: u64) -> String {
    format!(
        "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{file_len}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

fn respond_range_not_satisfiable(stream: &mut TcpStream, file_len: u64) {
    let _ = stream.write_all(range_not_satisfiable_response(file_len).as_bytes());
}

fn resolve_range(
    stream: &mut TcpStream,
    header: Option<&str>,
    file_len: u64,
) -> Option<(&'static str, u64, u64)> {
    match parse_range(header, file_len) {
        ByteRange::Full => Some(("200 OK", 0, file_len)),
        ByteRange::Partial { start, end } => Some(("206 Partial Content", start, end + 1)),
        ByteRange::Invalid => {
            respond_range_not_satisfiable(stream, file_len);
            None
        }
    }
}

fn response_head(status: &str, start: u64, end: u64, file_len: u64) -> String {
    let length = end.saturating_sub(start);
    let mut response = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nAccept-Ranges: bytes\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n"
    );
    if status.starts_with("206") {
        use std::fmt::Write as _;
        let _ = write!(
            response,
            "Content-Range: bytes {start}-{}/{file_len}\r\n",
            end - 1
        );
    }
    response.push_str("\r\n");
    response
}

/// Per-session state shared by the range server accept loop and workers.
#[cfg(feature = "embedded-torrent")]
struct RangeShared {
    handle: tokio::runtime::Handle,
    torrent: Arc<librqbit::ManagedTorrent>,
    file: ServedFile,
    auth: Arc<RangeAuth>,
    shutdown: Arc<AtomicBool>,
}

#[cfg(feature = "embedded-torrent")]
impl RangeShared {
    fn is_shutdown(&self) -> bool {
        self.shutdown.load(Ordering::Acquire)
    }
}

/// Engine state handed to [`RangeServer`] when its accept loop starts.
#[cfg(feature = "embedded-torrent")]
pub(super) struct RangeServerConfig {
    pub(super) handle: tokio::runtime::Handle,
    pub(super) torrent: Arc<librqbit::ManagedTorrent>,
    pub(super) file: ServedFile,
    pub(super) auth: Arc<RangeAuth>,
}

/// Bounded range-server accept loop plus its tracked connection workers.
#[cfg(feature = "embedded-torrent")]
pub(super) struct RangeServer {
    addr: SocketAddr,
    shutdown: Arc<AtomicBool>,
    workers: Arc<RangeWorkers>,
    accept: Option<std::thread::JoinHandle<()>>,
}

#[cfg(feature = "embedded-torrent")]
impl RangeServer {
    /// Start the blocking accept loop for an already-bound loopback listener.
    pub(super) fn spawn(listener: TcpListener, config: RangeServerConfig) -> std::io::Result<Self> {
        let shutdown = Arc::new(AtomicBool::new(false));
        let shared = Arc::new(RangeShared {
            handle: config.handle,
            torrent: config.torrent,
            file: config.file,
            auth: config.auth,
            shutdown: Arc::clone(&shutdown),
        });
        let handler = move |stream: TcpStream| serve_connection(stream, &shared);
        Self::spawn_with_handler(listener, shutdown, handler)
    }

    fn spawn_with_handler<F>(
        listener: TcpListener,
        shutdown: Arc<AtomicBool>,
        handler: F,
    ) -> std::io::Result<Self>
    where
        F: Fn(TcpStream) + Send + Sync + 'static,
    {
        let addr = listener.local_addr()?;
        let workers = Arc::new(RangeWorkers::default());
        let handler = Arc::new(handler);
        let accept = {
            let shutdown = Arc::clone(&shutdown);
            let workers = Arc::clone(&workers);
            std::thread::Builder::new()
                .name("playr-range-accept".to_string())
                .spawn(move || accept_loop(&listener, &shutdown, &workers, &handler))?
        };
        Ok(Self {
            addr,
            shutdown,
            workers,
            accept: Some(accept),
        })
    }

    /// Stop accepting, cancel active sockets, and join every worker.
    pub(super) fn stop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
        if let Some(accept) = self.accept.take() {
            if let Err(error) = TcpStream::connect_timeout(&self.addr, WAKE_CONNECT_TIMEOUT) {
                debug!(%error, "could not wake torrent range server accept loop");
            }
            if accept.join().is_err() {
                debug!("torrent range server accept thread panicked");
            }
        }
        self.workers.stop_and_join();
    }
}

#[cfg(feature = "embedded-torrent")]
impl Drop for RangeServer {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(feature = "embedded-torrent")]
#[derive(Default)]
struct RangeWorkers {
    active: AtomicUsize,
    state: Mutex<WorkerState>,
    next_id: AtomicU64,
}

#[cfg(feature = "embedded-torrent")]
#[derive(Default)]
struct WorkerState {
    sockets: Vec<(u64, TcpStream)>,
    handles: Vec<std::thread::JoinHandle<()>>,
}

#[cfg(feature = "embedded-torrent")]
impl RangeWorkers {
    fn try_acquire(self: &Arc<Self>, stream: &TcpStream) -> Option<ConnectionSlot> {
        let acquired = self
            .active
            .try_update(Ordering::AcqRel, Ordering::Acquire, |active| {
                (active < MAX_CONCURRENT_CONNECTIONS).then_some(active + 1)
            })
            .is_ok();
        if !acquired {
            return None;
        }
        let Ok(cancel_socket) = stream.try_clone() else {
            self.active.fetch_sub(1, Ordering::AcqRel);
            return None;
        };
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.state
            .lock()
            .expect("range worker state poisoned")
            .sockets
            .push((id, cancel_socket));
        Some(ConnectionSlot {
            workers: Arc::clone(self),
            id,
        })
    }

    fn register_handle(&self, handle: std::thread::JoinHandle<()>) {
        let finished = {
            let mut state = self.state.lock().expect("range worker state poisoned");
            let mut finished = Vec::new();
            let mut running = Vec::with_capacity(state.handles.len() + 1);
            for handle in state.handles.drain(..) {
                if handle.is_finished() {
                    finished.push(handle);
                } else {
                    running.push(handle);
                }
            }
            running.push(handle);
            state.handles = running;
            finished
        };
        for handle in finished {
            if handle.join().is_err() {
                debug!("torrent range connection worker panicked");
            }
        }
    }

    fn stop_and_join(&self) {
        let handles = {
            let mut state = self.state.lock().expect("range worker state poisoned");
            for (_, socket) in &state.sockets {
                if let Err(error) = socket.shutdown(Shutdown::Both) {
                    debug!(%error, "could not shut down range connection socket");
                }
            }
            state.sockets.clear();
            std::mem::take(&mut state.handles)
        };
        for handle in handles {
            if handle.join().is_err() {
                debug!("torrent range connection worker panicked");
            }
        }
    }
}

#[cfg(feature = "embedded-torrent")]
struct ConnectionSlot {
    workers: Arc<RangeWorkers>,
    id: u64,
}

#[cfg(feature = "embedded-torrent")]
impl Drop for ConnectionSlot {
    fn drop(&mut self) {
        {
            let mut state = self
                .workers
                .state
                .lock()
                .expect("range worker state poisoned");
            if let Some(index) = state.sockets.iter().position(|(id, _)| *id == self.id) {
                state.sockets.swap_remove(index);
            }
        }
        self.workers.active.fetch_sub(1, Ordering::AcqRel);
    }
}

#[cfg(feature = "embedded-torrent")]
fn accept_loop<F>(
    listener: &TcpListener,
    shutdown: &Arc<AtomicBool>,
    workers: &Arc<RangeWorkers>,
    handler: &Arc<F>,
) where
    F: Fn(TcpStream) + Send + Sync + 'static,
{
    while !shutdown.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _)) => {
                if shutdown.load(Ordering::Acquire) {
                    break;
                }
                spawn_worker(stream, workers, handler);
            }
            Err(error) => {
                if shutdown.load(Ordering::Acquire) {
                    break;
                }
                debug!(%error, "torrent range server accept failed");
                break;
            }
        }
    }
}

#[cfg(feature = "embedded-torrent")]
fn spawn_worker<F>(stream: TcpStream, workers: &Arc<RangeWorkers>, handler: &Arc<F>)
where
    F: Fn(TcpStream) + Send + Sync + 'static,
{
    let Some(slot) = workers.try_acquire(&stream) else {
        return;
    };
    let handler = Arc::clone(handler);
    let spawned = std::thread::Builder::new()
        .name("playr-range-conn".to_string())
        .spawn(move || {
            let _slot = slot;
            handler(stream);
        });
    match spawned {
        Ok(handle) => workers.register_handle(handle),
        Err(error) => debug!(%error, "could not spawn torrent range connection worker"),
    }
}

#[cfg(feature = "embedded-torrent")]
fn serve_connection(mut stream: TcpStream, shared: &RangeShared) {
    if shared.is_shutdown() || configure_stream(&stream, HEAD_READ_TIMEOUT, WRITE_TIMEOUT).is_err()
    {
        return;
    }
    let Some(head_text) = read_request_head(&mut stream, &shared.shutdown, HEAD_READ_TIMEOUT)
    else {
        return;
    };
    let Some(request) = parse_request_head(&head_text) else {
        respond_status(&mut stream, "400 Bad Request");
        return;
    };
    if request.method != "GET" && request.method != "HEAD" {
        respond_status(&mut stream, "405 Method Not Allowed");
        return;
    }
    if let Err(status) = shared.auth.authorize(&request) {
        respond_status(&mut stream, status);
        return;
    }
    let Some((status, start, end)) =
        resolve_range(&mut stream, request.range.as_deref(), shared.file.len)
    else {
        return;
    };
    let length = end.saturating_sub(start);
    let response = response_head(status, start, end, shared.file.len);
    if stream.write_all(response.as_bytes()).is_err() {
        return;
    }
    if request.method == "HEAD" || length == 0 || shared.is_shutdown() {
        return;
    }
    stream_body(stream, shared, start, length);
}

#[cfg(feature = "embedded-torrent")]
fn stream_body(mut writer: TcpStream, shared: &RangeShared, start: u64, length: u64) {
    use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};

    let handle = shared.handle.clone();
    let torrent = Arc::clone(&shared.torrent);
    let shutdown = Arc::clone(&shared.shutdown);
    let file = shared.file;
    handle.block_on(async move {
        let mut file_stream = match torrent.stream(file.id) {
            Ok(stream) => stream,
            Err(e) => {
                debug!(%e, "could not open torrent stream");
                return;
            }
        };
        if start > 0 {
            let mut seeked = false;
            while !shutdown.load(Ordering::Acquire) {
                match tokio::time::timeout(
                    SHUTDOWN_POLL_INTERVAL,
                    file_stream.seek(std::io::SeekFrom::Start(start)),
                )
                .await
                {
                    Ok(Ok(_)) => {
                        seeked = true;
                        break;
                    }
                    Ok(Err(e)) => {
                        debug!(%e, "torrent stream seek failed");
                        return;
                    }
                    Err(_) => {}
                }
            }
            if !seeked {
                return;
            }
        }
        let mut remaining = length;
        let mut buf = vec![0u8; CHUNK_BYTES];
        while remaining > 0 && !shutdown.load(Ordering::Acquire) {
            let want = usize::try_from(remaining.min(buf.len() as u64)).unwrap_or(buf.len());
            match tokio::time::timeout(SHUTDOWN_POLL_INTERVAL, file_stream.read(&mut buf[..want]))
                .await
            {
                Ok(Ok(0)) => break,
                Ok(Ok(n)) => {
                    if shutdown.load(Ordering::Acquire) || writer.write_all(&buf[..n]).is_err() {
                        break;
                    }
                    remaining -= n as u64;
                }
                Ok(Err(e)) => {
                    debug!(%e, "torrent stream read failed");
                    break;
                }
                Err(_) => {}
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_parsing_covers_full_open_ended_bounded_and_suffix() {
        assert_eq!(parse_range(None, 1000), ByteRange::Full);
        assert_eq!(
            parse_range(Some("bytes=100-"), 1000),
            ByteRange::Partial {
                start: 100,
                end: 999
            }
        );
        assert_eq!(
            parse_range(Some("bytes=100-199"), 1000),
            ByteRange::Partial {
                start: 100,
                end: 199
            }
        );
        assert_eq!(
            parse_range(Some("bytes=-100"), 1000),
            ByteRange::Partial {
                start: 900,
                end: 999
            }
        );
        // End past EOF clamps; suffix longer than the file takes it all.
        assert_eq!(
            parse_range(Some("bytes=900-5000"), 1000),
            ByteRange::Partial {
                start: 900,
                end: 999
            }
        );
        assert_eq!(
            parse_range(Some("bytes=-5000"), 1000),
            ByteRange::Partial { start: 0, end: 999 }
        );
    }

    #[test]
    fn range_parsing_rejects_out_of_range_and_malformed_headers() {
        assert_eq!(parse_range(Some("bytes=1000-"), 1000), ByteRange::Invalid);
        assert_eq!(parse_range(Some("bytes=200-100"), 1000), ByteRange::Invalid);
        assert_eq!(parse_range(Some("bytes=-0"), 1000), ByteRange::Invalid);
        assert_eq!(parse_range(Some("bytes=0-"), 0), ByteRange::Invalid);
        assert_eq!(parse_range(Some("bytes=abc-def"), 1000), ByteRange::Invalid);
        assert_eq!(parse_range(Some("bytes=0-1,3-4"), 1000), ByteRange::Invalid);
        assert_eq!(parse_range(Some("items=0-1"), 1000), ByteRange::Invalid);
        assert_eq!(parse_range(Some("bytes=100"), 1000), ByteRange::Invalid);
    }

    #[test]
    fn range_responses_preserve_200_206_416_status_and_headers() {
        let full = response_head("200 OK", 0, 4096, 4096);
        assert!(full.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(full.contains("Content-Length: 4096\r\n"));
        assert!(!full.contains("Content-Range:"));

        let partial = response_head("206 Partial Content", 10, 20, 4096);
        assert!(partial.starts_with("HTTP/1.1 206 Partial Content\r\n"));
        assert!(partial.contains("Content-Length: 10\r\n"));
        assert!(partial.contains("Content-Range: bytes 10-19/4096\r\n"));

        let unsat = range_not_satisfiable_response(4096);
        assert!(unsat.starts_with("HTTP/1.1 416 Range Not Satisfiable\r\n"));
        assert!(unsat.contains("Content-Range: bytes */4096\r\n"));
        assert!(unsat.contains("Content-Length: 0\r\n"));
    }

    #[test]
    fn request_head_yields_method_target_host_and_range_case_insensitively() {
        let head = "GET /Sintel.mkv HTTP/1.1\r\nHost: 127.0.0.1\r\nRange: bytes=10-20\r\n\r\n";
        let request = parse_request_head(head).expect("request line");
        assert_eq!(request.method, "GET");
        assert_eq!(request.target, "/Sintel.mkv");
        assert_eq!(request.host.as_deref(), Some("127.0.0.1"));
        assert_eq!(request.range.as_deref(), Some("bytes=10-20"));

        let request = parse_request_head("HEAD /x HTTP/1.1\r\n\r\n").expect("request line");
        assert_eq!(request.method, "HEAD");
        assert_eq!(request.target, "/x");
        assert_eq!(request.host, None);
        assert_eq!(request.range, None);
        assert_eq!(parse_request_head(""), None);
        assert_eq!(
            parse_request_head("GET / HTTP/1.1\r\nHost: a\r\nHost: b\r\n"),
            None
        );
    }

    fn test_auth() -> RangeAuth {
        RangeAuth::with_token(3347, "ab".repeat(CAPABILITY_BYTES))
    }

    fn request(target: &str, host: Option<&str>) -> RequestHead {
        RequestHead {
            method: "GET".to_string(),
            target: target.to_string(),
            host: host.map(str::to_string),
            range: None,
        }
    }

    #[test]
    fn range_auth_url_and_requests_require_exact_token_and_host() {
        let auth = test_auth();
        let url = auth.url("My Film.mkv");
        let token = "ab".repeat(CAPABILITY_BYTES);
        assert!(url.starts_with(&format!("http://127.0.0.1:3347/s/{token}/")));
        assert!(url.ends_with("My%20Film.mkv"));

        let valid_target = format!("/s/{token}/My%20Film.mkv");
        assert_eq!(
            auth.authorize(&request(&valid_target, Some("127.0.0.1:3347"))),
            Ok(())
        );
        assert_eq!(
            auth.authorize(&request(&format!("/s/{token}"), Some("127.0.0.1:3347"))),
            Ok(())
        );
        assert_eq!(
            auth.authorize(&request(
                &format!("/s/{token}/other?x=1"),
                Some("127.0.0.1:3347")
            )),
            Ok(())
        );

        // Missing or wrong Host is refused even with the right token.
        assert_eq!(
            auth.authorize(&request(&valid_target, None)),
            Err("403 Forbidden")
        );
        assert_eq!(
            auth.authorize(&request(&valid_target, Some("localhost:3347"))),
            Err("403 Forbidden")
        );
        assert_eq!(
            auth.authorize(&request(&valid_target, Some("127.0.0.1:9999"))),
            Err("403 Forbidden")
        );

        // Missing or wrong capability is refused even with a valid Host.
        let host = Some("127.0.0.1:3347");
        assert_eq!(
            auth.authorize(&request("/My%20Film.mkv", host)),
            Err("404 Not Found")
        );
        let wrong = "cd".repeat(CAPABILITY_BYTES);
        assert_eq!(
            auth.authorize(&request(&format!("/s/{wrong}/file"), host)),
            Err("404 Not Found")
        );
        assert_eq!(
            auth.authorize(&request(&format!("/other/{token}/file"), host)),
            Err("404 Not Found")
        );
        assert_eq!(
            auth.authorize(&request(&format!("/s/{token}x/file"), host)),
            Err("404 Not Found")
        );
    }

    #[test]
    fn generated_capabilities_are_unique_and_hex_encoded() {
        let first = RangeAuth::for_loopback_port(1001).expect("first capability");
        let second = RangeAuth::for_loopback_port(1001).expect("second capability");
        assert_eq!(first.token.len(), CAPABILITY_BYTES * 2);
        assert!(first.token.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_ne!(first.token, second.token);
        assert!(first.url("x.mkv").contains(&first.token));
        assert!(!first.url("x.mkv").contains(&second.token));
    }

    #[test]
    fn constant_time_eq_matches_equality() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
        assert!(constant_time_eq(b"", b""));
    }

    #[cfg(feature = "embedded-torrent")]
    fn wait_for(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !condition() {
            assert!(
                Instant::now() < deadline,
                "condition not met before deadline"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(feature = "embedded-torrent")]
    fn spawn_test_server<F>(handler: F) -> (RangeServer, SocketAddr, Arc<AtomicBool>)
    where
        F: Fn(TcpStream) + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let addr = listener.local_addr().expect("test listener addr");
        let shutdown = Arc::new(AtomicBool::new(false));
        let server = RangeServer::spawn_with_handler(listener, Arc::clone(&shutdown), handler)
            .expect("spawn test range server");
        (server, addr, shutdown)
    }

    #[cfg(feature = "embedded-torrent")]
    #[test]
    fn range_server_caps_connections_and_rejects_excess_without_spawning_workers() {
        use std::io::Read as _;

        let entered = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let exited = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let handler_entered = Arc::clone(&entered);
        let handler_exited = Arc::clone(&exited);
        let (mut server, addr, _shutdown) = spawn_test_server(move |mut stream| {
            handler_entered.fetch_add(1, Ordering::AcqRel);
            let mut byte = [0u8; 1];
            let _ = stream.read(&mut byte);
            handler_exited.fetch_add(1, Ordering::AcqRel);
        });
        let mut clients: Vec<TcpStream> = (0..MAX_CONCURRENT_CONNECTIONS)
            .map(|_| TcpStream::connect(addr).expect("connect within cap"))
            .collect();
        wait_for(|| entered.load(Ordering::Acquire) == MAX_CONCURRENT_CONNECTIONS);

        let mut excess = TcpStream::connect(addr).expect("connect excess");
        excess
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("set excess read timeout");
        let mut buf = [0u8; 1];
        match excess.read(&mut buf) {
            Ok(0) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::ConnectionReset
                        | std::io::ErrorKind::ConnectionAborted
                        | std::io::ErrorKind::BrokenPipe
                        | std::io::ErrorKind::UnexpectedEof
                ) => {}
            other => panic!("excess connection was not rejected promptly: {other:?}"),
        }
        assert_eq!(entered.load(Ordering::Acquire), MAX_CONCURRENT_CONNECTIONS);

        clients.pop();
        wait_for(|| exited.load(Ordering::Acquire) >= 1);
        let _replacement = TcpStream::connect(addr).expect("connect replacement");
        wait_for(|| entered.load(Ordering::Acquire) == MAX_CONCURRENT_CONNECTIONS + 1);
        assert_eq!(
            entered.load(Ordering::Acquire),
            MAX_CONCURRENT_CONNECTIONS + 1
        );
        let started = Instant::now();
        server.stop();
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "stop should cancel and join workers promptly"
        );
        assert_eq!(
            exited.load(Ordering::Acquire),
            MAX_CONCURRENT_CONNECTIONS + 1
        );
    }

    #[cfg(feature = "embedded-torrent")]
    #[test]
    fn slowloris_request_head_is_bounded_by_overall_deadline() {
        use std::io::Write as _;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind listener");
        let addr = listener.local_addr().expect("listener addr");
        let mut writer = TcpStream::connect(addr).expect("connect client");
        let (mut server_stream, _) = listener.accept().expect("accept server");
        let stop = Arc::new(AtomicBool::new(false));
        let writer_stop = Arc::clone(&stop);
        let writer_thread = std::thread::spawn(move || {
            let partial = b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n";
            for byte in partial.iter().cycle().take(4096) {
                if writer_stop.load(Ordering::Acquire) {
                    break;
                }
                if writer.write_all(&[*byte]).is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let shutdown = AtomicBool::new(false);
        let timeout = Duration::from_millis(200);
        let started = Instant::now();
        let result = read_request_head(&mut server_stream, &shutdown, timeout);
        let elapsed = started.elapsed();
        stop.store(true, Ordering::Release);
        let _ = writer_thread.join();
        assert!(result.is_none(), "slowloris head must time out");
        assert!(
            elapsed >= Duration::from_millis(150),
            "returned too early: {elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_secs(2),
            "slowloris pinned reader for {elapsed:?}"
        );
    }

    #[cfg(feature = "embedded-torrent")]
    #[test]
    fn non_reading_client_cannot_pin_blocked_socket_writes() {
        use std::io::Write as _;

        let listener = TcpListener::bind("127.0.0.1:0").expect("bind listener");
        let addr = listener.local_addr().expect("listener addr");
        let _client = TcpStream::connect(addr).expect("connect non-reading client");
        let (mut server_stream, _) = listener.accept().expect("accept server");
        configure_stream(
            &server_stream,
            Duration::from_millis(100),
            Duration::from_millis(150),
        )
        .expect("configure bounded socket timeouts");
        let started = Instant::now();
        let chunk = vec![0u8; CHUNK_BYTES];
        let mut timed_out = false;
        for _ in 0..4096 {
            match server_stream.write(&chunk) {
                Ok(_) => {}
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    timed_out = true;
                    break;
                }
                Err(error) => panic!("unexpected write error: {error}"),
            }
            assert!(
                started.elapsed() < Duration::from_secs(2),
                "write stayed blocked despite configured timeout"
            );
        }
        assert!(timed_out, "non-reading client must trigger write timeout");
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[cfg(feature = "embedded-torrent")]
    #[test]
    fn range_server_stop_wakes_accept_and_cancels_active_worker() {
        use std::io::Read as _;

        let entered = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let finished = Arc::new(AtomicBool::new(false));
        let handler_entered = Arc::clone(&entered);
        let handler_finished = Arc::clone(&finished);
        let (mut server, addr, _shutdown) = spawn_test_server(move |mut stream| {
            handler_entered.fetch_add(1, Ordering::AcqRel);
            let mut byte = [0u8; 1];
            let _ = stream.read(&mut byte);
            handler_finished.store(true, Ordering::Release);
        });
        let _client = TcpStream::connect(addr).expect("connect active client");
        wait_for(|| entered.load(Ordering::Acquire) == 1);
        let started = Instant::now();
        server.stop();
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "stop should wake accept and cancel active worker promptly"
        );
        assert!(finished.load(Ordering::Acquire));
        let connect_result = TcpStream::connect_timeout(&addr, Duration::from_millis(200));
        assert!(
            connect_result.is_err(),
            "listener must be closed after stop"
        );
    }
}
