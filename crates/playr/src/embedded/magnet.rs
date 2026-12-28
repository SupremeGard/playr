use crate::error::{Error, Result};

/// Parsed magnet link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedMagnet {
    /// BitTorrent v1 infohash.
    pub infohash: String,
    /// Display name from the `dn` parameter, when present.
    pub name: Option<String>,
}

/// Parse a magnet link into its infohash and optional display name.
///
/// # Errors
///
/// Returns [`Error::InvalidMagnet`] when the link has no usable v1 infohash.
pub fn parse_magnet(magnet: &str) -> Result<ParsedMagnet> {
    #[cfg(feature = "embedded-torrent")]
    {
        let parsed = librqbit::Magnet::parse(magnet).map_err(|e| Error::InvalidMagnet {
            detail: e.to_string(),
        })?;
        let infohash = parsed
            .as_id20()
            .map(|hash| hash.as_string())
            .ok_or_else(|| Error::InvalidMagnet {
                detail: "magnet link has no BitTorrent v1 infohash".to_string(),
            })?;
        Ok(ParsedMagnet {
            infohash,
            name: parsed.name,
        })
    }
    #[cfg(not(feature = "embedded-torrent"))]
    {
        fallback::parse_magnet(magnet)
    }
}

#[cfg(any(not(feature = "embedded-torrent"), test))]
mod fallback {
    use std::borrow::Cow;

    use super::{Error, ParsedMagnet, Result};

    const ID20_BYTES: usize = 20;
    const ID20_HEX_LEN: usize = ID20_BYTES * 2;
    const ID20_BASE32_LEN: usize = (ID20_BYTES / 5) * 8;
    const ID32_BYTES: usize = 32;
    const ID32_HEX_LEN: usize = ID32_BYTES * 2;
    const HEX_DIGITS: &[u8; 16] = b"0123456789abcdef";

    enum XtHash {
        V1(String),
        V2,
    }

    pub(super) fn parse_magnet(magnet: &str) -> Result<ParsedMagnet> {
        if magnet.len() == ID20_HEX_LEN
            && let Some(infohash) = parse_id20(magnet)
        {
            return Ok(ParsedMagnet {
                infohash,
                name: None,
            });
        }
        let cleaned = clean_url_input(magnet);
        let query = magnet_query(&cleaned)?;
        let mut v1_infohash = None;
        let mut infohash_found = false;
        let mut name = None;
        for (key, value) in query_pairs(query) {
            match key.as_str() {
                "xt" => match parse_xt(&value)? {
                    XtHash::V1(hash) => {
                        v1_infohash = Some(hash);
                        infohash_found = true;
                    }
                    XtHash::V2 => infohash_found = true,
                },
                "dn" if !value.is_empty() => name = Some(value),
                _ => {}
            }
        }
        if !infohash_found {
            return Err(invalid_magnet("magnet link has no infohash"));
        }
        let Some(infohash) = v1_infohash else {
            return Err(invalid_magnet("magnet link has no BitTorrent v1 infohash"));
        };
        Ok(ParsedMagnet { infohash, name })
    }

    fn parse_xt(value: &str) -> Result<XtHash> {
        if let Some(hash) = value.strip_prefix("urn:btih:") {
            let Some(infohash) = parse_id20(hash) else {
                return Err(invalid_magnet("invalid BitTorrent v1 infohash in xt"));
            };
            return Ok(XtHash::V1(infohash));
        }
        if let Some(hash) = value.strip_prefix("urn:btmh:1220") {
            if !is_valid_id32_hex(hash) {
                return Err(invalid_magnet("invalid BitTorrent v2 infohash in xt"));
            }
            return Ok(XtHash::V2);
        }
        Err(invalid_magnet("expected xt to start with btih or btmh"))
    }

