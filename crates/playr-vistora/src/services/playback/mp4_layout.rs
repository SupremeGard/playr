use std::time::Duration;

use tracing::debug;

const MAX_BOXES: usize = 32;
const HEADER_BYTES: usize = 16;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mp4Layout {
    Faststart,
    MoovAfterMdat,
    Unknown,
}

enum BoxSize {
    Bytes(u64),
    ToEof,
}

fn layout_agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| {
        let config = ureq::Agent::config_builder()
            .timeout_global(Some(REQUEST_TIMEOUT))
            .build();
        ureq::Agent::new_with_config(config)
    })
}

fn fetch_box_header(agent: &ureq::Agent, url: &str, offset: u64) -> Result<Vec<u8>, String> {
    let end = offset.saturating_add((HEADER_BYTES - 1) as u64);
    let range = format!("bytes={offset}-{end}");
    let mut response = agent
        .get(url)
        .header("Range", range.as_str())
        .call()
        .map_err(|error| error.to_string())?;
    let status = response.status().as_u16();
    if status != 206 {
        return Err(format!("unexpected HTTP status {status}"));
    }
    response
        .body_mut()
        .with_config()
        .limit(HEADER_BYTES as u64)
        .read_to_vec()
        .map_err(|error| error.to_string())
}

fn parse_box_header(bytes: &[u8]) -> Option<([u8; 4], BoxSize)> {
    let size_bytes: [u8; 4] = bytes.get(..4)?.try_into().ok()?;
    let kind: [u8; 4] = bytes.get(4..8)?.try_into().ok()?;
    let size = u32::from_be_bytes(size_bytes);
    match size {
        0 => Some((kind, BoxSize::ToEof)),
        1 => {
            let large: [u8; 8] = bytes.get(8..16)?.try_into().ok()?;
            let large = u64::from_be_bytes(large);
            (large >= 16).then_some((kind, BoxSize::Bytes(large)))
        }
        size if size >= 8 => Some((kind, BoxSize::Bytes(u64::from(size)))),
        _ => None,
    }
}

#[must_use]
pub(crate) fn inspect_mp4_layout(url: &str) -> Mp4Layout {
    let agent = layout_agent();
    let mut offset = 0_u64;
    for _ in 0..MAX_BOXES {
        let bytes = match fetch_box_header(agent, url, offset) {
            Ok(bytes) => bytes,
            Err(error) => {
                debug!(offset, %error, "mp4 layout: ranged header request failed");
                return Mp4Layout::Unknown;
            }
        };
        let Some((kind, size)) = parse_box_header(&bytes) else {
            debug!(
                offset,
                header_len = bytes.len(),
                "mp4 layout: malformed or short box header"
            );
            return Mp4Layout::Unknown;
        };
        match &kind {
            b"moov" => return Mp4Layout::Faststart,
            b"mdat" => return Mp4Layout::MoovAfterMdat,
            _ => {}
        }
        match size {
            BoxSize::Bytes(len) => {
                let Some(next) = offset.checked_add(len) else {
                    debug!(offset, len, "mp4 layout: box offset overflow");
                    return Mp4Layout::Unknown;
                };
                offset = next;
            }
            BoxSize::ToEof => {
                debug!(offset, "mp4 layout: box extends to EOF before moov or mdat");
                return Mp4Layout::Unknown;
            }
        }
    }
    debug!(
        offset,
        max_boxes = MAX_BOXES,
        "mp4 layout: box iteration limit reached"
    );
    Mp4Layout::Unknown
}

