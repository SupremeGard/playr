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
            lang: sidecar_lang(first),
        });
    };
    let mut untagged: Option<&PathBuf> = None;
    for path in sidecars {
        match sidecar_lang(path) {
            Some(tag) if tag.eq_ignore_ascii_case(preferred) => {
                return Some(LocalSubtitleChoice {
                    path: path.clone(),
                    lang: Some(tag),
                });
            }
            Some(_) => {}
            None => {
                if untagged.is_none() {
                    untagged = Some(path);
                }
            }
        }
    }
    untagged.map(|path| LocalSubtitleChoice {
        path: path.clone(),
        lang: None,
    })
}

fn sidecar_lang(path: &Path) -> Option<String> {
    path.file_name()
        .and_then(|name| name.to_str())
        .and_then(subtitle_lang_tag_for)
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
    Some(seconds.checked_mul(1000)?.checked_add(millis)?)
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
