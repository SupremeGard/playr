use super::*;

#[test]
fn choose_subtitle_prefers_stem_match_over_larger_unrelated_sub() {
    let files = vec![
        file(0, "Movie.2024.1080p.mkv", 900),
        file(1, "Movie.2024.1080p.srt", 10),
        file(2, "Other.Movie.2024.srt", 5000),
        file(3, "notes.txt", 9999),
    ];
    assert_eq!(
        choose_subtitle(&files, "Movie.2024.1080p.mkv", None),
        Some(1)
    );
    assert_eq!(
        choose_subtitle(&files, "movie.2024.1080P.MKV", None),
        Some(1)
    );
    let nested = vec![
        file(0, "subs/movie.2024.1080p.VTT", 10),
        file(1, "video/Movie.2024.1080p.mkv", 900),
    ];
    assert_eq!(
        choose_subtitle(&nested, "video/Movie.2024.1080p.mkv", None),
        Some(0)
    );
    let lang = vec![
        file(0, "Movie.en.srt", 10),
        file(1, "Other.srt", 5000),
        file(2, "Movie.mkv", 900),
    ];
    assert_eq!(choose_subtitle(&lang, "Movie.mkv", None), Some(0));
}

#[test]
fn subtitle_stem_key_strips_one_trailing_language_tag() {
    assert_eq!(subtitle_stem_key("Movie.en.srt"), "Movie");
    assert_eq!(subtitle_stem_key("Movie.en-US.srt"), "Movie");
    assert_eq!(subtitle_stem_key("Movie.eng.srt"), "Movie");
    assert_eq!(subtitle_stem_key("Movie.pt-BR.srt"), "Movie");
    assert_eq!(subtitle_stem_key("subs/Movie.EN.vtt"), "Movie");
    assert_eq!(subtitle_stem_key("Movie.2024.en.srt"), "Movie.2024");
    assert_eq!(subtitle_stem_key("My.Movie.1080p.en.srt"), "My.Movie.1080p");
    assert_eq!(subtitle_stem_key("Movie.mkv"), "Movie");
    assert_eq!(subtitle_stem_key("Movie.2024.srt"), "Movie.2024");
    assert_eq!(subtitle_stem_key("My.Movie.1080p.mkv"), "My.Movie.1080p");
    assert_eq!(subtitle_stem_key("Movie.e.srt"), "Movie.e");
    assert_eq!(subtitle_stem_key("Movie.engl.srt"), "Movie.engl");
    assert_eq!(subtitle_stem_key("Movie.e1.srt"), "Movie.e1");
    assert_eq!(subtitle_stem_key("Movie.en-USA.srt"), "Movie.en-USA");
    assert_eq!(subtitle_stem_key("Movie.en-US-x.srt"), "Movie.en-US-x");
    assert_eq!(subtitle_stem_key("en.srt"), "en");
    assert_eq!(subtitle_stem_key(".en.srt"), ".en");
    assert_eq!(subtitle_stem_key("Movie.fr.en.srt"), "Movie.fr");
    assert_eq!(subtitle_stem_key("noext"), "noext");
}

#[test]
fn choose_subtitle_prefers_language_tag_match_over_larger_unrelated() {
    let files = vec![
        file(0, "Movie.mkv", 900),
        file(1, "Movie.en.srt", 10),
        file(2, "Other.srt", 5000),
    ];
    assert_eq!(choose_subtitle(&files, "Movie.mkv", None), Some(1));
    for name in ["Movie.en-US.srt", "Movie.eng.srt", "Movie.pt-BR.srt"] {
        let files = vec![
            file(0, "Movie.mkv", 900),
            file(1, name, 10),
            file(2, "Other.srt", 5000),
        ];
        assert_eq!(
            choose_subtitle(&files, "Movie.mkv", None),
            Some(1),
            "{name}"
        );
    }
    let year = vec![
        file(0, "Movie.2024.mkv", 900),
        file(1, "Movie.2024.en.srt", 10),
        file(2, "Other.srt", 5000),
    ];
    assert_eq!(choose_subtitle(&year, "Movie.2024.mkv", None), Some(1));
    let dotted = vec![
        file(0, "My.Movie.1080p.mkv", 900),
        file(1, "My.Movie.1080p.en.srt", 10),
        file(2, "My.Movie.720p.en.srt", 5000),
    ];
    assert_eq!(
        choose_subtitle(&dotted, "My.Movie.1080p.mkv", None),
        Some(1)
    );
}

