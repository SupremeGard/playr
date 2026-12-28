use proptest::prelude::*;

use super::*;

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
    "PornBox - Vasya Silvia - Slippery Small Teen Ass Rough",
    "PornWorld 26 08 08 Rossa Vaxx And Matty XXX 2160p",
    "[PornHub] Dafne Michelle 19 Year Old Big Boobs",
    "PornHub - Crystal White - Sassy Bitch Got Her Cocktail",
    "PornHub - Amatemure - Asian Rough Anal Deepthroat - Amateur, Anal, Asian 1080p",
    "Erotic.Thriller.Collection.2024.1080p",
    "Nude.Eden.2023.720p.WEB-DL",
    "Naked.Lunchroom.Sessions.2024",
    "Sexual.Healing.Documentary.2022",
    "Sexuality.And.The.City.2023",
    "Hardcore.Henry.2015.1080p.BluRay",
    "Explicit.Content.Collection.2024",
    "Double.Blowjobs.Compilation.2024",
    "Weekend.Handjobs.2023.1080p",
    "Sex.Tape.2014.1080p.WEB-DL",
];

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
    assert_eq!(blocked_reason("Sex and the City S01E01", "sintel"), None);
    assert_eq!(blocked_reason("Sexy Beast 2000", "sintel"), None);
}

#[test]
fn xxx_film_is_blocked_even_when_the_query_asks_for_it() {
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
    assert_eq!(
        blocked_reason("XXXTentacion.Look.At.Me.The.Album.2022", "sintel"),
        None
    );
    assert_eq!(blocked_reason("Plan X 2024", "sintel"), None);
}

#[test]
fn query_never_exempts_a_blocked_title() {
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
    assert_eq!(blocked_for_texts(&[]), None);
    assert_eq!(blocked_for_texts(&[""]), None);
    assert_eq!(blocked_for_texts(&["", "   "]), None);
    assert_eq!(
        blocked_for_texts(&["Sintel 2010", "a clean description"]),
        None
    );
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
        prop_assert_eq!(reason, blocked_reason(&title, &query));
    }

    #[test]
    fn query_never_changes_the_classification(title in ".*", query in ".*") {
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
        prop_assume!(!is_blocked_for_query(&word, ""));
        let title = format!("{word} {year} 1080p");
        prop_assert_eq!(blocked_reason(&title, "sintel"), None);
    }
}
