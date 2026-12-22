#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EntityPolicy {
    decode_nbsp: bool,
    reject_nul: bool,
    max_entity_len: Option<usize>,
}

impl EntityPolicy {
    pub(crate) const CUE_TEXT: Self = Self {
        decode_nbsp: true,
        reject_nul: false,
        max_entity_len: None,
    };

    pub(crate) const XML_TEXT: Self = Self {
        decode_nbsp: false,
        reject_nul: true,
        max_entity_len: Some(10),
    };
}

pub(crate) fn unescape_entities(raw: &str, policy: EntityPolicy) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        let decoded = after
            .find(';')
            .filter(|end| policy.max_entity_len.is_none_or(|max_len| *end <= max_len))
            .and_then(|end| decode_entity(&after[..end], policy).map(|ch| (ch, end)));
        if let Some((ch, end)) = decoded {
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

fn decode_entity(entity: &str, policy: EntityPolicy) -> Option<char> {
    let named = match entity {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" if policy.decode_nbsp => Some(' '),
        _ => None,
    };
    if let Some(ch) = named {
        return Some(ch);
    }
    let value = entity
        .strip_prefix("#x")
        .or_else(|| entity.strip_prefix("#X"))
        .map_or_else(
            || {
                entity
                    .strip_prefix('#')
                    .and_then(|num| num.parse::<u32>().ok())
            },
            |num| u32::from_str_radix(num, 16).ok(),
        )?;
    if policy.reject_nul && value == 0 {
        return None;
    }
    char::from_u32(value)
}

#[cfg(test)]
mod tests {
    use super::{EntityPolicy, unescape_entities};

    const POLICIES: [EntityPolicy; 2] = [EntityPolicy::CUE_TEXT, EntityPolicy::XML_TEXT];

    #[test]
    fn named_entities_decode_for_both_policies_except_nbsp_in_xml() {
        for policy in POLICIES {
            assert_eq!(
                unescape_entities("&amp;&lt;&gt;&quot;&apos;", policy),
                "&<>\"'",
                "{policy:?}"
            );
        }
        assert_eq!(unescape_entities("x&nbsp;y", EntityPolicy::CUE_TEXT), "x y");
        assert_eq!(
            unescape_entities("x&nbsp;y", EntityPolicy::XML_TEXT),
            "x&nbsp;y"
        );
    }

    #[test]
    fn decimal_and_hex_numeric_references_decode_for_both_policies() {
        for policy in POLICIES {
            assert_eq!(
                unescape_entities("&#65;&#x42;&#X43;&#x1F600;", policy),
                "ABC\u{1F600}",
                "{policy:?}"
            );
        }
    }

    #[test]
    fn nul_numeric_references_decode_only_for_cue_text() {
        assert_eq!(
            unescape_entities("&#0;&#x0;&#X0;", EntityPolicy::CUE_TEXT),
            "\0\0\0"
        );
        assert_eq!(
            unescape_entities("&#0;&#x0;&#X0;", EntityPolicy::XML_TEXT),
            "&#0;&#x0;&#X0;"
        );
    }

    #[test]
    fn invalid_scalars_stay_literal_for_both_policies() {
        for policy in POLICIES {
            let input = "&#xD800;&#55296;&#1114112;&#x110000;&#999999999999999;";
            assert_eq!(unescape_entities(input, policy), input, "{policy:?}");
        }
    }

    #[test]
    fn xml_entity_length_cap_applies_at_semicolon_index_ten() {
        let at_boundary = "&#000000065;&#x00000041;";
        let over_boundary = "&#0000000065;&#x000000041;";
        assert_eq!(unescape_entities(at_boundary, EntityPolicy::XML_TEXT), "AA");
        assert_eq!(
            unescape_entities(over_boundary, EntityPolicy::XML_TEXT),
            over_boundary
        );
        assert_eq!(
            unescape_entities(over_boundary, EntityPolicy::CUE_TEXT),
            "AA"
        );
        assert_eq!(
            unescape_entities("&#0000000065;", EntityPolicy::CUE_TEXT),
            "A"
        );
    }

    #[test]
    fn malformed_unknown_and_missing_semicolons_stay_literal() {
        for policy in POLICIES {
            for (input, expected) in [
                ("&bogus;", "&bogus;"),
                ("&#;", "&#;"),
                ("&#x;", "&#x;"),
                ("&#z;", "&#z;"),
                ("&amp", "&amp"),
                ("&amp &lt;", "&amp <"),
            ] {
                assert_eq!(
                    unescape_entities(input, policy),
                    expected,
                    "{policy:?} input: {input:?}"
                );
            }
        }
    }

    #[test]
    fn consecutive_ampersands_single_progress_no_double_decode_and_plain_text() {
        for policy in POLICIES {
            assert_eq!(unescape_entities("&&amp;", policy), "&&", "{policy:?}");
            assert_eq!(unescape_entities("&amp;lt;", policy), "&lt;", "{policy:?}");
            assert_eq!(
                unescape_entities("&amp;nbsp;", policy),
                "&nbsp;",
                "{policy:?}"
            );
            assert_eq!(unescape_entities("&", policy), "&", "{policy:?}");
            assert_eq!(unescape_entities("a&b", policy), "a&b", "{policy:?}");
            assert_eq!(
                unescape_entities("plain text", policy),
                "plain text",
                "{policy:?}"
            );
        }
    }
}
