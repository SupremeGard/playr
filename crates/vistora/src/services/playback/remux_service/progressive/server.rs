mod http;
mod media;

use std::io;
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use super::{ProgressiveEventSink, ProgressiveOptions, ProgressivePlan, RemuxCancel, RemuxInput};
use crate::services::playback::loopback_http;
use crate::services::playback::remux_service::hardware::GpuBackend;

use self::http::{HEADER_READ_TIMEOUT, read_request, write_simple};
use self::media::stream_media;

const WRITE_POLL: Duration = Duration::from_millis(10);
pub(super) const CORS_HEADER: &str = "Access-Control-Allow-Origin: *\r\n";

pub(super) struct Config {
    pub(super) listener: TcpListener,
    pub(super) host: String,
    pub(super) token: String,
    pub(super) input: RemuxInput,
    pub(super) plan: ProgressivePlan,
    pub(super) options: ProgressiveOptions,
    pub(super) backend: GpuBackend,
    pub(super) cancel: RemuxCancel,
    pub(super) shutdown: Arc<AtomicBool>,
    pub(super) events: ProgressiveEventSink,
}

fn is_stopped(shutdown: &AtomicBool, cancel: &RemuxCancel) -> bool {
    shutdown.load(Ordering::SeqCst) || cancel.is_cancelled()
}

pub(super) fn run(cfg: Config) {
    let _ = cfg.listener.set_nonblocking(true);
    let expected_path = format!("/s/{}/stream.{}", cfg.token, cfg.plan.extension());
    while !is_stopped(&cfg.shutdown, &cfg.cancel) {
        match cfg.listener.accept() {
            Ok((stream, peer)) => {
                if !peer.ip().is_loopback() {
                    let _ = write_simple(stream, "403 Forbidden", None, "", b"");
                    continue;
                }
                if handle_connection(stream, &cfg, &expected_path) {
                    break;
                }
            }
            Err(error)
                if error.kind() == io::ErrorKind::WouldBlock
                    || error.kind() == io::ErrorKind::Interrupted =>
            {
                thread::sleep(WRITE_POLL);
            }
            Err(error) => {
                if is_stopped(&cfg.shutdown, &cfg.cancel) {
                    break;
                }
                tracing::debug!(%error, "progressive stream accept failed; retrying");
                thread::sleep(WRITE_POLL);
            }
        }
    }
}

fn handle_connection(mut stream: TcpStream, cfg: &Config, expected_path: &str) -> bool {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(HEADER_READ_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HEADER_READ_TIMEOUT));
    let Some(request) = read_request(&mut stream, &cfg.cancel, &cfg.shutdown, HEADER_READ_TIMEOUT)
    else {
        if !is_stopped(&cfg.shutdown, &cfg.cancel) {
            let _ = write_simple(stream, "400 Bad Request", None, "", b"");
        }
        return false;
    };
    if request.host.as_deref() != Some(cfg.host.as_str()) {
        let _ = write_simple(stream, "403 Forbidden", None, "", b"");
        return false;
    }
    let path = request.target.split(['?', '#']).next().unwrap_or_default();
    if !loopback_http::constant_time_eq(path.as_bytes(), expected_path.as_bytes()) {
        let _ = write_simple(stream, "403 Forbidden", None, "", b"");
        return false;
    }
    if request.method == "HEAD" {
        let meta = format!(
            "Content-Type: {}\r\nAccept-Ranges: none\r\n{CORS_HEADER}",
            cfg.plan.mime()
        );
        let _ = write_simple(stream, "200 OK", None, &meta, b"");
        return false;
    }
    if request.method != "GET" {
        let _ = write_simple(stream, "405 Method Not Allowed", None, "", b"");
        return false;
    }
    if let Some(range) = &request.range
        && range.trim() != "bytes=0-"
    {
        let _ = write_simple(
            stream,
            "416 Range Not Satisfiable",
            None,
            "Content-Range: bytes */0\r\n",
            b"",
        );
        return false;
    }
    stream_media(stream, cfg);
    true
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn run_survives_nonblocking_accept_gap_and_serves_next_request() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind listener");
        listener
            .set_nonblocking(true)
            .expect("nonblocking listener");
        let addr = listener.local_addr().expect("listener addr");
        let host = format!("127.0.0.1:{}", addr.port());
        let cancel = RemuxCancel::new();
        let shutdown = Arc::new(AtomicBool::new(false));
        let cfg = Config {
            listener,
            host,
            token: "test".to_string(),
            input: RemuxInput::Local(PathBuf::from("/nonexistent")),
            plan: ProgressivePlan::CopyH264,
            options: ProgressiveOptions::default(),
            backend: GpuBackend::Cpu,
            cancel: cancel.clone(),
            shutdown,
            events: Box::new(|_| {}),
        };
        let join = thread::spawn(move || run(cfg));
        let mut stream = TcpStream::connect(addr).expect("connect server");
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .expect("read timeout");
        stream
            .write_all(b"GET /wrong HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
            .expect("write request");
        let mut response = String::new();
        stream.read_to_string(&mut response).expect("read response");
        assert!(
            response.starts_with("HTTP/1.1 403 Forbidden"),
            "unexpected response: {response:?}"
        );
        cancel.cancel();
        join.join().expect("server thread exits cleanly");
    }

    #[test]
    fn head_response_allows_cross_origin_frame_capture() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind listener");
        let addr = listener.local_addr().expect("listener addr");
        let host = format!("127.0.0.1:{}", addr.port());
        let token = "test".to_string();
        let path = format!("/s/{token}/stream.mp4");
        let cfg = Config {
            listener,
            host: host.clone(),
            token,
            input: RemuxInput::Local(PathBuf::from("/nonexistent")),
            plan: ProgressivePlan::CopyH264,
            options: ProgressiveOptions::default(),
            backend: GpuBackend::Cpu,
            cancel: RemuxCancel::new(),
            shutdown: Arc::new(AtomicBool::new(false)),
            events: Box::new(|_| {}),
        };
        let mut client = TcpStream::connect(addr).expect("connect server");
        let (server_stream, _) = cfg.listener.accept().expect("accept client");
        client
            .write_all(
                format!("HEAD {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .expect("write request");
        assert!(
            !handle_connection(server_stream, &cfg, &path),
            "HEAD does not consume the single media GET"
        );
        let mut response = String::new();
        client.read_to_string(&mut response).expect("read response");
        assert!(response.starts_with("HTTP/1.1 200 OK"), "{response:?}");
        assert!(
            response.contains("Access-Control-Allow-Origin: *"),
            "{response:?}"
        );
        assert!(response.contains("Accept-Ranges: none"), "{response:?}");
    }
}
