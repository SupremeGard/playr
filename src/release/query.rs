use super::core::{find_episode_match, parse};
use super::tokens::{TitleToken, four_digit_year, is_resolution_key, title_tokens, token_key};

/// Clean a search query into a title and optional season/episode coordinates.
#[must_use]
pub fn query_episode(query: &str) -> (String, Option<u32>, Option<u32>) {
    let info = parse(query);
    let has_episode = info.season.is_some() || info.episode.is_some();
    if !has_episode && !looks_like_release_query(query) {
        return (query.to_string(), None, None);
    }
    let lower = query.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let title_part = find_episode_match(&lower, bytes)
        .and_then(|found| query.get(..found.start))
        .unwrap_or(query);
    let text = clean_query_title(title_part);
    let text = if text.is_empty() {
        query.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        text
    };
    (text, info.season, info.episode)
}

const QUERY_RELEASE_MARKERS: &[&str] = &[
    "webdl", "webrip", "bluray", "brrip", "bdrip", "hdrip", "dvdrip", "hdtv", "remux", "hdts",
    "camrip", "x264", "x265", "h264", "h265", "hevc", "avc", "av1", "xvid", "divx", "10bit",
    "eac3", "ac3", "aac", "dts", "dtshd", "ddp", "truehd", "atmos", "flac", "opus", "hdr", "hdr10",
    "proper", "repack", "web", "dl", "blu", "ray",
];

fn is_query_technical_marker(key: &str) -> bool {
    is_resolution_key(key) || QUERY_RELEASE_MARKERS.contains(&key)
}

fn is_query_episode_code(key: &str) -> bool {
    let info = parse(key);
    info.season.is_some() || info.episode.is_some()
}

fn is_query_release_boundary(tokens: &[TitleToken<'_>], index: usize, key: &str) -> bool {
    if matches!(key, "season" | "episode" | "ep") {
        return tokens.get(index + 1).is_some_and(|next| {
            let next_key = token_key(next.text);
            !next_key.is_empty()
                && (next_key.bytes().all(|byte| byte.is_ascii_digit())
                    || is_query_episode_code(&next_key))
        });
    }
    four_digit_year(key).is_some() || is_query_technical_marker(key) || is_query_episode_code(key)
}

fn release_prefix_end(raw: &str) -> Option<usize> {
    let tokens = title_tokens(raw);
    let mut has_title_token = false;
    for (index, token) in tokens.iter().enumerate() {
        let key = token_key(token.text);
        if key.is_empty() {
            continue;
        }
        if is_query_release_boundary(&tokens, index, &key) {
            if !has_title_token && four_digit_year(&key).is_some() {
                has_title_token = true;
                continue;
            }
            if has_title_token {
                return Some(token.start);
            }
            continue;
        }
        has_title_token = true;
    }
    None
}

fn is_single_letter_segment(segment: &str) -> bool {
    let mut chars = segment.chars();
    matches!((chars.next(), chars.next()), (Some(ch), None) if ch.is_alphabetic())
}

fn clean_query_word(word: &str) -> String {
    let word = word.trim_matches('_');
    if word.is_empty() || !word.contains('.') {
        return word.to_string();
    }
    let had_trailing_dot = word.ends_with('.');
    let segments: Vec<&str> = word.split('.').filter(|part| !part.is_empty()).collect();
    if segments.is_empty() {
        return String::new();
    }
    if segments.len() == 1 {
        let only = segments[0];
        let is_abbreviation =
            had_trailing_dot && only.chars().count() <= 2 && only.chars().all(char::is_alphabetic);
        return if is_abbreviation {
            format!("{only}.")
        } else {
            only.to_string()
        };
    }
    let mut suffix_start = segments.len();
    while suffix_start > 0 && is_single_letter_segment(segments[suffix_start - 1]) {
        suffix_start -= 1;
    }
    if segments.len() - suffix_start >= 2 {
        let mut out = String::new();
        for (index, segment) in segments[..suffix_start].iter().enumerate() {
            if index > 0 {
                out.push(' ');
            }
            out.push_str(segment);
        }
        if suffix_start > 0 {
            out.push(' ');
        }
        out.push_str(&segments[suffix_start..].join("."));
        if had_trailing_dot {
            out.push('.');
        }
        return out;
    }
    segments.join(" ")
}

fn clean_query_prefix(prefix: &str) -> String {
    let trimmed = prefix.trim();
    let mut end = trimmed.len();
    while let Some(ch) = trimmed[..end].chars().next_back() {
        if ch.is_whitespace()
            || matches!(
                ch,
                '_' | '-' | '(' | ')' | '[' | ']' | '{' | '}' | '/' | '\\' | '|' | ',' | ';' | ':'
            )
        {
            end -= ch.len_utf8();
        } else {
            break;
        }
    }
    trimmed[..end]
        .split_whitespace()
        .map(clean_query_word)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

fn clean_query_title(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let prefix =
        release_prefix_end(trimmed).map_or(trimmed, |end| trimmed.get(..end).unwrap_or(trimmed));
    clean_query_prefix(prefix)
}

fn looks_like_release_query(query: &str) -> bool {
    title_tokens(query)
        .iter()
        .any(|token| is_query_technical_marker(&token_key(token.text)))
}
