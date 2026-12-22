use proptest::prelude::*;

use super::*;

#[test]
fn parses_sxxexx_releases() {
    let info = parse("Breaking.Bad.S01E02.1080p.WEB-DL.x264-GROUP");
    assert_eq!(info.season, Some(1));
    assert_eq!(info.episode, Some(2));
    assert_eq!(info.episode_end, None);
    assert!(!info.is_pack);
    assert_eq!(info.quality, Some(1080));
    assert_eq!(info.clean_title, "Breaking Bad GROUP");
}

#[test]
fn parses_episode_ranges() {
    let info = parse("Show S01E02-E03 720p");
    assert_eq!(
        (info.season, info.episode, info.episode_end),
        (Some(1), Some(2), Some(3))
    );
    assert!(!info.is_pack);

    let info = parse("Show S02E05E06");
    assert_eq!(
        (info.season, info.episode, info.episode_end),
        (Some(2), Some(5), Some(6))
    );
}

#[test]
fn parses_1x02_notation() {
    let info = parse("Some Show 2x05 HDTV");
    assert_eq!((info.season, info.episode), (Some(2), Some(5)));
    let info = parse("Movie 1920x1080 rip");
    assert_eq!((info.season, info.episode), (None, None));
}

#[test]
fn parses_season_episode_words() {
    let info = parse("A Show Season 2 Episode 5");
    assert_eq!((info.season, info.episode), (Some(2), Some(5)));
    assert_eq!(info.clean_title, "A Show");

    let info = parse("A Show Season 3");
    assert_eq!((info.season, info.episode), (Some(3), None));
    assert!(info.is_pack);
}

#[test]
fn parses_season_packs() {
    let info = parse("Breaking Bad S01 (Complete)");
    assert_eq!(info.season, Some(1));
    assert_eq!(info.episode, None);
    assert!(info.is_pack);

    let info = parse("Show Season 2 Pack 1080p");
    assert!(info.is_pack);
    assert_eq!(info.season, Some(2));
}

#[test]
fn parses_movie_years_and_quality() {
    let info = parse("Sintel 2010 1080p BluRay x264");
    assert_eq!(info.year, Some(2010));
    assert_eq!(info.quality, Some(1080));
    assert_eq!(info.season, None);
    assert_eq!(info.clean_title, "Sintel");

    assert_eq!(
        parse("Billu Barber 2009 Dv Drip X264 AAC-Wanxsz").quality,
        Some(480)
    );
    assert_eq!(parse("Film 2020 WEBRip").quality, None);
    assert_eq!(parse("Film 2020 2160p UHD").quality, Some(2160));
    assert_eq!(parse("Sintel.2010.1080p.WEBRip").year, Some(2010));
}

#[test]
fn query_episode_strips_the_markers_and_keeps_movies_untouched() {
    assert_eq!(
        query_episode("breaking bad s01e02"),
        ("breaking bad".to_string(), Some(1), Some(2))
    );
    assert_eq!(
        query_episode("Breaking Bad Season 2 Episode 5"),
        ("Breaking Bad".to_string(), Some(2), Some(5))
    );
    assert_eq!(
        query_episode("sintel 2010"),
        ("sintel 2010".to_string(), None, None)
    );
}

#[test]
fn query_episode_preserves_title_punctuation_and_initialisms() {
    assert_eq!(
        query_episode("The O.C. s01e01"),
        ("The O.C.".to_string(), Some(1), Some(1))
    );
    assert_eq!(
        query_episode("The O.C. S01E02-E03"),
        ("The O.C.".to_string(), Some(1), Some(2))
    );
    assert_eq!(
        query_episode("Dr. No S01E02"),
        ("Dr. No".to_string(), Some(1), Some(2))
    );
    assert_eq!(
        query_episode("Spider-Man: No Way Home S02E03"),
        ("Spider-Man: No Way Home".to_string(), Some(2), Some(3))
    );
    assert_eq!(
        query_episode("The O.C."),
        ("The O.C.".to_string(), None, None)
    );
}

#[test]
fn query_episode_cleans_raw_release_targets_without_junk() {
    assert_eq!(
        query_episode(
            "The O.C. Season 01 S01 (1080p WEB-DL x265 HEVC EAC3 Dolby Digital Plus) NoGroup"
        ),
        ("The O.C.".to_string(), Some(1), None)
    );
    assert_eq!(
        query_episode("The.O.C.S01E01.1080p.WEB-DL.x265-GROUP"),
        ("The O.C.".to_string(), Some(1), Some(1))
    );
    assert_eq!(
        query_episode("Sintel.2010.1080p.WEBRip.x264-GROUP"),
        ("Sintel".to_string(), None, None)
    );
    assert_eq!(
        query_episode("Spider-Man.No.Way.Home.2021.1080p.BluRay.x265"),
        ("Spider-Man No Way Home".to_string(), None, None)
    );
}

