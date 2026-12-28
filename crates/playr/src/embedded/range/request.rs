#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ByteRange {
    Full,
    Partial { start: u64, end: u64 },
    Invalid,
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RequestHead {
    pub(crate) method: String,
    pub(crate) target: String,
    pub(crate) host: Option<String>,
    pub(crate) range: Option<String>,
}

#[must_use]
pub(crate) fn parse_request_head(head: &str) -> Option<RequestHead> {
    let mut lines = head.lines();
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let target = parts.next()?.to_string();
    let mut host: Option<String> = None;
    let mut range = None;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        let name = name.trim();
        let value = value.trim();
        if name.eq_ignore_ascii_case("host") {
            if let Some(previous) = &host
                && !previous.eq_ignore_ascii_case(value)
            {
                return None;
            }
            host = Some(value.to_string());
        } else if name.eq_ignore_ascii_case("range") {
            range = Some(value.to_string());
        }
    }
    Some(RequestHead {
        method,
        target,
        host,
        range,
    })
}

#[cfg(feature = "embedded-torrent")]
#[derive(Debug, Clone, Copy)]
pub(in crate::embedded) struct ServedFile {
    pub(in crate::embedded) id: usize,
    pub(in crate::embedded) len: u64,
}

#[cfg(feature = "embedded-torrent")]
impl ServedFile {
    pub(in crate::embedded) const fn new(id: usize, len: u64) -> Self {
        Self { id, len }
    }
}
