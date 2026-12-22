use super::super::display_title::clean_display_title;
use playr::backend::release::{four_digit_year, title_tokens, token_key};
use playr::backend::search::{Hit, HitSource};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TitleMatchKey {
    normalized: String,
    folded_initialisms: String,
    elided: String,
    title_qualifier: Option<u32>,
    trailing_numbers: Vec<u32>,
}

fn elide_punctuation(text: &str) -> String {
    text.chars()
        .filter(|ch| !matches!(ch, '\'' | '’' | '-'))
        .collect()
}

fn is_wrapped_release_year(raw: &str, start: usize, end: usize) -> bool {
    let before = raw[..start].trim_end();
    let after = raw[end..].trim_start();
    (before.ends_with('(') && after.starts_with(')'))
        || (before.ends_with('[') && after.starts_with(']'))
        || (before.ends_with('{') && after.starts_with('}'))
}

fn title_number_context(raw: &str) -> (Option<u32>, Vec<u32>) {
    let tokens = title_tokens(raw);
    let mut numbers = Vec::new();
    let mut last_number_index = None;
    let mut last_number_wrapped = false;
    for (index, token) in tokens.iter().enumerate() {
        let key = token_key(token.text);
        if key.is_empty() {
            continue;
        }
        if index == 0 {
            continue;
        }
        if let Some(value) = four_digit_year(&key) {
            numbers.push(value);
            last_number_index = Some(index);
            last_number_wrapped = is_wrapped_release_year(raw, token.start, token.end);
        }
    }
    let Some(last_index) = last_number_index else {
        return (None, numbers);
    };
    let has_tail_after_last = tokens[last_index + 1..]
        .iter()
        .any(|token| token.text.chars().any(char::is_alphanumeric));
    let qualifier = if numbers.len() >= 2 {
        numbers.get(numbers.len() - 2).copied()
    } else if last_number_wrapped || has_tail_after_last {
        None
    } else {
        numbers.first().copied()
    };
    (qualifier, numbers)
}

fn fold_initialisms(normalized: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut initials = String::new();
    for word in normalized.split_whitespace() {
        let is_initial = word.chars().count() == 1 && word.chars().all(char::is_alphabetic);
        if is_initial {
            initials.push_str(word);
        } else {
            if !initials.is_empty() {
                words.push(std::mem::take(&mut initials));
            }
            words.push(word.to_string());
        }
    }
    if !initials.is_empty() {
        words.push(initials);
    }
    words.join(" ")
}

fn strip_complete_title_suffix(cleaned: &str) -> &str {
    let lower = cleaned.to_ascii_lowercase();
    for suffix in [
        "the complete series",
        "complete series",
        "complete collection",
        "all seasons",
        "entire series",
    ] {
        if lower.ends_with(suffix) {
            return cleaned[..cleaned.len() - suffix.len()].trim_end();
        }
    }
    cleaned
}

pub(super) fn title_match_key(raw: &str) -> Option<TitleMatchKey> {
    let cleaned = clean_display_title(raw);
    let cleaned = strip_complete_title_suffix(&cleaned);
    let normalized = playr::backend::normalize(cleaned);
    if normalized.is_empty() {
        return None;
    }
    let elided = playr::backend::normalize(&elide_punctuation(cleaned));
    let (title_qualifier, trailing_numbers) = title_number_context(raw);
    Some(TitleMatchKey {
        folded_initialisms: fold_initialisms(&normalized),
        normalized,
        elided,
        title_qualifier,
        trailing_numbers,
    })
}

fn title_keys_match(wanted: &TitleMatchKey, candidate: &TitleMatchKey) -> bool {
    let base_matches = wanted.normalized == candidate.normalized
        || wanted.folded_initialisms == candidate.folded_initialisms
        || (!wanted.elided.is_empty() && wanted.elided == candidate.elided);
    if !base_matches {
        return false;
    }
    wanted.title_qualifier.map_or_else(
        || candidate.title_qualifier.is_none(),
        |qualifier| candidate.trailing_numbers.contains(&qualifier),
    )
}

fn magnet_dn_matches(magnet: &str, wanted: &TitleMatchKey) -> bool {
    let Ok(parsed) = playr::backend::embedded::parse_magnet(magnet) else {
        return true;
    };
    let Some(name) = parsed
        .name
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
    else {
        return true;
    };
    title_match_key(name).is_some_and(|candidate| title_keys_match(wanted, &candidate))
}

pub(super) fn hit_matches_title(hit: &Hit, wanted: &TitleMatchKey) -> bool {
    let Some(title) = title_match_key(&hit.title) else {
        return false;
    };
    if !title_keys_match(wanted, &title) {
        return false;
    }
    match &hit.source {
        HitSource::Magnet { magnet, .. } => magnet_dn_matches(magnet, wanted),
        _ => true,
    }
}