    fn clean_url_input(input: &str) -> Cow<'_, str> {
        let trimmed = input.trim_matches(|c: char| c <= ' ');
        if !trimmed
            .bytes()
            .any(|byte| matches!(byte, b'\t' | b'\n' | b'\r'))
        {
            return Cow::Borrowed(trimmed);
        }
        let cleaned = trimmed
            .chars()
            .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
            .collect();
        Cow::Owned(cleaned)
    }

    fn magnet_query(magnet: &str) -> Result<&str> {
        let (scheme, rest) = magnet
            .split_once(':')
            .ok_or_else(|| invalid_magnet("magnet link must be a valid URL"))?;
        if !scheme.eq_ignore_ascii_case("magnet") {
            return Err(invalid_magnet("expected scheme magnet"));
        }
        let before_fragment = rest.split_once('#').map_or(rest, |(before, _)| before);
        before_fragment
            .split_once('?')
            .map(|(_, query)| query)
            .ok_or_else(|| invalid_magnet("magnet link has no query"))
    }

    fn query_pairs(query: &str) -> impl Iterator<Item = (String, String)> + '_ {
        query
            .split('&')
            .filter(|pair| !pair.is_empty())
            .map(|pair| {
                let (raw_key, raw_value) = pair.split_once('=').unwrap_or((pair, ""));
                (
                    decode_query_component(raw_key),
                    decode_query_component(raw_value),
                )
            })
    }

    fn decode_query_component(raw: &str) -> String {
        let bytes = raw.as_bytes();
        let mut decoded = Vec::with_capacity(bytes.len());
        let mut index = 0;
        while let Some(&byte) = bytes.get(index) {
            match byte {
                b'+' => {
                    decoded.push(b' ');
                    index += 1;
                }
                b'%' => {
                    if let Some(value) = percent_escape(bytes, index + 1) {
                        decoded.push(value);
                        index += 3;
                    } else {
                        decoded.push(byte);
                        index += 1;
                    }
                }
                _ => {
                    decoded.push(byte);
                    index += 1;
                }
            }
        }
        String::from_utf8_lossy(&decoded).into_owned()
    }

    fn percent_escape(bytes: &[u8], start: usize) -> Option<u8> {
        let high = hex_digit(*bytes.get(start)?)?;
        let low = hex_digit(*bytes.get(start.checked_add(1)?)?)?;
        Some((high << 4) | low)
    }

    fn parse_id20(input: &str) -> Option<String> {
        if input.len() == ID20_HEX_LEN {
            let mut bytes = [0u8; ID20_BYTES];
            if !decode_hex(input, &mut bytes) {
                return None;
            }
            return Some(encode_hex(&bytes));
        }
        if input.len() == ID20_BASE32_LEN {
            return decode_base32_id20(input).map(|bytes| encode_hex(&bytes));
        }
        None
    }

    fn is_valid_id32_hex(input: &str) -> bool {
        if input.len() != ID32_HEX_LEN {
            return false;
        }
        let mut bytes = [0u8; ID32_BYTES];
        decode_hex(input, &mut bytes)
    }

    fn decode_hex(input: &str, out: &mut [u8]) -> bool {
        if input.len() != out.len().saturating_mul(2) {
            return false;
        }
        let (pairs, remainder) = input.as_bytes().as_chunks::<2>();
        if !remainder.is_empty() {
            return false;
        }
        for (pair, slot) in pairs.iter().zip(out.iter_mut()) {
            let [high_byte, low_byte] = *pair;
            let Some(high) = hex_digit(high_byte) else {
                return false;
            };
            let Some(low) = hex_digit(low_byte) else {
                return false;
            };
            *slot = (high << 4) | low;
        }
        true
    }

    fn decode_base32_id20(input: &str) -> Option<[u8; ID20_BYTES]> {
        if input.len() != ID20_BASE32_LEN {
            return None;
        }
        let mut output = [0u8; ID20_BYTES];
        let mut accumulator: u32 = 0;
        let mut buffered_bits: u32 = 0;
        let mut output_index = 0usize;
        for byte in input.bytes() {
            let value = match byte {
                b'A'..=b'Z' => u32::from(byte - b'A'),
                b'2'..=b'7' => u32::from(byte - b'2' + 26),
                _ => return None,
            };
            accumulator = (accumulator << 5) | value;
            buffered_bits += 5;
            if buffered_bits >= 8 {
                buffered_bits -= 8;
                let slot = output.get_mut(output_index)?;
                let decoded = (accumulator >> buffered_bits) & 0xff;
                *slot = u8::try_from(decoded).ok()?;
                output_index += 1;
            }
            accumulator &= if buffered_bits == 0 {
                0
            } else {
                (1u32 << buffered_bits) - 1
            };
        }
        if buffered_bits != 0 || output_index != ID20_BYTES {
            return None;
        }
        Some(output)
    }

    const fn hex_digit(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }

    fn encode_hex(bytes: &[u8]) -> String {
        let mut output = String::with_capacity(bytes.len() * 2);
        for &byte in bytes {
            for nibble in [byte >> 4, byte & 0x0f] {
                let digit = HEX_DIGITS.get(usize::from(nibble)).copied().unwrap_or(b'0');
                output.push(char::from(digit));
            }
        }
        output
    }

    fn invalid_magnet(detail: &str) -> Error {
        Error::InvalidMagnet {
            detail: detail.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn magnet_parsing_extracts_infohash_and_name() {
        let parsed =
            parse_magnet("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Sintel")
                .expect("valid magnet");
        assert_eq!(parsed.infohash, "a779fa758f2229586eebc2e5960eb32fe5659596");
        assert_eq!(parsed.name.as_deref(), Some("Sintel"));

        let invalid = parse_magnet("magnet:?xt=urn:btih:deadbeef");
        assert!(
            matches!(invalid, Err(Error::InvalidMagnet { .. })),
            "{invalid:?}"
        );
        let missing = parse_magnet("magnet:?dn=Sintel");
        assert!(
            matches!(missing, Err(Error::InvalidMagnet { .. })),
            "{missing:?}"
        );
    }

    #[cfg(not(feature = "embedded-torrent"))]
    #[test]
    fn fallback_accepts_bare_hex_infohash() {
        let parsed = parse_magnet("A779FA758F2229586EEBC2E5960EB32FE5659596")
            .expect("bare 40-char hex hash");
        assert_eq!(parsed.infohash, "a779fa758f2229586eebc2e5960eb32fe5659596");
        assert_eq!(parsed.name, None);
    }

    #[cfg(not(feature = "embedded-torrent"))]
    #[test]
    fn fallback_normalizes_base32_and_uppercase_hex() {
        let base32 = parse_magnet("magnet:?xt=urn:btih:Z7QRDHYSJCA4U4HXGBXTFYUSDFGIRQMV")
            .expect("base32 infohash");
        assert_eq!(base32.infohash, "cfe1119f124881ca70f7306f32e292194c88c195");

        let upper = parse_magnet("magnet:?xt=urn:btih:A779FA758F2229586EEBC2E5960EB32FE5659596")
            .expect("uppercase hex infohash");
        assert_eq!(upper.infohash, "a779fa758f2229586eebc2e5960eb32fe5659596");
    }

    #[cfg(not(feature = "embedded-torrent"))]
    #[test]
    fn fallback_decodes_dn_percent_and_plus() {
        let parsed = parse_magnet(
            "magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Hello+World%20%2B%2F%28Test%29",
        )
        .expect("valid magnet");
        assert_eq!(parsed.name.as_deref(), Some("Hello World +/(Test)"));
    }

    #[cfg(not(feature = "embedded-torrent"))]
    #[test]
    fn fallback_dn_uses_last_non_empty_value() {
        let hex = "a779fa758f2229586eebc2e5960eb32fe5659596";
        let cases = [
            (format!("magnet:?xt=urn:btih:{hex}"), None),
            (format!("magnet:?xt=urn:btih:{hex}&dn="), None),
            (
                format!("magnet:?xt=urn:btih:{hex}&dn=First&dn=&dn=Second&dn="),
                Some("Second"),
            ),
            (
                format!("magnet:?dn=First&xt=urn:btih:{hex}&dn=Second"),
                Some("Second"),
            ),
        ];
        for (input, expected) in cases {
            let parsed = parse_magnet(&input).expect("valid magnet");
            assert_eq!(parsed.name.as_deref(), expected, "input {input:?}");
        }
    }

    #[cfg(not(feature = "embedded-torrent"))]
    #[test]
    fn fallback_rejects_invalid_or_unknown_xt() {
        let hex = "a779fa758f2229586eebc2e5960eb32fe5659596";
        let cases = [
            "magnet:?xt=urn:btih:deadbeef".to_string(),
            format!("magnet:?xt=urn:sha1:{hex}"),
            format!("magnet:?xt=urn:btih:{hex}&xt=urn:unknown:value"),
            "magnet:?xt=urn:btih:z7qrdhysjca4u4hxgbxtfyusdfgirqmv".to_string(),
            "magnet:?xt=urn:btmh:1220not-a-valid-v2-hash".to_string(),
        ];
        for input in cases {
            let parsed = parse_magnet(&input);
            assert!(
                matches!(parsed, Err(Error::InvalidMagnet { .. })),
                "input {input:?}: {parsed:?}"
            );
        }
    }

    #[cfg(not(feature = "embedded-torrent"))]
    #[test]
    fn fallback_rejects_v2_only_magnet() {
        let parsed = parse_magnet(
            "magnet:?xt=urn:btmh:1220caf1e1c30e81cb361b9ee167c4aa64228a7fa4fa9f6105232b28ad099f3a302e",
        );
        assert!(
            matches!(parsed, Err(Error::InvalidMagnet { .. })),
            "{parsed:?}"
        );

        let hybrid = parse_magnet(
            "magnet:?xt=urn:btmh:1220caf1e1c30e81cb361b9ee167c4aa64228a7fa4fa9f6105232b28ad099f3a302e&xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596&dn=Hybrid",
        )
        .expect("hybrid magnet");
        assert_eq!(hybrid.infohash, "a779fa758f2229586eebc2e5960eb32fe5659596");
        assert_eq!(hybrid.name.as_deref(), Some("Hybrid"));
    }

    #[cfg(all(test, feature = "embedded-torrent"))]
    #[test]
    fn fallback_matches_librqbit_parser_on_corpus() {
        let hex = "a779fa758f2229586eebc2e5960eb32fe5659596";
        let hex_upper = "A779FA758F2229586EEBC2E5960EB32FE5659596";
        let other = "cfe1119f124881ca70f7306f32e292194c88c195";
        let base32 = "Z7QRDHYSJCA4U4HXGBXTFYUSDFGIRQMV";
        let v2 = "caf1e1c30e81cb361b9ee167c4aa64228a7fa4fa9f6105232b28ad099f3a302e";
        let corpus = [
            hex.to_string(),
            hex_upper.to_string(),
            base32.to_string(),
            format!("magnet:?xt=urn:btih:{hex}"),
            format!("magnet:?xt=urn:btih:{hex_upper}"),
            format!("magnet:?xt=urn:btih:{base32}"),
            format!("magnet:?xt=urn:btih:{other}"),
            format!("MAGNET:?xt=urn:btih:{hex}"),
            format!("magnet:?xt=urn:btih:{hex}&dn=Hello+World%20%2B%2F"),
            format!(
                "magnet:?xt=urn:btih:{hex}&dn=%D0%92%D0%BE%D0%B9%D0%BD%D0%B0+%D1%84%D0%B8%D0%BB%D1%8C%D0%BC"
            ),
            format!("magnet:?xt=urn:btih:{hex}&dn=bad%FFname"),
            format!("magnet:?xt=urn:btih:{hex}&dn=Hello%ZZWorld"),
            format!("magnet:?xt=urn:btih:{hex}&dn="),
            format!("magnet:?xt=urn:btih:{hex}&dn=First&dn=&dn=Second&dn="),
            format!("magnet:?xt=urn%3Abtih%3A{hex}&%64%6E=Encoded+Name"),
            format!("magnet:?xt=urn:btih:{hex}&tr=udp%3A%2F%2Ftracker&so=0-2,4,junk&unknown=value"),
            format!("magnet:?xt=urn:btih:{hex}&xt=urn:btih:{other}&dn=Last"),
            format!("magnet:?xt=urn:btih:{other}&xt=urn:btih:{hex}&dn=Last"),
            format!("magnet:?xt=urn:btih:{hex}&xt="),
            format!("magnet:?xt=&xt=urn:btih:{hex}"),
            format!("magnet:?xt=urn:btih:{hex}&xt=urn:btih:deadbeef"),
            format!("magnet:?xt=urn:btmh:1220{v2}&xt=urn:btih:{hex}&dn=Hybrid"),
            format!("magnet:?xt=urn:btih:{hex}&xt=urn:btmh:1220{v2}&dn=Hybrid"),
            format!("magnet:?xt=urn:btmh:1220{v2}"),
            "magnet:?xt=urn:btmh:1220not-a-valid-v2-hash".to_string(),
            "magnet:?xt=urn:btih:deadbeef".to_string(),
            format!("magnet:?xt=urn:sha1:{hex}"),
            format!("magnet:?xt=urn:btih:{hex}&xt=urn:unknown:value"),
            format!("magnet:?xt=urn:unknown:value&xt=urn:btih:{hex}"),
            "magnet:?xt=urn:btih:ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ".to_string(),
            format!("magnet:?xt=urn:btih:{}", base32.to_ascii_lowercase()),
            "magnet:?dn=Sintel".to_string(),
            "magnet:".to_string(),
            format!("magnet:?xt=urn:btih:{hex}#fragment"),
            format!("magnet:?xt=urn:btih:{hex}&dn=Foo#Bar&dn=Baz"),
            format!("magnet:#fragment?xt=urn:btih:{hex}"),
            format!("https://example.com/?xt=urn:btih:{hex}"),
            "not a magnet link".to_string(),
            format!(" {hex} "),
            format!("  magnet:?xt=urn:btih:{hex}  "),
            format!("magnet:?xt=urn:btih:{hex}&dn=Tab\tName"),
        ];

        for input in &corpus {
            let engine = parse_magnet(input);
            let fallback = super::fallback::parse_magnet(input);
            match (engine, fallback) {
                (Ok(expected), Ok(actual)) => {
                    assert_eq!(actual, expected, "input {input:?}");
                }
                (Err(engine_error), Err(fallback_error)) => {
                    assert!(
                        matches!(engine_error, Error::InvalidMagnet { .. }),
                        "input {input:?}: {engine_error:?}"
                    );
                    assert!(
                        matches!(fallback_error, Error::InvalidMagnet { .. }),
                        "input {input:?}: {fallback_error:?}"
                    );
                }
                (engine, fallback) => {
                    panic!(
                        "parser mismatch for {input:?}: engine={engine:?}, fallback={fallback:?}"
                    );
                }
            }
        }
    }
}
