#[must_use]
pub(crate) fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[must_use]
pub(crate) fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let keep = max_chars.saturating_sub(1);
    let mut out: String = text.chars().take(keep).collect();
    out.push('…');
    out
}

#[must_use]
pub(crate) fn collapse_and_truncate(text: &str, max_chars: usize) -> String {
    truncate_chars(&collapse_whitespace(text), max_chars)
}

#[must_use]
pub(crate) fn sanitize_control_text(raw: &str, max_chars: usize) -> String {
    raw.chars()
        .filter(|ch| !ch.is_control())
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_string()
}

#[must_use]
pub(crate) const fn plural<'a>(is_singular: bool, one: &'a str, many: &'a str) -> &'a str {
    if is_singular { one } else { many }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapse_whitespace_flattens_runs_and_trims_edges() {
        assert_eq!(collapse_whitespace("  a\n\t b   c "), "a b c");
        assert_eq!(collapse_whitespace("\r\n\t"), "");
    }

    #[test]
    fn truncate_chars_counts_scalars_and_appends_ellipsis() {
        assert_eq!(truncate_chars("short", 10), "short");
        assert_eq!(truncate_chars("0123456789abcdef", 8), "0123456…");
        assert_eq!(truncate_chars("ééééé", 4), "ééé…");
        assert_eq!(truncate_chars("日本語テスト", 4), "日本語…");
        assert_eq!(truncate_chars("😀ab", 2), "😀…");
    }

    #[test]
    fn truncate_chars_ellipsis_boundary_keeps_exact_budget() {
        assert_eq!(truncate_chars("abcd", 4), "abcd");
        assert_eq!(truncate_chars("abcde", 4), "abc…");
        assert_eq!(truncate_chars("abcde", 1), "…");
        assert_eq!(truncate_chars("abcde", 0), "…");
        assert_eq!(truncate_chars("", 0), "");
    }

    #[test]
    fn collapse_and_truncate_collapses_before_budgeting() {
        assert_eq!(collapse_and_truncate("  a\n b  ", 10), "a b");
        assert_eq!(collapse_and_truncate("0123456789abcdef", 8), "0123456…");
        assert_eq!(collapse_and_truncate("short", 10), "short");
    }

    #[test]
    fn sanitize_control_text_strips_controls_before_taking_and_trims() {
        assert_eq!(sanitize_control_text(" a\u{0000}b\tc\n", 10), "abc");
        assert_eq!(sanitize_control_text("ééé\u{0007}é", 4), "éééé");
        assert_eq!(sanitize_control_text("  ab cd", 4), "ab");
        assert_eq!(sanitize_control_text("abc\ndef", 4), "abcd");
    }

    #[test]
    fn plural_selects_one_or_many() {
        assert_eq!(plural(true, "episode", "episodes"), "episode");
        assert_eq!(plural(false, "episode", "episodes"), "episodes");
        assert_eq!(plural(true, "", "s"), "");
        assert_eq!(plural(false, "", "s"), "s");
    }
}
