use std::fmt::Write as _;
use std::io::{BufRead as _, BufReader, Read as _, Write as IoWrite};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use super::{encoder_available, tools_available};

pub(super) fn parse_url(url: &str) -> (String, String) {
    let rest = url.strip_prefix("http://").expect("loopback http url");
    let (authority, path) = rest.split_once('/').expect("url path");
    (authority.to_string(), format!("/{path}"))
}

pub(super) fn connect(url: &str) -> (TcpStream, String, String) {
    let (authority, path) = parse_url(url);
    let stream = TcpStream::connect(&authority).expect("connect progressive loopback server");
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .expect("read timeout");
    stream
        .set_write_timeout(Some(Duration::from_secs(5)))
        .expect("write timeout");
    (stream, authority, path)
}

pub(super) fn send_request(
    stream: &mut TcpStream,
    method: &str,
    path: &str,
    host: &str,
    extra_headers: &str,
) {
    write!(
        stream,
        "{method} {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{extra_headers}\r\n"
    )
    .expect("write http request");
    stream.flush().expect("flush request");
}

pub(super) fn read_head(reader: &mut BufReader<TcpStream>) -> String {
    let mut head = String::new();
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line).expect("read response head");
        if read == 0 {
            break;
        }
        head.push_str(&line);
        if line == "\r\n" || line == "\n" {
            break;
        }
    }
    head
}

pub(super) fn read_chunk(reader: &mut BufReader<TcpStream>) -> Option<Vec<u8>> {
    let mut size_line = String::new();
    let read = reader.read_line(&mut size_line).expect("read chunk size");
    if read == 0 {
        return None;
    }
    let size = usize::from_str_radix(size_line.trim(), 16).expect("hex chunk size");
    if size == 0 {
        let mut trailer = String::new();
        let _ = reader.read_line(&mut trailer);
        return None;
    }
    let mut chunk = vec![0_u8; size];
    reader.read_exact(&mut chunk).expect("read chunk body");
    let mut crlf = [0_u8; 2];
    reader.read_exact(&mut crlf).expect("read chunk crlf");
    assert_eq!(&crlf, b"\r\n");
    Some(chunk)
}

pub(super) fn read_simple_response(mut stream: TcpStream) -> String {
    let mut response = String::new();
    stream
        .read_to_string(&mut response)
        .expect("read simple response");
    response
}

pub(super) fn status_code(head: &str) -> u16 {
    head.split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .expect("status code")
}

pub(super) fn make_hevc_10bit_hdr_mkv_fixture(dir: &Path, name: &str) -> Option<PathBuf> {
    if !tools_available() || !encoder_available("libx265") {
        return None;
    }
    let path = dir.join(name);
    let mut command = Command::new("ffmpeg");
    command
        .args(["-y", "-hide_banner", "-loglevel", "error"])
        .args([
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=10:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=440:sample_rate=48000:duration=2",
            "-filter_complex",
            "[1:a]pan=5.1|c0=c0|c1=c0|c2=c0|c3=c0|c4=c0|c5=c0[a]",
            "-map",
            "0:v",
            "-map",
            "[a]",
            "-vf",
            "setparams=color_primaries=bt2020:color_trc=smpte2084:colorspace=bt2020nc",
            "-pix_fmt",
            "yuv420p10le",
            "-color_primaries",
            "bt2020",
            "-color_trc",
            "smpte2084",
            "-colorspace",
            "bt2020nc",
            "-color_range",
            "tv",
            "-c:v",
            "libx265",
            "-preset",
            "ultrafast",
            "-x265-params",
            "log-level=error:repeat-headers=1",
            "-c:a",
            "aac",
            "-b:a",
            "192k",
            "-ar",
            "48000",
            "-ac",
            "6",
            "-shortest",
        ])
        .arg(&path);
    let output = command.output().ok()?;
    (output.status.success()
        && path.is_file()
        && std::fs::metadata(&path).is_ok_and(|metadata| metadata.len() > 0))
    .then_some(path)
}

pub(super) struct SlowInputServer {
    pub(super) url: String,
    bytes_sent: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl SlowInputServer {
    #[expect(
        clippy::cast_precision_loss,
        reason = "small test fixtures: byte count/rate approximation only"
    )]
    pub(super) fn start(path: &Path, duration: Duration) -> Self {
        let data = Arc::new(std::fs::read(path).expect("read slow fixture"));
        let rate = (data.len() as f64 / duration.as_secs_f64()).max(1024.0);
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind slow server");
        listener.set_nonblocking(true).expect("nonblocking slow");
        let addr = listener.local_addr().expect("slow addr");
        let stop = Arc::new(AtomicBool::new(false));
        let stop_thread = Arc::clone(&stop);
        let bytes_sent = Arc::new(AtomicUsize::new(0));
        let sent = Arc::clone(&bytes_sent);
        let thread = std::thread::spawn(move || {
            while !stop_thread.load(Ordering::Relaxed) {
                let Ok((mut stream, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(5));
                    continue;
                };
                let _ = stream.set_nonblocking(false);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
                let mut head = Vec::new();
                let mut buf = [0_u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match stream.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                let text = String::from_utf8_lossy(&head);
                let range = text.lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.trim()
                        .eq_ignore_ascii_case("range")
                        .then(|| value.trim().to_string())
                });
                let len = data.len();
                let (status, start, end) = range.as_deref().map_or(("200 OK", 0, len), |spec| {
                    let (a, b) = spec
                        .strip_prefix("bytes=")
                        .and_then(|s| s.split_once('-'))
                        .expect("range spec");
                    let start = a.parse::<usize>().unwrap_or(0).min(len);
                    let end = if b.is_empty() {
                        len
                    } else {
                        b.parse::<usize>()
                            .unwrap_or(len.saturating_sub(1))
                            .saturating_add(1)
                            .min(len)
                    };
                    ("206 Partial Content", start, end.max(start))
                });
                let mut response = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: video/x-matroska\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\n",
                    end - start
                );
                if status.starts_with("206") {
                    write!(
                        response,
                        "Content-Range: bytes {start}-{}/{len}\r\n",
                        end.saturating_sub(1)
                    )
                    .expect("range header");
                }
                response.push_str("Connection: close\r\n\r\n");
                if stream.write_all(response.as_bytes()).is_err() {
                    continue;
                }
                let chunk = 1024;
                let mut offset = start;
                while offset < end && !stop_thread.load(Ordering::Relaxed) {
                    let next = (offset + chunk).min(end);
                    if stream.write_all(&data[offset..next]).is_err() {
                        break;
                    }
                    sent.fetch_add(next - offset, Ordering::Relaxed);
                    offset = next;
                    let sleep =
                        Duration::from_secs_f64((next - (next - chunk).max(start)) as f64 / rate);
                    let deadline = Instant::now() + sleep;
                    while Instant::now() < deadline && !stop_thread.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
            }
        });
        Self {
            url: format!("http://{addr}/Slow.mkv"),
            bytes_sent,
            stop,
            thread: Some(thread),
        }
    }

    pub(super) fn bytes_sent(&self) -> usize {
        self.bytes_sent.load(Ordering::Relaxed)
    }
}

impl Drop for SlowInputServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
