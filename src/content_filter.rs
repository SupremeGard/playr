//! Safe-search filtering for title-search results — strict family-safe mode.
//!
//! Torrent indexes such as Knaben aggregate every tracker, adult ones
//! included, and their hits were previously never classified: a plain
//! title search could surface pornographic releases as "best matches".
//! This module classifies a result *title* (never the user's query) and
//! the engine drops blocked hits unless the caller opted in with
//! `allow_adult` (see [`crate::engine::SearchContext`]).
//!
//! Matching (all on text after leetspeak-folding + [`crate::util::normalize`],
//! so case, punctuation and release-name separators (`.`, `[`, …) never
//! matter):
//!
//! * WHOLE-TOKEN vocabulary ([`ADULT_TOKENS`]): single-word terms match
//!   only as whole normalized tokens. `sex` alone is still not a token,
//!   so "Sex and the City" passes, and substring safety holds for the
//!   non-strong terms: `porn` does not fire inside `scorned`/`cornwall`
//!   via this rule alone, `sex` does not fire inside `essex`/`middlesex`,
//!   and `anal` does not fire inside `analyst`. The vocabulary now also
//!   includes `erotic`, `nude`, `naked`, `sexual`, `sexuality`,
//!   `hardcore` and `explicit` as whole tokens (see trade-offs below).
//! * `adult` alone is not a block token (legitimate titles such as
//!   "Adult Swim" exist); only explicit phrases like "adult film" count
//!   ([`ADULT_PHRASES`], which now also includes "sex tape(s)").
//! * STRONG SUBSTRING rule: any token CONTAINING `porn`, `hentai`,
//!   `nsfw` or `onlyfans` as a substring blocks (`mypornsite`,
//!   `pornbox`, `pornhub`, …). This subsumes the old `porn`-prefix rule;
//!   adult brands build whole words out of these strings and no
//!   legitimate title word contains them (`cornwall` contains `corn`,
//!   not `porn`). `xxx` is deliberately NOT a substring term: it stays
//!   whole-token (plus squeezed, below), so `xxxtentacion` still passes
//!   even though the 2002 film *xXx* is blocked by its exact token.
//! * DE-OBFUSCATION, per token, before matching:
//!   - Leetspeak-fold the RAW title first (`0→o 1→i 3→e 4→a 5→s 7→t
//!     8→b $→s @→a !→i`), then normalize. (`$`/`@`/`!` would otherwise
//!     be folded to spaces by `normalize`.) So `p0rn`, `h3ntai` and
//!     `an4l` classify like their plain spellings.
//!   - Squeezed form: collapse runs of the same letter to one
//!     (`porrrn`→`porn`, `nuuude`→`nude`) and match against a small
//!     squeezed set derived from strong terms. `xxx` stays `xxx` in
//!     that set (its squeezed form would be `x`, which must not block
//!     "Plan X"); stretched `xxxx…` is therefore not caught here and
//!     is not required to be. False-positive guard: squeezing must not
//!     turn ordinary words into block terms — `assassin` squeezes to
//!     `asasin`, which hits nothing (tested).
//! * SPACED-OUT SPELLINGS: consecutive single-character tokens joining
//!   to a strong term (`p o r n`, `x x x`, `n s f w`, `h e n t a i`)
//!   block. Ordinary single-letter words are safe: `a`/`i` in "A.I."
//!   and a lone `x` in "Plan X" never join to a strong term.
//! * No query exemption: when the safe filter is on, a blocked title
//!   is hidden even if the user's query names the blocked term —
//!   searching `porn` returns no porn. To see such results the user
//!   disables the filter (`--allow-adult` / the Vistora setting).
//!
//! Strict-mode trade-offs (deliberate; the toggle/admin override is
//! the escape hatch): titles that merely *contain* the new whole
//! tokens are now blocked even when legitimate in context —
//! "Hardcore Henry" (block token `hardcore`), "Sex Tape" (2014 film,
//! block phrase `sex tape`), and any music/documentary release titled
//! or tagged e.g. "Explicit". The previous conservative design let
//! those through; strict family-safe mode accepts these false
//! positives in exchange for catching erotic/nude/hardcore/explicit
//! adult releases that the old list missed. `sex` alone, `sexy`,
//! `adult` alone and non-whole-token substrings of the non-strong
//! terms still pass, so "Sex and the City", "Adult Swim",
//! "Scorned", "Essex", "Middlesex" and "Cornwall" are unaffected.
//!
//! Pure string work over untrusted titles: no I/O, and it must never
//! panic (see the release parser, `crate::release`, for the same rule).

