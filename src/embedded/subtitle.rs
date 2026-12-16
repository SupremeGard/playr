//! Pure subtitle selection for embedded torrent playback.
//!
//! Helpers that decide which file in a torrent is a subtitle, which
//! subtitle best matches the chosen video, and how the chosen
//! subtitle is named on disk. Everything here is pure string and
//! slice logic over [`super::TorrentFile`], split out of
//! [`super`] so each behaviour can be tested in isolation; the
//! download and playback flow that consumes these helpers stays in
//! the parent module.

use super::TorrentFile;

const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "vtt", "ass", "sub"];

fn basename(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

fn file_extension(name: &str) -> Option<&str> {
    basename(name).rsplit_once('.').map(|(_, ext)| ext)
}

fn is_subtitle(name: &str) -> bool {
    file_extension(name).is_some_and(|ext| {
        SUBTITLE_EXTENSIONS
            .iter()
            .any(|known| ext.eq_ignore_ascii_case(known))
    })
}

/// Stem of a torrent file name: its basename with only the final
/// extension stripped (so `Movie.en.srt` stems to `Movie.en`).
fn file_stem(name: &str) -> &str {
    let base = basename(name);
    base.rsplit_once('.').map_or(base, |(stem, _)| stem)
}

/// Whether a dot-separated segment has language-tag shape: 2-3 ASCII
/// letters, optionally followed by `-` and exactly 2 ASCII letters
/// (e.g. `en`, `eng`, `pt-BR`).
fn is_language_tag(segment: &str) -> bool {
    let (primary, region) = match segment.split_once('-') {
        Some((primary, region)) => (primary, Some(region)),
        None => (segment, None),
    };
    let primary_ok =
        (2..=3).contains(&primary.len()) && primary.bytes().all(|b| b.is_ascii_alphabetic());
    let region_ok = region
        .is_none_or(|region| region.len() == 2 && region.bytes().all(|b| b.is_ascii_alphabetic()));
    primary_ok && region_ok
}

/// Trailing `.<lang>` segment of a stem, when it has language-tag
/// shape and stripping it would not empty the stem: `(base, lang)`.
fn trailing_lang_segment(stem: &str) -> Option<(&str, &str)> {
    let (base, lang) = stem.rsplit_once('.')?;
    (!base.is_empty() && is_language_tag(lang)).then_some((base, lang))
}

/// Canonical form of a language tag: primary subtag lowercased,
/// region subtag uppercased (`EN` -> `en`, `pt-br` -> `pt-BR`).
/// Returns `None` when the segment is not language-tag shaped.
fn normalize_language_tag(segment: &str) -> Option<String> {
    if !is_language_tag(segment) {
        return None;
    }
    match segment.split_once('-') {
        Some((primary, region)) => Some(format!(
            "{}-{}",
            primary.to_ascii_lowercase(),
            region.to_ascii_uppercase()
        )),
        None => Some(segment.to_ascii_lowercase()),
    }
}

/// Comparison key for a language tag: the whole tag lowercased, so
/// `en-US`, `EN-us` and the requested `en-us` all compare equal.
fn lang_tag_compare_key(tag: &str) -> String {
    tag.trim().to_ascii_lowercase()
}

/// Language tag of a subtitle (or any) file name: its trailing
/// dot-segment when language-tag shaped, in canonical form (see
/// [`normalize_language_tag`]), e.g. `Movie.EN.srt` -> `en` and
/// `Movie.en-us.srt` -> `en-US`. `None` for untagged names and for
/// names that are only a tag (`en.srt`), mirroring
/// [`subtitle_stem_key`].
#[must_use]
pub(crate) fn subtitle_lang_tag(name: &str) -> Option<String> {
    let stem = file_stem(name);
    let (_, lang) = trailing_lang_segment(stem)?;
    normalize_language_tag(lang)
}

/// Comparison key for subtitle matching: the basename with its final
/// extension stripped, and then a single trailing `.<lang>` segment
/// stripped when that segment has language-tag shape (see
/// [`is_language_tag`]). So `Movie.en.srt` and `Movie.mkv` share the
/// key `Movie`, and `Movie.2024.en.srt` keys to `Movie.2024`. Only
/// one segment is stripped, and never when doing so would empty the
/// stem (a name that is only a language tag, e.g. `en.srt`, keeps
/// its stem).
#[must_use]
pub(crate) fn subtitle_stem_key(name: &str) -> String {
    let stem = file_stem(name);
    match trailing_lang_segment(stem) {
        Some((base, _)) => base.to_string(),
        None => stem.to_string(),
    }
}

/// Lowercased, filesystem-safe extension for saving a downloaded
/// subtitle (`subtitle.<ext>`); falls back to `srt`.
pub(super) fn subtitle_extension(name: &str) -> String {
    let ext: String = file_extension(name)
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect::<String>()
        .to_ascii_lowercase();
    if ext.is_empty() {
        "srt".to_string()
    } else {
        ext
    }
}

/// Indices (into `files`) of the subtitle files among `files`
/// (`.srt`/`.vtt`/`.ass`/`.sub`, case-insensitive).
#[must_use]
pub(crate) fn subtitle_candidates(files: &[TorrentFile]) -> Vec<usize> {
    files
        .iter()
        .enumerate()
        .filter(|(_, file)| is_subtitle(&file.name))
        .map(|(index, _)| index)
        .collect()
}

/// Drains the candidates in `remaining` that satisfy `predicate`
/// into one tier, largest-first (ties: smallest index).
fn take_tier<F: FnMut(usize) -> bool>(
    remaining: &mut Vec<usize>,
    files: &[TorrentFile],
    mut predicate: F,
) -> Vec<usize> {
    let mut tier = Vec::new();
    let mut rest = Vec::new();
    for index in remaining.drain(..) {
        if predicate(index) {
            tier.push(index);
        } else {
            rest.push(index);
        }
    }
    tier.sort_by(|&a, &b| files[b].len.cmp(&files[a].len).then_with(|| a.cmp(&b)));
    *remaining = rest;
    tier
}

/// Every subtitle candidate for `chosen_video_name` in tier order
/// (see [`ranked_subtitle_candidates`]), plus the length of the
/// confirmed prefix: entries before that count come from tiers
/// automatic selection may pick (see [`choose_subtitle`]), entries
/// at or after it are manual-only tiers.
fn ranked_with_confirmed_count(
    files: &[TorrentFile],
    chosen_video_name: &str,
    preferred_lang: Option<&str>,
) -> (Vec<usize>, usize) {
    let mut remaining = subtitle_candidates(files);
    let mut ranked = Vec::with_capacity(remaining.len());
    let video_stem = file_stem(chosen_video_name);
    let is_exact = |index: usize| file_stem(&files[index].name).eq_ignore_ascii_case(video_stem);

    if let Some(preferred) = preferred_lang {
        let wanted_key = lang_tag_compare_key(preferred);
        let is_requested = |index: usize| {
            subtitle_lang_tag(&files[index].name)
                .is_some_and(|tag| lang_tag_compare_key(&tag) == wanted_key)
        };
        let video_key = subtitle_stem_key(chosen_video_name);
        let is_stem_match =
            |index: usize| subtitle_stem_key(&files[index].name).eq_ignore_ascii_case(&video_key);
        // (1) exact stem + requested lang tag.
        ranked.extend(take_tier(&mut remaining, files, |index| {
            is_exact(index) && is_requested(index)
        }));
        // (2) exact stem, untagged.
        ranked.extend(take_tier(&mut remaining, files, |index| {
            is_exact(index) && subtitle_lang_tag(&files[index].name).is_none()
        }));
        // (3) language-stripped stem match + requested lang tag.
        ranked.extend(take_tier(&mut remaining, files, |index| {
            is_stem_match(index) && is_requested(index)
        }));
        // Tiers (1)-(3) are confirmed; what follows is manual-only.
        let confirmed = ranked.len();
        // (4) language-stripped stem match, any tag.
        ranked.extend(take_tier(&mut remaining, files, is_stem_match));
        // (5) largest subtitle overall.
        ranked.extend(take_tier(&mut remaining, files, |_| true));
        return (ranked, confirmed);
    }

    // (1) exact stem match.
    ranked.extend(take_tier(&mut remaining, files, is_exact));
    // (2) language-stripped stem match.
    let video_key = subtitle_stem_key(chosen_video_name);
    ranked.extend(take_tier(&mut remaining, files, |index| {
        subtitle_stem_key(&files[index].name).eq_ignore_ascii_case(&video_key)
    }));
    // Tiers (1)-(2) are confirmed; what follows is manual-only.
    let confirmed = ranked.len();
    // (3) largest subtitle overall.
    ranked.extend(take_tier(&mut remaining, files, |_| true));
    (ranked, confirmed)
}

/// Indices (into `files`) of every subtitle candidate, each exactly
/// once, in the preference order used by [`choose_subtitle`] for the
/// video named `chosen_video_name`: tiers in order, largest-first
/// within a tier (ties: smallest index). This is the MANUAL ranking
/// (interactive picker, `--sub-pick`): it always lists every
/// candidate, including the manual-only tiers automatic selection
/// must not pick from, so when no confirmed tier has a candidate
/// the first entry is NOT an automatic winner. Automatic selection
/// uses [`choose_subtitle`], never this list's head alone.
#[must_use]
pub(crate) fn ranked_subtitle_candidates(
    files: &[TorrentFile],
    chosen_video_name: &str,
    preferred_lang: Option<&str>,
) -> Vec<usize> {
    ranked_with_confirmed_count(files, chosen_video_name, preferred_lang).0
}

/// Index (into `files`) of the subtitle AUTOMATIC selection may
/// attach alongside the chosen video named `chosen_video_name`, or
/// `None` when only manual-only tiers remain. Each tier takes the
/// largest file (ties: smallest index).
///
/// Confirmed tiers (automatic selection may pick these):
///
/// Without `preferred_lang`: (1) a subtitle whose basename stem
/// (extension stripped only) matches the video's,
/// case-insensitively; (2) a subtitle whose [`subtitle_stem_key`]
/// matches the video's key (so a language-tagged `Movie.en.srt`
/// matches `Movie.mkv`) — sync is proven by the stem and no
/// language was requested to contradict.
///
/// With `preferred_lang` (matched case-insensitively against the
/// subtitle's [`subtitle_lang_tag`]): (1) exact stem match carrying
/// the requested language tag; (2) exact stem match, untagged;
/// (3) language-stripped stem match carrying the requested tag.
/// Note tier (2) outranks tier (3): an untagged exact `Movie.srt`
/// beats `Movie.en.srt` for `--sub-lang en`.
///
/// Manual-only tiers (still listed by
/// [`ranked_subtitle_candidates`] for the picker / `--sub-pick`,
/// never auto-picked): a stem match whose tag differs from — or,
/// when a language was requested, is unknown against — the request,
/// and the largest subtitle overall. Picking either silently would
/// attach a possibly wrong-language / wrong-sync subtitle, so
/// `None` (play without a subtitle) is returned instead.
///
/// `None` also when the torrent carries no subtitle.
#[must_use]
pub(crate) fn choose_subtitle(
    files: &[TorrentFile],
    chosen_video_name: &str,
    preferred_lang: Option<&str>,
) -> Option<usize> {
    let (ranked, confirmed) = ranked_with_confirmed_count(files, chosen_video_name, preferred_lang);
    if confirmed == 0 {
        None
    } else {
        ranked.first().copied()
    }
}

/// Parses one line of interactive subtitle-picker input into the
/// chosen candidate: the 0-based index into the ranked candidate
/// list, `Some(default_index)` for empty input, or `None` when the
/// user asked for no subtitle (`n`, `none`, or `0`,
/// case-insensitive). `default_index` must be a valid index into
/// `candidate_count` candidates.
///
/// # Errors
///
/// Returns `Err` with a message naming the valid choices when the
/// trimmed input is neither empty, `n`/`none`/`0`, nor a number in
/// `1..=candidate_count` (including out-of-range, negative, and
/// non-numeric input).
pub(crate) fn parse_subtitle_pick(
    input: &str,
    candidate_count: usize,
    default_index: usize,
) -> Result<Option<usize>, String> {
    debug_assert!(default_index < candidate_count);
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(Some(default_index));
    }
    if trimmed == "0" || trimmed.eq_ignore_ascii_case("n") || trimmed.eq_ignore_ascii_case("none") {
        return Ok(None);
    }
    match trimmed.parse::<usize>() {
        Ok(0) => Ok(None),
        Ok(number) if number <= candidate_count => Ok(Some(number - 1)),
        _ => Err(format!(
            "enter a number 1-{candidate_count}, 0 for none, or just Enter"
        )),
    }
}

