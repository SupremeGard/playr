use std::fmt::Write as _;
use std::io::{self, Read, Write as IoWrite};
use std::net::TcpStream;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::Duration;

use super::super::RemuxCancel;
use super::{WRITE_POLL, is_stopped};

const REQUEST_MAX_BYTES: usize = 8192;
pub(super) const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) struct Request {
    pub(super) method: String,
    pub(super) target: String,
    pub(super) host: Option<String>,
    pub(super) range: Option<String>,
}

pub(super) fn read_request(stream: &mut TcpStream) -> Option<Request> {
    let mut buf = Vec::new();
    let mut chunk = [0_u8; 1024];
    loop {
        if buf.len() > REQUEST_MAX_BYTES {
            return None;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return None,
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    let text = std::str::from_utf8(&buf).ok()?;
    let mut lines = text.split("\r\n");
    let mut first = lines.next()?.split_whitespace();
    let method = first.next()?.to_string();
    let target = first.next()?.to_string();
    let _version = first.next()?;
    let mut host = None;
    let mut range = None;
    for line in lines {
        if line.is_empty() {
            break;
        }
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        if name.trim().eq_ignore_ascii_case("host") {
            host = Some(value.to_string());
        } else if name.trim().eq_ignore_ascii_case("range") {
            range = Some(value.to_string());
        }
    }
    Some(Request {
        method,
        target,
        host,
        range,
    })
}

pub(super) fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.iter()
        .zip(right)
        .fold(0_u8, |diff, (a, b)| diff | (a ^ b))
        == 0
}

pub(super) fn write_simple(
    mut stream: TcpStream,
    status: &str,
    content_type: Option<&str>,
    extra_headers: &str,
    body: &[u8],
) -> io::Result<()> {
    let mut head = format!(
        "HTTP/1.1 {status}\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    if let Some(content_type) = content_type {
        let _ = write!(head, "Content-Type: {content_type}\r\n");
    }
    head.push_str(extra_headers);
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

pub(super) fn write_all_cancellable(
    stream: &mut TcpStream,
    mut bytes: &[u8],
    cancel: &RemuxCancel,
    shutdown: &AtomicBool,
) -> io::Result<()> {
    while !bytes.is_empty() {
        if is_stopped(shutdown, cancel) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
        }
        match stream.write(bytes) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::WriteZero, "stream closed")),
            Ok(n) => bytes = &bytes[n..],
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock
                        | io::ErrorKind::TimedOut
                        | io::ErrorKind::Interrupted
                ) =>
            {
                thread::sleep(WRITE_POLL);
            }
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

pub(super) fn write_chunk(
    stream: &mut TcpStream,
    data: &[u8],
    cancel: &RemuxCancel,
    shutdown: &AtomicBool,
) -> io::Result<()> {
    let mut framed = Vec::with_capacity(data.len() + 32);
    let _ = write!(framed, "{:X}\r\n", data.len());
    framed.extend_from_slice(data);
    framed.extend_from_slice(b"\r\n");
    write_all_cancellable(stream, &framed, cancel, shutdown)
}

pub(super) fn write_failure_response(stream: TcpStream) {
    let _ = write_simple(
        stream,
        "503 Service Unavailable",
        Some("text/plain; charset=utf-8"),
        "",
        b"progressive stream failed\n",
    );
}
