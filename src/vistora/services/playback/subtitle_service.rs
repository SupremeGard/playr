//! Integrated-subtitle conversion and remembered-preference derivation.
//!
//! Pure string work (plus one small file-conversion helper at the
//! edge): SubRip (`.srt`), WebVTT (`.vtt`), SubStation Alpha /
//! Advanced SubStation Alpha (`.ssa`/`.ass`), and MicroDVD (`.sub`)
//! subtitle content is normalised to a WebVTT document the embedded
//! `<video><track>` can consume. Conversion limits are documented on
//! [`convert_to_webvtt`]: styling is dropped (ASS override blocks and
//! SRT/ASS inline tags are stripped to plain text), entities are
//! unescaped then re-escaped for WebVTT, malformed cues are skipped,
//! and a document with no usable cues is an error rather than an
//! empty track.
//!
//! This module also derives the remembered explicit subtitle
//! preference (`explicit_subtitle_pref`) recorded when an
//! integrated-player session ends: only subtitle choices the user
//! explicitly made during the session generalise, mirroring
//! `embedded::derive_subtitle_pref`'s philosophy for CLI plays — an
//! automatically chosen track alone records nothing.

use std::path::{Path, PathBuf};

use super::super::error::{Result, ServiceError};
use crate::history::SubtitlePref;

/// Convert subtitle `content` (named `source_name`, whose extension
/// selects the parser; content sniffing is the fallback for unknown
/// extensions) to a WebVTT document.
///
/// Limits (best-effort, by design):
///
/// * SRT timing `HH:MM:SS,mmm` becomes WebVTT `HH:MM:SS.mmm`; ASS
///   `H:MM:SS.cc` likewise. Cue text has inline markup stripped
///   (`<i>`/`<b>`/`<font>`, ASS `{...}` override blocks) and
///   entities unescaped, then `&`/`<`/`>` re-escaped so WebVTT
///   parses the text literally.
/// * ASS/SSA keeps only the `Dialogue` rows' text and times —
///   positioning, styles, fonts and karaoke tags are dropped.
/// * MicroDVD `.sub` frame numbers assume 25 fps (documented
///   approximation; frame-based files carry no rate).
/// * Binary `.sub` (VobSub) and unknown formats are rejected.
///
/// # Errors
///
/// Returns `ServiceError::Validation` with a human-readable reason
/// when the format is unsupported/invalid or no usable cue survives
/// parsing. Callers surface the reason and play without subtitles; a
/// subtitle failure must never fail playback.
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

/// Convert the subtitle file at `path` to WebVTT, writing the result
/// beside it (`subtitle.srt` -> `subtitle.vtt`; a `.vtt` input is
/// validated and returned as-is).
///
/// # Errors
///
/// Propagates read/write failures as `ServiceError::Io` with their
/// context preserved, or the conversion's `ServiceError::Validation`.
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

/// Language tag of a subtitle file name, delegating to the embedded
/// engine's canonical parser (`embedded::subtitle::subtitle_lang_tag`,
/// re-exported `pub(crate)` from `embedded.rs` for this caller).
#[must_use]
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "used only by this module's unit tests")
)]
pub(crate) fn subtitle_lang_tag_for(name: &str) -> Option<String> {
    crate::embedded::subtitle::subtitle_lang_tag(name)
}

/// Derive the remembered subtitle preference for an integrated play
/// from this session's explicit interactions.
///
/// Only explicit intent generalises (mirroring
/// `embedded::derive_subtitle_pref`): when the user never touched a
/// subtitle control this session, `explicit` is false and nothing is
/// recorded — the automatically chosen track alone is not intent.
/// When the final state is subtitles-off, the explicit choice is
/// [`SubtitlePref::None`]; when on, it is the track's language tag
/// as [`SubtitlePref::Lang`] (a tagless track cannot generalise and
/// records nothing, exactly like a tagless explicit CLI pick).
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

/// One converted cue: millisecond times plus already-cleaned text
/// (markup stripped, entities unescaped, WebVTT-escaped).
struct Cue {
    start_ms: u64,
    end_ms: u64,
    text: String,
}

