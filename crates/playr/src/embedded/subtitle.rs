#[cfg(any(feature = "embedded-torrent", test))]
use super::TorrentFile;

#[cfg(any(feature = "embedded-torrent", test))]
const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "vtt", "ass", "sub"];

fn basename(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

#[cfg(any(feature = "embedded-torrent", test))]
fn file_extension(name: &str) -> Option<&str> {
    basename(name).rsplit_once('.').map(|(_, ext)| ext)
}

#[cfg(any(feature = "embedded-torrent", test))]
fn is_subtitle(name: &str) -> bool {
    file_extension(name).is_some_and(|ext| {
        SUBTITLE_EXTENSIONS
            .iter()
            .any(|known| ext.eq_ignore_ascii_case(known))
    })
}

fn file_stem(name: &str) -> &str {
    let base = basename(name);
    base.rsplit_once('.').map_or(base, |(stem, _)| stem)
}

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

fn trailing_lang_segment(stem: &str) -> Option<(&str, &str)> {
    let (base, lang) = stem.rsplit_once('.')?;
    (!base.is_empty() && is_language_tag(lang)).then_some((base, lang))
}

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

#[cfg(any(feature = "embedded-torrent", test))]
fn lang_tag_compare_key(tag: &str) -> String {
    tag.trim().to_ascii_lowercase()
}

/// Extract the normalized language tag from a subtitle file name.
#[must_use]
pub fn subtitle_lang_tag(name: &str) -> Option<String> {
    let stem = file_stem(name);
    let (_, lang) = trailing_lang_segment(stem)?;
    normalize_language_tag(lang)
}

#[cfg(any(feature = "embedded-torrent", test))]
#[must_use]
pub(crate) fn subtitle_stem_key(name: &str) -> String {
    let stem = file_stem(name);
    match trailing_lang_segment(stem) {
        Some((base, _)) => base.to_string(),
        None => stem.to_string(),
    }
}

#[cfg(any(feature = "embedded-torrent", test))]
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

#[cfg(any(feature = "embedded-torrent", test))]
#[must_use]
pub(crate) fn subtitle_candidates(files: &[TorrentFile]) -> Vec<usize> {
    files
        .iter()
        .enumerate()
        .filter(|(_, file)| is_subtitle(&file.name))
        .map(|(index, _)| index)
        .collect()
}

#[cfg(any(feature = "embedded-torrent", test))]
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

#[cfg(any(feature = "embedded-torrent", test))]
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
        ranked.extend(take_tier(&mut remaining, files, |index| {
            is_exact(index) && is_requested(index)
        }));
        ranked.extend(take_tier(&mut remaining, files, |index| {
            is_exact(index) && subtitle_lang_tag(&files[index].name).is_none()
        }));
        ranked.extend(take_tier(&mut remaining, files, |index| {
            is_stem_match(index) && is_requested(index)
        }));
        let confirmed = ranked.len();
        ranked.extend(take_tier(&mut remaining, files, is_stem_match));
        ranked.extend(take_tier(&mut remaining, files, |_| true));
        return (ranked, confirmed);
    }

    ranked.extend(take_tier(&mut remaining, files, is_exact));
    let video_key = subtitle_stem_key(chosen_video_name);
    ranked.extend(take_tier(&mut remaining, files, |index| {
        subtitle_stem_key(&files[index].name).eq_ignore_ascii_case(&video_key)
    }));
    let confirmed = ranked.len();
    ranked.extend(take_tier(&mut remaining, files, |_| true));
    (ranked, confirmed)
}

#[cfg(any(feature = "embedded-torrent", test))]
#[must_use]
pub(crate) fn ranked_subtitle_candidates(
    files: &[TorrentFile],
    chosen_video_name: &str,
    preferred_lang: Option<&str>,
) -> Vec<usize> {
    ranked_with_confirmed_count(files, chosen_video_name, preferred_lang).0
}

#[cfg(any(feature = "embedded-torrent", test))]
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

#[cfg(any(feature = "embedded-torrent", test))]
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

#[cfg(any(feature = "embedded-torrent", test))]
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

#[cfg(any(feature = "embedded-torrent", test))]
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
mod tests;
