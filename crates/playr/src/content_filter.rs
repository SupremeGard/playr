use crate::util::normalize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum BlockReason {
    Adult,
}

const ADULT_TOKENS: &[&str] = &[
    "porn",
    "porno",
    "pornography",
    "pornographic",
    "pornstar",
    "pornstars",
    "xxx",
    "nsfw",
    "hentai",
    "milf",
    "milfs",
    "gilf",
    "onlyfans",
    "bdsm",
    "escort",
    "escorts",
    "jav",
    "javhd",
    "pornhub",
    "xvideos",
    "xhamster",
    "brazzers",
    "bangbros",
    "realitykings",
    "creampie",
    "creampies",
    "cumshot",
    "cumshots",
    "blowjob",
    "blowjobs",
    "gangbang",
    "gangbangs",
    "dildo",
    "dildos",
    "strapon",
    "uncensored",
    "anal",
    "deepthroat",
    "handjob",
    "handjobs",
    "bukkake",
    "erotic",
    "nude",
    "naked",
    "sexual",
    "sexuality",
    "hardcore",
    "explicit",
];

const ADULT_PHRASES: &[&[&str]] = &[
    &["adult", "film"],
    &["adult", "films"],
    &["adult", "movie"],
    &["adult", "movies"],
    &["adult", "video"],
    &["adult", "videos"],
    &["adult", "actress"],
    &["adult", "actor"],
    &["adult", "entertainer"],
    &["adult", "entertainment"],
    &["adult", "performer"],
    &["adult", "performers"],
    &["adult", "star"],
    &["adult", "stars"],
    &["adult", "content"],
    &["adult", "cinema"],
    &["only", "fans"],
    &["sex", "tape"],
    &["sex", "tapes"],
    &["wicked", "pictures"],
];

const STRONG_SUBSTRINGS: &[&str] = &["porn", "hentai", "nsfw", "onlyfans"];

const SQUEEZED_BLOCK: &[&str] = &[
    "porn", "xxx", "hentai", "nsfw", "milf", "anal", "nude", "erotic",
];

const SPACED_STRONG: &[&str] = &["porn", "xxx", "nsfw", "hentai"];

fn leet_fold(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '0' => 'o',
            '1' | '!' => 'i',
            '3' => 'e',
            '4' | '@' => 'a',
            '5' | '$' => 's',
            '7' => 't',
            '8' => 'b',
            other => other,
        })
        .collect()
}

fn squeeze(token: &str) -> String {
    let mut out = String::with_capacity(token.len());
    let mut prev: Option<char> = None;
    for c in token.chars() {
        if prev != Some(c) {
            out.push(c);
        }
        prev = Some(c);
    }
    out
}

fn token_blocked(token: &str) -> bool {
    if ADULT_TOKENS.contains(&token) {
        return true;
    }
    if STRONG_SUBSTRINGS
        .iter()
        .any(|strong| token.contains(strong))
    {
        return true;
    }
    SQUEEZED_BLOCK.contains(&squeeze(token).as_str())
}

fn has_spaced_strong(tokens: &[&str]) -> bool {
    SPACED_STRONG.iter().any(|strong| {
        let len = strong.len();
        len > 0
            && tokens.len() >= len
            && tokens.windows(len).any(|window| {
                window.iter().all(|t| t.chars().count() == 1) && window.concat() == *strong
            })
    })
}

fn contains_blocked(normalized: &str) -> bool {
    let tokens: Vec<&str> = normalized.split_whitespace().collect();
    if tokens.iter().any(|token| token_blocked(token)) {
        return true;
    }
    if has_spaced_strong(&tokens) {
        return true;
    }
    ADULT_PHRASES.iter().any(|phrase| {
        !phrase.is_empty() && tokens.windows(phrase.len()).any(|window| window == *phrase)
    })
}

#[must_use]
pub(crate) fn blocked_reason(title: &str, _query: &str) -> Option<BlockReason> {
    contains_blocked(&normalize(&leet_fold(title))).then_some(BlockReason::Adult)
}

#[must_use]
pub(crate) fn is_blocked_for_query(title: &str, query: &str) -> bool {
    blocked_reason(title, query).is_some()
}

#[must_use]
pub(crate) fn blocked_for_texts(texts: &[&str]) -> Option<BlockReason> {
    texts.iter().find_map(|text| blocked_reason(text, ""))
}

#[cfg(test)]
mod tests;
