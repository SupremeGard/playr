use crate::services::{MediaKind, MediaRef};
use playr::backend::release::{
    TitleToken, four_digit_year, is_resolution_key, title_tokens, token_key,
};

fn all_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn is_digit_run_bounded(text: &str, min_len: usize, max_len: usize) -> bool {
    all_digits(text) && (min_len..=max_len).contains(&text.len())
}

fn is_episode_code(key: &str) -> bool {
    if let Some(rest) = key.strip_prefix('s') {
        return is_season_rest(rest);
    }
    if let Some(rest) = key.strip_prefix('e') {
        return is_digit_run_bounded(rest, 1, 3);
    }
    if let Some((season, episode)) = key.split_once('x') {
        return is_digit_run_bounded(season, 1, 2) && is_digit_run_bounded(episode, 1, 3);
    }
    false
}

const fn is_season_rest(rest: &str) -> bool {
    let bytes = rest.as_bytes();
    let mut index = 0;
    let mut runs = 0;
    while index < bytes.len() {
        let run_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        let run_len = index - run_start;
        let max_len = if runs == 0 { 2 } else { 3 };
        if run_len == 0 || run_len > max_len {
            return false;
        }
        runs += 1;
        if index == bytes.len() {
            break;
        }
        if bytes[index] == b'e' || bytes[index] == b's' {
            index += 1;
            if index == bytes.len() {
                return false;
            }
        } else {
            return false;
        }
    }
    runs > 0
}

