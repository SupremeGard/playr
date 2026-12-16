//! Parsing for sibling Kodi/Jellyfin `.nfo` sidecar metadata.

use std::io::Read as _;
use std::path::Path;

/// Cap on `.nfo` bytes read per file (1 MiB): real Kodi/Jellyfin
/// `.nfo`s are a few KiB, so this only bounds pathological inputs.
pub(super) const MAX_NFO_BYTES: usize = 1024 * 1024;

/// Metadata extracted from one Kodi/Jellyfin-style `.nfo`. Every field
/// is independently optional: malformed or partial XML degrades
/// per-field instead of failing the whole parse. Issue #63 threads
/// `original_title` (title fallback), `runtime_minutes`, cast,
/// director and episode season/episode onto the ref.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct NfoMetadata {
    /// `<title>` (never blank).
    pub(super) title: Option<String>,
    /// `<originaltitle>` (never blank).
    pub(super) original_title: Option<String>,
    /// `<year>`, else the leading year of `<premiered>` (validated to
    /// the same 1900..=2100 range as [`parse_year`]).
    pub(super) year: Option<i64>,
    /// `<plot>`, else `<outline>` (never blank).
    pub(super) overview: Option<String>,
    /// Plain-float `<rating>` payload only (e.g. `8.5`); forms like
    /// `85/100` or nested `<ratings><value>…` do not parse → `None`.
    pub(super) rating: Option<f64>,
    /// Every non-blank `<genre>`, in document order.
    pub(super) genres: Vec<String>,
    /// Plain-integer `<runtime>` in minutes.
    pub(super) runtime_minutes: Option<i64>,
    /// First non-blank `<poster>`, else `<thumb>` payload.
    pub(super) poster_ref: Option<String>,
    /// Every `<actor>` person name (issue #63): the nested `<name>`
    /// when present, else the plain payload text.
    pub(super) cast: Vec<String>,
    /// Every `<director>` person name (issue #63), same rule as cast.
    pub(super) director: Vec<String>,
    /// `<season>` for episode NFOs (0..=99; 0 is specials).
    pub(super) season: Option<u32>,
    /// `<episode>` for episode NFOs (0..=999).
    pub(super) episode: Option<u32>,
}

/// Sidecar poster text from a Kodi/Jellyfin `.nfo`: the first
/// `<poster>…</poster>` or `<thumb …>…</thumb>` payload, trimmed. Pure.
pub(super) fn parse_nfo_poster(text: &str) -> Option<String> {
    nfo_tag_values(text, "poster")
        .into_iter()
        .next()
        .or_else(|| nfo_tag_values(text, "thumb").into_iter().next())
}

/// Parse the fields this service threads from a Kodi/Jellyfin `.nfo`
/// document (see [`NfoMetadata`] and the precedence table on
/// [`media_ref_for`]). Hand-rolled tag scanning, like the poster
/// extraction that preceded it — no XML dependency. Pure and total:
/// empty/malformed input yields unset fields, never a panic/error.
pub(super) fn parse_nfo_metadata(text: &str) -> NfoMetadata {
    let lower = text.to_ascii_lowercase();
    let values = |tag: &str| nfo_tag_values_lower(text, &lower, tag);
    let first = |tag: &str| values(tag).into_iter().next();
    let year = first("year")
        .and_then(|value| value.parse::<i64>().ok())
        .filter(|year| (1900..=2100).contains(year))
        .or_else(|| first("premiered").and_then(|value| year_prefix(&value)));
    NfoMetadata {
        title: first("title"),
        original_title: first("originaltitle"),
        year,
        overview: first("plot").or_else(|| first("outline")),
        rating: first("rating")
            .and_then(|value| value.parse::<f64>().ok())
            .filter(|rating| rating.is_finite()),
        genres: values("genre"),
        runtime_minutes: first("runtime")
            .and_then(|value| value.parse::<i64>().ok())
            .filter(|minutes| *minutes > 0),
        poster_ref: first("poster").or_else(|| first("thumb")),
        cast: values("actor")
            .iter()
            .filter_map(|value| nfo_person_name(value))
            .collect(),
        director: values("director")
            .iter()
            .filter_map(|value| nfo_person_name(value))
            .collect(),
        season: first("season")
            .and_then(|value| value.parse::<i64>().ok())
            .and_then(|season| u32::try_from(season).ok())
            .filter(|season| *season <= 99),
        episode: first("episode")
            .and_then(|value| value.parse::<i64>().ok())
            .and_then(|episode| u32::try_from(episode).ok())
            .filter(|episode| *episode <= 999),
    }
}

