use std::io;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use super::super::loopback_http;
use super::http;
use super::shared::Shared;
use super::upstream;

const ACCEPT_POLL: Duration = Duration::from_millis(5);
const REQUEST_READ_TIMEOUT: Duration = Duration::from_secs(5);
const LOCAL_WRITE_TIMEOUT: Duration = Duration::from_secs(30);

pub(super) fn accept_loop(shared: Arc<Shared>, listener: TcpListener) {
    let _ = listener.set_nonblocking(true);
    while !shared.shutdown_requested() {
        match listener.accept() {
            Ok((stream, peer)) => handle_accepted(&shared, stream, peer),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => thread::sleep(ACCEPT_POLL),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
}

fn reject_connection(mut stream: TcpStream, status: u16) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_write_timeout(Some(Duration::from_secs(1)));
    let _ = http::write_simple(&mut stream, status, &[], b"");
}

fn handle_accepted(shared: &Arc<Shared>, stream: TcpStream, peer: SocketAddr) {
    if shared.shutdown_requested() {
        return;
    }
    if !peer.ip().is_loopback() {
        reject_connection(stream, 403);
        return;
    }
    let Some(slot) = shared.limiter.try_acquire() else {
        reject_connection(stream, 503);
        return;
    };
    let worker_shared = Arc::clone(shared);
    let _ = thread::Builder::new()
        .name("vistora-media-proxy-conn".to_string())
        .spawn(move || {
            let _slot = slot;
            handle_connection(worker_shared, stream);
        });
}

fn parse_capability_target(target: &str, expected_token: &str) -> Result<u64, u16> {
    if target
        .chars()
        .any(|character| character.is_control() || character.is_whitespace())
        || target.contains(['?', '#'])
    {
        return Err(400);
    }
    let Some(rest) = target.strip_prefix("/p/") else {
        return Err(404);
    };
    let mut parts = rest.split('/');
    let Some(token) = parts.next() else {
        return Err(404);
    };
    let Some(id_part) = parts.next() else {
        return Err(404);
    };
    let Some(filename) = parts.next() else {
        return Err(404);
    };
    if parts.next().is_some() || filename.is_empty() {
        return Err(400);
    }
    if !loopback_http::constant_time_eq(token.as_bytes(), expected_token.as_bytes()) {
        return Err(403);
    }
    id_part.parse::<u64>().map_err(|_| 404)
}

fn handle_connection(shared: Arc<Shared>, mut stream: TcpStream) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(REQUEST_READ_TIMEOUT));
    let _ = stream.set_write_timeout(Some(LOCAL_WRITE_TIMEOUT));
    let Some(_socket_guard) = shared.track_socket(&stream) else {
        return;
    };
    let Some(request) = http::read_request(&mut stream) else {
        let _ = http::write_simple(&mut stream, 400, &[], b"");
        return;
    };
    let expected_host = format!("127.0.0.1:{}", shared.port);
    if request.host.as_deref() != Some(expected_host.as_str()) {
        let _ = http::write_simple(&mut stream, 403, &[], b"");
        return;
    }
    let id = match parse_capability_target(&request.target, &shared.token) {
        Ok(id) => id,
        Err(status) => {
            let _ = http::write_simple(&mut stream, status, &[], b"");
            return;
        }
    };
    let Some(upstream_url) = shared.lookup_upstream(id) else {
        let _ = http::write_simple(&mut stream, 404, &[], b"");
        return;
    };
    match request.method.as_str() {
        "OPTIONS" => {
            let _ = http::write_simple(&mut stream, 204, &[("Allow", "GET, HEAD, OPTIONS")], b"");
        }
        "GET" | "HEAD" => upstream::serve_request(&shared, &mut stream, &request, &upstream_url),
        _ => {
            let _ = http::write_simple(&mut stream, 405, &[("Allow", "GET, HEAD, OPTIONS")], b"");
        }
    }
}