#[test]
fn choose_subtitle_tier_order_exact_then_language_then_none() {
    let both_lang = vec![
        file(0, "Movie.mkv", 900),
        file(1, "Movie.en.srt", 100),
        file(2, "Movie.fr.srt", 300),
        file(3, "Other.srt", 5000),
    ];
    assert_eq!(choose_subtitle(&both_lang, "Movie.mkv", None), Some(2));
    let exact = vec![
        file(0, "Movie.mkv", 900),
        file(1, "Movie.srt", 10),
        file(2, "Movie.en.srt", 5000),
    ];
    assert_eq!(choose_subtitle(&exact, "Movie.mkv", None), Some(1));
    let tied = vec![
        file(0, "Movie.mkv", 900),
        file(1, "Movie.en.srt", 300),
        file(2, "Movie.fr.srt", 300),
    ];
    assert_eq!(choose_subtitle(&tied, "Movie.mkv", None), Some(1));
    let video_lang = vec![file(0, "Movie.en.srt", 10), file(1, "Other.srt", 5000)];
    assert_eq!(choose_subtitle(&video_lang, "Movie.en.mkv", None), Some(0));
    let none_match = vec![
        file(0, "Movie.mkv", 900),
        file(1, "Other.en.srt", 10),
        file(2, "Another.srt", 5000),
    ];
    assert_eq!(choose_subtitle(&none_match, "Movie.mkv", None), None);
}

#[test]
fn subtitle_lang_tag_extracts_and_normalizes_the_trailing_tag() {
    assert_eq!(subtitle_lang_tag("Movie.en.srt").as_deref(), Some("en"));
    assert_eq!(subtitle_lang_tag("Movie.EN.srt").as_deref(), Some("en"));
    assert_eq!(subtitle_lang_tag("Movie.eng.srt").as_deref(), Some("eng"));
    assert_eq!(
        subtitle_lang_tag("Movie.en-US.srt").as_deref(),
        Some("en-US")
    );
    assert_eq!(
        subtitle_lang_tag("Movie.en-us.srt").as_deref(),
        Some("en-US")
    );
    assert_eq!(
        subtitle_lang_tag("subs/Movie.PT-br.VTT").as_deref(),
        Some("pt-BR")
    );
    assert_eq!(
        subtitle_lang_tag("Movie.2024.en.srt").as_deref(),
        Some("en")
    );
    assert_eq!(subtitle_lang_tag("Movie.srt"), None);
    assert_eq!(subtitle_lang_tag("Movie.2024.srt"), None);
    assert_eq!(subtitle_lang_tag("Movie.engl.srt"), None);
    assert_eq!(subtitle_lang_tag("en.srt"), None);
    assert_eq!(subtitle_lang_tag("noext"), None);
    for tag in ["en-US", "EN-us", "en-us"] {
        assert_eq!(lang_tag_compare_key(tag), "en-us");
    }
    assert_eq!(
        lang_tag_compare_key(&subtitle_lang_tag("Movie.EN-US.srt").expect("tag")),
        lang_tag_compare_key("en-us")
    );
}

#[test]
fn choose_subtitle_with_preferred_lang_follows_the_tier_table() {
    let tier1 = vec![
        file(0, "Movie.en.srt", 10),
        file(1, "Movie.fr.srt", 5000),
        file(2, "Other.srt", 9000),
    ];
    assert_eq!(choose_subtitle(&tier1, "Movie.en.mkv", Some("en")), Some(0));
    let tier2 = vec![file(0, "Movie.srt", 10), file(1, "Movie.en.srt", 5000)];
    assert_eq!(choose_subtitle(&tier2, "Movie.mkv", Some("en")), Some(0));
    let tier3 = vec![
        file(0, "Movie.pt.srt", 5000),
        file(1, "Movie.en.srt", 10),
        file(2, "Other.srt", 9000),
    ];
    assert_eq!(choose_subtitle(&tier3, "Movie.mkv", Some("en")), Some(1));
    let tier4 = vec![
        file(0, "Movie.fr.srt", 100),
        file(1, "Movie.pt.srt", 300),
        file(2, "Other.srt", 5000),
    ];
    assert_eq!(choose_subtitle(&tier4, "Movie.mkv", Some("en")), None);
    let tier5 = vec![
        file(0, "Another.en.srt", 10),
        file(1, "Other.srt", 5000),
        file(2, "Third.pt.srt", 100),
    ];
    assert_eq!(choose_subtitle(&tier5, "Movie.mkv", Some("en")), None);
    let tied = vec![
        file(0, "Movie.en.srt", 300),
        file(1, "Movie.EN.ass", 300),
        file(2, "Movie.fr.srt", 5000),
    ];
    assert_eq!(choose_subtitle(&tied, "Movie.mkv", Some("en")), Some(0));
}