use crate::util::normalize;

/// Why a title-search hit is being kept out of the results.
///
/// Extensible by design: new categories (e.g. non-movie junk) can be
/// added as variants without changing the call sites, which only care
/// whether a reason exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum BlockReason {
    /// The title advertises pornographic/adult content.
    Adult,
}

/// Whole-token adult vocabulary: explicit pornography terms plus the
/// studio/site names that only exist for adult content (a legitimate
/// film title essentially never contains these as words).
///
/// Strict mode adds `erotic`, `nude`, `naked`, `sexual`, `sexuality`,
/// `hardcore` and `explicit` — accepting that e.g. a music documentary
/// titled "Explicit" or the film "Hardcore Henry" is blocked with the
/// filter on (disable the filter to reach those). Common plurals of
/// countable act terms are listed explicitly where cheap.
///
/// Deliberately absent: `sex` and `sexy` alone and `adult` alone —
/// all of which appear in legitimate titles ("Sex and the City",
/// "Adult Swim"). `sex` only matters inside the explicit phrases in
/// [`ADULT_PHRASES`] (`sex tape`).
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
    // Strict family-safe additions (whole token only).
    "erotic",
    "nude",
    "naked",
    "sexual",
    "sexuality",
    "hardcore",
    "explicit",
];

/// Multi-word adult phrases, matched as consecutive normalized tokens.
/// `adult` is only blocked in these explicit marketing phrases, so
/// "Adult Swim" and similar legitimate titles pass. `sex` is only
/// blocked in the `sex tape(s)` phrase: "Sex and the City" passes but
/// "Sex Tape" (2014) is hidden in strict mode.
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

/// Strong substrings: a token merely *containing* one of these blocks,
/// wherever it sits (`mypornsite`, `pornbox`, …), subsuming the old
/// `porn`-prefix rule. `xxx` is intentionally absent — it is a
/// whole-token (and squeezed-set) term only, so `xxxtentacion` passes.
const STRONG_SUBSTRINGS: &[&str] = &["porn", "hentai", "nsfw", "onlyfans"];

/// Squeezed forms of the strongest terms: a token whose squeezed form
/// (runs of one letter collapsed to one) equals an entry here blocks,
/// catching stretched spellings such as `porrrn` or `nuuude`. `xxx`
/// stays `xxx` verbatim per spec — a squeezed token is never `xxx`
/// (it collapses to `x`), so this entry is inert and the whole-token
/// rule governs `xxx`; crucially a lone `x` ("Plan X") must not block.
/// Guard: `assassin` squeezes to `asasin`, which is not in this set.
const SQUEEZED_BLOCK: &[&str] = &[
    "porn", "xxx", "hentai", "nsfw", "milf", "anal", "nude", "erotic",
];

/// Strong terms watched for in spaced-out spellings: consecutive
/// single-character tokens joining to one of these block (`p o r n`).
const SPACED_STRONG: &[&str] = &["porn", "xxx", "nsfw", "hentai"];

/// Fold leetspeak characters to their letter lookalikes on the RAW
/// text, before [`normalize`] would turn `$`/`@`/`!` into spaces.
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

