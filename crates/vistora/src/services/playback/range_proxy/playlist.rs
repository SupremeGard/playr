use super::url::{ReferenceResolution, resolve_reference};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PlaylistRewriteError {
    InvalidUtf8,
    InvalidReference,
    LoopbackReference,
    RegistrationFailed,
}

type RegisterReference<'a> = &'a mut dyn FnMut(&str) -> Result<String, PlaylistRewriteError>;

pub(super) fn rewrite_playlist(
    base_url: &str,
    body: &[u8],
    mut register: impl FnMut(&str) -> Result<String, PlaylistRewriteError>,
) -> Result<Vec<u8>, PlaylistRewriteError> {
    let text = std::str::from_utf8(body).map_err(|_| PlaylistRewriteError::InvalidUtf8)?;
    let (bom, text) = text
        .strip_prefix('\u{feff}')
        .map_or(("", text), |rest| ("\u{feff}", rest));
    let mut output = String::with_capacity(text.len() + bom.len());
    output.push_str(bom);
    for piece in text.split_inclusive('\n') {
        let (content, ending) = split_line_ending(piece);
        let rewritten = rewrite_line(base_url, content, &mut register)?;
        output.push_str(&rewritten);
        output.push_str(ending);
    }
    Ok(output.into_bytes())
}

fn split_line_ending(piece: &str) -> (&str, &str) {
    piece.strip_suffix('\n').map_or((piece, ""), |content| {
        content
            .strip_suffix('\r')
            .map_or((content, "\n"), |content| (content, "\r\n"))
    })
}

fn rewrite_line(
    base_url: &str,
    line: &str,
    register: RegisterReference<'_>,
) -> Result<String, PlaylistRewriteError> {
    let trimmed_start = line.trim_start();
    if trimmed_start.is_empty() {
        return Ok(line.to_string());
    }
    if trimmed_start.starts_with("#EXT") {
        return rewrite_tag_line(base_url, line, register);
    }
    if trimmed_start.starts_with('#') {
        return Ok(line.to_string());
    }
    let trimmed = line.trim();
    let Some(reference) = rewrite_reference(base_url, trimmed, register)? else {
        return Ok(line.to_string());
    };
    let prefix_end = line.len() - trimmed_start.len();
    let suffix_start = line.trim_end().len();
    let mut output = String::with_capacity(line.len() + reference.len());
    output.push_str(&line[..prefix_end]);
    output.push_str(&reference);
    output.push_str(&line[suffix_start..]);
    Ok(output)
}

fn rewrite_reference(
    base_url: &str,
    reference: &str,
    register: RegisterReference<'_>,
) -> Result<Option<String>, PlaylistRewriteError> {
    match resolve_reference(base_url, reference) {
        ReferenceResolution::NonHttp => Ok(None),
        ReferenceResolution::Invalid => Err(PlaylistRewriteError::InvalidReference),
        ReferenceResolution::Http(resolved) => Ok(Some(register(&resolved)?)),
    }
}

struct UriSpan {
    start: usize,
    end: usize,
}

const fn skip_spaces(bytes: &[u8], mut index: usize) -> usize {
    while index < bytes.len() && matches!(bytes[index], b' ' | b'\t') {
        index += 1;
    }
    index
}

const fn quoted_value_end(bytes: &[u8], quote: usize) -> Option<usize> {
    let mut index = quote + 1;
    while index < bytes.len() {
        if bytes[index] == b'"' {
            return Some(index);
        }
        index += 1;
    }
    None
}

fn scan_uri_spans(line: &str, start: usize) -> Vec<UriSpan> {
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut index = start;
    while index < bytes.len() {
        while index < bytes.len() && matches!(bytes[index], b' ' | b'\t' | b',' | b';') {
            index += 1;
        }
        if index >= bytes.len() {
            break;
        }
        if bytes[index] == b'"' {
            index = quoted_value_end(bytes, index).map_or(bytes.len(), |end| end + 1);
            continue;
        }
        let key_start = index;
        while index < bytes.len() && !matches!(bytes[index], b'=' | b',' | b'"' | b' ' | b'\t') {
            index += 1;
        }
        if index == key_start {
            index += 1;
            continue;
        }
        let key = &line[key_start..index];
        index = skip_spaces(bytes, index);
        if index >= bytes.len() || bytes[index] != b'=' {
            continue;
        }
        index = skip_spaces(bytes, index + 1);
        if index >= bytes.len() {
            if key.eq_ignore_ascii_case("URI") {
                spans.push(UriSpan {
                    start: index,
                    end: index,
                });
            }
            break;
        }
        if bytes[index] == b'"' {
            let Some(end_quote) = quoted_value_end(bytes, index) else {
                if key.eq_ignore_ascii_case("URI") {
                    spans.push(UriSpan {
                        start: index + 1,
                        end: bytes.len(),
                    });
                }
                break;
            };
            if key.eq_ignore_ascii_case("URI") {
                spans.push(UriSpan {
                    start: index + 1,
                    end: end_quote,
                });
            }
            index = end_quote + 1;
        } else {
            let value_start = index;
            while index < bytes.len() && bytes[index] != b',' {
                index += 1;
            }
            let mut value_end = index;
            while value_end > value_start && matches!(bytes[value_end - 1], b' ' | b'\t') {
                value_end -= 1;
            }
            if key.eq_ignore_ascii_case("URI") {
                spans.push(UriSpan {
                    start: value_start,
                    end: value_end,
                });
            }
        }
    }
    spans
}

fn rewrite_tag_line(
    base_url: &str,
    line: &str,
    register: RegisterReference<'_>,
) -> Result<String, PlaylistRewriteError> {
    let Some(colon) = line.find(':') else {
        return Ok(line.to_string());
    };
    let spans = scan_uri_spans(line, colon + 1);
    if spans.is_empty() {
        return Ok(line.to_string());
    }
    let mut output = String::with_capacity(line.len());
    let mut cursor = 0;
    for span in spans {
        output.push_str(&line[cursor..span.start]);
        let value = &line[span.start..span.end];
        let trimmed = value.trim();
        match rewrite_reference(base_url, trimmed, register)? {
            Some(replacement) => output.push_str(&replacement),
            None => output.push_str(value),
        }
        cursor = span.end;
    }
    output.push_str(&line[cursor..]);
    Ok(output)
}