/// Frame rate assumed for MicroDVD `.sub` timestamps (see module docs).
const MICRODVD_FPS: u64 = 25;

fn extension_of(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    base.rsplit_once('.')
        .map_or_else(String::new, |(_, ext)| ext.to_ascii_lowercase())
}

/// Strip a leading BOM and unify line endings to `\n`.
fn normalize_lines(content: &str) -> String {
    content
        .strip_prefix('\u{FEFF}')
        .unwrap_or(content)
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

/// Fallback dispatch by content when the extension names no known
/// format (a renamed download, an extensionless temp file, …).
///
/// # Errors
/// `ServiceError::Validation` when no known format is recognised.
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

/// Validated-light WebVTT passthrough: the header is checked, line
/// endings/BOM already normalised, cue content trusted as authored.
///
/// # Errors
/// `ServiceError::Validation` when the content is not WebVTT.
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

/// Render cues as a WebVTT document.
///
/// # Errors
/// `ServiceError::Validation` when no usable cue survives parsing.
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

/// Parse `HH:MM:SS,mmm` / `H:MM:SS.cc` style clocks to milliseconds.
/// Two-part `MM:SS` clocks are tolerated; fractions are right-padded
/// or truncated to three digits.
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
    Some(((hours * 60 + minutes) * 60 + seconds) * 1000 + millis)
}

/// Parse the two clocks around a `-->` timing line.
fn parse_timing_line(line: &str) -> Option<(u64, u64)> {
    let (start, end) = line.split_once("-->")?;
    let end = end.split_whitespace().next()?;
    Some((parse_clock_ms(start)?, parse_clock_ms(end)?))
}

/// SubRip: blank-line-separated blocks; the timing line is found
/// anywhere in the block, malformed blocks are skipped.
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

/// ASS/SSA: `Dialogue` rows only, column order from the `Format:`
/// line (standard order by default); override blocks dropped.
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

/// MicroDVD: `{startFrame}{endFrame}text` per line at 25 fps.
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
        if let Some(text) = clean_cue_text(text) {
            cues.push(Cue {
                start_ms: start_frame * (1000 / MICRODVD_FPS),
                end_ms: end_frame * (1000 / MICRODVD_FPS),
                text,
            });
        }
    }
    cues
}

/// Clean one cue's raw text: `<br>` becomes a newline, inline tags
/// and (for ASS) override blocks are stripped, entities unescaped,
/// then the result WebVTT-escaped. `None` when nothing survives.
fn clean_cue_text(raw: &str) -> Option<String> {
    let without_breaks = replace_br_tags(raw);
    let stripped = strip_tags(&without_breaks);
    finish_cue_text(&stripped)
}

fn clean_ass_text(raw: &str) -> Option<String> {
    let without_overrides = strip_ass_overrides(raw)
        .replace("\\N", "\n")
        .replace("\\n", "\n")
        .replace("\\h", " ");
    clean_cue_text(&without_overrides)
}

fn finish_cue_text(stripped: &str) -> Option<String> {
    let unescaped = unescape_entities(stripped);
    let lines: Vec<String> = unescaped.lines().map(escape_vtt_text).collect();
    let joined = lines.join("\n");
    let trimmed = joined.trim();
    if trimmed.is_empty() {
        None
    } else {
        // Preserve leading/trailing spaces of a middle line only via
        // the joined text; the cue as a whole is trimmed at the edges.
        Some(joined.trim_matches('\n').to_string())
    }
}

/// Replace `<br>`, `<br/>`, `<br />` (any case) with newlines before
/// generic tag stripping would swallow them.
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

/// Remove every `<...>` span, keeping the text between tags.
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

/// Remove ASS `{...}` override blocks (positioning, styles, karaoke).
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

