/// A release-title token with its exact byte span in the source string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TitleToken<'a> {
    /// Token text slice.
    pub text: &'a str,
    /// Byte offset of the token start.
    pub start: usize,
    /// Byte offset one past the token end.
    pub end: usize,
}

const fn is_delimiter(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            '.' | '_' | '(' | ')' | '[' | ']' | '{' | '}' | '/' | '\\' | '|' | ',' | ';' | ':'
        )
}

/// Split a release title into delimiter-separated tokens with byte spans.
///
/// Delimiters are whitespace and `. _ ( ) [ ] { } / \ | , ; :`; spans index
/// into `raw` as UTF-8 byte offsets.
#[must_use]
pub fn title_tokens(raw: &str) -> Vec<TitleToken<'_>> {
    let mut tokens = Vec::new();
    let mut start: Option<usize> = None;
    let mut last_end = 0;
    for (index, ch) in raw.char_indices() {
        if is_delimiter(ch) {
            if let Some(token_start) = start.take() {
                tokens.push(TitleToken {
                    text: &raw[token_start..last_end],
                    start: token_start,
                    end: last_end,
                });
            }
        } else {
            if start.is_none() {
                start = Some(index);
            }
            last_end = index + ch.len_utf8();
        }
    }
    if let Some(token_start) = start {
        tokens.push(TitleToken {
            text: &raw[token_start..last_end],
            start: token_start,
            end: last_end,
        });
    }
    tokens
}

/// Keep ASCII alphanumeric characters from a token and lowercase them.
#[must_use]
pub fn token_key(token: &str) -> String {
    token
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|ch| ch.to_ascii_lowercase())
        .collect()
}

/// Return the year for a four-digit key within 1900..=2099.
#[must_use]
pub fn four_digit_year(key: &str) -> Option<u32> {
    if key.len() != 4 || !key.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let value = key.parse::<u32>().ok()?;
    (1900..=2099).contains(&value).then_some(value)
}

/// Return whether a token key is a known resolution or height marker.
#[must_use]
pub fn is_resolution_key(key: &str) -> bool {
    if matches!(key, "4k" | "uhd" | "8k") {
        return true;
    }
    key.strip_suffix('p').is_some_and(|height| {
        (3..=4).contains(&height.len()) && height.bytes().all(|byte| byte.is_ascii_digit())
    })
}

#[cfg(test)]
mod tests {
    use super::{four_digit_year, is_resolution_key, title_tokens, token_key};

    #[test]
    fn title_tokens_split_delimiters_and_keep_exact_spans() {
        let raw = "  Breaking.Bad_(S01E02) [1080p]/WEB-DL| {x264},;:  ";
        let tokens = title_tokens(raw);
        let texts: Vec<&str> = tokens.iter().map(|token| token.text).collect();
        assert_eq!(
            texts,
            ["Breaking", "Bad", "S01E02", "1080p", "WEB-DL", "x264"]
        );
        for token in &tokens {
            assert_eq!(&raw[token.start..token.end], token.text);
        }
        assert_eq!((tokens[0].start, tokens[0].end), (2, 10));
        assert_eq!((tokens[2].start, tokens[2].end), (16, 22));
    }

    #[test]
    fn title_tokens_handle_empty_and_only_delimiters() {
        assert_eq!(title_tokens("").len(), 0);
        assert_eq!(title_tokens(" ._()[]{}/\\|,;:\t\n").len(), 0);
        let leading = title_tokens("..Title");
        assert_eq!(leading.len(), 1);
        assert_eq!(
            (leading[0].text, leading[0].start, leading[0].end),
            ("Title", 2, 7)
        );
        let trailing = title_tokens("Title..");
        assert_eq!(trailing.len(), 1);
        assert_eq!(
            (trailing[0].text, trailing[0].start, trailing[0].end),
            ("Title", 0, 5)
        );
    }

    #[test]
    fn title_tokens_preserve_unicode_byte_spans() {
        let raw = "Amélie.(1999) 1080p";
        let tokens = title_tokens(raw);
        let texts: Vec<&str> = tokens.iter().map(|token| token.text).collect();
        assert_eq!(texts, ["Amélie", "1999", "1080p"]);
        assert_eq!((tokens[0].start, tokens[0].end), (0, "Amélie".len()));
        assert_eq!(
            (
                &raw[tokens[1].start..tokens[1].end],
                tokens[1].start,
                tokens[1].end
            ),
            ("1999", 9, 13)
        );
    }

    #[test]
    fn token_key_keeps_ascii_alphanumerics_lowercased() {
        assert_eq!(token_key("S01E02"), "s01e02");
        assert_eq!(token_key("WEB-DL"), "webdl");
        assert_eq!(token_key("4K_UHD"), "4kuhd");
        assert_eq!(token_key("Amélie"), "amlie");
        assert_eq!(token_key("---"), "");
    }

    #[test]
    fn four_digit_year_bounds_are_inclusive_1900_to_2099() {
        assert_eq!(four_digit_year("1899"), None);
        assert_eq!(four_digit_year("1900"), Some(1900));
        assert_eq!(four_digit_year("2099"), Some(2099));
        assert_eq!(four_digit_year("2100"), None);
        assert_eq!(four_digit_year("202"), None);
        assert_eq!(four_digit_year("20a1"), None);
    }

    #[test]
    fn resolution_keys_match_known_labels_and_three_or_four_digit_heights() {
        for key in ["4k", "uhd", "8k", "1080p", "2160p", "999p", "000p"] {
            assert!(is_resolution_key(key), "expected resolution: {key}");
        }
        for key in ["10000p", "480i", "720", "99p", "p", ""] {
            assert!(!is_resolution_key(key), "expected non-resolution: {key}");
        }
    }
}
