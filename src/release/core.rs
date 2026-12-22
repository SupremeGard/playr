/// Release-name metadata parsed from a title or file name.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ReleaseInfo {
    /// Title stripped of release metadata.
    pub clean_title: String,
    /// Release year, when present.
    pub year: Option<i64>,
    /// Season number, when present.
    pub season: Option<u32>,
    /// Episode number, when present.
    pub episode: Option<u32>,
    /// Last episode covered by a range or pack.
    pub episode_end: Option<u32>,
    /// Whether the release is a season or series pack.
    pub is_pack: bool,
    /// Advertised quality height in pixels.
    pub quality: Option<u32>,
}

/// Parse release metadata from a title or file name.
#[must_use]
pub fn parse(title: &str) -> ReleaseInfo {
    let lower = title.to_ascii_lowercase();
    let bytes = lower.as_bytes();

    let episode_match = find_episode_match(&lower, bytes);
    let year_match = find_year(bytes);

    let (season, episode, episode_end, span) =
        episode_match
            .as_ref()
            .map_or((None, None, None, None), |found| {
                (
                    found.season,
                    found.episode,
                    found.episode_end,
                    Some((found.start, found.end)),
                )
            });
    let is_pack = episode.is_none()
        && (season.is_some()
            || lower.contains("season pack")
            || ((lower.contains("complete") || lower.contains("pack"))
                && (lower.contains("season") || lower.contains("series"))));

    ReleaseInfo {
        clean_title: clean_title(title, span, year_match),
        year: year_match.map(|(year, _, _)| i64::from(year)),
        season,
        episode,
        episode_end,
        is_pack,
        quality: quality_height(&lower),
    }
}

pub(super) fn find_episode_match(lower: &str, bytes: &[u8]) -> Option<EpisodeMatch> {
    find_season_episode(lower, bytes)
        .or_else(|| find_season_words(lower, bytes))
        .or_else(|| find_nxm(lower, bytes))
}

fn quality_height(lower: &str) -> Option<u32> {
    for (token, height) in [
        ("2160p", 2160),
        ("1440p", 1440),
        ("1080p", 1080),
        ("720p", 720),
        ("480p", 480),
    ] {
        if lower.contains(token) {
            return Some(height);
        }
    }
    if lower.contains("4k") || lower.contains("uhd") {
        return Some(2160);
    }
    let compact: String = lower.chars().filter(char::is_ascii_alphanumeric).collect();
    if compact.contains("dvdrip") {
        return Some(480);
    }
    None
}

pub(super) struct EpisodeMatch {
    season: Option<u32>,
    episode: Option<u32>,
    episode_end: Option<u32>,
    pub(super) start: usize,
    end: usize,
}

fn digit_run(bytes: &[u8], at: usize) -> Option<(u32, usize)> {
    let mut value: u32 = 0;
    let mut index = at;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        value = value
            .checked_mul(10)?
            .checked_add(u32::from(bytes[index] - b'0'))?;
        index += 1;
    }
    (index > at).then_some((value, index))
}

const fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn find_season_episode(lower: &str, bytes: &[u8]) -> Option<EpisodeMatch> {
    let mut index = 0;
    while index < bytes.len() {
        let at_boundary = index == 0 || !is_word_byte(bytes[index - 1]);
        if bytes[index] == b's'
            && at_boundary
            && let Some((season, after_season)) = digit_run(bytes, index + 1)
        {
            let season_digits = after_season - (index + 1);
            if season <= 99 && (1..=2).contains(&season_digits) {
                return match episode_after(lower, bytes, after_season) {
                    Some((episode, episode_end, end)) => Some(EpisodeMatch {
                        season: Some(season),
                        episode: Some(episode),
                        episode_end,
                        start: index,
                        end,
                    }),
                    None => Some(EpisodeMatch {
                        season: Some(season),
                        episode: None,
                        episode_end: None,
                        start: index,
                        end: after_season,
                    }),
                };
            }
        }
        index += 1;
    }
    None
}

fn episode_after(lower: &str, bytes: &[u8], at: usize) -> Option<(u32, Option<u32>, usize)> {
    if bytes.get(at) != Some(&b'e') {
        return None;
    }
    let (episode, after_episode) = digit_run(bytes, at + 1)?;
    if episode > 999 || after_episode - (at + 1) > 3 {
        return None;
    }
    let rest = &lower[after_episode..];
    let range_at = rest.strip_prefix("-e").map_or_else(
        || (rest.starts_with('e') || rest.starts_with('-')).then_some(after_episode + 1),
        |stripped| {
            stripped
                .starts_with(|c: char| c.is_ascii_digit())
                .then_some(after_episode + 2)
        },
    );
    if let Some(range_start) = range_at
        && let Some((end_episode, after_end)) = digit_run(bytes, range_start)
        && end_episode > episode
        && end_episode <= 999
    {
        return Some((episode, Some(end_episode), after_end));
    }
    Some((episode, None, after_episode))
}