/// Unescape the common named entities plus decimal/hex numeric ones.
fn unescape_entities(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        let entity_end = after.find(';');
        let decoded = entity_end.and_then(|end| decode_entity(&after[..end]));
        if let (Some(end), Some(ch)) = (entity_end, decoded) {
            out.push(ch);
            rest = &after[end + 1..];
        } else {
            out.push('&');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn decode_entity(entity: &str) -> Option<char> {
    match entity {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        _ => entity
            .strip_prefix("#x")
            .or_else(|| entity.strip_prefix("#X"))
            .map_or_else(
                || {
                    entity
                        .strip_prefix('#')
                        .and_then(|num| num.parse::<u32>().ok())
                        .and_then(char::from_u32)
                },
                |num| u32::from_str_radix(num, 16).ok().and_then(char::from_u32),
            ),
    }
}

/// Escape text for a WebVTT cue payload.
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

#[cfg(test)]
mod tests {
    use super::{convert_to_webvtt, explicit_subtitle_pref, subtitle_lang_tag_for};
    use crate::history::SubtitlePref;

    #[test]
    fn srt_timing_and_multiline_text_convert_to_webvtt() {
        let srt = "1\n00:00:01,000 --> 00:00:02,500\nHello world\nsecond line\n\n\
                   2\n01:02:03,040 --> 01:02:04,005\nNext cue\n";
        let vtt = convert_to_webvtt(srt, "movie.en.srt").expect("srt converts");
        assert_eq!(
            vtt,
            "WEBVTT\n\n00:00:01.000 --> 00:00:02.500\nHello world\nsecond line\n\n\
             01:02:03.040 --> 01:02:04.005\nNext cue\n"
        );
    }

    #[test]
    fn srt_strips_inline_tags_unescapes_entities_and_escapes_for_webvtt() {
        let srt = "1\n00:00:01,000 --> 00:00:02,000\n<i>Hi</i> &amp; &quot;bye&quot; \
                   &lt;tag&gt; <font color=\"#fff\">x</font><br>line &#65;&#x42;\n";
        let vtt = convert_to_webvtt(srt, "m.srt").expect("srt converts");
        assert_eq!(
            vtt,
            "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHi &amp; \"bye\" &lt;tag&gt; x\nline AB\n"
        );
    }

    #[test]
    fn srt_malformed_blocks_are_skipped_and_empty_result_is_an_error() {
        let srt = "garbage block\nno timing here\n\n\
                   7\nnot-a-timing --> nope\nBad cue\n\n\
                   8\n00:00:05,000 --> 00:00:06,000\nGood cue\n";
        let vtt = convert_to_webvtt(srt, "m.srt").expect("one good cue converts");
        assert_eq!(vtt, "WEBVTT\n\n00:00:05.000 --> 00:00:06.000\nGood cue\n");
        assert!(convert_to_webvtt("no cues at all\n", "m.srt").is_err());
        assert!(convert_to_webvtt("", "m.srt").is_err());
    }

    #[test]
    fn webvtt_passthrough_is_validated_light() {
        let vtt = "WEBVTT - a title\n\n00:00:01.000 --> 00:00:02.000\nHi\n";
        assert_eq!(
            convert_to_webvtt(vtt, "m.vtt").expect("vtt passes through"),
            "WEBVTT - a title\n\n00:00:01.000 --> 00:00:02.000\nHi\n"
        );
        // CRLF and a BOM are normalised away.
        let crlf = "\u{FEFF}WEBVTT\r\n\r\n00:00:01.000 --> 00:00:02.000\r\nHi\r\n";
        assert_eq!(
            convert_to_webvtt(crlf, "m.vtt").expect("crlf vtt converts"),
            "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHi\n"
        );
        assert!(convert_to_webvtt("not a webvtt file\n", "m.vtt").is_err());
    }

    #[test]
    fn ass_dialogue_rows_extract_text_and_times_dropping_overrides() {
        let ass = "[Script Info]\nTitle: x\n\n[Events]\n\
                   Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Text\n\
                   Dialogue: 0,0:00:01.50,0:00:04.25,Default,,0,0,0,{\\pos(10,20)}Hello, \\Nworld!\n\
                   Comment: 0,0:00:09.00,0:00:10.00,Default,,0,0,0,ignored\n\
                   Dialogue: 0,1:02:03.05,1:02:05.99,Default,,0,0,0,Second {\\i1}cue{/i}\n";
        let vtt = convert_to_webvtt(ass, "movie.ass").expect("ass converts");
        assert_eq!(
            vtt,
            "WEBVTT\n\n00:00:01.500 --> 00:00:04.250\nHello, \nworld!\n\n\
             01:02:03.050 --> 01:02:05.990\nSecond cue\n"
        );
    }

    #[test]
    fn ass_honours_a_reordered_format_line() {
        let ass = "[Events]\n\
                   Format: Start, End, Text, Layer\n\
                   Dialogue: 0:00:02.00,0:00:03.00,Reordered,0\n";
        let vtt = convert_to_webvtt(ass, "m.ssa").expect("ssa converts");
        assert_eq!(vtt, "WEBVTT\n\n00:00:02.000 --> 00:00:03.000\nReordered\n");
    }

    #[test]
    fn microdvd_sub_frames_convert_at_25fps_with_tags_stripped() {
        // Frame 25 = 1.000s, frame 50 = 2.000s at the documented 25 fps.
        let sub = "{25}{50}<i>Hello</i> frames\n{75}{100}Second\nnot a cue line\n";
        let vtt = convert_to_webvtt(sub, "m.sub").expect("microdvd converts");
        assert_eq!(
            vtt,
            "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\nHello frames\n\n\
             00:00:03.000 --> 00:00:04.000\nSecond\n"
        );
    }

    #[test]
    fn unknown_and_binary_formats_are_rejected() {
        assert!(convert_to_webvtt("\u{0}\u{1}binary", "m.sub").is_err());
        assert!(convert_to_webvtt("whatever\n", "m.idx").is_err());
        assert!(convert_to_webvtt("whatever\n", "m.txt").is_err());
    }

    #[test]
    fn format_is_sniffed_when_extension_is_unknown() {
        let srt = "1\n00:00:01,000 --> 00:00:02,000\nSniffed\n";
        assert!(
            convert_to_webvtt(srt, "m.bin")
                .expect("srt sniffed")
                .contains("Sniffed")
        );
        let ass =
            "[Events]\nFormat: Start, End, Text\nDialogue: 0:00:01.00,0:00:02.00,Sniffed ass\n";
        assert!(
            convert_to_webvtt(ass, "m.bin")
                .expect("ass sniffed")
                .contains("Sniffed ass")
        );
    }

    #[test]
    fn lang_tag_delegates_to_the_embedded_parser() {
        assert_eq!(subtitle_lang_tag_for("Movie.EN.srt").as_deref(), Some("en"));
        assert_eq!(
            subtitle_lang_tag_for("Movie.pt-br.ass").as_deref(),
            Some("pt-BR")
        );
        assert_eq!(subtitle_lang_tag_for("Movie.srt"), None);
    }

    #[test]
    fn explicit_pref_records_nothing_without_explicit_interaction() {
        // An auto-chosen track alone is not intent.
        assert_eq!(explicit_subtitle_pref(false, true, Some("en")), None);
        assert_eq!(explicit_subtitle_pref(false, false, Some("en")), None);
    }

    #[test]
    fn explicit_pref_maps_final_toggle_state_and_track_language() {
        // Explicitly off at close: the reserved no-subtitles pref.
        assert_eq!(
            explicit_subtitle_pref(true, false, Some("en")),
            Some(SubtitlePref::None)
        );
        // Explicitly on (toggle/delay/size touched): the track language,
        // normalised the way history JSON does (trim + lowercase).
        assert_eq!(
            explicit_subtitle_pref(true, true, Some("EN")),
            Some(SubtitlePref::Lang("en".to_string()))
        );
        assert_eq!(
            explicit_subtitle_pref(true, true, Some(" pt-BR ")),
            Some(SubtitlePref::Lang("pt-br".to_string()))
        );
        // Tagless track: nothing generalizable to record.
        assert_eq!(explicit_subtitle_pref(true, true, None), None);
        assert_eq!(explicit_subtitle_pref(true, true, Some("  ")), None);
    }
}
