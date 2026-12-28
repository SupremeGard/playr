use super::super::super::entities::{EntityPolicy, unescape_entities};

pub(super) fn clean_cue_text(raw: &str) -> Option<String> {
    let without_breaks = replace_br_tags(raw);
    let stripped = strip_tags(&without_breaks);
    finish_cue_text(&stripped)
}

pub(super) fn clean_ass_text(raw: &str) -> Option<String> {
    let without_overrides = strip_ass_overrides(raw)
        .replace("\\N", "\n")
        .replace("\\n", "\n")
        .replace("\\h", " ");
    clean_cue_text(&without_overrides)
}

fn finish_cue_text(stripped: &str) -> Option<String> {
    let unescaped = unescape_entities(stripped, EntityPolicy::CUE_TEXT);
    let lines: Vec<String> = unescaped.lines().map(escape_vtt_text).collect();
    let joined = lines.join("\n");
    let trimmed = joined.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(joined.trim_matches('\n').to_string())
    }
}

fn replace_br_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(pos) = rest.find('<') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        let Some(end) = after.find('>') else {
            out.push_str(&rest[pos..]);
            return out;
        };
        let tag = after[..end].trim().to_ascii_lowercase();
        let tag = tag.trim_end_matches('/');
        if tag == "br" {
            out.push('\n');
        }
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    out
}

fn strip_tags(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(pos) = rest.find('<') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        if let Some(end) = after.find('>') {
            rest = &after[end + 1..];
        } else {
            out.push('<');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn strip_ass_overrides(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(pos) = rest.find('{') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        if let Some(end) = after.find('}') {
            rest = &after[end + 1..];
        } else {
            rest = "";
            break;
        }
    }
    out.push_str(rest);
    out
}

fn escape_vtt_text(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    for ch in line.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}
