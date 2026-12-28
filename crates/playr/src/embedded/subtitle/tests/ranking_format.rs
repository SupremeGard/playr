use super::*;

#[test]
fn subtitle_candidates_ignores_non_subtitles_and_empty_is_none() {
    let files = vec![
        file(0, "Movie.mkv", 900),
        file(1, "Movie.SRT", 100),
        file(2, "subs/movie.vtt", 100),
        file(3, "x.ass", 100),
        file(4, "y.sub", 100),
        file(5, "poster.jpg", 100),
        file(6, "notes.txt", 100),
        file(7, "srt", 100),
        file(8, "fake.srt.jpg", 100),
    ];
    assert_eq!(subtitle_candidates(&files), vec![1, 2, 3, 4]);
    assert_eq!(choose_subtitle(&[], "Movie.mkv", None), None);
    let no_subs = vec![file(0, "Movie.mkv", 900), file(1, "poster.jpg", 10)];
    assert_eq!(choose_subtitle(&no_subs, "Movie.mkv", None), None);
    assert_eq!(subtitle_candidates(&no_subs), Vec::<usize>::new());
}

#[test]
fn subtitle_extension_is_lowercased_and_safe() {
    assert_eq!(subtitle_extension("a/b/Movie.SRT"), "srt");
    assert_eq!(subtitle_extension("Movie.en.VTT"), "vtt");
    assert_eq!(subtitle_extension("noext"), "srt");
}

#[test]
fn ranked_subtitle_candidates_contains_every_candidate_once_in_tier_order_without_preferred_lang() {
    let files = vec![
        file(0, "Movie.mkv", 900),
        file(1, "Movie.en.srt", 100),
        file(2, "Movie.srt", 10),
        file(3, "Movie.fr.srt", 300),
        file(4, "Other.srt", 5000),
        file(5, "Other.en.srt", 200),
        file(6, "notes.txt", 9999),
        file(7, "Movie.ass", 50),
    ];
    let ranked = ranked_subtitle_candidates(&files, "Movie.mkv", None);
    assert_eq!(ranked, vec![7, 2, 3, 1, 4, 5]);
    let mut sorted = ranked.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, subtitle_candidates(&files));
    assert_eq!(
        ranked.first().copied(),
        choose_subtitle(&files, "Movie.mkv", None)
    );
}

#[test]
fn ranked_subtitle_candidates_contains_every_candidate_once_in_tier_order_with_preferred_lang() {
    let files = vec![
        file(0, "Movie.mkv", 900),
        file(1, "Movie.fr.srt", 5000),
        file(2, "Movie.en.srt", 10),
        file(3, "Movie.srt", 10),
        file(4, "Other.en.srt", 9000),
        file(5, "Movie.pt.srt", 300),
        file(6, "Another.srt", 100),
        file(7, "Movie.EN.ass", 20),
    ];
    let ranked = ranked_subtitle_candidates(&files, "Movie.mkv", Some("en"));
    assert_eq!(ranked, vec![3, 7, 2, 1, 5, 4, 6]);
    let mut sorted = ranked.clone();
    sorted.sort_unstable();
    assert_eq!(sorted, subtitle_candidates(&files));
    assert_eq!(
        ranked.first().copied(),
        choose_subtitle(&files, "Movie.mkv", Some("en"))
    );
    let tier1 = vec![
        file(0, "Movie.en.srt", 10),
        file(1, "Movie.srt", 5000),
        file(2, "Movie.fr.srt", 9000),
        file(3, "Other.srt", 7000),
    ];
    let ranked = ranked_subtitle_candidates(&tier1, "Movie.en.mkv", Some("en"));
    assert_eq!(ranked, vec![0, 2, 1, 3]);
    assert_eq!(
        ranked.first().copied(),
        choose_subtitle(&tier1, "Movie.en.mkv", Some("en"))
    );
}

#[test]
fn ranked_subtitle_candidates_ties_break_to_smallest_index_within_a_tier() {
    let files = vec![
        file(0, "Movie.mkv", 900),
        file(1, "Movie.en.srt", 300),
        file(2, "Movie.fr.srt", 300),
        file(3, "Movie.pt.srt", 100),
    ];
    assert_eq!(
        ranked_subtitle_candidates(&files, "Movie.mkv", None),
        vec![1, 2, 3]
    );
    let files = vec![
        file(0, "a.srt", 100),
        file(1, "b.ass", 300),
        file(2, "c.sub", 300),
    ];
    assert_eq!(
        ranked_subtitle_candidates(&files, "Movie.mkv", None),
        vec![1, 2, 0]
    );
}