#[test]
fn choose_subtitle_preferred_lang_matches_case_and_region_variants() {
    for (name, wanted) in [
        ("Movie.pt-BR.srt", "pt-BR"),
        ("Movie.PT-br.srt", "pt-BR"),
        ("Movie.pt-br.srt", "PT-BR"),
        ("Movie.EN-us.srt", "en-US"),
        ("Movie.en-US.srt", "EN-us"),
        ("Movie.eng.srt", "ENG"),
    ] {
        let files = vec![
            file(0, "Movie.fr.srt", 5000),
            file(1, name, 10),
            file(2, "Other.srt", 9000),
        ];
        assert_eq!(
            choose_subtitle(&files, "Movie.mkv", Some(wanted)),
            Some(1),
            "{name} wanted {wanted}"
        );
    }
    let files = vec![file(0, "Movie.en-US.srt", 10), file(1, "Other.srt", 9000)];
    assert_eq!(choose_subtitle(&files, "Movie.mkv", Some("en")), None);
    let files = vec![file(0, "Movie.en.srt", 10), file(1, "Movie.fr.srt", 5000)];
    assert_eq!(choose_subtitle(&files, "Movie.mkv", None), Some(1));
}

#[test]
fn choose_subtitle_has_no_largest_overall_fallback_but_largest_wins_within_a_confirmed_tier() {
    let files = vec![
        file(0, "Movie.mkv", 900),
        file(1, "a.srt", 100),
        file(2, "b.ass", 300),
        file(3, "c.sub", 200),
        file(4, "d.jpg", 9999),
    ];
    assert_eq!(choose_subtitle(&files, "Movie.mkv", None), None);
    let multi = vec![
        file(0, "Movie.mkv", 900),
        file(1, "Movie.srt", 100),
        file(2, "movie.ASS", 300),
    ];
    assert_eq!(choose_subtitle(&multi, "Movie.mkv", None), Some(2));
}

#[test]
fn no_auto_pick_when_only_unrelated_or_largest_candidates_exist() {
    let files = vec![
        file(0, "a.srt", 100),
        file(1, "b.ass", 300),
        file(2, "c.sub", 200),
    ];
    assert_eq!(choose_subtitle(&files, "Movie.mkv", None), None);
    let files = vec![file(0, "Another.en.srt", 10), file(1, "Other.srt", 5000)];
    assert_eq!(choose_subtitle(&files, "Movie.mkv", Some("en")), None);
    assert_eq!(choose_subtitle(&files, "Movie.mkv", None), None);
}

#[test]
fn no_auto_pick_when_only_any_tag_stem_match_and_a_language_was_requested() {
    let files = vec![
        file(0, "Movie.fr.srt", 100),
        file(1, "Movie.pt.srt", 300),
        file(2, "Other.srt", 5000),
    ];
    assert_eq!(choose_subtitle(&files, "Movie.mkv", Some("en")), None);
    assert_eq!(choose_subtitle(&files, "Movie.mkv", None), Some(1));
}

#[test]
fn manual_ranking_still_surfaces_all_candidates_when_no_auto_pick_exists() {
    let files = vec![
        file(0, "Movie.mkv", 900),
        file(1, "Movie.fr.srt", 100),
        file(2, "Movie.pt.srt", 300),
        file(3, "Other.srt", 5000),
        file(4, "Another.en.srt", 10),
    ];
    let ranked = ranked_subtitle_candidates(&files, "Movie.mkv", Some("en"));
    assert_eq!(ranked, vec![2, 1, 3, 4]);
    assert_eq!(choose_subtitle(&files, "Movie.mkv", Some("en")), None);
    let mut sorted = ranked.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, subtitle_candidates(&files));
    let unrelated = vec![
        file(0, "a.srt", 100),
        file(1, "b.ass", 300),
        file(2, "c.sub", 200),
    ];
    assert_eq!(
        ranked_subtitle_candidates(&unrelated, "Movie.mkv", None),
        vec![1, 2, 0]
    );
    assert_eq!(choose_subtitle(&unrelated, "Movie.mkv", None), None);
}
