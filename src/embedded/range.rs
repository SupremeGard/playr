//! Localhost HTTP range server helpers for embedded torrent playback.
//!
//! Parses single-range `Range:` headers and request heads, and serves the
//! chosen torrent file over a loopback TCP connection with the exact
//! `200`/`206`/`416`/HEAD responses the player expects.

#[cfg(feature = "embedded-torrent")]
use tracing::debug;

/// Longest HTTP request head the range server will read, in bytes.
const MAX_HEAD_BYTES: usize = 8192;
/// Streaming chunk size between the torrent engine and the player socket.
pub(super) const CHUNK_BYTES: usize = 64 * 1024;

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

/// Extract `(method, range header)` from an HTTP request head.
#[must_use]
pub(crate) fn parse_request_head(head: &str) -> Option<(String, Option<String>)> {
    let mut lines = head.lines();
    let request_line = lines.next()?;
    let method = request_line.split_whitespace().next()?.to_string();
    let range = lines.find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.trim()
            .eq_ignore_ascii_case("range")
            .then(|| value.trim().to_string())
    });
    Some((method, range))
}

#[cfg(feature = "embedded-torrent")]
pub(super) fn serve_connection(
    mut stream: std::net::TcpStream,
    handle: &tokio::runtime::Handle,
    torrent: &std::sync::Arc<librqbit::ManagedTorrent>,
    file_id: usize,
    file_len: u64,
) {
    use std::io::{Read as _, Write as _};
    use std::time::Duration;

    use tokio::io::{AsyncReadExt as _, AsyncSeekExt as _};

    let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
    let mut head = Vec::with_capacity(1024);
    let mut chunk = [0u8; 1024];
    loop {
        if head.len() >= MAX_HEAD_BYTES || head.ends_with(b"\r\n\r\n") {
            break;
        }
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => head.extend_from_slice(&chunk[..n]),
            Err(_) => return,
        }
    }
    let head_text = String::from_utf8_lossy(&head);
    let Some((method, range_header)) = parse_request_head(&head_text) else {
        let _ = stream.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n");
        return;
    };
    if method != "GET" && method != "HEAD" {
        let _ = stream.write_all(b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\n\r\n");
        return;
    }
    let (status, start, end) = match parse_range(range_header.as_deref(), file_len) {
        ByteRange::Full => ("200 OK", 0, file_len),
        ByteRange::Partial { start, end } => ("206 Partial Content", start, end + 1),
        ByteRange::Invalid => {
            let _ = stream.write_all(
                format!(
                    "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{file_len}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )
                .as_bytes(),
            );
            return;
        }
    };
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
    if stream.write_all(response.as_bytes()).is_err() {
        return;
    }
    if method == "HEAD" || length == 0 {
        return;
    }
    let torrent = torrent.clone();
    let handle = handle.clone();
    let Ok(mut writer) = stream.try_clone() else {
        return;
    };
    handle.block_on(async move {
        let mut file_stream = match torrent.stream(file_id) {
            Ok(stream) => stream,
            Err(e) => {
                debug!(%e, "could not open torrent stream");
                return;
            }
        };
        if start > 0 {
            if let Err(e) = file_stream.seek(std::io::SeekFrom::Start(start)).await {
                debug!(%e, "torrent stream seek failed");
                return;
            }
        }
        let mut remaining = length;
        let mut buf = vec![0u8; CHUNK_BYTES];
        while remaining > 0 {
            let want = usize::try_from(remaining.min(buf.len() as u64)).unwrap_or(buf.len());
            match file_stream.read(&mut buf[..want]).await {
                Ok(0) => break,
                Ok(n) => {
                    if writer.write_all(&buf[..n]).is_err() {
                        break;
                    }
                    remaining -= n as u64;
                }
                Err(e) => {
                    debug!(%e, "torrent stream read failed");
                    break;
                }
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
    fn request_head_yields_method_and_range_case_insensitively() {
        let head = "GET /Sintel.mkv HTTP/1.1\r\nHost: 127.0.0.1\r\nRange: bytes=10-20\r\n\r\n";
        let (method, range) = parse_request_head(head).expect("request line");
        assert_eq!(method, "GET");
        assert_eq!(range.as_deref(), Some("bytes=10-20"));

        let (method, range) = parse_request_head("HEAD /x HTTP/1.1\r\n\r\n").expect("request line");
        assert_eq!(method, "HEAD");
        assert_eq!(range, None);
        assert_eq!(parse_request_head(""), None);
    }
}