#[test]
fn choose_subtitle_winner_is_gated_on_fixture_shapes_while_ranking_keeps_every_candidate() {
    let cases = vec![
        (
            vec![
                file(0, "Movie.2024.1080p.mkv", 900),
                file(1, "Movie.2024.1080p.srt", 10),
                file(2, "Other.Movie.2024.srt", 5000),
            ],
            "Movie.2024.1080p.mkv",
            None,
            Some(1),
        ),
        (
            vec![
                file(0, "Movie.mkv", 900),
                file(1, "Movie.en.srt", 100),
                file(2, "Movie.fr.srt", 300),
                file(3, "Other.srt", 5000),
            ],
            "Movie.mkv",
            None,
            Some(2),
        ),
        (
            vec![
                file(0, "Movie.mkv", 900),
                file(1, "a.srt", 100),
                file(2, "b.ass", 300),
            ],
            "Movie.mkv",
            None,
            None,
        ),
        (
            vec![file(0, "Movie.srt", 10), file(1, "Movie.en.srt", 5000)],
            "Movie.mkv",
            Some("en"),
            Some(0),
        ),
        (
            vec![
                file(0, "Another.en.srt", 10),
                file(1, "Other.srt", 5000),
                file(2, "Third.pt.srt", 100),
            ],
            "Movie.mkv",
            Some("en"),
            None,
        ),
        (vec![file(0, "Movie.mkv", 900)], "Movie.mkv", None, None),
        (vec![], "Movie.mkv", None, None),
    ];
    for (files, video, lang, winner) in cases {
        let ranked = ranked_subtitle_candidates(&files, video, lang);
        assert_eq!(
            choose_subtitle(&files, video, lang),
            winner,
            "video {video} lang {lang:?}"
        );
        if winner.is_some() {
            assert_eq!(ranked.first().copied(), winner, "video {video}");
        }
        let mut sorted = ranked.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, subtitle_candidates(&files), "video {video}");
    }
}

#[test]
fn parse_subtitle_pick_empty_and_whitespace_return_the_default_index() {
    assert_eq!(parse_subtitle_pick("", 3, 0), Ok(Some(0)));
    assert_eq!(parse_subtitle_pick("", 3, 2), Ok(Some(2)));
    assert_eq!(parse_subtitle_pick("   ", 3, 1), Ok(Some(1)));
    assert_eq!(parse_subtitle_pick("\t \n", 3, 1), Ok(Some(1)));
}

#[test]
fn parse_subtitle_pick_zero_n_and_none_return_no_subtitle_case_insensitively() {
    for input in [
        "0", "n", "N", "none", "NONE", "NoNe", " 0 ", " n ", " None ",
    ] {
        assert_eq!(
            parse_subtitle_pick(input, 3, 0),
            Ok(None),
            "input {input:?}"
        );
    }
}

#[test]
fn parse_subtitle_pick_numbers_within_range_return_the_zero_based_index() {
    assert_eq!(parse_subtitle_pick("1", 3, 0), Ok(Some(0)));
    assert_eq!(parse_subtitle_pick("2", 3, 0), Ok(Some(1)));
    assert_eq!(parse_subtitle_pick("3", 3, 0), Ok(Some(2)));
    assert_eq!(parse_subtitle_pick(" 2 ", 3, 0), Ok(Some(1)));
}

#[test]
fn parse_subtitle_pick_out_of_range_and_garbage_return_the_exact_error_message() {
    let expected = Err("enter a number 1-3, 0 for none, or just Enter".to_string());
    for input in ["4", "99", "abc", "-1", "1.5", "nonee", "1a"] {
        assert_eq!(
            parse_subtitle_pick(input, 3, 0),
            expected,
            "input {input:?}"
        );
    }
}

#[test]
fn human_bytes_formats_bytes_kib_and_mib_at_the_boundaries() {
    assert_eq!(human_bytes(0), "0 B");
    assert_eq!(human_bytes(1023), "1023 B");
    assert_eq!(human_bytes(1024), "1.0 KiB");
    assert_eq!(human_bytes(1536), "1.5 KiB");
    assert_eq!(human_bytes(1024 * 1024 - 1), "1024.0 KiB");
    assert_eq!(human_bytes(1024 * 1024), "1.0 MiB");
    assert_eq!(human_bytes(3 * 1024 * 1024 / 2), "1.5 MiB");
}

#[test]
fn format_subtitle_candidates_shows_tag_and_default_marker_only_on_the_default_line() {
    let files = vec![
        file(0, "Movie.mkv", 900),
        file(1, "Movie.en.srt", 1023),
        file(2, "Movie.fr.srt", 1024),
        file(3, "Other.srt", 1536),
        file(4, "subs/Big.ass", 1024 * 1024),
    ];
    let ranked = vec![1, 2, 3, 4];
    assert_eq!(
        format_subtitle_candidates(&files, &ranked, 0),
        [
            "  1. Movie.en.srt [en] (1023 B) (default)",
            "  2. Movie.fr.srt [fr] (1.0 KiB)",
            "  3. Other.srt (1.5 KiB)",
            "  4. subs/Big.ass (1.0 MiB)",
        ]
        .join("\n")
    );
    assert_eq!(
        format_subtitle_candidates(&files, &ranked, 2),
        [
            "  1. Movie.en.srt [en] (1023 B)",
            "  2. Movie.fr.srt [fr] (1.0 KiB)",
            "  3. Other.srt (1.5 KiB) (default)",
            "  4. subs/Big.ass (1.0 MiB)",
        ]
        .join("\n")
    );
    assert_eq!(
        format_subtitle_candidates(&files, &[3, 1], 1),
        "  1. Other.srt (1.5 KiB)\n  2. Movie.en.srt [en] (1023 B) (default)"
    );
    assert_eq!(format_subtitle_candidates(&files, &[], 0), "");
}