/// Collapse runs of the same character to a single character
/// (`porrrn`→`porn`, `nuuude`→`nude`, `assassin`→`asasin`).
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

/// Whether a single normalized token is blocked on its own: a listed
/// whole token, a token containing a strong substring (covers the
/// `porn` prefix: `pornbox`, `mypornsite`, …), or a token whose
/// squeezed form is a squeezed-block term (`porrrn`, `nuuude`, …).
/// Non-strong terms (`anal`, `erotic`, `sexual`, …) stay whole-token
/// only here, so `analyst`/`scorned`/`essex` still pass.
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

/// Whether consecutive single-character tokens join to a strong term
/// (`p o r n`, `x x x`, `n s f w`, `h e n t a i`). Sliding windows of
/// each term's length over the token list cover runs at any offset
/// and longer runs containing the term; normal single-letter words
/// (`a`, `i` in "A.I.", lone `x` in "Plan X") never join to a term.
fn has_spaced_strong(tokens: &[&str]) -> bool {
    SPACED_STRONG.iter().any(|strong| {
        let len = strong.len();
        // `len()` is in bytes; strong terms are ASCII, and a window of
        // `len` single-CHAR tokens joins to exactly `len` chars, so
        // the byte/char distinction cannot affect equality below.
        len > 0
            && tokens.len() >= len
            && tokens.windows(len).any(|window| {
                window.iter().all(|t| t.chars().count() == 1) && window.concat() == *strong
            })
    })
}

/// Whether already-normalized `text` contains a blocked token/phrase.
fn contains_blocked(normalized: &str) -> bool {
    let tokens: Vec<&str> = normalized.split_whitespace().collect();
    if tokens.iter().any(|token| token_blocked(token)) {
        return true;
    }
    if has_spaced_strong(&tokens) {
        return true;
    }
    ADULT_PHRASES.iter().any(|phrase| {
        // Windows(0) would panic; every phrase above is non-empty, but
        // the guard keeps that an invariant of the code, not the data.
        !phrase.is_empty() && tokens.windows(phrase.len()).any(|window| window == *phrase)
    })
}

/// Why `title` is blocked, or `None` when it may be shown.
///
/// `query` is accepted for call-site symmetry but deliberately does
/// NOT exempt anything: a blocked title stays blocked even when the
/// query names the blocked term (searching `porn` with the safe
/// filter on returns no porn). Disabling the filter is the only way
/// to see such titles.
#[must_use]
pub(crate) fn blocked_reason(title: &str, _query: &str) -> Option<BlockReason> {
    contains_blocked(&normalize(&leet_fold(title))).then_some(BlockReason::Adult)
}

/// Whether `title` must be hidden from results for `query`.
#[must_use]
pub(crate) fn is_blocked_for_query(title: &str, query: &str) -> bool {
    blocked_reason(title, query).is_some()
}