const RELEASE_MARKERS: &[&str] = &[
    "webdl", "webrip", "bluray", "brrip", "bdrip", "hdrip", "dvdrip", "hdtv", "remux", "hdts",
    "camrip", "x264", "x265", "h264", "h265", "hevc", "avc", "av1", "xvid", "divx", "10bit",
    "eac3", "ac3", "aac", "dts", "dtshd", "ddp", "truehd", "atmos", "flac", "opus", "hdr", "hdr10",
    "proper", "repack",
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum EpisodeTokenPolicy {
    Strip,
    Keep,
}

fn is_release_boundary(
    tokens: &[TitleToken<'_>],
    index: usize,
    key: &str,
    episode_policy: EpisodeTokenPolicy,
) -> bool {
    if matches!(key, "season" | "episode" | "ep") {
        return matches!(episode_policy, EpisodeTokenPolicy::Strip)
            && tokens.get(index + 1).is_some_and(|next| {
                let next_key = token_key(next.text);
                !next_key.is_empty() && (all_digits(&next_key) || is_episode_code(&next_key))
            });
    }
    if matches!(episode_policy, EpisodeTokenPolicy::Keep) && is_episode_code(key) {
        return false;
    }
    four_digit_year(key).is_some()
        || is_resolution_key(key)
        || is_episode_code(key)
        || RELEASE_MARKERS.contains(&key)
}

fn is_single_letter(segment: &str) -> bool {
    let mut chars = segment.chars();
    matches!((chars.next(), chars.next()), (Some(ch), None) if ch.is_alphabetic())
}

fn clean_word(word: &str) -> String {
    let word = word.trim_matches('_');
    if word.is_empty() {
        return String::new();
    }
    if !word.contains('.') {
        return word.to_string();
    }
    let had_trailing_dot = word.ends_with('.');
    let segments: Vec<&str> = word.split('.').filter(|part| !part.is_empty()).collect();
    if segments.is_empty() {
        return String::new();
    }
    if segments.len() == 1 {
        return word.to_string();
    }
    let mut suffix_start = segments.len();
    while suffix_start > 0 && is_single_letter(segments[suffix_start - 1]) {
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

fn strip_hyphenated_release_tail(title: &str) -> String {
    let mut stripped = title.trim_end();
    while let Some((head, tail)) = stripped.rsplit_once('-') {
        let key = token_key(tail);
        if head.is_empty()
            || !(four_digit_year(&key).is_some()
                || is_resolution_key(&key)
                || RELEASE_MARKERS.contains(&key.as_str()))
        {
            break;
        }
        stripped = head.trim_end();
    }
    stripped.to_string()
}

fn clean_prefix(prefix: &str) -> Option<String> {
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
    let mut core = &trimmed[..end];
    while let Some(without) = core.strip_suffix('.') {
        let last_segment = without.rsplit('.').next().unwrap_or("");
        let is_abbreviation = (1..=2).contains(&last_segment.chars().count())
            && last_segment.chars().all(char::is_alphabetic);
        if is_abbreviation {
            break;
        }
        core = without.trim_end_matches('_');
    }
    let normalized = core.replace('_', " ");
    let words: Vec<String> = normalized
        .split_whitespace()
        .map(clean_word)
        .filter(|word| !word.is_empty())
        .collect();
    let cleaned = words.join(" ");
    let cleaned = strip_hyphenated_release_tail(&cleaned);
    (!cleaned.is_empty()).then_some(cleaned)
}

fn collapse_whitespace(raw: &str) -> String {
    raw.split_whitespace().collect::<Vec<_>>().join(" ")
}

const HYPHENATED_NAME_PAIRS: &[(&str, &str)] = &[("spider", "man"), ("ant", "man")];

fn trim_word(word: &str) -> &str {
    word.trim_matches(|ch: char| !ch.is_alphabetic())
}

fn restore_hyphenated_names(title: &str) -> String {
    let words: Vec<&str> = title.split_whitespace().collect();
    if words.len() < 2 {
        return title.to_string();
    }
    let mut out = String::with_capacity(title.len() + 1);
    let mut index = 0;
    let mut first = true;
    while index < words.len() {
        if !first {
            out.push(' ');
        }
        first = false;
        if index + 1 < words.len() {
            let left = trim_word(words[index]);
            let right = trim_word(words[index + 1]);
            let pair = HYPHENATED_NAME_PAIRS
                .iter()
                .any(|(first_word, second_word)| {
                    left.eq_ignore_ascii_case(first_word) && right.eq_ignore_ascii_case(second_word)
                });
            if pair {
                out.push_str(words[index]);
                out.push('-');
                out.push_str(words[index + 1]);
                index += 2;
                continue;
            }
        }
        out.push_str(words[index]);
        index += 1;
    }
    out
}

fn is_locator_or_path(raw: &str) -> bool {
    playr::backend::media::is_url(raw)
        || playr::backend::media::is_magnet(raw)
        || raw.contains('/')
        || raw.contains('\\')
        || std::path::Path::new(raw).is_absolute()
}

fn is_leading_title_year(has_title_token: bool, key: &str) -> bool {
    !has_title_token && four_digit_year(key).is_some()
}

fn clean_display_title_impl(raw: &str, episode_policy: EpisodeTokenPolicy) -> String {
    let collapsed = collapse_whitespace(raw);
    if collapsed.is_empty() {
        return String::new();
    }
    let fallback = clean_prefix(raw).unwrap_or(collapsed);
    let tokens = title_tokens(raw);
    let mut has_title_token = false;
    for (index, token) in tokens.iter().enumerate() {
        let key = token_key(token.text);
        if key.is_empty() {
            continue;
        }
        if is_release_boundary(&tokens, index, &key, episode_policy) {
            if is_leading_title_year(has_title_token, &key) {
                has_title_token = true;
                continue;
            }
            if has_title_token
                && let Some(cleaned) = clean_prefix(&raw[..token.start])
                && cleaned.chars().any(char::is_alphanumeric)
            {
                return restore_hyphenated_names(&cleaned);
            }
            continue;
        }
        has_title_token = true;
    }
    restore_hyphenated_names(&fallback)
}

#[must_use]
pub(crate) fn clean_display_title(raw: &str) -> String {
    clean_display_title_impl(raw, EpisodeTokenPolicy::Strip)
}

#[must_use]
pub(crate) fn clean_title_keeping_episodes(raw: &str) -> String {
    clean_display_title_impl(raw, EpisodeTokenPolicy::Keep)
}

#[must_use]
pub(crate) fn clean_magnet_title(query: &str) -> Option<String> {
    let parsed = playr::backend::embedded::parse_magnet(query).ok()?;
    let cleaned = clean_display_title(&parsed.name?);
    (!cleaned.is_empty()).then_some(cleaned)
}

#[must_use]
pub(crate) fn media_from_title(title: &str, source_label: &str) -> MediaRef {
    let display_title = clean_stored_display_title(title);
    MediaRef {
        id: title.to_string(),
        title: display_title,
        year: None,
        source_label: source_label.to_string(),
        quality: None,
        seeds: 0,
        episode_label: None,
        play_target: Some(title.to_string()),
        poster_path: None,
        backdrop_path: None,
        overview: String::new(),
        rating: None,
        genres: Vec::new(),
        cast: Vec::new(),
        kind: MediaKind::Movie,
        ..Default::default()
    }
}

#[must_use]
pub(crate) fn clean_stored_display_title(raw: &str) -> String {
    if is_locator_or_path(raw) {
        return raw.to_string();
    }
    let parsed = playr::backend::release::parse(raw);
    let release_like = raw.contains('.')
        || raw.contains('_')
        || raw.contains('(')
        || raw.contains('[')
        || parsed.quality.is_some()
        || parsed.season.is_some()
        || parsed.episode.is_some();
    let base = if release_like {
        clean_display_title(raw)
    } else {
        collapse_whitespace(raw)
    };
    if base.is_empty() && !raw.trim().is_empty() {
        raw.to_string()
    } else {
        restore_hyphenated_names(&base)
    }
}

#[cfg(test)]
mod tests {
    use super::clean_display_title;

    #[test]
    fn cleans_reported_season_pack_release_to_show_title() {
        let raw = "The O.C. Season 01 S01 (1080p WEB-DL x265 HEVC EAC3 Dolby Digital Plus) NoGroup";
        assert_eq!(clean_display_title(raw), "The O.C.");
    }

    #[test]
    fn cleans_episode_and_movie_release_names_preserving_title_punctuation() {
        assert_eq!(
            clean_display_title("Breaking.Bad.S01E02.1080p.WEB-DL.x264-GROUP"),
            "Breaking Bad"
        );
        assert_eq!(
            clean_display_title("Spider-Man.No.Way.Home.2021.1080p.BluRay.x265"),
            "Spider-Man No Way Home"
        );
        assert_eq!(
            clean_display_title("Sintel.2010.1080p.WEBRip.x264-GROUP"),
            "Sintel"
        );
        assert_eq!(
            clean_display_title("The.O.C.S01E01.1080p.WEB-DL"),
            "The O.C."
        );
        assert_eq!(clean_display_title("Dr. No 1962 1080p BluRay"), "Dr. No");
        assert_eq!(
            clean_display_title("The Office: Superfan S01E01 1080p"),
            "The Office: Superfan"
        );
        assert_eq!(clean_display_title("Show Season 2 Episode 5 720p"), "Show");
        assert_eq!(clean_display_title("Show 1x02 HDTV"), "Show");
    }

    #[test]
    fn already_clean_and_leading_number_titles_pass_through() {
        for clean in [
            "Harbor Light",
            "The O.C.",
            "Dr. No",
            "Spider-Man: No Way Home",
            "Charlotte's Web",
            "Season of the Witch",
            "9-1-1",
            "The 100",
            "S.W.A.T.",
            "Amélie",
        ] {
            assert_eq!(clean_display_title(clean), clean, "clean title: {clean}");
        }
        assert_eq!(clean_display_title("1883 S01E01 1080p WEB-DL"), "1883");
        assert_eq!(
            clean_display_title("2001 A Space Odyssey 1968 1080p"),
            "2001 A Space Odyssey"
        );
        assert_eq!(clean_display_title("Blade Runner 2049"), "Blade Runner");
    }

    #[test]
    fn dotted_release_names_restore_canonical_hyphens_and_keep_numbers() {
        assert_eq!(
            clean_display_title("Spider.Man.No.Way.Home.2021.1080p"),
            "Spider-Man No Way Home"
        );
        assert_eq!(
            clean_display_title("Spider-Man.No.Way.Home.2021.1080p.BluRay.x265"),
            "Spider-Man No Way Home"
        );
        assert_eq!(
            clean_display_title("Dune.Part.Two.2024.1080p"),
            "Dune Part Two"
        );
        assert_eq!(
            clean_display_title("The.O.C.S01E01.1080p.WEB-DL"),
            "The O.C."
        );
    }

    #[test]
    fn weird_or_junk_inputs_fall_back_safely() {
        assert_eq!(clean_display_title(""), "");
        assert_eq!(clean_display_title("   "), "");
        assert_eq!(clean_display_title("1080p WEB-DL"), "1080p WEB-DL");
        assert_eq!(clean_display_title("The O.C. Season 01 S01"), "The O.C.");
        assert_eq!(clean_display_title("  The   O.C.  "), "The O.C.");
        assert_eq!(clean_display_title("Amélie 2001 1080p"), "Amélie");
    }
}