pub(super) fn magnet_matches_request_title(magnet: &str, query: &str) -> bool {
    title_match_key(query).is_some_and(|wanted| magnet_dn_matches(magnet, &wanted))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(left: &str, right: &str) -> bool {
        match (title_match_key(left), title_match_key(right)) {
            (Some(wanted), Some(candidate)) => title_keys_match(&wanted, &candidate),
            _ => false,
        }
    }

    #[test]
    fn title_tokens_keep_unicode_spans_and_year_boundaries() {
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
        assert_eq!(four_digit_year("1899"), None);
        assert_eq!(four_digit_year("1900"), Some(1900));
        assert_eq!(four_digit_year("2099"), Some(2099));
        assert_eq!(four_digit_year("2100"), None);
        assert_eq!(four_digit_year("202"), None);
        assert_eq!(four_digit_year("20a1"), None);
    }

    #[test]
    fn elided_apostrophe_and_hyphen_title_variants_match() {
        assert!(matches(
            "Schitt's Creek",
            "Schitts.Creek.S01E01.1080p.WEB-DL"
        ));
        assert!(matches(
            "Schitt’s Creek",
            "Schitt's.Creek.S01E01.720p.WEB-DL"
        ));
        assert!(matches("Spider-Man", "Spiderman.2002.1080p.BluRay"));
        assert!(matches(
            "Spider-Man: No Way Home",
            "Spider.Man.No.Way.Home.2021.1080p"
        ));
        assert!(!matches("Schitt's Creek", "Schitts Creek News"));
        assert!(!matches("Spider-Man", "Spider Man Villain"));
    }

    fn test_hit(title: &str, source: HitSource) -> Hit {
        Hit {
            title: title.to_string(),
            year: None,
            downloads: 0,
            seeds: 0,
            quality: None,
            season: None,
            episode: None,
            episode_end: None,
            is_pack: false,
            source_name: None,
            source,
        }
    }

    #[test]
    fn parenthesized_release_years_match_plain_requests_in_titles_and_magnet_dn() {
        assert!(matches(
            "Spider-Man: No Way Home",
            "Spider-Man: No Way Home (2021)"
        ));
        assert!(matches(
            "Spider-Man: No Way Home",
            "Spider-Man: No Way Home (2021) 1080p"
        ));
        assert!(matches("Dune Part Two", "Dune: Part Two (2024)"));
        assert!(matches("Dune Part Two", "Dune Part Two (2024)"));
        assert!(matches("Dune Part Two", "Dune Part Two [2024]"));
        assert!(!matches(
            "Spider-Man: No Way Home",
            "Spider-Man: No Way Home Villain (2021)"
        ));
        assert!(!matches("Dune Part Two", "Dune Part One (2024)"));

        let spider_magnet = format!(
            "magnet:?xt=urn:btih:{}&dn=Spider-Man%3A%20No%20Way%20Home%20%282021%29",
            "a".repeat(40)
        );
        let wanted = title_match_key("Spider-Man: No Way Home").expect("spider request key");
        assert!(
            magnet_matches_request_title(&spider_magnet, "Spider-Man: No Way Home"),
            "YTS-shaped parenthesized year magnet dn must match the plain request"
        );
        let spider_hit = test_hit(
            "Spider-Man: No Way Home",
            HitSource::Magnet {
                magnet: spider_magnet,
                engine: playr::backend::error::Engine::Yts,
            },
        );
        assert!(hit_matches_title(&spider_hit, &wanted));

        let dune_magnet = format!(
            "magnet:?xt=urn:btih:{}&dn=Dune%3A%20Part%20Two%20%282024%29",
            "b".repeat(40)
        );
        let dune_wanted = title_match_key("Dune Part Two").expect("dune request key");
        assert!(magnet_matches_request_title(&dune_magnet, "Dune Part Two"));
        let dune_yts = test_hit(
            "Dune: Part Two",
            HitSource::Magnet {
                magnet: dune_magnet,
                engine: playr::backend::error::Engine::Yts,
            },
        );
        assert!(hit_matches_title(&dune_yts, &dune_wanted));

        let dune_archive = test_hit(
            "Dune Part Two (2024)",
            HitSource::Archive {
                identifier: "dune-part-two-2024".to_string(),
            },
        );
        assert!(
            hit_matches_title(&dune_archive, &dune_wanted),
            "archive hit with parenthesized release year must match the plain request"
        );
    }

    #[test]
    fn numeric_title_qualifiers_stay_distinct_from_release_years() {
        assert!(matches(
            "Blade Runner 2049",
            "Blade Runner 2049 2017 1080p BluRay"
        ));
        assert!(matches(
            "Blade Runner 2049",
            "Blade.Runner.2049.2017.1080p.WEB-DL"
        ));
        assert!(matches("Blade Runner 2049", "Blade Runner 2049"));
        assert!(!matches(
            "Blade Runner 2049",
            "Blade Runner 1982 1080p BluRay"
        ));
        assert!(!matches("Blade Runner 2049", "Blade Runner 1080p BluRay"));
        assert!(matches("Blade Runner", "Blade Runner 1982 1080p BluRay"));
        assert!(matches("Blade Runner", "Blade Runner 1080p BluRay"));
        assert!(!matches(
            "Blade Runner",
            "Blade Runner 2049 2017 1080p BluRay"
        ));
        assert!(matches("Sintel", "Sintel.2010.1080p.WEBRip.x264-GROUP"));
        assert!(matches(
            "2001 A Space Odyssey",
            "2001.A.Space.Odyssey.1968.1080p"
        ));
    }
}