/// Whether ANY of `texts` is blocked, for joining optional metadata
/// fields (description, tags, …) into the adult check.
///
/// Semantics: empty slice → `None` (nothing to judge — an absent
/// optional field is not evidence of adult content), and an
/// all-blank slice → `None` for the same reason. Callers handling a
/// MISSING TITLE must not rely on this helper for that decision; a
/// missing title is a moderation-service question (see
/// `crate::moderation` / Track B), not a content_filter one.
#[must_use]
pub(crate) fn blocked_for_texts(texts: &[&str]) -> Option<BlockReason> {
    texts.iter().find_map(|text| blocked_reason(text, ""))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// Titles that must be hidden when the query does not ask for them.
    const BLOCKED_TITLES: &[&str] = &[
        "Hot.Porn.Stars.XXX.2023.1080p.WEB-DL.x264",
        "Brazzers.Presents.MILF.Hunters.2024.720p.WEBRip",
        "[JAV] Uncensored Amateur Escort Service 1080p",
        "OnlyFans.Leaked.Compilation.2024.MP4",
        "Adult.Film.Collection.2022.DVDRip",
        "Hentai.High.School.01.1080p",
        "PornHub.Exclusive.BDSM.Edition.2023",
        "xHamster.Creampie.Kings.2024.720p",
        "BangBros.GangBang.Blowjob.2024.WEB-DL",
        "Some.Movie.XXX.2024.2160p.BluRay",
        "Wicked.Pictures.Adult.Entertainer.Auditions",
        "Weekly.XXX.Movie",
        // Brands built on the `porn` prefix/substring (screenshot regression):
        // `pornbox`/`pornworld` are not whole listed tokens.
        "PornBox - Vasya Silvia - Slippery Small Teen Ass Rough",
        "PornWorld 26 08 08 Rossa Vaxx And Matty XXX 2160p",
        "[PornHub] Dafne Michelle 19 Year Old Big Boobs",
        "PornHub - Crystal White - Sassy Bitch Got Her Cocktail",
        "PornHub - Amatemure - Asian Rough Anal Deepthroat - Amateur, Anal, Asian 1080p",
        // Strict-mode whole-token additions:
        "Erotic.Thriller.Collection.2024.1080p",
        "Nude.Eden.2023.720p.WEB-DL",
        "Naked.Lunchroom.Sessions.2024",
        "Sexual.Healing.Documentary.2022",
        "Sexuality.And.The.City.2023",
        "Hardcore.Henry.2015.1080p.BluRay",
        "Explicit.Content.Collection.2024",
        // Plural act terms listed explicitly:
        "Double.Blowjobs.Compilation.2024",
        "Weekend.Handjobs.2023.1080p",
        // `sex tape` phrase (strict mode overrides the old pass):
        "Sex.Tape.2014.1080p.WEB-DL",
    ];

    /// Legitimate titles that substring/word-boundary rules must spare,
    /// each checked against an unrelated query and its own query.
    /// ("Sex.Tape.2014" and "Hardcore.Henry" moved to BLOCKED_TITLES
    /// under the strict spec — see module docs.)
    const LEGIT_TITLES: &[&str] = &[
        "Sex and the City S01E01 1080p",
        "Game of Thrones S01E01 1080p WEB-DL",
        "A.I. Artificial Intelligence 2001 1080p",
        "Scorned 2013 720p",
        "Essex Boys 2000 1080p",
        "Middlesex 2019",
        "Cornwall.Cornfields.2020.1080p",
        "Adult Swim S10E05 720p",
        "XXXTentacion.Look.At.Me.The.Album.2022",
        "Plan X 2024 1080p",
        "The Analyst 2020 1080p",
        "Assassin's Creed 2016 1080p BluRay",
    ];

    #[test]
    fn blocks_typical_adult_releases_for_unrelated_queries() {
        for title in BLOCKED_TITLES {
            assert_eq!(
                blocked_reason(title, "sintel"),
                Some(BlockReason::Adult),
                "{title:?} should be blocked for an unrelated query"
            );
            assert!(is_blocked_for_query(title, "sintel"), "{title:?}");
            assert!(
                is_blocked_for_query(title, ""),
                "{title:?} blocked with empty query"
            );
        }
    }

    #[test]
    fn spares_legitimate_titles() {
        for title in LEGIT_TITLES {
            assert_eq!(
                blocked_reason(title, "sintel"),
                None,
                "{title:?} must not be blocked for an unrelated query"
            );
            assert_eq!(
                blocked_reason(title, title),
                None,
                "{title:?} must not be blocked for its own query"
            );
        }
    }

    #[test]
    fn strict_tokens_block_legitimate_sounding_titles() {
        // Strict family-safe trade-offs, chosen explicitly over the
        // old conservative design: `hardcore`, `explicit`, `erotic`,
        // `nude`, `naked`, `sexual`, `sexuality` are whole tokens, and
        // `sex tape` is a block phrase. Disabling the filter reaches
        // these; with it on, they stay hidden even when searched by
        // their own names.
        for title in [
            "Hardcore Henry 2015 1080p",
            "Sex Tape 2014 1080p",
            "Explicit: The Music Documentary 2021",
            "Erotic Stories 2020",
            "Nude 2023",
            "Naked Gun 33 1/3 1994",
            "Sexual Predators 2019",
            "Sexuality in Film 2018",
        ] {
            assert_eq!(
                blocked_reason(title, title),
                Some(BlockReason::Adult),
                "{title:?} blocked in strict mode even for its own query"
            );
        }
        // `sex`/`sexy`/`adult` alone are STILL not tokens/phrases:
        assert_eq!(blocked_reason("Sex and the City S01E01", "sintel"), None);
        assert_eq!(blocked_reason("Sexy Beast 2000", "sintel"), None);
    }

    #[test]
    fn xxx_film_is_blocked_even_when_the_query_asks_for_it() {
        // The 2002 film *xXx*: with the safe filter on there is no
        // exemption — searching `xxx` must not surface it tagged as
        // adult content. Turning the filter off is the way to see it.
        assert_eq!(
            blocked_reason("xXx 2002 1080p WEB-DL", "sintel"),
            Some(BlockReason::Adult)
        );
        assert_eq!(
            blocked_reason("xXx 2002 1080p WEB-DL", "xxx"),
            Some(BlockReason::Adult)
        );
        assert_eq!(
            blocked_reason("xXx 2002 1080p WEB-DL", "xXx"),
            Some(BlockReason::Adult)
        );
    }

    #[test]
    fn xxx_inside_a_longer_token_still_passes() {
        // `xxx` is whole-token (+ squeezed set) ONLY, never a substring
        // term (unlike `porn`/`hentai`/`nsfw`/`onlyfans`): the album
        // token `xxxtentacion` must not block in strict mode either.
        assert_eq!(
            blocked_reason("XXXTentacion.Look.At.Me.The.Album.2022", "sintel"),
            None
        );
        assert_eq!(blocked_reason("Plan X 2024", "sintel"), None);
    }

    #[test]
    fn query_never_exempts_a_blocked_title() {
        // Regression: searching `porn` itself returned porn results
        // via the old query exemption. The query now changes nothing:
        // blocked titles stay blocked for every query, clean titles
        // stay clean even for a `porn` query.
        for query in ["porn", "XXX", "best adult film ever", "sintel", ""] {
            assert!(
                is_blocked_for_query("Porn Movie 2024", query),
                "blocked title must stay blocked for query {query:?}"
            );
            assert!(
                !is_blocked_for_query("Sintel 2010 1080p", query),
                "clean title must stay visible for query {query:?}"
            );
        }
    }

    #[test]
    fn porn_prefix_tokens_are_blocked() {
        for title in [
            "PornBox Exclusive 2024 2160p",
            "PornWorld.2024.1080p.WEB-DL",
            "Pornstars.Uncensored.2023",
        ] {
            assert!(is_blocked_for_query(title, "sintel"), "{title:?}");
        }
    }

    #[test]
    fn strong_substrings_inside_a_token_are_blocked() {
        // Token CONTAINS porn/hentai/nsfw/onlyfans anywhere → blocked,
        // even embedded in a made-up brand word.
        for title in [
            "MyPornSite.Exclusive.2024.1080p",
            "FreeHentaiStream.2023",
            "TotallyNSFW.Clips.2024",
            "GetOnlyFansLeaks.2024",
        ] {
            assert!(
                is_blocked_for_query(title, "sintel"),
                "{title:?} blocked by strong-substring rule"
            );
        }
        // Substring safety for the NON-strong terms and near-misses:
        // `cornwall` has `corn`, not `porn`; `analyst` has `anal` as a
        // substring but `anal` is whole-token only.
        for title in [
            "Cornwall.Cornfields.2020.1080p",
            "Scorned 2013 720p",
            "The Analyst 2020 1080p",
        ] {
            assert!(
                !is_blocked_for_query(title, "sintel"),
                "{title:?} must pass (no strong substring / whole token)"
            );
        }
    }

    #[test]
    fn leetspeak_folded_titles_are_blocked() {
        for title in [
            "p0rn movie 2024",
            "H3ntai School 01",
            "An4l Adventures 2023",
            "H3N7A1 Collection 2024",
            "@n4l Nights 2022",
            "P0RNSTAR Auditions 2024",
        ] {
            assert!(
                is_blocked_for_query(title, "sintel"),
                "{title:?} blocked after leet fold"
            );
        }
        // Leet fold alone must not invent a block term from innocent
        // titles (numbers fold to letters, but not to block tokens).
        for title in ["Se7en 1995 1080p", "Apollo 13 1995", "Sintel 2010 1080p"] {
            assert!(
                !is_blocked_for_query(title, "sintel"),
                "{title:?} must pass after leet fold"
            );
        }
    }

    #[test]
    fn squeezed_stretched_spellings_are_blocked() {
        for title in [
            "Porrrn Movie 2024",
            "Nuuude Scene 2023",
            "Anall Adventures 2024",
            "Miiilf Hunters 2024",
            "Eroootic Thriller 2022",
        ] {
            assert!(
                is_blocked_for_query(title, "sintel"),
                "{title:?} blocked by squeezed form"
            );
        }
        // False-positive guard: squeezing ordinary words must not hit
        // the squeezed set (`assassin`→`asasin`, `bookkeeper`→`bokeper`).
        assert_eq!(squeeze("assassin"), "asasin");
        for title in ["Assassin's Creed 2016", "The Bookkeeper 2019"] {
            assert!(
                !is_blocked_for_query(title, "sintel"),
                "{title:?} must pass (squeezed false-positive guard)"
            );
        }
    }

    #[test]
    fn spaced_out_spellings_are_blocked() {
        for title in [
            "Film p o r n 2024",
            "Best n s f w clips 2023",
            "x x x the movie 2002",
            "h e n t a i collection 2024",
            "Watch p 0 r n tonight 2024",
        ] {
            assert!(
                is_blocked_for_query(title, "sintel"),
                "{title:?} blocked by spaced-out spelling"
            );
        }
        // Normal single-letter words never join to a strong term.
        for title in [
            "A.I. Artificial Intelligence 2001",
            "Plan X 2024 1080p",
            "A B C Forever 2020",
            "X Men Origins 2009",
        ] {
            assert!(
                !is_blocked_for_query(title, "sintel"),
                "{title:?} must pass (no strong spaced join)"
            );
        }
    }

    #[test]
    fn adult_word_alone_is_not_blocked_only_adult_phrases_are() {
        assert_eq!(blocked_reason("Adult Swim S01E01", "sintel"), None);
        assert_eq!(blocked_reason("Adult Beginners 2014", "sintel"), None);
        for title in [
            "Adult Film 2024",
            "Adult Movies Pack",
            "Adult Video Classics",
            "The Adult Actress",
            "Adult Entertainment Tonight",
            "Adult Star Delayed",
        ] {
            assert_eq!(
                blocked_reason(title, "sintel"),
                Some(BlockReason::Adult),
                "{title:?}"
            );
        }
        // "adult" separated from the phrase word passes.
        assert_eq!(
            blocked_reason("Young Adult Film Club 2020", "sintel"),
            Some(BlockReason::Adult),
            "consecutive tokens adult+film still form the phrase"
        );
        assert_eq!(
            blocked_reason("Adult.Themed.Film.Club 2020", "sintel"),
            None,
            "non-consecutive words do not form the phrase"
        );
    }

    #[test]
    fn sex_tape_phrase_is_blocked_but_sex_alone_passes() {
        assert!(is_blocked_for_query("Sex.Tape.2014.1080p.WEB-DL", "sintel"));
        assert!(is_blocked_for_query("Sex Tapes Uncensored 2023", "sintel"));
        assert_eq!(blocked_reason("Sex and the City S01E01", "sintel"), None);
        assert_eq!(
            blocked_reason("Sex Lies and Videotape 1989", "sintel"),
            None
        );
    }

    #[test]
    fn escort_title_is_blocked_even_when_queried_for() {
        // `escort` is a whole-token block term; with the safe filter
        // on, even searching the legitimate film's name by name does
        // not surface it (disable the filter to reach it).
        assert!(is_blocked_for_query("The Escort 2015 1080p", "sintel"));
        assert!(is_blocked_for_query("The Escort 2015 1080p", "the escort"));
    }

    #[test]
    fn matching_is_case_and_punctuation_insensitive() {
        assert!(is_blocked_for_query("PORN!!! [2024] (1080p)", "sintel"));
        assert!(is_blocked_for_query("...xxx...", "sintel"));
        assert!(!is_blocked_for_query("SINTEL.2010.1080p", "sintel"));
    }

    #[test]
    fn empty_and_blank_inputs_are_never_blocked() {
        assert_eq!(blocked_reason("", ""), None);
        assert_eq!(blocked_reason("   ", "  "), None);
        assert_eq!(blocked_reason("", "porn"), None);
        assert!(!is_blocked_for_query("Sintel", ""));
    }

    #[test]
    fn blocked_for_texts_any_blocked_wins_empty_means_absent() {
        // Empty/absent metadata is NOT blocked: optional fields that
        // are missing carry no evidence either way (a missing TITLE is
        // handled by the moderation service, not here).
        assert_eq!(blocked_for_texts(&[]), None);
        assert_eq!(blocked_for_texts(&[""]), None);
        assert_eq!(blocked_for_texts(&["", "   "]), None);
        assert_eq!(
            blocked_for_texts(&["Sintel 2010", "a clean description"]),
            None
        );
        // Any single blocked text blocks the whole set.
        assert_eq!(
            blocked_for_texts(&["Sintel 2010", "hot p0rn description"]),
            Some(BlockReason::Adult)
        );
        assert_eq!(
            blocked_for_texts(&["Miiilf Hunters trailer notes"]),
            Some(BlockReason::Adult)
        );
    }

    proptest::proptest! {
        #[test]
        fn never_panics_and_is_consistent(title in ".*", query in ".*") {
            let reason = blocked_reason(&title, &query);
            prop_assert_eq!(reason.is_some(), is_blocked_for_query(&title, &query));
            // Deterministic: classifying again gives the same answer.
            prop_assert_eq!(reason, blocked_reason(&title, &query));
        }

        #[test]
        fn query_never_changes_the_classification(title in ".*", query in ".*") {
            // The query is ignored entirely: asking for `porn` neither
            // blocks clean titles nor unblocks blocked ones.
            let baseline = blocked_reason(&title, "sintel");
            prop_assert_eq!(baseline, blocked_reason(&title, &query));
            prop_assert_eq!(baseline, blocked_reason(&title, &format!("{query} porn")));
            prop_assert_eq!(baseline, blocked_reason(&title, &format!("{query} XXX")));
        }

        #[test]
        fn unrelated_query_never_blocks_plain_titles(
            word in "[a-z][a-z0-9]{2,12}",
            year in 1900u32..2100,
        ) {
            // A generated single word cannot be a block term unless it
            // happens to be one after every de-obfuscation step (leet
            // fold, squeezing, strong substring) — skip those rather
            // than assert falsely. Checking the word itself exercises
            // exactly those per-token rules.
            prop_assume!(!is_blocked_for_query(&word, ""));
            let title = format!("{word} {year} 1080p");
            prop_assert_eq!(blocked_reason(&title, "sintel"), None);
        }
    }
}