#[test]
fn release_junk_tokens_cover_years_resolutions_codecs_and_episode_codes() {
    for junk in [
        "2024", "1080p", "480p", "4k", "uhd", "bluray", "bdrip", "dvdrip", "webrip", "web", "hdtv",
        "x264", "x265", "h264", "h265", "hevc", "aac", "ac3", "dts", "proper", "repack", "s01",
        "s01e02", "e02",
    ] {
        assert!(is_release_junk_token(junk), "expected junk token: {junk}");
    }
    for title_word in [
        "trailer", "sample", "complete", "blu", "ray", "avc", "internal", "limited", "extras",
        "bonus", "outtakes", "reality", "e", "s01x", "s01e02x",
    ] {
        assert!(
            !is_release_junk_token(title_word),
            "expected title token: {title_word}"
        );
    }
}

#[test]
fn preview_token_sets_keep_exact_markers_and_title_start_guard() {
    for marker in [
        "sample", "samples", "trailer", "trailers", "teaser", "teasers", "proof", "proofs",
        "preview", "previews",
    ] {
        let name = format!("Movie.{marker}.mkv");
        assert!(is_preview_name(&name), "search marker: {name}");
        assert!(is_pick_preview_name(&name), "pick marker: {name}");
        let stem = format!("Movie {marker}");
        assert!(is_preview_stem(&stem), "library marker: {stem}");
    }
    for marker in ["extra", "extras", "bonus", "bonuses", "outtake", "outtakes"] {
        let name = format!("Extras/{marker} Feature.mkv");
        assert!(is_pick_preview_name(&name), "pick marker: {name}");
        assert!(
            !is_preview_name(&format!("Movie.{marker}.mkv")),
            "search must not treat {marker} as a preview"
        );
        assert!(
            !is_preview_stem(&format!("Movie {marker}")),
            "library must not treat {marker} as a preview"
        );
    }
    for name in [
        "Trailer Park Boys S01E01.mkv",
        "Trailer Park Boys.mkv",
        "Sintel.2010.mkv",
    ] {
        assert!(!is_preview_name(name), "search title: {name}");
        assert!(!is_pick_preview_name(name), "pick title: {name}");
    }
    for stem in [
        "Trailer Park Boys S01E01",
        "Trailer Park Boys",
        "Sintel 2010",
    ] {
        assert!(!is_preview_stem(stem), "library title: {stem}");
    }
    assert!(is_preview_name("Trailer.2024.1080p.mkv"));
    assert!(is_pick_preview_name("Trailer.2024.1080p.mkv"));
    assert!(is_preview_stem("Trailer 2024 1080p"));
    assert!(is_preview_stem("Sample People"));
    assert!(!is_preview_name("The Sampler mit.mkv"));
    assert!(!is_pick_preview_name("The Sampler mit.mkv"));
    assert!(!is_preview_stem("The Sampler mit"));
}

#[test]
fn pick_extra_junk_tokens_extend_the_title_start_guard_only() {
    for extra_junk in ["Blu Ray", "Internal Limited", "Avc Complete"] {
        let name = format!("Trailer {extra_junk}.mkv");
        assert!(is_pick_preview_name(&name), "pick: {name}");
        assert!(!is_preview_name(&name), "search: {name}");
        let stem = format!("Trailer {extra_junk}");
        assert!(!is_preview_stem(&stem), "library: {stem}");
    }
}

#[test]
fn preview_extraction_keeps_pick_directory_stripping_and_search_behavior() {
    assert!(!is_pick_preview_name("Sample/Film.mkv"));
    assert!(is_preview_name("Sample/Film.mkv"));
}

proptest::proptest! {
    #[test]
    fn parser_never_panics(text in ".*") {
        let info = parse(&text);
        if let (Some(season), Some(episode)) = (info.season, info.episode) {
            prop_assert!(season <= 99);
            prop_assert!(episode <= 999);
        }
        if let Some(end) = info.episode_end {
            prop_assert!(end <= 999);
        }
        if let Some(year) = info.year {
            prop_assert!((1900..=2099).contains(&year));
        }
    }

    #[test]
    fn generated_sxxexx_round_trips(season in 1..=99u32, episode in 1..=999u32) {
        let title = format!("Some Show S{season:02}E{episode:02} 1080p");
        let info = parse(&title);
        prop_assert_eq!(info.season, Some(season));
        prop_assert_eq!(info.episode, Some(episode));
        prop_assert_eq!(info.clean_title, "Some Show");
    }
}