#[cfg(test)]
mod tests {
    use std::io::{Read as _, Write as _};
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    fn spawn_range_server(body: Vec<u8>, ignore_range: bool) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind range fixture");
        let port = listener.local_addr().expect("fixture addr").port();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let mut request = Vec::new();
                let mut chunk = [0_u8; 1024];
                loop {
                    match stream.read(&mut chunk) {
                        Ok(0) | Err(_) => break,
                        Ok(read) => {
                            request.extend_from_slice(&chunk[..read]);
                            if request.windows(4).any(|window| window == b"\r\n\r\n") {
                                break;
                            }
                        }
                    }
                }
                let request = String::from_utf8_lossy(&request).into_owned();
                let range = request.lines().find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.trim()
                        .eq_ignore_ascii_case("range")
                        .then(|| value.trim().to_string())
                });
                let response = match range {
                    Some(range) if !ignore_range => ranged_response(&body, &range),
                    _ => full_response(&body),
                };
                let _ = stream.write_all(&response);
            }
        });
        format!("http://127.0.0.1:{port}/film.mp4")
    }

    fn full_response(body: &[u8]) -> Vec<u8> {
        let mut response = format!(
            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        response.extend_from_slice(body);
        response
    }

    fn ranged_response(body: &[u8], range: &str) -> Vec<u8> {
        let Some(spec) = range.strip_prefix("bytes=") else {
            return full_response(body);
        };
        let Some((start, end)) = spec.split_once('-') else {
            return full_response(body);
        };
        let (Ok(start), Ok(end)) = (start.parse::<usize>(), end.parse::<usize>()) else {
            return full_response(body);
        };
        if start >= body.len() || start > end {
            return b"HTTP/1.1 416 Range Not Satisfiable\r\nConnection: close\r\n\
                     Content-Length: 0\r\n\r\n"
                .to_vec();
        }
        let end = end.min(body.len() - 1);
        let payload = &body[start..=end];
        let mut response = format!(
            "HTTP/1.1 206 Partial Content\r\nConnection: close\r\n\
             Content-Range: bytes {start}-{end}/{}\r\nContent-Length: {}\r\n\r\n",
            body.len(),
            payload.len()
        )
        .into_bytes();
        response.extend_from_slice(payload);
        response
    }

    fn box_bytes(kind: &[u8], payload: &[u8]) -> Vec<u8> {
        let size = 8 + payload.len();
        let mut out = Vec::with_capacity(size);
        out.extend_from_slice(
            &u32::try_from(size)
                .expect("box size fits u32")
                .to_be_bytes(),
        );
        out.extend_from_slice(kind);
        out.extend_from_slice(payload);
        out
    }

    fn large_box(kind: &[u8], payload: &[u8]) -> Vec<u8> {
        let size = 16 + payload.len();
        let mut out = Vec::with_capacity(size);
        out.extend_from_slice(&1_u32.to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(
            &u64::try_from(size)
                .expect("box size fits u64")
                .to_be_bytes(),
        );
        out.extend_from_slice(payload);
        out
    }

    fn zero_sized_box(kind: &[u8], payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(8 + payload.len());
        out.extend_from_slice(&0_u32.to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(payload);
        out
    }

    fn concat(parts: &[Vec<u8>]) -> Vec<u8> {
        parts.concat()
    }

    #[test]
    fn faststart_moov_before_mdat_is_classified() {
        let body = concat(&[
            box_bytes(b"ftyp", b"isom\0\0\0\0"),
            box_bytes(b"moov", b"metadata"),
            box_bytes(b"mdat", b"frames"),
        ]);
        let url = spawn_range_server(body, false);
        assert_eq!(inspect_mp4_layout(&url), Mp4Layout::Faststart);
    }

    #[test]
    fn moov_after_mdat_is_classified() {
        let body = concat(&[
            box_bytes(b"ftyp", b"isom\0\0\0\0"),
            box_bytes(b"free", b""),
            box_bytes(b"mdat", b"frames"),
            box_bytes(b"moov", b"metadata"),
        ]);
        let url = spawn_range_server(body, false);
        assert_eq!(inspect_mp4_layout(&url), Mp4Layout::MoovAfterMdat);
    }

    #[test]
    fn largesize_header_advances_by_largesize() {
        let body = concat(&[
            large_box(b"ftyp", b"0123456789abcdef"),
            box_bytes(b"moov", b""),
            box_bytes(b"mdat", b"frames"),
        ]);
        let url = spawn_range_server(body, false);
        assert_eq!(inspect_mp4_layout(&url), Mp4Layout::Faststart);
    }

    #[test]
    fn zero_sized_final_box_without_moov_is_unknown() {
        let body = concat(&[
            box_bytes(b"ftyp", b"isom"),
            zero_sized_box(b"free", b"padding"),
        ]);
        let url = spawn_range_server(body, false);
        assert_eq!(inspect_mp4_layout(&url), Mp4Layout::Unknown);
    }

    #[test]
    fn zero_sized_mdat_is_classified_as_moov_after_mdat() {
        let body = concat(&[
            box_bytes(b"ftyp", b"isom"),
            zero_sized_box(b"mdat", b"frames"),
        ]);
        let url = spawn_range_server(body, false);
        assert_eq!(inspect_mp4_layout(&url), Mp4Layout::MoovAfterMdat);
    }

    #[test]
    fn malformed_ranges_and_short_headers_are_unknown() {
        let malformed = concat(&[vec![0, 0, 0, 4, b'f', b'r', b'e', b'e']]);
        let url = spawn_range_server(malformed, false);
        assert_eq!(inspect_mp4_layout(&url), Mp4Layout::Unknown);

        let short = b"ftyp".to_vec();
        let url = spawn_range_server(short, false);
        assert_eq!(inspect_mp4_layout(&url), Mp4Layout::Unknown);

        let beyond_eof = concat(&[
            vec![0x7f, 0xff, 0xff, 0xff, b'f', b'r', b'e', b'e'],
            box_bytes(b"moov", b""),
        ]);
        let url = spawn_range_server(beyond_eof, false);
        assert_eq!(inspect_mp4_layout(&url), Mp4Layout::Unknown);
    }

    #[test]
    fn non_partial_content_response_is_unknown() {
        let body = concat(&[box_bytes(b"ftyp", b"isom"), box_bytes(b"moov", b"")]);
        let url = spawn_range_server(body, true);
        assert_eq!(inspect_mp4_layout(&url), Mp4Layout::Unknown);
    }

    #[test]
    fn box_iteration_limit_yields_unknown() {
        let mut parts = vec![box_bytes(b"ftyp", b"isom")];
        parts.extend((0..MAX_BOXES + 8).map(|_| box_bytes(b"free", b"")));
        let url = spawn_range_server(parts.concat(), false);
        assert_eq!(inspect_mp4_layout(&url), Mp4Layout::Unknown);
    }
}
