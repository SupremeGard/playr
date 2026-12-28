use std::path::{Path, PathBuf};

use super::super::error::{Result, ServiceError};
use playr::backend::history::SubtitlePref;

mod clean;
use clean::{clean_ass_text, clean_cue_text};

pub(crate) fn convert_to_webvtt(content: &str, source_name: &str) -> Result<String> {
    let normalized = normalize_lines(content);
    match extension_of(source_name).as_str() {
        "vtt" => webvtt_passthrough(&normalized),
        "srt" => cues_to_webvtt(parse_srt(&normalized)),
        "ass" | "ssa" => cues_to_webvtt(parse_ass(&normalized)),
        "sub" => cues_to_webvtt(parse_microdvd(&normalized)),
        _ => sniff_and_convert(&normalized),
    }
}

pub(crate) fn convert_file_to_webvtt(path: &Path) -> Result<PathBuf> {
    let bytes = std::fs::read(path).map_err(|error| {
        ServiceError::io_with_context(
            format!("could not read subtitle {}: {error}", path.display()),
            &error,
        )
    })?;
    let content = String::from_utf8_lossy(&bytes);
    let source_name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let vtt = convert_to_webvtt(&content, &source_name)?;
    if extension_of(&source_name) == "vtt" {
        return Ok(path.to_path_buf());
    }
    let out_path = path.with_extension("vtt");
    std::fs::write(&out_path, &vtt).map_err(|error| {
        ServiceError::io_with_context(
            format!("could not write subtitle {}: {error}", out_path.display()),
            &error,
        )
    })?;
    Ok(out_path)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LocalSubtitleChoice {
    pub(crate) path: PathBuf,
    pub(crate) lang: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SidecarLanguage {
    display: String,
    base: String,
    region: Option<String>,
}

const LANGUAGE_ALIASES: &[(&str, &[&str])] = &[
    ("af", &["afr", "afrikaans"]),
    ("ar", &["ara", "arabic"]),
    ("bg", &["bul", "bulgarian"]),
    ("bn", &["ben", "bengali"]),
    ("cs", &["ces", "cze", "czech"]),
    ("da", &["dan", "danish"]),
    ("de", &["deu", "ger", "german"]),
    ("el", &["ell", "gre", "greek"]),
    ("en", &["eng", "english"]),
    ("es", &["spa", "spanish", "castilian"]),
    ("et", &["est", "estonian"]),
    ("fa", &["fas", "per", "persian", "farsi"]),
    ("fi", &["fin", "finnish"]),
    ("fr", &["fra", "fre", "french"]),
    ("he", &["heb", "hebrew", "iw"]),
    ("hi", &["hin", "hindi"]),
    ("hr", &["hrv", "croatian"]),
    ("hu", &["hun", "hungarian"]),
    ("id", &["ind", "indonesian"]),
    ("it", &["ita", "italian"]),
    ("ja", &["jpn", "japanese"]),
    ("ko", &["kor", "korean"]),
    ("lt", &["lit", "lithuanian"]),
    ("lv", &["lav", "latvian"]),
    ("ms", &["msa", "may", "malay"]),
    ("nl", &["nld", "dut", "dutch"]),
    ("no", &["nor", "norwegian"]),
    ("pl", &["pol", "polish"]),
    ("pt", &["por", "portuguese"]),
    ("ro", &["ron", "rum", "romanian"]),
    ("ru", &["rus", "russian"]),
    ("sk", &["slk", "slo", "slovak"]),
    ("sl", &["slv", "slovenian"]),
    ("sr", &["srp", "serbian"]),
    ("sv", &["swe", "swedish"]),
    ("ta", &["tam", "tamil"]),
    ("te", &["tel", "telugu"]),
    ("th", &["tha", "thai"]),
    ("tl", &["tgl", "tagalog", "fil", "filipino"]),
    ("tr", &["tur", "turkish"]),
    ("uk", &["ukr", "ukrainian"]),
    ("vi", &["vie", "vietnamese"]),
    ("zh", &["zho", "chi", "chinese", "mandarin", "cantonese"]),
];

const SIDECAR_QUALIFIERS: &[&str] = &[
    "sdh",
    "forced",
    "default",
    "cc",
    "closedcaptions",
    "hi",
    "dub",
    "dubbed",
    "track",
    "full",
];

fn basename(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

fn canonical_language_base(token: &str) -> Option<String> {
    let lower = token.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return None;
    }
    if let Some((canonical, _)) = LANGUAGE_ALIASES
        .iter()
        .find(|(canonical, aliases)| *canonical == lower || aliases.contains(&lower.as_str()))
    {
        return Some((*canonical).to_string());
    }
    ((2..=3).contains(&lower.len()) && lower.bytes().all(|byte| byte.is_ascii_alphabetic()))
        .then_some(lower)
}

fn is_region_segment(segment: &str) -> bool {
    segment.len() == 2 && segment.bytes().all(|byte| byte.is_ascii_alphabetic())
}

#[must_use]
pub(crate) fn language_search_code(raw: &str) -> Option<String> {
    parse_language_key(raw).map(|language| language.base)
}

fn parse_language_key(raw: &str) -> Option<SidecarLanguage> {
    let normalized = raw.trim().replace('_', "-").to_ascii_lowercase();
    if normalized.is_empty() {
        return None;
    }
    let mut parts = normalized.split('-');
    let first = parts.next()?;
    let base = canonical_language_base(first)?;
    let region = match (parts.next(), parts.next()) {
        (None, _) => None,
        (Some(region), None) if is_region_segment(region) => Some(region.to_ascii_uppercase()),
        _ => return None,
    };
    let display = region
        .as_deref()
        .map_or_else(|| base.clone(), |region| format!("{base}-{region}"));
    Some(SidecarLanguage {
        display,
        base,
        region,
    })
}

fn fuzzy_sidecar_language(name: &str) -> Option<SidecarLanguage> {
    let base = basename(name);
    let stem = base.rsplit_once('.').map_or(base, |(stem, _)| stem);
    let lower = stem.to_ascii_lowercase();
    let mut tokens: Vec<&str> = lower
        .split(|ch: char| {
            ch.is_whitespace()
                || matches!(
                    ch,
                    '.' | '_' | '(' | ')' | '[' | ']' | '{' | '}' | '+' | ',' | ';' | '~' | '='
                )
        })
        .filter(|token| !token.is_empty())
        .collect();
    while tokens
        .last()
        .is_some_and(|token| SIDECAR_QUALIFIERS.contains(token))
    {
        tokens.pop();
    }
    if tokens.is_empty() {
        return None;
    }
    if tokens.len() >= 3 {
        let region = tokens[tokens.len() - 1];
        let language = tokens[tokens.len() - 2];
        if is_region_segment(region) && parse_language_key(language).is_some() {
            let joined = format!("{language}-{region}");
            if let Some(key) = parse_language_key(&joined) {
                return Some(key);
            }
        }
    }
    let last = *tokens.last()?;
    trailing_language_token(last, tokens.len() >= 2)
}

fn trailing_language_token(token: &str, has_prefix: bool) -> Option<SidecarLanguage> {
    if let Some(key) = parse_language_key(token) {
        return has_prefix.then_some(key);
    }
    let parts: Vec<&str> = token.split('-').filter(|part| !part.is_empty()).collect();
    if parts.len() >= 3 {
        let joined = format!("{}-{}", parts[parts.len() - 2], parts[parts.len() - 1]);
        if let Some(key) = parse_language_key(&joined) {
            return Some(key);
        }
    }
    if parts.len() >= 2 {
        let last = *parts.last()?;
        if let Some(key) = parse_language_key(last) {
            return Some(key);
        }
    }
    None
}

fn is_sidecar_qualifier(tag: &str) -> bool {
    SIDECAR_QUALIFIERS
        .iter()
        .any(|qualifier| qualifier.eq_ignore_ascii_case(tag))
}

fn sidecar_language_from_name(name: &str) -> Option<SidecarLanguage> {
    if let Some(tag) = subtitle_lang_tag_for(name) {
        if !is_sidecar_qualifier(&tag) {
            let mut key = parse_language_key(&tag)?;
            key.display = tag;
            return Some(key);
        }
        if let Some(key) = fuzzy_sidecar_language(name) {
            return Some(key);
        }
        return None;
    }
    fuzzy_sidecar_language(name)
}

fn sidecar_language_info(path: &Path) -> Option<SidecarLanguage> {
    let name = path.file_name()?.to_str()?;
    sidecar_language_from_name(name)
}

#[must_use]
pub(crate) fn sidecar_language_tag(name: &str) -> Option<String> {
    sidecar_language_from_name(name).map(|language| language.display)
}

fn language_matches(preferred: &SidecarLanguage, candidate: &SidecarLanguage) -> bool {
    if preferred.base != candidate.base {
        return false;
    }
    match (&preferred.region, &candidate.region) {
        (None, _) | (Some(_), None) => true,
        (Some(preferred), Some(candidate)) => preferred.eq_ignore_ascii_case(candidate),
    }
}

fn exact_language_matches(preferred: &SidecarLanguage, candidate: &SidecarLanguage) -> bool {
    preferred.base == candidate.base && preferred.region == candidate.region
}

#[must_use]
pub(crate) fn select_local_sidecar(
    sidecars: &[PathBuf],
    preferred_lang: Option<&str>,
) -> Option<LocalSubtitleChoice> {
    let first = sidecars.first()?;
    let preferred = preferred_lang
        .map(str::trim)
        .filter(|lang| !lang.is_empty());
    if preferred.is_some_and(|lang| lang.eq_ignore_ascii_case("none")) {
        return None;
    }
    let Some(preferred) = preferred else {
        return Some(LocalSubtitleChoice {
            path: first.clone(),
            lang: sidecar_language_tag_for(first),
        });
    };
    let wanted = parse_language_key(preferred);
    let mut untagged: Option<&PathBuf> = None;
    let mut fuzzy: Option<&PathBuf> = None;
    for path in sidecars {
        let Some(candidate) = sidecar_language_info(path) else {
            if untagged.is_none() {
                untagged = Some(path);
            }
            continue;
        };
        let Some(wanted) = wanted.as_ref() else {
            continue;
        };
        if exact_language_matches(wanted, &candidate) {
            return Some(LocalSubtitleChoice {
                path: path.clone(),
                lang: Some(candidate.display),
            });
        }
        if fuzzy.is_none() && language_matches(wanted, &candidate) {
            fuzzy = Some(path);
        }
    }
    fuzzy
        .map(|path| LocalSubtitleChoice {
            path: path.clone(),
            lang: sidecar_language_tag_for(path),
        })
        .or_else(|| {
            untagged.map(|path| LocalSubtitleChoice {
                path: path.clone(),
                lang: None,
            })
        })
}

fn sidecar_language_tag_for(path: &Path) -> Option<String> {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(sidecar_language_tag)
}

#[must_use]
pub(crate) fn subtitle_lang_tag_for(name: &str) -> Option<String> {
    playr::backend::embedded::subtitle_lang_tag(name)
}

#[must_use]
pub(crate) fn explicit_subtitle_pref(
    explicit: bool,
    subtitles_enabled: bool,
    track_lang: Option<&str>,
) -> Option<SubtitlePref> {
    if !explicit {
        return None;
    }
    if !subtitles_enabled {
        return Some(SubtitlePref::None);
    }
    let normalized = track_lang.unwrap_or_default().trim().to_ascii_lowercase();
    if normalized.is_empty() {
        None
    } else if normalized == "none" {
        Some(SubtitlePref::None)
    } else {
        Some(SubtitlePref::Lang(normalized))
    }
}

struct Cue {
    start_ms: u64,
    end_ms: u64,
    text: String,
}

const MICRODVD_FPS: u64 = 25;

fn extension_of(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    base.rsplit_once('.')
        .map_or_else(String::new, |(_, ext)| ext.to_ascii_lowercase())
}

fn normalize_lines(content: &str) -> String {
    content
        .strip_prefix('\u{FEFF}')
        .unwrap_or(content)
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

fn sniff_and_convert(normalized: &str) -> Result<String> {
    let first = normalized.lines().find(|line| !line.trim().is_empty());
    if first.is_some_and(|line| line.starts_with("WEBVTT")) {
        webvtt_passthrough(normalized)
    } else if normalized.contains("Dialogue:") {
        cues_to_webvtt(parse_ass(normalized))
    } else if normalized.contains("-->") {
        cues_to_webvtt(parse_srt(normalized))
    } else if first.is_some_and(|line| line.trim_start().starts_with('{')) {
        cues_to_webvtt(parse_microdvd(normalized))
    } else {
        Err(ServiceError::Validation(
            "unsupported subtitle format".to_string(),
        ))
    }
}

fn webvtt_passthrough(normalized: &str) -> Result<String> {
    if !normalized.starts_with("WEBVTT") {
        return Err(ServiceError::Validation("not a WebVTT file".to_string()));
    }
    let mut out = normalized.to_string();
    if !out.ends_with('\n') {
        out.push('\n');
    }
    Ok(out)
}

fn cues_to_webvtt(cues: Vec<Cue>) -> Result<String> {
    use std::fmt::Write as _;

    if cues.is_empty() {
        return Err(ServiceError::Validation(
            "no usable subtitle cues found".to_string(),
        ));
    }
    let mut out = String::from("WEBVTT\n\n");
    for cue in cues {
        let _ = write!(
            out,
            "{} --> {}\n{}\n\n",
            format_vtt_time(cue.start_ms),
            format_vtt_time(cue.end_ms),
            cue.text
        );
    }
    while out.ends_with('\n') {
        out.pop();
    }
    out.push('\n');
    Ok(out)
}

fn format_vtt_time(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}.{:03}",
        ms / 3_600_000,
        (ms / 60_000) % 60,
        (ms / 1000) % 60,
        ms % 1000
    )
}

fn parse_clock_ms(text: &str) -> Option<u64> {
    let text = text.trim();
    let (main, fraction) = match text.rfind(['.', ',']) {
        Some(pos)
            if text[pos + 1..].bytes().all(|b| b.is_ascii_digit())
                && !text[pos + 1..].is_empty() =>
        {
            (&text[..pos], &text[pos + 1..])
        }
        _ => (text, ""),
    };
    let parts: Vec<&str> = main.split(':').collect();
    let (hours, minutes, seconds) = match parts.as_slice() {
        [hours, minutes, seconds] => (
            hours.parse::<u64>().ok()?,
            minutes.parse::<u64>().ok()?,
            seconds.parse::<u64>().ok()?,
        ),
        [minutes, seconds] => (
            0,
            minutes.parse::<u64>().ok()?,
            seconds.parse::<u64>().ok()?,
        ),
        _ => return None,
    };
    let mut millis_text = fraction.to_string();
    while millis_text.len() < 3 {
        millis_text.push('0');
    }
    millis_text.truncate(3);
    let millis: u64 = if millis_text.is_empty() {
        0
    } else {
        millis_text.parse().ok()?
    };
    let seconds = hours
        .checked_mul(60)?
        .checked_add(minutes)?
        .checked_mul(60)?
        .checked_add(seconds)?;
    seconds.checked_mul(1000)?.checked_add(millis)
}

fn parse_timing_line(line: &str) -> Option<(u64, u64)> {
    let (start, end) = line.split_once("-->")?;
    let end = end.split_whitespace().next()?;
    Some((parse_clock_ms(start)?, parse_clock_ms(end)?))
}

fn parse_srt(normalized: &str) -> Vec<Cue> {
    let mut cues = Vec::new();
    let mut block: Vec<&str> = Vec::new();
    let flush = |block: &mut Vec<&str>, cues: &mut Vec<Cue>| {
        if block.is_empty() {
            return;
        }
        if let Some(pos) = block.iter().position(|line| line.contains("-->"))
            && let Some((start_ms, end_ms)) = parse_timing_line(block[pos])
            && let Some(text) = clean_cue_text(&block[pos + 1..].join("\n"))
        {
            cues.push(Cue {
                start_ms,
                end_ms,
                text,
            });
        }
        block.clear();
    };
    for line in normalized.lines() {
        if line.trim().is_empty() {
            flush(&mut block, &mut cues);
        } else {
            block.push(line);
        }
    }
    flush(&mut block, &mut cues);
    cues
}

fn parse_ass(normalized: &str) -> Vec<Cue> {
    let mut fields: Vec<String> = [
        "Layer", "Start", "End", "Style", "Name", "MarginL", "MarginR", "MarginV", "Text",
    ]
    .iter()
    .map(|name| name.to_ascii_lowercase())
    .collect();
    let mut cues = Vec::new();
    for line in normalized.lines() {
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed
            .strip_prefix("Format:")
            .or_else(|| trimmed.strip_prefix("format:"))
        {
            fields = rest
                .split(',')
                .map(|name| name.trim().to_ascii_lowercase())
                .collect();
        } else if let Some(rest) = trimmed
            .strip_prefix("Dialogue:")
            .or_else(|| trimmed.strip_prefix("dialogue:"))
        {
            let index_of = |name: &str| fields.iter().position(|field| field == name);
            let (Some(start_i), Some(end_i), Some(text_i)) =
                (index_of("start"), index_of("end"), index_of("text"))
            else {
                continue;
            };
            let columns: Vec<&str> = rest.splitn(fields.len(), ',').collect();
            let (Some(start), Some(end), Some(text)) = (
                columns.get(start_i),
                columns.get(end_i),
                columns.get(text_i),
            ) else {
                continue;
            };
            let (Some(start_ms), Some(end_ms)) = (parse_clock_ms(start), parse_clock_ms(end))
            else {
                continue;
            };
            if let Some(text) = clean_ass_text(text) {
                cues.push(Cue {
                    start_ms,
                    end_ms,
                    text,
                });
            }
        }
    }
    cues
}

fn parse_microdvd(normalized: &str) -> Vec<Cue> {
    let mut cues = Vec::new();
    for line in normalized.lines() {
        let Some(rest) = line.trim_start().strip_prefix('{') else {
            continue;
        };
        let Some((start_text, rest)) = rest.split_once('}') else {
            continue;
        };
        let Some(rest) = rest.strip_prefix('{') else {
            continue;
        };
        let Some((end_text, text)) = rest.split_once('}') else {
            continue;
        };
        let (Ok(start_frame), Ok(end_frame)) = (
            start_text.trim().parse::<u64>(),
            end_text.trim().parse::<u64>(),
        ) else {
            continue;
        };
        let (Some(start_ms), Some(end_ms)) = (
            start_frame.checked_mul(1000 / MICRODVD_FPS),
            end_frame.checked_mul(1000 / MICRODVD_FPS),
        ) else {
            continue;
        };
        if let Some(text) = clean_cue_text(text) {
            cues.push(Cue {
                start_ms,
                end_ms,
                text,
            });
        }
    }
    cues
}

#[cfg(test)]
mod tests;
