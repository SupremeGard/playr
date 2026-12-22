use std::fmt::Write as _;
use std::io::{self, Read, Write as IoWrite};
use std::net::TcpStream;
use std::sync::atomic::AtomicBool;
use std::thread;
use std::time::{Duration, Instant};

use super::super::RemuxCancel;
use super::{WRITE_POLL, is_stopped};

const REQUEST_MAX_BYTES: usize = 8192;
const REQUEST_POLL: Duration = Duration::from_millis(250);
pub(super) const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) struct Request {
    pub(super) method: String,
    pub(super) target: String,
    pub(super) host: Option<String>,
    pub(super) range: Option<String>,
}

pub(super) fn read_request(
    stream: &mut TcpStream,
    cancel: &RemuxCancel,
    shutdown: &AtomicBool,
    timeout: Duration,
) -> Option<Request> {
    let deadline = Instant::now() + timeout;
    let mut buf = Vec::new();
    let mut chunk = [0_u8; 1024];
    loop {
        if is_stopped(shutdown, cancel) || buf.len() >= REQUEST_MAX_BYTES {
            return None;
        }
        if buf.windows(4).any(|window| window == b"\r\n\r\n") {
            break;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return None;
        }
        let slice = remaining.min(REQUEST_POLL);
        if stream.set_read_timeout(Some(slice)).is_err() {
            return None;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return None,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                if Instant::now() >= deadline {
                    return None;
                }
            }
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

#[cfg(test)]
mod tests {
    use std::net::TcpListener;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;
    use std::thread;
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn slowloris_request_head_is_bounded_by_overall_deadline() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind listener");
        let addr = listener.local_addr().expect("listener addr");
        let mut writer = TcpStream::connect(addr).expect("connect client");
        let (mut server_stream, _) = listener.accept().expect("accept server");
        let stop = Arc::new(AtomicBool::new(false));
        let writer_stop = Arc::clone(&stop);
        let writer_thread = thread::spawn(move || {
            let partial = b"GET / HTTP/1.1\r\nHost: 127.0.0.1\r\n";
            for byte in partial.iter().cycle().take(4096) {
                if writer_stop.load(std::sync::atomic::Ordering::Acquire) {
                    break;
                }
                if writer.write_all(&[*byte]).is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(10));
            }
        });
        let cancel = RemuxCancel::new();
        let started = Instant::now();
        let result = read_request(
            &mut server_stream,
            &cancel,
            &stop,
            Duration::from_millis(200),
        );
        let elapsed = started.elapsed();
        stop.store(true, std::sync::atomic::Ordering::Release);
        let _ = writer_thread.join();
        assert!(result.is_none(), "slowloris head must time out");
        assert!(
            elapsed >= Duration::from_millis(150),
            "too early: {elapsed:?}"
        );
        assert!(
            elapsed < Duration::from_secs(2),
            "pinned reader: {elapsed:?}"
        );
    }

    #[test]
    fn cancelled_request_head_returns_promptly() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind listener");
        let addr = listener.local_addr().expect("listener addr");
        let _writer = TcpStream::connect(addr).expect("connect client");
        let (mut server_stream, _) = listener.accept().expect("accept server");
        let cancel = RemuxCancel::new();
        let cancel_thread = cancel.clone();
        let canceller = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            cancel_thread.cancel();
        });
        let shutdown = AtomicBool::new(false);
        let started = Instant::now();
        let result = read_request(
            &mut server_stream,
            &cancel,
            &shutdown,
            Duration::from_secs(5),
        );
        canceller.join().expect("canceller thread");
        assert!(result.is_none(), "cancelled request must abort");
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "cancel wait: {:?}",
            started.elapsed()
        );
    }
}