/// One `<actor>`/`<director>` payload → the person name (issue #63):
/// the nested `<name>…</name>` when the payload carries one (the
/// Kodi `<actor><name>…<role>…` shape), else the payload with any
/// remaining tags stripped. Blank results are `None`. Pure.
fn nfo_person_name(payload: &str) -> Option<String> {
    if payload.contains('<') {
        if let Some(name) = nfo_tag_values(payload, "name").into_iter().next() {
            return Some(name);
        }
        let mut stripped = String::with_capacity(payload.len());
        let mut rest = payload;
        while let Some(open) = rest.find('<') {
            stripped.push_str(&rest[..open]);
            match rest[open..].find('>') {
                Some(close) => rest = &rest[open + close + 1..],
                None => break,
            }
        }
        let cleaned = stripped.trim().to_string();
        return (!cleaned.is_empty()).then_some(cleaned);
    }
    let trimmed = payload.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Leading `YYYY` of a `<premiered>` value (`1999-03-04` → `1999`),
/// range-validated like [`parse_year`]; `None` for anything else.
fn year_prefix(value: &str) -> Option<i64> {
    let prefix = value.trim().get(..4)?;
    if prefix.bytes().all(|b| b.is_ascii_digit()) {
        prefix
            .parse::<i64>()
            .ok()
            .filter(|year| (1900..=2100).contains(year))
    } else {
        None
    }
}

/// All non-blank payloads of `<tag>…</tag>` in `text`, entity-decoded
/// and trimmed, in document order. Tag matching is ASCII
/// case-insensitive and boundary-checked (`<titles>` is not
/// `<title>`); attributes on the opening tag are skipped. An
/// unclosed tag ends the scan (that field is simply absent), and
/// `<!-- … -->` comments are skipped. Pure.
fn nfo_tag_values(text: &str, tag: &str) -> Vec<String> {
    let lower = text.to_ascii_lowercase();
    nfo_tag_values_lower(text, &lower, tag)
}

/// [`nfo_tag_values`] over a pre-lowercased copy: `to_ascii_lowercase`
/// preserves byte lengths, so offsets into `lower` index `text` too.
fn nfo_tag_values_lower(text: &str, lower: &str, tag: &str) -> Vec<String> {
    let bytes = lower.as_bytes();
    let mut values = Vec::new();
    let mut pos = 0_usize;
    while let Some(rel) = lower[pos..].find('<') {
        let start = pos + rel;
        if lower[start..].starts_with("<!--") {
            match lower[start + 4..].find("-->") {
                Some(end) => {
                    pos = start + 4 + end + 3;
                    continue;
                }
                None => break,
            }
        }
        let name_start = start + 1;
        let mut name_end = name_start;
        while bytes.get(name_end).is_some_and(u8::is_ascii_alphanumeric) {
            name_end += 1;
        }
        if name_end == name_start || &lower[name_start..name_end] != tag {
            pos = name_start;
            continue;
        }
        // Boundary: the byte after the name must be `>`, `/`
        // (self-closing), or whitespace before attributes — anything
        // else (e.g. `<title-x>`) is a different tag.
        if !matches!(
            bytes.get(name_end).copied(),
            Some(b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n')
        ) {
            pos = name_end;
            continue;
        }
        let Some(gt_rel) = lower[name_end..].find('>') else {
            break;
        };
        if bytes[name_end + gt_rel - 1] == b'/' {
            // Self-closing `<tag/>`: no payload.
            pos = name_end + gt_rel + 1;
            continue;
        }
        let content_start = name_end + gt_rel + 1;
        let closing = format!("</{tag}>");
        let Some(end_rel) = lower[content_start..].find(&closing) else {
            // Unclosed tag: this field is absent, never an error.
            break;
        };
        if let Some(value) = clean_nfo_value(&text[content_start..content_start + end_rel]) {
            values.push(value);
        }
        pos = content_start + end_rel + closing.len();
    }
    values
}

/// Trim one raw tag payload; unwrap a whole-value `<![CDATA[…]]>`
/// verbatim (no entity decoding inside CDATA), otherwise decode XML
/// entities. Blank payloads are `None`.
fn clean_nfo_value(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let cleaned = trimmed
        .strip_prefix("<![CDATA[")
        .and_then(|rest| rest.strip_suffix("]]>"))
        .map_or_else(
            || decode_xml_entities(trimmed).trim().to_string(),
            |cdata| cdata.trim().to_string(),
        );
    if cleaned.is_empty() {
        None
    } else {
        Some(cleaned)
    }
}

/// Decode the basic XML entities in one left-to-right pass:
/// `&amp; &lt; &gt; &quot; &apos;`, decimal `&#39;`, hex `&#x27;`.
/// Single-pass means `&amp;lt;` decodes to the literal `&lt;`.
/// Unknown, unterminated, or invalid (e.g. surrogate/out-of-range)
/// entities are preserved verbatim. Pure.
fn decode_xml_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let decoded = after
            .find(';')
            .filter(|semi| *semi <= 10)
            .and_then(|semi| decode_entity(&after[..semi]).map(|value| (value, semi)));
        if let Some((value, semi)) = decoded {
            out.push_str(&value);
            rest = &after[semi + 1..];
        } else {
            out.push('&');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

/// One entity body (between `&` and `;`) → its replacement, if known
/// and valid. Numeric references must be a nonzero scalar value.
fn decode_entity(entity: &str) -> Option<String> {
    match entity {
        "amp" => Some("&".to_string()),
        "lt" => Some("<".to_string()),
        "gt" => Some(">".to_string()),
        "quot" => Some("\"".to_string()),
        "apos" => Some("'".to_string()),
        _ if entity.starts_with("#x") || entity.starts_with("#X") => {
            u32::from_str_radix(&entity[2..], 16)
                .ok()
                .filter(|value| *value != 0)
                .and_then(char::from_u32)
                .map(|ch| ch.to_string())
        }
        _ if entity.starts_with('#') => entity[1..]
            .parse::<u32>()
            .ok()
            .filter(|value| *value != 0)
            .and_then(char::from_u32)
            .map(|ch| ch.to_string()),
        _ => None,
    }
}

/// Read a `.nfo` file lossily as UTF-8, capped at [`MAX_NFO_BYTES`].
/// Any I/O failure is `None` — a bad sidecar must never fail a scan.
pub(super) fn read_nfo_text(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    let cap = u64::try_from(MAX_NFO_BYTES).unwrap_or(u64::MAX);
    file.take(cap).read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Parsed sibling `{stem}.nfo` for `video`, when that sidecar exists
/// and can be read. Fields beyond the read cap are simply absent.
pub(super) fn sibling_nfo_metadata(video: &Path) -> Option<NfoMetadata> {
    let dir = video.parent()?;
    let stem = video.file_stem()?.to_string_lossy();
    let nfo = dir.join(format!("{stem}.nfo"));
    if !nfo.is_file() {
        return None;
    }
    let text = read_nfo_text(&nfo)?;
    Some(parse_nfo_metadata(&text))
}

#[cfg(test)]
mod tests {
    use super::{
        MAX_NFO_BYTES, decode_xml_entities, parse_nfo_metadata, parse_nfo_poster, read_nfo_text,
    };

    #[test]
    fn parse_nfo_poster_reads_poster_and_thumb_tags() {
        let nfo = "<movie><poster>art/poster.jpg</poster><thumb>http://x/t.jpg</thumb></movie>";
        assert_eq!(parse_nfo_poster(nfo).as_deref(), Some("art/poster.jpg"));
        let thumb_only = "<movie><thumb aspect=\"poster\">http://x/t.jpg</thumb></movie>";
        assert_eq!(
            parse_nfo_poster(thumb_only).as_deref(),
            Some("http://x/t.jpg")
        );
        assert_eq!(parse_nfo_poster("<movie><title>X</title></movie>"), None);
        assert_eq!(parse_nfo_poster("<movie><poster>  </poster></movie>"), None);
    }

    #[test]
    fn parse_nfo_metadata_reads_full_movie_fields() {
        let nfo = "<movie>\
            <title>Pretty Title</title>\
            <originaltitle>Original Título</originaltitle>\
            <year>2005</year>\
            <premiered>2004-12-31</premiered>\
            <rating>8.5</rating>\
            <runtime>121</runtime>\
            <plot>A long plot.</plot>\
            <outline>A short outline.</outline>\
            <genre>Drama</genre><genre>Comedy</genre>\
            <poster>art/poster.jpg</poster>\
            </movie>";
        let meta = parse_nfo_metadata(nfo);
        assert_eq!(meta.title.as_deref(), Some("Pretty Title"));
        assert_eq!(meta.original_title.as_deref(), Some("Original Título"));
        // <year> wins over <premiered> when both are present.
        assert_eq!(meta.year, Some(2005));
        assert_eq!(meta.rating, Some(8.5));
        assert_eq!(meta.runtime_minutes, Some(121));
        // <plot> wins over <outline>.
        assert_eq!(meta.overview.as_deref(), Some("A long plot."));
        assert_eq!(meta.genres, ["Drama", "Comedy"]);
        assert_eq!(meta.poster_ref.as_deref(), Some("art/poster.jpg"));
    }

    #[test]
    fn parse_nfo_metadata_decodes_xml_entities() {
        let nfo = "<movie>\
            <title>Tom &amp; Jerry &lt;3 &#39;toons&#39; &#65;&#x42; &quot;q&quot; &apos;a&apos;</title>\
            <plot>Fish &amp;lt; chips &bogus; & bare</plot>\
            </movie>";
        let meta = parse_nfo_metadata(nfo);
        assert_eq!(
            meta.title.as_deref(),
            Some("Tom & Jerry <3 'toons' AB \"q\" 'a'")
        );
        // Single-pass decoding: &amp;lt; stays literal "&lt;", unknown
        // or unterminated entities are preserved verbatim.
        assert_eq!(
            meta.overview.as_deref(),
            Some("Fish &lt; chips &bogus; & bare")
        );
        assert_eq!(decode_xml_entities("&gt;"), ">");
        assert_eq!(decode_xml_entities("&#x1F600;"), "\u{1F600}");
        assert_eq!(decode_xml_entities("&#xD800;"), "&#xD800;");
        assert_eq!(decode_xml_entities("plain"), "plain");
    }

    #[test]
    fn parse_nfo_metadata_handles_missing_and_blank_fields() {
        let meta = parse_nfo_metadata("<movie><title>Only Title</title></movie>");
        assert_eq!(meta.title.as_deref(), Some("Only Title"));
        assert_eq!(meta.original_title, None);
        assert_eq!(meta.year, None);
        assert_eq!(meta.rating, None);
        assert_eq!(meta.runtime_minutes, None);
        assert_eq!(meta.overview, None);
        assert_eq!(meta.genres, Vec::<String>::new());
        assert_eq!(meta.poster_ref, None);

        let blank = parse_nfo_metadata(
            "<movie><title>  </title><plot></plot><genre> </genre><genre>Drama</genre></movie>",
        );
        assert_eq!(blank.title, None);
        assert_eq!(blank.overview, None);
        assert_eq!(blank.genres, ["Drama"]);
    }

    #[test]
    fn parse_nfo_metadata_degrades_per_field_on_malformed_xml() {
        assert_eq!(parse_nfo_metadata(""), parse_nfo_metadata("not xml at all"));
        let meta = parse_nfo_metadata("<movie><title>Good</title><genre>Drama<rating>8.0</movie>");
        // Complete fields survive; unclosed ones are dropped, no panic.
        assert_eq!(meta.title.as_deref(), Some("Good"));
        assert_eq!(meta.genres, Vec::<String>::new());
        assert_eq!(meta.rating, None);
    }

    #[test]
    fn parse_nfo_metadata_year_falls_back_to_premiered_and_validates_range() {
        let from_premiered = parse_nfo_metadata("<movie><premiered>1999-03-04</premiered></movie>");
        assert_eq!(from_premiered.year, Some(1999));
        // Out-of-range <year> is ignored, then <premiered> applies.
        let invalid_year =
            parse_nfo_metadata("<movie><year>1899</year><premiered>2001-01-01</premiered></movie>");
        assert_eq!(invalid_year.year, Some(2001));
        let junk_year = parse_nfo_metadata("<movie><year>soon</year></movie>");
        assert_eq!(junk_year.year, None);
        let junk_premiered = parse_nfo_metadata("<movie><premiered>unknown</premiered></movie>");
        assert_eq!(junk_premiered.year, None);
    }

    #[test]
    fn parse_nfo_metadata_rating_accepts_plain_floats_only() {
        let rating_of = |text: &str| {
            parse_nfo_metadata(&format!("<movie><rating>{text}</rating></movie>")).rating
        };
        assert_eq!(rating_of("8.5"), Some(8.5));
        assert_eq!(rating_of(" 7 "), Some(7.0));
        assert_eq!(rating_of("85/100"), None);
        assert_eq!(rating_of("N/A"), None);
        assert_eq!(rating_of(""), None);
    }

    #[test]
    fn parse_nfo_metadata_outline_fallback_runtime_and_tag_boundaries() {
        let meta = parse_nfo_metadata(
            "<movie><outline>Short.</outline><runtime> 90 </runtime><titles>Wrong</titles></movie>",
        );
        assert_eq!(meta.overview.as_deref(), Some("Short."));
        assert_eq!(meta.runtime_minutes, Some(90));
        // <titles> must not be read as <title>.
        assert_eq!(meta.title, None);

        let junk_runtime = parse_nfo_metadata("<movie><runtime>90 min</runtime></movie>");
        assert_eq!(junk_runtime.runtime_minutes, None);
    }

    #[test]
    fn parse_nfo_metadata_unwraps_cdata_in_plot() {
        let meta =
            parse_nfo_metadata("<movie><plot><![CDATA[A <b>raw</b> &amp; plot]]></plot></movie>");
        assert_eq!(meta.overview.as_deref(), Some("A <b>raw</b> &amp; plot"));
    }

    #[test]
    fn read_nfo_text_caps_oversized_files() {
        let dir = tempfile::tempdir().expect("tempdir");
        let nfo = dir.path().join("big.nfo");
        let mut content = "<movie><!--".to_string();
        content.push_str(&"x".repeat(MAX_NFO_BYTES));
        content.push_str("--><title>Late Title</title></movie>");
        std::fs::write(&nfo, content).expect("nfo");
        let text = read_nfo_text(&nfo).expect("capped read");
        assert!(text.len() <= MAX_NFO_BYTES, "read must be capped");
        // Fields beyond the cap are simply absent, never a failure.
        assert_eq!(parse_nfo_metadata(&text).title, None);
    }
}
