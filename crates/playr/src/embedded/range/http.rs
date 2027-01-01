#[cfg(feature = "embedded-torrent")]
use std::io::Write as _;
#[cfg(feature = "embedded-torrent")]
use std::net::TcpStream;
#[cfg(feature = "embedded-torrent")]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(feature = "embedded-torrent")]
use std::time::{Duration, Instant};

#[cfg(feature = "embedded-torrent")]
use super::{ByteRange, parse_range};

#[cfg(feature = "embedded-torrent")]
const MAX_HEAD_BYTES: usize = 8192;
#[cfg(feature = "embedded-torrent")]
pub(super) const HEAD_READ_TIMEOUT: Duration = Duration::from_secs(5);
#[cfg(feature = "embedded-torrent")]
pub(super) const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
#[cfg(feature = "embedded-torrent")]
pub(super) const SHUTDOWN_POLL_INTERVAL: Duration = Duration::from_millis(250);

#[cfg(feature = "embedded-torrent")]
pub(super) fn configure_stream(
    stream: &TcpStream,
    read_timeout: Duration,
    write_timeout: Duration,
) -> std::io::Result<()> {
    stream.set_read_timeout(Some(read_timeout))?;
    stream.set_write_timeout(Some(write_timeout))?;
    Ok(())
}

#[cfg(feature = "embedded-torrent")]
pub(super) fn read_request_head(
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

#[cfg(feature = "embedded-torrent")]
pub(super) fn respond_status(stream: &mut TcpStream, status: &str) {
    let response = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    let _ = stream.write_all(response.as_bytes());
}

pub(super) fn range_not_satisfiable_response(file_len: u64) -> String {
    format!(
        "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{file_len}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    )
}

#[cfg(feature = "embedded-torrent")]
pub(super) fn respond_range_not_satisfiable(stream: &mut TcpStream, file_len: u64) {
    let _ = stream.write_all(range_not_satisfiable_response(file_len).as_bytes());
}

#[cfg(feature = "embedded-torrent")]
pub(super) fn resolve_range(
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

pub(super) fn response_head(status: &str, start: u64, end: u64, file_len: u64) -> String {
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
