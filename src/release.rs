//! Release-name parsing: turn a torrent release title into structured
//! facts (clean title, year, season/episode, pack flag, quality height).
//!
//! Handles the spellings release names actually use: `S01E02`,
//! `S01E02-E03` ranges, `1x02`, `Season 2 Episode 5`, a bare `S01` season
//! pack, movie years, and quality tokens (`1080p`, `WEBRip`, `DVDRip`).
//! Parsing is hand-rolled digit scanning over an ASCII-lowercased copy
//! (same byte indices, so spans map back onto the original); it must
//! never panic on arbitrary input — engines feed it untrusted titles.

/// Structured facts parsed from one release title.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ReleaseInfo {
    /// Title with season/episode tokens, year and release junk removed.
    pub clean_title: String,
    /// First plausible release year (1900..=2099), when present.
    pub year: Option<i64>,
    /// Season number (`S01`, `1x02`, "Season 2"), when present.
    pub season: Option<u32>,
    /// Episode number within the season, when present.
    pub episode: Option<u32>,
    /// Last episode of an `S01E02-E03` range, when present.
    pub episode_end: Option<u32>,
    /// A whole-season pack: a season with no episode, or an explicit
    /// "season pack" / "complete season" marker.
    pub is_pack: bool,
    /// Advertised video height (`1080p` -> 1080, `DVDRip` -> 480).
    pub quality: Option<u32>,
}

/// Parse a release title into structured facts. Never panics.
#[must_use]
pub(crate) fn parse(title: &str) -> ReleaseInfo {
    let lower = title.to_ascii_lowercase();
    let bytes = lower.as_bytes();

    let episode_match = find_season_episode(&lower, bytes)
        .or_else(|| find_season_words(&lower, bytes))
        .or_else(|| find_nxm(&lower, bytes));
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

/// Split a search query into (text to send engines, season, episode).
///
/// A query like `"breaking bad s01e02"` parses to season/episode and the
/// stripped text `"breaking bad"`; a plain movie title comes back
/// unchanged with no season/episode, so movie searches are untouched.
#[must_use]
pub(crate) fn query_episode(query: &str) -> (String, Option<u32>, Option<u32>) {
    let info = parse(query);
    if info.season.is_none() && info.episode.is_none() {
        return (query.to_string(), None, None);
    }
    let text = if info.clean_title.is_empty() {
        query.to_string()
    } else {
        info.clean_title
    };
    (text, info.season, info.episode)
}

/// Height a release name advertises, when it advertises one at all.
/// A `DVDRip` advertises no pixel height but is an SD source by
/// definition, so it ranks (and is capped) as 480p rather than unknown.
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
    // Release names spell it "DvDrip", "DVDRip", even "Dv Drip"; compare
    // with punctuation and spaces removed.
    let compact: String = lower.chars().filter(char::is_ascii_alphanumeric).collect();
    if compact.contains("dvdrip") {
        return Some(480);
    }
    None
}

/// A season/episode occurrence and its byte span in the title.
struct EpisodeMatch {
    season: Option<u32>,
    episode: Option<u32>,
    episode_end: Option<u32>,
    start: usize,
    end: usize,
}

/// Digit run starting at `at`: `(value, next_index)`, and its length.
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

/// `S01E02`, `S01E02-E03`, `S01E02E03`, `S01E02-03`, and bare `S01`.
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