fn find_season_words(lower: &str, bytes: &[u8]) -> Option<EpisodeMatch> {
    if let Some(start) = find_word(lower, "season")
        && let Some((season, after_season)) = int_after_word(lower, bytes, start + "season".len())
        && season <= 99
    {
        let mut end = after_season;
        let mut episode = None;
        for word in ["episode", "ep"] {
            if let Some(word_at) = find_word_at(lower, word, after_season) {
                if let Some((value, after)) = int_after_word(lower, bytes, word_at + word.len())
                    && value <= 999
                {
                    episode = Some(value);
                    end = after;
                }
                break;
            }
        }
        return Some(EpisodeMatch {
            season: Some(season),
            episode,
            episode_end: None,
            start,
            end,
        });
    }
    let start = find_word(lower, "episode")?;
    let (episode, end) = int_after_word(lower, bytes, start + "episode".len())?;
    (episode <= 999).then_some(EpisodeMatch {
        season: None,
        episode: Some(episode),
        episode_end: None,
        start,
        end,
    })
}

fn find_nxm(lower: &str, bytes: &[u8]) -> Option<EpisodeMatch> {
    let _ = lower;
    let mut index = 0;
    while index < bytes.len() {
        let at_boundary = index == 0 || !is_word_byte(bytes[index - 1]);
        if bytes[index].is_ascii_digit()
            && at_boundary
            && let Some((season, after_season)) = digit_run(bytes, index)
        {
            let season_digits = after_season - index;
            if (1..=2).contains(&season_digits)
                && (1..=99).contains(&season)
                && bytes.get(after_season) == Some(&b'x')
                && let Some((episode, after_episode)) = digit_run(bytes, after_season + 1)
            {
                let episode_digits = after_episode - (after_season + 1);
                if episode <= 999 && (1..=3).contains(&episode_digits) {
                    return Some(EpisodeMatch {
                        season: Some(season),
                        episode: Some(episode),
                        episode_end: None,
                        start: index,
                        end: after_episode,
                    });
                }
            }
        }
        index += 1;
    }
    None
}

fn find_word(lower: &str, word: &str) -> Option<usize> {
    find_word_at(lower, word, 0)
}

fn find_word_at(lower: &str, word: &str, from: usize) -> Option<usize> {
    let bytes = lower.as_bytes();
    let mut search = from;
    while let Some(found) = lower.get(search..)?.find(word) {
        let start = search + found;
        let before_ok = start == 0 || !is_word_byte(bytes[start - 1]);
        let after = start + word.len();
        let after_ok = after >= bytes.len() || !is_word_byte(bytes[after]);
        if before_ok && after_ok {
            return Some(start);
        }
        search = start + 1;
    }
    None
}

fn int_after_word(lower: &str, bytes: &[u8], at: usize) -> Option<(u32, usize)> {
    let trimmed = lower
        .get(at..)?
        .trim_start_matches([' ', '.', '_', '-', ':']);
    let offset = at + (lower.get(at..)?.len() - trimmed.len());
    digit_run(bytes, offset)
}

fn find_year(bytes: &[u8]) -> Option<(u32, usize, usize)> {
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index].is_ascii_digit()
            && (index == 0 || !bytes[index - 1].is_ascii_digit())
            && let Some((value, after)) = digit_run(bytes, index)
        {
            if after - index == 4 && (1900..=2099).contains(&value) {
                return Some((value, index, after));
            }
            index = after;
            continue;
        }
        index += 1;
    }
    None
}

const JUNK_TOKENS: &[&str] = &[
    "2160p", "1440p", "1080p", "720p", "480p", "576p", "4k", "uhd", "webrip", "web", "webdl", "dl",
    "bluray", "bdrip", "brrip", "hdrip", "dvdrip", "dvd", "x264", "x265", "h264", "h265", "hevc",
    "avc", "aac", "ac3", "dts", "proper", "repack", "remux", "internal", "limited", "extended",
];

fn clean_title(
    title: &str,
    span: Option<(usize, usize)>,
    year: Option<(u32, usize, usize)>,
) -> String {
    let mut kept = String::with_capacity(title.len());
    let mut spans: Vec<(usize, usize)> = Vec::new();
    if let Some(span) = span {
        spans.push(span);
    }
    if let Some((_, start, end)) = year {
        spans.push((start, end));
    }
    spans.sort_unstable();
    let mut cursor = 0;
    for (start, end) in spans {
        if start > cursor
            && let Some(part) = title.get(cursor..start)
        {
            kept.push_str(part);
        }
        cursor = cursor.max(end);
    }
    if let Some(rest) = title.get(cursor..) {
        kept.push_str(rest);
    }

    let tokens: Vec<&str> = kept
        .split(|c: char| c.is_whitespace() || matches!(c, '.' | '_' | '-' | '(' | ')' | '[' | ']'))
        .filter(|token| !token.is_empty())
        .filter(|token| {
            let key: String = token
                .to_ascii_lowercase()
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .collect();
            !JUNK_TOKENS.contains(&key.as_str())
                && !matches!(
                    key.as_str(),
                    "season" | "episode" | "ep" | "complete" | "pack"
                )
        })
        .collect();
    let cleaned = tokens.join(" ");
    if cleaned.is_empty() {
        title.split_whitespace().collect::<Vec<_>>().join(" ")
    } else {
        cleaned
    }
}
