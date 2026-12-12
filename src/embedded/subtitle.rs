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

/// Index (into `files`) of the subtitle to use alongside the chosen
/// video named `chosen_video_name`. Preference order, each tier
/// taking the largest file (ties: smallest index):
///
/// Without `preferred_lang`: (1) a subtitle whose basename stem
/// (extension stripped only) matches the video's,
/// case-insensitively; (2) a subtitle whose [`subtitle_stem_key`]
/// matches the video's key (so a language-tagged `Movie.en.srt`
/// matches `Movie.mkv`); (3) the largest subtitle overall.
///
/// With `preferred_lang` (matched case-insensitively against the
/// subtitle's [`subtitle_lang_tag`]): (1) exact stem match carrying
/// the requested language tag; (2) exact stem match, untagged;
/// (3) language-stripped stem match carrying the requested tag;
/// (4) language-stripped stem match with any tag; (5) the largest
/// subtitle overall. Note tier (2) outranks tier (3): an untagged
/// exact `Movie.srt` beats `Movie.en.srt` for `--sub-lang en`.
///
/// `None` when the torrent carries no subtitle.
#[must_use]
pub(crate) fn choose_subtitle(
    files: &[TorrentFile],
    chosen_video_name: &str,
    preferred_lang: Option<&str>,
) -> Option<usize> {
    let candidates = subtitle_candidates(files);
    if candidates.is_empty() {
        return None;
    }
    let largest = |pool: &[usize]| {
        pool.iter()
            .copied()
            .max_by_key(|&index| (files[index].len, std::cmp::Reverse(index)))
    };
    let video_stem = file_stem(chosen_video_name);
    let is_exact = |index: usize| file_stem(&files[index].name).eq_ignore_ascii_case(video_stem);
    let is_requested = |index: usize, wanted_key: &str| {
        subtitle_lang_tag(&files[index].name)
            .is_some_and(|tag| lang_tag_compare_key(&tag) == wanted_key)
    };

    if let Some(preferred) = preferred_lang {
        let wanted_key = lang_tag_compare_key(preferred);
        // (1) exact stem + requested lang tag.
        let tier: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|&index| is_exact(index) && is_requested(index, &wanted_key))
            .collect();
        if let Some(pick) = largest(&tier) {
            return Some(pick);
        }
        // (2) exact stem, untagged.
        let tier: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|&index| is_exact(index) && subtitle_lang_tag(&files[index].name).is_none())
            .collect();
        if let Some(pick) = largest(&tier) {
            return Some(pick);
        }
        // (3) language-stripped stem match + requested lang tag;
        // (4) language-stripped stem match, any tag.
        let video_key = subtitle_stem_key(chosen_video_name);
        let stem_matching: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|&index| subtitle_stem_key(&files[index].name).eq_ignore_ascii_case(&video_key))
            .collect();
        let tier: Vec<usize> = stem_matching
            .iter()
            .copied()
            .filter(|&index| is_requested(index, &wanted_key))
            .collect();
        if let Some(pick) = largest(&tier) {
            return Some(pick);
        }
        if let Some(pick) = largest(&stem_matching) {
            return Some(pick);
        }
        // (5) largest subtitle overall.
        return largest(&candidates);
    }

    let exact: Vec<usize> = candidates
        .iter()
        .copied()
        .filter(|&index| is_exact(index))
        .collect();
    if let Some(pick) = largest(&exact) {
        return Some(pick);
    }
    let video_key = subtitle_stem_key(chosen_video_name);
    let lang_matching: Vec<usize> = candidates
        .iter()
        .copied()
        .filter(|&index| subtitle_stem_key(&files[index].name).eq_ignore_ascii_case(&video_key))
        .collect();
    largest(&lang_matching).or_else(|| largest(&candidates))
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
    fn choose_subtitle_tier_order_exact_then_language_then_largest() {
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
        // No exact or language match: largest subtitle overall.
        let none_match = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Other.en.srt", 10),
            file(2, "Another.srt", 5000),
        ];
        assert_eq!(choose_subtitle(&none_match, "Movie.mkv", None), Some(2));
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
        // (4) requested absent: any-tag stem match, largest in tier.
        let tier4 = vec![
            file(0, "Movie.fr.srt", 100),
            file(1, "Movie.pt.srt", 300),
            file(2, "Other.srt", 5000),
        ];
        assert_eq!(choose_subtitle(&tier4, "Movie.mkv", Some("en")), Some(1));
        // (5) requested present but on unrelated stems only:
        // falls back to the largest subtitle overall.
        let tier5 = vec![
            file(0, "Another.en.srt", 10),
            file(1, "Other.srt", 5000),
            file(2, "Third.pt.srt", 100),
        ];
        assert_eq!(choose_subtitle(&tier5, "Movie.mkv", Some("en")), Some(1));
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
        // requested tag, but tier (4) still picks it over unrelated.
        let files = vec![file(0, "Movie.en-US.srt", 10), file(1, "Other.srt", 9000)];
        assert_eq!(choose_subtitle(&files, "Movie.mkv", Some("en")), Some(0));
        // No preference: the requested-language tiers do not apply
        // (largest wins within the stem-key tier).
        let files = vec![file(0, "Movie.en.srt", 10), file(1, "Movie.fr.srt", 5000)];
        assert_eq!(choose_subtitle(&files, "Movie.mkv", None), Some(1));
    }

    #[test]
    fn choose_subtitle_falls_back_to_the_largest_subtitle() {
        let files = vec![
            file(0, "Movie.mkv", 900),
            file(1, "a.srt", 100),
            file(2, "b.ass", 300),
            file(3, "c.sub", 200),
            file(4, "d.jpg", 9999),
        ];
        assert_eq!(choose_subtitle(&files, "Movie.mkv", None), Some(2));
        // Among stem matches the largest wins too.
        let multi = vec![
            file(0, "Movie.mkv", 900),
            file(1, "Movie.srt", 100),
            file(2, "movie.ASS", 300),
        ];
        assert_eq!(choose_subtitle(&multi, "Movie.mkv", None), Some(2));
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
}