/// Episode part after an `Sxx`: `E02`, optionally ranged (`-E03`, `E03`, `-03`).
fn episode_after(lower: &str, bytes: &[u8], at: usize) -> Option<(u32, Option<u32>, usize)> {
    if bytes.get(at) != Some(&b'e') {
        return None;
    }
    let (episode, after_episode) = digit_run(bytes, at + 1)?;
    if episode > 999 || after_episode - (at + 1) > 3 {
        return None;
    }
    // Range forms: S01E02-E03, S01E02E03, S01E02-03.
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

/// `Season 2 Episode 5`, `Season 2`, and bare `Episode 5`.
fn find_season_words(lower: &str, bytes: &[u8]) -> Option<EpisodeMatch> {
    if let Some(start) = find_word(lower, "season")
        && let Some((season, after_season)) = int_after_word(lower, bytes, start + "season".len())
        && season <= 99
    {
        // Optional "episode N" / "ep N" right after the season.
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

/// `1x02` episode notation. Resolution runs like `1920x1080` have a
/// too-long season part and are rejected.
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

/// First whole-word occurrence of `word` in `lower`.
fn find_word(lower: &str, word: &str) -> Option<usize> {
    find_word_at(lower, word, 0)
}

/// First whole-word occurrence of `word` at or after `from`.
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

/// First integer after a word, skipping spaces and separators.
fn int_after_word(lower: &str, bytes: &[u8], at: usize) -> Option<(u32, usize)> {
    let trimmed = lower
        .get(at..)?
        .trim_start_matches([' ', '.', '_', '-', ':']);
    let offset = at + (lower.get(at..)?.len() - trimmed.len());
    digit_run(bytes, offset)
}

/// First plausible 4-digit year (1900..=2099) and its span.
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

/// File-stem tokens advertising a preview (trailer/sample/teaser/etc.)
/// rather than the feature itself, shared by catalog search and the
/// local library. The torrent picker additionally treats
/// [`PICK_EXTRA_PREVIEW_TOKENS`] as preview markers.
pub(crate) const PREVIEW_TOKENS: &[&str] = &[
    "sample", "samples", "trailer", "trailers", "teaser", "teasers", "proof", "proofs", "preview",
    "previews",
];

/// Additional preview-marker tokens the torrent picker treats as
/// previews (extras/bonus/outtakes), beyond [`PREVIEW_TOKENS`].
const PICK_EXTRA_PREVIEW_TOKENS: &[&str] =
    &["extra", "extras", "bonus", "bonuses", "outtake", "outtakes"];

/// Additional release-junk tokens the torrent picker treats as junk
/// when applying its title-start guard, beyond [`is_release_junk_token`].
const PICK_EXTRA_JUNK_TOKENS: &[&str] = &["blu", "ray", "avc", "internal", "limited", "complete"];

/// Whether `token` (already normalised) is release junk that carries no
/// title meaning: a year, a resolution, a codec tag, or an `S01E02` /
/// `e02`-style episode code. Used by preview-name classification's
/// title-start guard; the torrent picker additionally applies its extra
/// junk set in [`is_pick_preview_name`].
fn is_release_junk_token(token: &str) -> bool {
    if token.bytes().all(|byte| byte.is_ascii_digit()) {
        return true;
    }
    if token.len() > 1
        && token.ends_with('p')
        && token[..token.len() - 1]
            .bytes()
            .all(|byte| byte.is_ascii_digit())
    {
        return true;
    }
    let all_digits =
        |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if let Some(rest) = token.strip_prefix('s') {
        if all_digits(rest) {
            return true;
        }
        if let Some((season, episode)) = rest.split_once('e') {
            return all_digits(season) && all_digits(episode);
        }
    }
    token.strip_prefix('e').is_some_and(all_digits)
        || matches!(
            token,
            "4k" | "uhd"
                | "bluray"
                | "brrip"
                | "bdrip"
                | "dvdrip"
                | "webrip"
                | "web"
                | "hdtv"
                | "x264"
                | "x265"
                | "h264"
                | "h265"
                | "hevc"
                | "aac"
                | "ac3"
                | "dts"
                | "proper"
                | "repack"
        )
}

/// Shared preview-name classification over a normalised file stem.
/// Tokens are matched whole after [`crate::util::normalize`]; the
/// title-start guard reads a sole leading marker followed by at least
/// two further non-junk title tokens as part of the title itself (so
/// `Trailer Park Boys S01E01` stays a real episode while `Trailer.mkv`
/// and `Trailer.2024.1080p.mkv` are previews).
fn is_preview_stem_with(stem: &str, extra_markers: &[&str], extra_junk: &[&str]) -> bool {
    let normalized = crate::util::normalize(stem);
    let tokens: Vec<&str> = normalized.split_whitespace().collect();
    let markers: Vec<usize> = tokens
        .iter()
        .enumerate()
        .filter(|(_, token)| PREVIEW_TOKENS.contains(token) || extra_markers.contains(token))
        .map(|(index, _)| index)
        .collect();
    if markers.is_empty() {
        return false;
    }
    if markers == [0] {
        let title_tokens_after = tokens[1..]
            .iter()
            .filter(|token| !(is_release_junk_token(token) || extra_junk.contains(token)))
            .count();
        if title_tokens_after >= 2 {
            return false;
        }
    }
    true
}

/// Whether a file stem advertises a preview under the shared
/// search/library marker set.
pub(crate) fn is_preview_stem(stem: &str) -> bool {
    is_preview_stem_with(stem, &[], &[])
}

/// Whether a catalog-search file name advertises a preview: the stem is
/// the name without its final extension, normalised as before.
pub(crate) fn is_preview_name(name: &str) -> bool {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    is_preview_stem(stem)
}

/// Whether a torrent file name advertises a preview/extra. Only the
/// base name (last `/` or `\` component) is stemmed, so directory names
/// never trigger the classification; markers and title-start junk use
/// the torrent picker's broader sets.
pub(crate) fn is_pick_preview_name(name: &str) -> bool {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = base.rsplit_once('.').map_or(base, |(stem, _)| stem);
    is_preview_stem_with(stem, PICK_EXTRA_PREVIEW_TOKENS, PICK_EXTRA_JUNK_TOKENS)
}

/// Release-junk tokens dropped from the clean title.
const JUNK_TOKENS: &[&str] = &[
    "2160p", "1440p", "1080p", "720p", "480p", "576p", "4k", "uhd", "webrip", "web", "webdl", "dl",
    "bluray", "bdrip", "brrip", "hdrip", "dvdrip", "dvd", "x264", "x265", "h264", "h265", "hevc",
    "avc", "aac", "ac3", "dts", "proper", "repack", "remux", "internal", "limited", "extended",
];

/// Title with the season/episode and year spans removed and junk tokens
/// dropped; falls back to the collapsed original when nothing remains.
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

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn parses_sxxexx_releases() {
        let info = parse("Breaking.Bad.S01E02.1080p.WEB-DL.x264-GROUP");
        assert_eq!(info.season, Some(1));
        assert_eq!(info.episode, Some(2));
        assert_eq!(info.episode_end, None);
        assert!(!info.is_pack);
        assert_eq!(info.quality, Some(1080));
        assert_eq!(info.clean_title, "Breaking Bad GROUP");
    }

    #[test]
    fn parses_episode_ranges() {
        let info = parse("Show S01E02-E03 720p");
        assert_eq!(
            (info.season, info.episode, info.episode_end),
            (Some(1), Some(2), Some(3))
        );
        assert!(!info.is_pack);

        let info = parse("Show S02E05E06");
        assert_eq!(
            (info.season, info.episode, info.episode_end),
            (Some(2), Some(5), Some(6))
        );
    }

    #[test]
    fn parses_1x02_notation() {
        let info = parse("Some Show 2x05 HDTV");
        assert_eq!((info.season, info.episode), (Some(2), Some(5)));
        // A resolution is not an episode.
        let info = parse("Movie 1920x1080 rip");
        assert_eq!((info.season, info.episode), (None, None));
    }

    #[test]
    fn parses_season_episode_words() {
        let info = parse("A Show Season 2 Episode 5");
        assert_eq!((info.season, info.episode), (Some(2), Some(5)));
        assert_eq!(info.clean_title, "A Show");

        let info = parse("A Show Season 3");
        assert_eq!((info.season, info.episode), (Some(3), None));
        assert!(info.is_pack);
    }

    #[test]
    fn parses_season_packs() {
        let info = parse("Breaking Bad S01 (Complete)");
        assert_eq!(info.season, Some(1));
        assert_eq!(info.episode, None);
        assert!(info.is_pack);

        let info = parse("Show Season 2 Pack 1080p");
        assert!(info.is_pack);
        assert_eq!(info.season, Some(2));
    }

    #[test]
    fn parses_movie_years_and_quality() {
        let info = parse("Sintel 2010 1080p BluRay x264");
        assert_eq!(info.year, Some(2010));
        assert_eq!(info.quality, Some(1080));
        assert_eq!(info.season, None);
        assert_eq!(info.clean_title, "Sintel");

        assert_eq!(
            parse("Billu Barber 2009 Dv Drip X264 AAC-Wanxsz").quality,
            Some(480)
        );
        assert_eq!(parse("Film 2020 WEBRip").quality, None);
        assert_eq!(parse("Film 2020 2160p UHD").quality, Some(2160));
        // Dot-separated years are found where the old whitespace scan missed.
        assert_eq!(parse("Sintel.2010.1080p.WEBRip").year, Some(2010));
    }

    #[test]
    fn query_episode_strips_the_markers_and_keeps_movies_untouched() {
        assert_eq!(
            query_episode("breaking bad s01e02"),
            ("breaking bad".to_string(), Some(1), Some(2))
        );
        assert_eq!(
            query_episode("Breaking Bad Season 2 Episode 5"),
            ("Breaking Bad".to_string(), Some(2), Some(5))
        );
        assert_eq!(
            query_episode("sintel 2010"),
            ("sintel 2010".to_string(), None, None)
        );
    }

    #[test]
    fn release_junk_tokens_cover_years_resolutions_codecs_and_episode_codes() {
        for junk in [
            "2024", "1080p", "480p", "4k", "uhd", "bluray", "bdrip", "dvdrip", "webrip", "web",
            "hdtv", "x264", "x265", "h264", "h265", "hevc", "aac", "ac3", "dts", "proper",
            "repack", "s01", "s01e02", "e02",
        ] {
            assert!(is_release_junk_token(junk), "expected junk token: {junk}");
        }
        for title_word in [
            "trailer", "sample", "complete", "blu", "ray", "avc", "internal", "limited", "extras",
            "bonus", "outtakes", "reality", "e", "s01x", "s01e02x",
        ] {
            assert!(
                !is_release_junk_token(title_word),
                "expected title token: {title_word}"
            );
        }
    }

    #[test]
    fn preview_token_sets_keep_exact_markers_and_title_start_guard() {
        for marker in [
            "sample", "samples", "trailer", "trailers", "teaser", "teasers", "proof", "proofs",
            "preview", "previews",
        ] {
            let name = format!("Movie.{marker}.mkv");
            assert!(is_preview_name(&name), "search marker: {name}");
            assert!(is_pick_preview_name(&name), "pick marker: {name}");
            let stem = format!("Movie {marker}");
            assert!(is_preview_stem(&stem), "library marker: {stem}");
        }
        // Only the torrent picker treats extras/bonus/outtakes as previews.
        for marker in ["extra", "extras", "bonus", "bonuses", "outtake", "outtakes"] {
            let name = format!("Extras/{marker} Feature.mkv");
            assert!(is_pick_preview_name(&name), "pick marker: {name}");
            assert!(
                !is_preview_name(&format!("Movie.{marker}.mkv")),
                "search must not treat {marker} as a preview"
            );
            assert!(
                !is_preview_stem(&format!("Movie {marker}")),
                "library must not treat {marker} as a preview"
            );
        }
        // Title-start exception: a sole leading marker with at least two
        // title tokens after it belongs to the title.
        for name in [
            "Trailer Park Boys S01E01.mkv",
            "Trailer Park Boys.mkv",
            "Sintel.2010.mkv",
        ] {
            assert!(!is_preview_name(name), "search title: {name}");
            assert!(!is_pick_preview_name(name), "pick title: {name}");
        }
        for stem in [
            "Trailer Park Boys S01E01",
            "Trailer Park Boys",
            "Sintel 2010",
        ] {
            assert!(!is_preview_stem(stem), "library title: {stem}");
        }
        // A leading marker followed by release junk or only one title
        // token is still a preview.
        assert!(is_preview_name("Trailer.2024.1080p.mkv"));
        assert!(is_pick_preview_name("Trailer.2024.1080p.mkv"));
        assert!(is_preview_stem("Trailer 2024 1080p"));
        assert!(is_preview_stem("Sample People"));
        // Whole tokens only: a marker substring is not a marker.
        assert!(!is_preview_name("The Sampler mit.mkv"));
        assert!(!is_pick_preview_name("The Sampler mit.mkv"));
        assert!(!is_preview_stem("The Sampler mit"));
    }

    #[test]
    fn pick_extra_junk_tokens_extend_the_title_start_guard_only() {
        for extra_junk in ["Blu Ray", "Internal Limited", "Avc Complete"] {
            let name = format!("Trailer {extra_junk}.mkv");
            assert!(is_pick_preview_name(&name), "pick: {name}");
            assert!(!is_preview_name(&name), "search: {name}");
            let stem = format!("Trailer {extra_junk}");
            assert!(!is_preview_stem(&stem), "library: {stem}");
        }
    }

    #[test]
    fn preview_extraction_keeps_pick_directory_stripping_and_search_behavior() {
        // The torrent picker stems only the base name (directories ignored);
        // catalog search normalises the pre-extension name as before.
        assert!(!is_pick_preview_name("Sample/Film.mkv"));
        assert!(is_preview_name("Sample/Film.mkv"));
    }

    proptest::proptest! {
        #[test]
        fn parser_never_panics(text in ".*") {
            let info = parse(&text);
            if let (Some(season), Some(episode)) = (info.season, info.episode) {
                prop_assert!(season <= 99);
                prop_assert!(episode <= 999);
            }
            if let Some(end) = info.episode_end {
                prop_assert!(end <= 999);
            }
            if let Some(year) = info.year {
                prop_assert!((1900..=2099).contains(&year));
            }
        }

        #[test]
        fn generated_sxxexx_round_trips(season in 1..=99u32, episode in 1..=999u32) {
            let title = format!("Some Show S{season:02}E{episode:02} 1080p");
            let info = parse(&title);
            prop_assert_eq!(info.season, Some(season));
            prop_assert_eq!(info.episode, Some(episode));
            prop_assert_eq!(info.clean_title, "Some Show");
        }
    }
}