/// Human-readable file size: bytes below 1 KiB, then KiB, then MiB,
/// each with one decimal place above the byte range.
fn human_bytes(len: u64) -> String {
    if len < 1024 {
        format!("{len} B")
    } else if len < 1024 * 1024 {
        #[expect(
            clippy::cast_precision_loss,
            reason = "len < 1 MiB in this branch (guard above), far below f64's 2^53 exact-integer range, so the u64 to f64 cast is exact; only the /1024 display division is fractional"
        )]
        let kib = len as f64 / 1024.0;
        format!("{kib:.1} KiB")
    } else {
        #[expect(
            clippy::cast_precision_loss,
            reason = "display-only size in the subtitle picker, formatted to one decimal; cast precision loss needs len > 2^53 bytes (~9 PiB), far beyond any real subtitle/torrent file size"
        )]
        let mib = len as f64 / (1024.0 * 1024.0);
        format!("{mib:.1} MiB")
    }
}

/// One display line per candidate in `ranked` (indices into
/// `files`), joined by `\n` with no trailing newline:
/// `  {n}. {name}` plus ` [{tag}]` when the file carries a language
/// tag, ` ({size})`, and ` (default)` on the line at position
/// `default_index` (0-based into `ranked`).
#[must_use]
pub(crate) fn format_subtitle_candidates(
    files: &[TorrentFile],
    ranked: &[usize],
    default_index: usize,
) -> String {
    let lines: Vec<String> = ranked
        .iter()
        .enumerate()
        .map(|(position, &index)| {
            let file = &files[index];
            let number = position + 1;
            let tag_suffix =
                subtitle_lang_tag(&file.name).map_or_else(String::new, |tag| format!(" [{tag}]"));
            let default_suffix = if position == default_index {
                " (default)"
            } else {
                ""
            };
            format!(
                "  {number}. {}{tag_suffix} ({}){default_suffix}",
                file.name,
                human_bytes(file.len)
            )
        })
        .collect();
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(id: usize, name: &str, len: u64) -> TorrentFile {
        TorrentFile {
            id,
            name: name.to_string(),
            len,
        }
    }

    #[test]
    fn choose_subtitle_prefers_stem_match_over_larger_unrelated_sub() {
        let files = vec![
            file(0, "Movie.2024.1080p.mkv", 900),
            file(1, "Movie.2024.1080p.srt", 10),
            file(2, "Other.Movie.2024.srt", 5000),
            file(3, "notes.txt", 9999),
        ];
        // Same stem (extension stripped, case-insensitive) wins even
        // though the unrelated subtitle is far larger.
        assert_eq!(
            choose_subtitle(&files, "Movie.2024.1080p.mkv", None),
            Some(1)
        );
        assert_eq!(
            choose_subtitle(&files, "movie.2024.1080P.MKV", None),
            Some(1)
        );
        // Basename compare: directories on either side are ignored.
        let nested = vec![
            file(0, "subs/movie.2024.1080p.VTT", 10),
            file(1, "video/Movie.2024.1080p.mkv", 900),
        ];
        assert_eq!(
            choose_subtitle(&nested, "video/Movie.2024.1080p.mkv", None),
            Some(0)
        );
        // The language-suffix case now lives in the stem-key tier
        // below; it no longer falls back to the largest subtitle.
        let lang = vec![
            file(0, "Movie.en.srt", 10),
            file(1, "Other.srt", 5000),
            file(2, "Movie.mkv", 900),
        ];
        assert_eq!(choose_subtitle(&lang, "Movie.mkv", None), Some(0));
    }

    #[test]
    fn subtitle_stem_key_strips_one_trailing_language_tag() {
        assert_eq!(subtitle_stem_key("Movie.en.srt"), "Movie");
        assert_eq!(subtitle_stem_key("Movie.en-US.srt"), "Movie");
        assert_eq!(subtitle_stem_key("Movie.eng.srt"), "Movie");
        assert_eq!(subtitle_stem_key("Movie.pt-BR.srt"), "Movie");
        assert_eq!(subtitle_stem_key("subs/Movie.EN.vtt"), "Movie");
        assert_eq!(subtitle_stem_key("Movie.2024.en.srt"), "Movie.2024");
        assert_eq!(subtitle_stem_key("My.Movie.1080p.en.srt"), "My.Movie.1080p");
        // No language tag: the stem itself (final extension stripped).
        assert_eq!(subtitle_stem_key("Movie.mkv"), "Movie");
        assert_eq!(subtitle_stem_key("Movie.2024.srt"), "Movie.2024");
        assert_eq!(subtitle_stem_key("My.Movie.1080p.mkv"), "My.Movie.1080p");
        // Not language-tag shape: 1 or 4+ letters, digits, a longer
        // region, or a second hyphen all keep the segment.
        assert_eq!(subtitle_stem_key("Movie.e.srt"), "Movie.e");
        assert_eq!(subtitle_stem_key("Movie.engl.srt"), "Movie.engl");
        assert_eq!(subtitle_stem_key("Movie.e1.srt"), "Movie.e1");
        assert_eq!(subtitle_stem_key("Movie.en-USA.srt"), "Movie.en-USA");
        assert_eq!(subtitle_stem_key("Movie.en-US-x.srt"), "Movie.en-US-x");
        // A name that is only a language tag is never emptied, and
        // only one segment is stripped.
        assert_eq!(subtitle_stem_key("en.srt"), "en");
        assert_eq!(subtitle_stem_key(".en.srt"), ".en");
        assert_eq!(subtitle_stem_key("Movie.fr.en.srt"), "Movie.fr");
        assert_eq!(subtitle_stem_key("noext"), "noext");
    }

    #[test]
    fn choose_subtitle_prefers_language_tag_match_over_larger_unrelated() {
        // `Movie.en.srt` beats an unrelated far larger subtitle.
        let files = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.en.srt", 10),
            file(2, "Other.srt", 5000),
        ];
        assert_eq!(choose_subtitle(&files, "Movie.mkv", None), Some(1));
        // Region and three-letter tags match too.
        for name in ["Movie.en-US.srt", "Movie.eng.srt", "Movie.pt-BR.srt"] {
            let files = vec![
                file(0, "Movie.mkv", 900),
                file(1, name, 10),
                file(2, "Other.srt", 5000),
            ];
            assert_eq!(
                choose_subtitle(&files, "Movie.mkv", None),
                Some(1),
                "{name}"
            );
        }
        // Year-bearing stems: `Movie.2024.en.srt` keys to `Movie.2024`.
        let year = vec![
            file(0, "Movie.2024.mkv", 900),
            file(1, "Movie.2024.en.srt", 10),
            file(2, "Other.srt", 5000),
        ];
        assert_eq!(choose_subtitle(&year, "Movie.2024.mkv", None), Some(1));
        // Dotted video stems: `My.Movie.1080p.en.srt` keys to the
        // video stem `My.Movie.1080p`.
        let dotted = vec![
            file(0, "My.Movie.1080p.mkv", 900),
            file(1, "My.Movie.1080p.en.srt", 10),
            file(2, "My.Movie.720p.en.srt", 5000),
        ];
        assert_eq!(
            choose_subtitle(&dotted, "My.Movie.1080p.mkv", None),
            Some(1)
        );
    }

    #[test]
    fn choose_subtitle_tier_order_exact_then_language_then_none() {
        // Both language-tagged: largest wins within the tier.
        let both_lang = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.en.srt", 100),
            file(2, "Movie.fr.srt", 300),
            file(3, "Other.srt", 5000),
        ];
        assert_eq!(choose_subtitle(&both_lang, "Movie.mkv", None), Some(2));
        // An exact stem match still beats a larger language match.
        let exact = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.srt", 10),
            file(2, "Movie.en.srt", 5000),
        ];
        assert_eq!(choose_subtitle(&exact, "Movie.mkv", None), Some(1));
        // Equal sizes within a tier: smallest index wins.
        let tied = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.en.srt", 300),
            file(2, "Movie.fr.srt", 300),
        ];
        assert_eq!(choose_subtitle(&tied, "Movie.mkv", None), Some(1));
        // A language tag on the video side keys the same way.
        let video_lang = vec![file(0, "Movie.en.srt", 10), file(1, "Other.srt", 5000)];
        assert_eq!(choose_subtitle(&video_lang, "Movie.en.mkv", None), Some(0));
        // No exact or language match: the largest-overall tier is
        // manual-only, so automatic selection picks nothing.
        let none_match = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Other.en.srt", 10),
            file(2, "Another.srt", 5000),
        ];
        assert_eq!(choose_subtitle(&none_match, "Movie.mkv", None), None);
    }

    #[test]
    fn subtitle_lang_tag_extracts_and_normalizes_the_trailing_tag() {
        assert_eq!(subtitle_lang_tag("Movie.en.srt").as_deref(), Some("en"));
        assert_eq!(subtitle_lang_tag("Movie.EN.srt").as_deref(), Some("en"));
        assert_eq!(subtitle_lang_tag("Movie.eng.srt").as_deref(), Some("eng"));
        assert_eq!(
            subtitle_lang_tag("Movie.en-US.srt").as_deref(),
            Some("en-US")
        );
        assert_eq!(
            subtitle_lang_tag("Movie.en-us.srt").as_deref(),
            Some("en-US")
        );
        assert_eq!(
            subtitle_lang_tag("subs/Movie.PT-br.VTT").as_deref(),
            Some("pt-BR")
        );
        assert_eq!(
            subtitle_lang_tag("Movie.2024.en.srt").as_deref(),
            Some("en")
        );
        // Untagged, non-tag segments, and a name that is only a tag.
        assert_eq!(subtitle_lang_tag("Movie.srt"), None);
        assert_eq!(subtitle_lang_tag("Movie.2024.srt"), None);
        assert_eq!(subtitle_lang_tag("Movie.engl.srt"), None);
        assert_eq!(subtitle_lang_tag("en.srt"), None);
        assert_eq!(subtitle_lang_tag("noext"), None);
        // Comparison keys lowercase the whole (canonical) tag.
        for tag in ["en-US", "EN-us", "en-us"] {
            assert_eq!(lang_tag_compare_key(tag), "en-us");
        }
        assert_eq!(
            lang_tag_compare_key(&subtitle_lang_tag("Movie.EN-US.srt").expect("tag")),
            lang_tag_compare_key("en-us")
        );
    }

    #[test]
    fn choose_subtitle_with_preferred_lang_follows_the_tier_table() {
        // (1) exact stem + requested tag beats everything smaller.
        // The video stem itself ends in `.en`, so the exact-stem
        // subtitle carrying `en` is this tier.
        let tier1 = vec![
            file(0, "Movie.en.srt", 10),
            file(1, "Movie.fr.srt", 5000),
            file(2, "Other.srt", 9000),
        ];
        assert_eq!(choose_subtitle(&tier1, "Movie.en.mkv", Some("en")), Some(0));
        // (2) exact untagged beats (3) language-stripped requested:
        // `Movie.srt` wins over the far larger `Movie.en.srt`.
        let tier2 = vec![file(0, "Movie.srt", 10), file(1, "Movie.en.srt", 5000)];
        assert_eq!(choose_subtitle(&tier2, "Movie.mkv", Some("en")), Some(0));
        // (3) language-stripped requested beats (4) other-lang stem
        // matches even when they are larger.
        let tier3 = vec![
            file(0, "Movie.pt.srt", 5000),
            file(1, "Movie.en.srt", 10),
            file(2, "Other.srt", 9000),
        ];
        assert_eq!(choose_subtitle(&tier3, "Movie.mkv", Some("en")), Some(1));
        // (4) requested absent: any-tag stem match is manual-only
        // when a language was requested but every stem match carries
        // a different tag, so automatic selection picks nothing.
        let tier4 = vec![
            file(0, "Movie.fr.srt", 100),
            file(1, "Movie.pt.srt", 300),
            file(2, "Other.srt", 5000),
        ];
        assert_eq!(choose_subtitle(&tier4, "Movie.mkv", Some("en")), None);
        // (5) requested present but on unrelated stems only: the
        // largest-overall tier is manual-only, so automatic
        // selection picks nothing (the requested language is not
        // silently overridden by a differently-tagged largest file).
        let tier5 = vec![
            file(0, "Another.en.srt", 10),
            file(1, "Other.srt", 5000),
            file(2, "Third.pt.srt", 100),
        ];
        assert_eq!(choose_subtitle(&tier5, "Movie.mkv", Some("en")), None);
        // Within a requested tier, largest wins; ties: smallest index.
        let tied = vec![
            file(0, "Movie.en.srt", 300),
            file(1, "Movie.EN.ass", 300),
            file(2, "Movie.fr.srt", 5000),
        ];
        assert_eq!(choose_subtitle(&tied, "Movie.mkv", Some("en")), Some(0));
    }

    #[test]
    fn choose_subtitle_preferred_lang_matches_case_and_region_variants() {
        // Region variants match case-insensitively on both sides.
        for (name, wanted) in [
            ("Movie.pt-BR.srt", "pt-BR"),
            ("Movie.PT-br.srt", "pt-BR"),
            ("Movie.pt-br.srt", "PT-BR"),
            ("Movie.EN-us.srt", "en-US"),
            ("Movie.en-US.srt", "EN-us"),
            ("Movie.eng.srt", "ENG"),
        ] {
            let files = vec![
                file(0, "Movie.fr.srt", 5000),
                file(1, name, 10),
                file(2, "Other.srt", 9000),
            ];
            assert_eq!(
                choose_subtitle(&files, "Movie.mkv", Some(wanted)),
                Some(1),
                "{name} wanted {wanted}"
            );
        }
        // A bare language does not match a region-tagged file as the
        // requested tag, and the any-tag stem-match tier is
        // manual-only once a language was requested, so automatic
        // selection picks nothing.
        let files = vec![file(0, "Movie.en-US.srt", 10), file(1, "Other.srt", 9000)];
        assert_eq!(choose_subtitle(&files, "Movie.mkv", Some("en")), None);
        // No preference: the requested-language tiers do not apply
        // (largest wins within the stem-key tier).
        let files = vec![file(0, "Movie.en.srt", 10), file(1, "Movie.fr.srt", 5000)];
        assert_eq!(choose_subtitle(&files, "Movie.mkv", None), Some(1));
    }

    #[test]
    fn choose_subtitle_has_no_largest_overall_fallback_but_largest_wins_within_a_confirmed_tier() {
        // Only unrelated subtitles: the largest-overall tier is
        // manual-only, so automatic selection picks nothing.
        let files = vec![
            file(0, "Movie.mkv", 900),
            file(1, "a.srt", 100),
            file(2, "b.ass", 300),
            file(3, "c.sub", 200),
            file(4, "d.jpg", 9999),
        ];
        assert_eq!(choose_subtitle(&files, "Movie.mkv", None), None);
        // Among confirmed (exact-stem) matches the largest wins.
        let multi = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.srt", 100),
            file(2, "movie.ASS", 300),
        ];
        assert_eq!(choose_subtitle(&multi, "Movie.mkv", None), Some(2));
    }

    #[test]
    fn no_auto_pick_when_only_unrelated_or_largest_candidates_exist() {
        // No language requested: unrelated stems only.
        let files = vec![
            file(0, "a.srt", 100),
            file(1, "b.ass", 300),
            file(2, "c.sub", 200),
        ];
        assert_eq!(choose_subtitle(&files, "Movie.mkv", None), None);
        // Language requested: the requested tag on an unrelated stem
        // is not a confirmed match (sync is unproven), and the
        // largest overall is manual-only.
        let files = vec![file(0, "Another.en.srt", 10), file(1, "Other.srt", 5000)];
        assert_eq!(choose_subtitle(&files, "Movie.mkv", Some("en")), None);
        assert_eq!(choose_subtitle(&files, "Movie.mkv", None), None);
    }

    #[test]
    fn no_auto_pick_when_only_any_tag_stem_match_and_a_language_was_requested() {
        let files = vec![
            file(0, "Movie.fr.srt", 100),
            file(1, "Movie.pt.srt", 300),
            file(2, "Other.srt", 5000),
        ];
        // Sync matches but the language contradicts the request:
        // manual-only.
        assert_eq!(choose_subtitle(&files, "Movie.mkv", Some("en")), None);
        // Without a language request the same stem-match tier is
        // confirmed (largest wins within it).
        assert_eq!(choose_subtitle(&files, "Movie.mkv", None), Some(1));
    }

    #[test]
    fn manual_ranking_still_surfaces_all_candidates_when_no_auto_pick_exists() {
        let files = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.fr.srt", 100),
            file(2, "Movie.pt.srt", 300),
            file(3, "Other.srt", 5000),
            file(4, "Another.en.srt", 10),
        ];
        // With `en` requested nothing is confirmed, yet the manual
        // ranking still lists every candidate: any-tag stem matches
        // largest-first, then the rest largest-first.
        let ranked = ranked_subtitle_candidates(&files, "Movie.mkv", Some("en"));
        assert_eq!(ranked, vec![2, 1, 3, 4]);
        assert_eq!(choose_subtitle(&files, "Movie.mkv", Some("en")), None);
        let mut sorted = ranked.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, subtitle_candidates(&files));
        // Largest-only ranking is likewise unchanged for manual use.
        let unrelated = vec![
            file(0, "a.srt", 100),
            file(1, "b.ass", 300),
            file(2, "c.sub", 200),
        ];
        assert_eq!(
            ranked_subtitle_candidates(&unrelated, "Movie.mkv", None),
            vec![1, 2, 0]
        );
        assert_eq!(choose_subtitle(&unrelated, "Movie.mkv", None), None);
    }

    #[test]
    fn subtitle_candidates_ignores_non_subtitles_and_empty_is_none() {
        let files = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.SRT", 100),
            file(2, "subs/movie.vtt", 100),
            file(3, "x.ass", 100),
            file(4, "y.sub", 100),
            file(5, "poster.jpg", 100),
            file(6, "notes.txt", 100),
            file(7, "srt", 100),
            file(8, "fake.srt.jpg", 100),
        ];
        assert_eq!(subtitle_candidates(&files), vec![1, 2, 3, 4]);
        assert_eq!(choose_subtitle(&[], "Movie.mkv", None), None);
        let no_subs = vec![file(0, "Movie.mkv", 900), file(1, "poster.jpg", 10)];
        assert_eq!(choose_subtitle(&no_subs, "Movie.mkv", None), None);
        assert_eq!(subtitle_candidates(&no_subs), Vec::<usize>::new());
    }

    #[test]
    fn subtitle_extension_is_lowercased_and_safe() {
        assert_eq!(subtitle_extension("a/b/Movie.SRT"), "srt");
        assert_eq!(subtitle_extension("Movie.en.VTT"), "vtt");
        assert_eq!(subtitle_extension("noext"), "srt");
    }

    #[test]
    fn ranked_subtitle_candidates_contains_every_candidate_once_in_tier_order_without_preferred_lang()
     {
        let files = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.en.srt", 100),
            file(2, "Movie.srt", 10),
            file(3, "Movie.fr.srt", 300),
            file(4, "Other.srt", 5000),
            file(5, "Other.en.srt", 200),
            file(6, "notes.txt", 9999),
            file(7, "Movie.ass", 50),
        ];
        let ranked = ranked_subtitle_candidates(&files, "Movie.mkv", None);
        // Tier 1 (exact): 7, 2. Tier 2 (stem key): 3, 1. Tier 3: 4, 5.
        assert_eq!(ranked, vec![7, 2, 3, 1, 4, 5]);
        let mut sorted = ranked.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, subtitle_candidates(&files));
        assert_eq!(
            ranked.first().copied(),
            choose_subtitle(&files, "Movie.mkv", None)
        );
    }

    #[test]
    fn ranked_subtitle_candidates_contains_every_candidate_once_in_tier_order_with_preferred_lang()
    {
        let files = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.fr.srt", 5000),
            file(2, "Movie.en.srt", 10),
            file(3, "Movie.srt", 10),
            file(4, "Other.en.srt", 9000),
            file(5, "Movie.pt.srt", 300),
            file(6, "Another.srt", 100),
            file(7, "Movie.EN.ass", 20),
        ];
        let ranked = ranked_subtitle_candidates(&files, "Movie.mkv", Some("en"));
        // Tier 2 (exact untagged): 3. Tier 3 (stem key + en): 7, 2.
        // Tier 4 (stem key, any tag): 1, 5. Tier 5 (rest): 4, 6.
        assert_eq!(ranked, vec![3, 7, 2, 1, 5, 4, 6]);
        let mut sorted = ranked.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, subtitle_candidates(&files));
        assert_eq!(
            ranked.first().copied(),
            choose_subtitle(&files, "Movie.mkv", Some("en"))
        );
        // Tier 1: video stem itself ends in `.en`, so the exact-stem
        // subtitle carrying `en` ranks first.
        let tier1 = vec![
            file(0, "Movie.en.srt", 10),
            file(1, "Movie.srt", 5000),
            file(2, "Movie.fr.srt", 9000),
            file(3, "Other.srt", 7000),
        ];
        let ranked = ranked_subtitle_candidates(&tier1, "Movie.en.mkv", Some("en"));
        assert_eq!(ranked, vec![0, 2, 1, 3]);
        assert_eq!(
            ranked.first().copied(),
            choose_subtitle(&tier1, "Movie.en.mkv", Some("en"))
        );
    }

    #[test]
    fn ranked_subtitle_candidates_ties_break_to_smallest_index_within_a_tier() {
        let files = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.en.srt", 300),
            file(2, "Movie.fr.srt", 300),
            file(3, "Movie.pt.srt", 100),
        ];
        assert_eq!(
            ranked_subtitle_candidates(&files, "Movie.mkv", None),
            vec![1, 2, 3]
        );
        let files = vec![
            file(0, "a.srt", 100),
            file(1, "b.ass", 300),
            file(2, "c.sub", 300),
        ];
        assert_eq!(
            ranked_subtitle_candidates(&files, "Movie.mkv", None),
            vec![1, 2, 0]
        );
    }

    #[test]
    fn choose_subtitle_winner_is_gated_on_fixture_shapes_while_ranking_keeps_every_candidate() {
        let cases = vec![
            (
                vec![
                    file(0, "Movie.2024.1080p.mkv", 900),
                    file(1, "Movie.2024.1080p.srt", 10),
                    file(2, "Other.Movie.2024.srt", 5000),
                ],
                "Movie.2024.1080p.mkv",
                None,
                Some(1),
            ),
            (
                vec![
                    file(0, "Movie.mkv", 900),
                    file(1, "Movie.en.srt", 100),
                    file(2, "Movie.fr.srt", 300),
                    file(3, "Other.srt", 5000),
                ],
                "Movie.mkv",
                None,
                Some(2),
            ),
            (
                vec![
                    file(0, "Movie.mkv", 900),
                    file(1, "a.srt", 100),
                    file(2, "b.ass", 300),
                ],
                "Movie.mkv",
                None,
                // Largest overall is manual-only: no auto-pick.
                None,
            ),
            (
                vec![file(0, "Movie.srt", 10), file(1, "Movie.en.srt", 5000)],
                "Movie.mkv",
                Some("en"),
                Some(0),
            ),
            (
                vec![
                    file(0, "Another.en.srt", 10),
                    file(1, "Other.srt", 5000),
                    file(2, "Third.pt.srt", 100),
                ],
                "Movie.mkv",
                Some("en"),
                // Only manual-only tiers remain: no auto-pick.
                None,
            ),
            (vec![file(0, "Movie.mkv", 900)], "Movie.mkv", None, None),
            (vec![], "Movie.mkv", None, None),
        ];
        for (files, video, lang, winner) in cases {
            let ranked = ranked_subtitle_candidates(&files, video, lang);
            assert_eq!(
                choose_subtitle(&files, video, lang),
                winner,
                "video {video} lang {lang:?}"
            );
            // A confirmed winner is the head of the manual ranking;
            // when only manual-only tiers remain the ranking still
            // lists every candidate but nothing is auto-picked.
            if winner.is_some() {
                assert_eq!(ranked.first().copied(), winner, "video {video}");
            }
            let mut sorted = ranked.clone();
            sorted.sort_unstable();
            assert_eq!(sorted, subtitle_candidates(&files), "video {video}");
        }
    }

    #[test]
    fn parse_subtitle_pick_empty_and_whitespace_return_the_default_index() {
        assert_eq!(parse_subtitle_pick("", 3, 0), Ok(Some(0)));
        assert_eq!(parse_subtitle_pick("", 3, 2), Ok(Some(2)));
        assert_eq!(parse_subtitle_pick("   ", 3, 1), Ok(Some(1)));
        assert_eq!(parse_subtitle_pick("\t \n", 3, 1), Ok(Some(1)));
    }

    #[test]
    fn parse_subtitle_pick_zero_n_and_none_return_no_subtitle_case_insensitively() {
        for input in [
            "0", "n", "N", "none", "NONE", "NoNe", " 0 ", " n ", " None ",
        ] {
            assert_eq!(
                parse_subtitle_pick(input, 3, 0),
                Ok(None),
                "input {input:?}"
            );
        }
    }

    #[test]
    fn parse_subtitle_pick_numbers_within_range_return_the_zero_based_index() {
        assert_eq!(parse_subtitle_pick("1", 3, 0), Ok(Some(0)));
        assert_eq!(parse_subtitle_pick("2", 3, 0), Ok(Some(1)));
        assert_eq!(parse_subtitle_pick("3", 3, 0), Ok(Some(2)));
        assert_eq!(parse_subtitle_pick(" 2 ", 3, 0), Ok(Some(1)));
    }

    #[test]
    fn parse_subtitle_pick_out_of_range_and_garbage_return_the_exact_error_message() {
        let expected = Err("enter a number 1-3, 0 for none, or just Enter".to_string());
        for input in ["4", "99", "abc", "-1", "1.5", "nonee", "1a"] {
            assert_eq!(
                parse_subtitle_pick(input, 3, 0),
                expected,
                "input {input:?}"
            );
        }
    }

    #[test]
    fn human_bytes_formats_bytes_kib_and_mib_at_the_boundaries() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(1023), "1023 B");
        assert_eq!(human_bytes(1024), "1.0 KiB");
        assert_eq!(human_bytes(1536), "1.5 KiB");
        assert_eq!(human_bytes(1024 * 1024 - 1), "1024.0 KiB");
        assert_eq!(human_bytes(1024 * 1024), "1.0 MiB");
        assert_eq!(human_bytes(3 * 1024 * 1024 / 2), "1.5 MiB");
    }

    #[test]
    fn format_subtitle_candidates_shows_tag_and_default_marker_only_on_the_default_line() {
        let files = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.en.srt", 1023),
            file(2, "Movie.fr.srt", 1024),
            file(3, "Other.srt", 1536),
            file(4, "subs/Big.ass", 1024 * 1024),
        ];
        let ranked = vec![1, 2, 3, 4];
        assert_eq!(
            format_subtitle_candidates(&files, &ranked, 0),
            [
                "  1. Movie.en.srt [en] (1023 B) (default)",
                "  2. Movie.fr.srt [fr] (1.0 KiB)",
                "  3. Other.srt (1.5 KiB)",
                "  4. subs/Big.ass (1.0 MiB)",
            ]
            .join("\n")
        );
        assert_eq!(
            format_subtitle_candidates(&files, &ranked, 2),
            [
                "  1. Movie.en.srt [en] (1023 B)",
                "  2. Movie.fr.srt [fr] (1.0 KiB)",
                "  3. Other.srt (1.5 KiB) (default)",
                "  4. subs/Big.ass (1.0 MiB)",
            ]
            .join("\n")
        );
        // Ranked order, not file order, drives the listing.
        assert_eq!(
            format_subtitle_candidates(&files, &[3, 1], 1),
            "  1. Other.srt (1.5 KiB)\n  2. Movie.en.srt [en] (1023 B) (default)"
        );
        assert_eq!(format_subtitle_candidates(&files, &[], 0), "");
    }
}
