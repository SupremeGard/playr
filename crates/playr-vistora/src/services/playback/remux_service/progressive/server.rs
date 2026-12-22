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
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(WRITE_POLL);
            }
            Err(_) => break,
        }
    }
}

fn handle_connection(mut stream: TcpStream, cfg: &Config, expected_path: &str) -> bool {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(HEADER_READ_TIMEOUT));
    let _ = stream.set_write_timeout(Some(HEADER_READ_TIMEOUT));
    let Some(request) = read_request(&mut stream) else {
        let _ = write_simple(stream, "400 Bad Request", None, "", b"");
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
            "Content-Type: {}\r\nAccept-Ranges: none\r\n",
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
