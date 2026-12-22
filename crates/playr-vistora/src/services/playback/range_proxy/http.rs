use std::fmt::Write as _;
use std::io::{self, Read, Write};
use std::net::TcpStream;

use ureq::http::{HeaderMap, HeaderValue, StatusCode};

pub(super) const MAX_REQUEST_HEAD_BYTES: usize = 16 * 1024;

pub(super) struct LocalRequest {
    pub(super) method: String,
    pub(super) target: String,
    pub(super) host: Option<String>,
    pub(super) range: Option<String>,
}

fn valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn parse_header_pairs<'a>(
    lines: impl Iterator<Item = &'a str>,
) -> Option<(Option<String>, Option<String>)> {
    let mut host = None;
    let mut range = None;
    for line in lines {
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':')?;
        let name = name.trim();
        if !valid_header_name(name) {
            return None;
        }
        let value = value.trim();
        if value.chars().any(char::is_control) {
            return None;
        }
        if name.eq_ignore_ascii_case("host") {
            if host.is_some() {
                return None;
            }
            host = Some(value.to_string());
        } else if name.eq_ignore_ascii_case("range") {
            if range.is_some() {
                return None;
            }
            range = Some(value.to_string());
        }
    }
    Some((host, range))
}

pub(super) fn read_request(stream: &mut TcpStream) -> Option<LocalRequest> {
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 1024];
    loop {
        if bytes.len() > MAX_REQUEST_HEAD_BYTES {
            return None;
        }
        match stream.read(&mut chunk) {
            Ok(0) => return None,
            Ok(read) => {
                bytes.extend_from_slice(&chunk[..read]);
                if bytes.windows(4).any(|window| window == b"\r\n\r\n") {
                    break;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
    if bytes.len() > MAX_REQUEST_HEAD_BYTES {
        return None;
    }
    let text = std::str::from_utf8(&bytes).ok()?;
    let mut lines = text.split("\r\n");
    let mut request_line = lines.next()?.split_whitespace();
    let method = request_line.next()?.to_string();
    let target = request_line.next()?.to_string();
    let version = request_line.next()?;
    if request_line.next().is_some() || !version.starts_with("HTTP/1.") || target.is_empty() {
        return None;
    }
    if target.chars().any(char::is_control) {
        return None;
    }
    let (host, range) = parse_header_pairs(lines)?;
    Some(LocalRequest {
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

pub(super) fn valid_range_header(value: &str) -> bool {
    let trimmed = value.trim();
    let Some(rest) = trimmed
        .get(..6)
        .filter(|prefix| prefix.eq_ignore_ascii_case("bytes="))
        .map(|_| &trimmed[6..])
    else {
        return false;
    };
    !rest.is_empty()
        && rest.len() <= 256
        && rest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'-' | b',' | b' '))
}

fn status_line(status: u16) -> String {
    let reason = StatusCode::from_u16(status)
        .ok()
        .and_then(|code| code.canonical_reason())
        .unwrap_or("Status");
    format!("HTTP/1.1 {status} {reason}")
}

fn append_common_headers(head: &mut String) {
    head.push_str("Connection: close\r\n");
    head.push_str("Cache-Control: no-store\r\n");
    head.push_str("Access-Control-Allow-Origin: *\r\n");
    head.push_str("Access-Control-Allow-Methods: GET, HEAD, OPTIONS\r\n");
    head.push_str("Access-Control-Allow-Headers: Range, Content-Type\r\n");
    head.push_str(
        "Access-Control-Expose-Headers: Content-Length, Content-Range, Content-Type, \
         Accept-Ranges, ETag, Last-Modified\r\n",
    );
}

pub(super) fn write_head(
    stream: &mut TcpStream,
    status: u16,
    headers: &[(String, String)],
) -> io::Result<()> {
    let mut head = status_line(status);
    head.push_str("\r\n");
    append_common_headers(&mut head);
    for (name, value) in headers {
        let _ = write!(head, "{name}: {value}\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.flush()
}

pub(super) fn write_simple(
    stream: &mut TcpStream,
    status: u16,
    extra_headers: &[(&str, &str)],
    body: &[u8],
) -> io::Result<()> {
    let mut headers: Vec<(String, String)> = extra_headers
        .iter()
        .map(|(name, value)| ((*name).to_string(), (*value).to_string()))
        .collect();
    if status != 204 {
        headers.push(("Content-Length".to_string(), body.len().to_string()));
    }
    write_head(stream, status, &headers)?;
    if !body.is_empty() {
        stream.write_all(body)?;
        stream.flush()?;
    }
    Ok(())
}

pub(super) fn sanitize_header_value(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 1024 {
        return None;
    }
    if !trimmed
        .bytes()
        .all(|byte| byte == b'\t' || (0x20..=0x7e).contains(&byte))
    {
        return None;
    }
    Some(trimmed.to_string())
}

pub(super) fn parsed_content_length(value: &str) -> Option<u64> {
    let trimmed = value.trim();
    if trimmed.is_empty() || !trimmed.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    trimmed.parse().ok()
}

fn header_first_text(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|value: &HeaderValue| value.to_str().ok())
        .and_then(sanitize_header_value)
}

pub(super) fn content_length(headers: &HeaderMap) -> Option<u64> {
    let mut values = headers.get_all("content-length").iter();
    let first = values.next()?;
    if values.next().is_some() {
        return None;
    }
    let text = first.to_str().ok()?;
    parsed_content_length(text)
}

const FORWARDED_HEADERS: [(&str, &str); 6] = [
    ("content-type", "Content-Type"),
    ("content-length", "Content-Length"),
    ("content-range", "Content-Range"),
    ("accept-ranges", "Accept-Ranges"),
    ("etag", "ETag"),
    ("last-modified", "Last-Modified"),
];

pub(super) fn forwarded_headers(
    headers: &HeaderMap,
    include_content_length: bool,
) -> Vec<(String, String)> {
    let mut forwarded = Vec::new();
    for (source_name, output_name) in FORWARDED_HEADERS {
        if source_name == "content-length" {
            if include_content_length && let Some(length) = content_length(headers) {
                forwarded.push((output_name.to_string(), length.to_string()));
            }
            continue;
        }
        if let Some(value) = header_first_text(headers, source_name) {
            forwarded.push((output_name.to_string(), value));
        }
    }
    forwarded
}

pub(super) fn upstream_content_type(headers: &HeaderMap) -> Option<String> {
    header_first_text(headers, "content-type")
}

pub(super) fn redirect_location(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get("location")?.to_str().ok()?;
    let location = sanitize_header_value(raw)?;
    if location.starts_with('#') {
        return None;
    }
    Some(location)
}
