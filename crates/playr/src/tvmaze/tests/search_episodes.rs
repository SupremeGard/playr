use super::*;

#[test]
fn search_parses_best_hit_from_live_shaped_fixture() {
    let value: Value = serde_json::from_str(SEARCH_JSON).expect("fixture is JSON");
    assert_eq!(
        parse_show_search(&value),
        Some(ShowRef {
            id: 17861,
            name: "Dark".to_string(),
            image: Some("https://example.com/dark-original.jpg".to_string()),
        })
    );
}

#[test]
fn search_prefers_highest_score_and_skips_malformed_hits() {
    let value = json!([
        {"show": {"id": 1, "name": "Scoreless"}},
        {"score": 0.9, "show": {"name": "Missing Id"}},
        {"score": 0.8, "show": {"id": 2, "name": "   "}},
        {"score": 0.5, "show": {"id": 3, "name": "Low"}},
        {"score": 0.7, "show": {"id": 4, "name": "Higher"}},
        {"score": 0.99},
        null,
        "junk",
    ]);
    assert_eq!(
        parse_show_search(&value),
        Some(ShowRef {
            id: 4,
            name: "Higher".to_string(),
            image: None,
        })
    );
}

#[test]
fn search_empty_or_malformed_is_none() {
    for value in [
        json!([]),
        json!(null),
        json!({}),
        json!(42),
        json!([{"score": 1.0, "show": {"id": "17861", "name": "String Id"}}]),
        json!([{"score": 1.0, "show": {"id": -1, "name": "Negative"}}]),
    ] {
        assert_eq!(parse_show_search(&value), None, "input: {value}");
    }
}

#[test]
fn episodes_parse_sorted_from_live_shaped_fixture() {
    let value: Value = serde_json::from_str(EPISODES_JSON).expect("fixture is JSON");
    assert_eq!(
        parse_episodes(&value),
        vec![
            ep_art(1, 1, Some("Pilot"), None, None, Some("2013-06-24")),
            ep_art(1, 2, Some("The Fire"), None, None, Some("2013-07-01")),
            ep_art(1, 3, Some("Manhunt"), None, None, Some("2013-07-08")),
        ]
    );
}

#[test]
fn episodes_parse_image_medium_preferred_runtime_and_airdate() {
    let value = json!([
        {"id": 1, "name": "Pilot", "season": 1, "number": 1,
         "airdate": "2024-01-01", "runtime": 42,
         "image": {"medium": "https://img.example.com/ep1-medium.jpg",
                   "original": "https://img.example.com/ep1-original.jpg"}},
        {"id": 2, "name": "Original Only", "season": 1, "number": 2,
         "airdate": "2024-01-08", "runtime": 45,
         "image": {"original": "https://img.example.com/ep2-original.jpg"}},
        {"id": 3, "name": "Medium Only", "season": 1, "number": 3,
         "airdate": "", "runtime": null,
         "image": {"medium": "https://img.example.com/ep3-medium.jpg"}},
        {"id": 4, "name": "No Art", "season": 1, "number": 4,
         "airdate": "2024-01-22"},
        {"id": 5, "name": "Blank Medium Falls Back", "season": 1, "number": 5,
         "runtime": "long",
         "image": {"medium": "  ", "original": "https://img.example.com/ep5-original.jpg"}},
        {"id": 6, "name": "Null Image", "season": 1, "number": 6,
         "airdate": null, "runtime": 30.5, "image": null},
    ]);
    assert_eq!(
        parse_episodes(&value),
        vec![
            ep_art(
                1,
                1,
                Some("Pilot"),
                Some("https://img.example.com/ep1-medium.jpg"),
                Some(42),
                Some("2024-01-01"),
            ),
            ep_art(
                1,
                2,
                Some("Original Only"),
                Some("https://img.example.com/ep2-original.jpg"),
                Some(45),
                Some("2024-01-08"),
            ),
            ep_art(
                1,
                3,
                Some("Medium Only"),
                Some("https://img.example.com/ep3-medium.jpg"),
                None,
                None,
            ),
            ep_art(1, 4, Some("No Art"), None, None, Some("2024-01-22")),
            ep_art(
                1,
                5,
                Some("Blank Medium Falls Back"),
                Some("https://img.example.com/ep5-original.jpg"),
                None,
                None,
            ),
            ep_art(1, 6, Some("Null Image"), None, None, None),
        ]
    );
}

#[test]
fn episodes_skip_unnumbered_and_malformed_entries() {
    let value = json!([
        {"name": "S02E01", "season": 2, "number": 1},
        {"name": "Unnumbered special", "season": 1, "number": null},
        {"name": "Missing number", "season": 1},
        {"name": "Missing season", "number": 4},
        {"name": "Negative", "season": -1, "number": 1},
        {"name": "Fractional", "season": 1, "number": 2.5},
        {"name": " S01E01 ", "season": 1, "number": 1},
        {"name": null, "season": 1, "number": 3},
        null,
    ]);
    assert_eq!(
        parse_episodes(&value),
        vec![
            ep(1, 1, Some("S01E01")),
            ep(1, 3, None),
            ep(2, 1, Some("S02E01")),
        ]
    );
}

#[test]
fn episodes_keep_numbered_season_zero_specials_first() {
    let value = json!([
        {"name": "Pilot", "season": 1, "number": 1},
        {"name": "Behind the scenes", "season": 0, "number": 2},
        {"name": "Unnumbered extra", "season": 0, "number": null},
    ]);
    let episodes = parse_episodes(&value);
    assert_eq!(
        episodes,
        vec![ep(0, 2, Some("Behind the scenes")), ep(1, 1, Some("Pilot")),]
    );
    assert_eq!(next_after(&episodes, 0, 2), Some((1, 1)));
    assert_eq!(next_after(&episodes, 0, 1), Some((0, 2)));
}

#[test]
fn episodes_non_array_top_level_is_empty() {
    for value in [json!(null), json!({}), json!(42), json!("nope")] {
        assert_eq!(parse_episodes(&value), Vec::new(), "input: {value}");
    }
}

#[test]
fn next_after_mid_season_and_season_finale_rollover() {
    let episodes = dark_episodes();
    assert_eq!(next_after(&episodes, 1, 1), Some((1, 2)));
    assert_eq!(next_after(&episodes, 1, 3), Some((2, 1)));
    assert_eq!(next_after(&episodes, 2, 2), Some((3, 8)));
}

#[test]
fn next_after_gaps_before_first_and_after_last() {
    let episodes = dark_episodes();
    assert_eq!(next_after(&episodes, 1, 0), Some((1, 1)));
    assert_eq!(next_after(&episodes, 0, 9), Some((1, 1)));
    assert_eq!(next_after(&episodes, 2, 7), Some((3, 8)));
    assert_eq!(next_after(&episodes, 3, 8), None);
    assert_eq!(next_after(&episodes, 9, 9), None);
    assert_eq!(next_after(&[], 1, 1), None);
}

#[test]
fn next_after_does_not_require_sorted_input() {
    let mut episodes = dark_episodes();
    episodes.reverse();
    assert_eq!(next_after(&episodes, 1, 3), Some((2, 1)));
}

#[test]
fn episode_title_returns_matching_episode_name() {
    let episodes = dark_episodes();
    assert_eq!(episode_title(&episodes, 3, 8), Some("Das Paradies"));
    assert_eq!(episode_title(&episodes, 3, 9), None);
    let nameless = vec![ep(1, 1, None)];
    assert_eq!(episode_title(&nameless, 1, 1), None);
}

#[test]
fn blank_title_short_circuits_without_a_request() {
    assert_eq!(search_show("").expect("blank title is Ok"), None);
    assert_eq!(search_show("   ").expect("blank title is Ok"), None);
}

#[test]
fn url_builders_encode_and_join() {
    assert_eq!(
        search_url_with_base("https://api.tvmaze.com", "the office (us)"),
        "https://api.tvmaze.com/search/shows?q=the%20office%20%28us%29"
    );
    assert_eq!(
        search_url_with_base("https://api.tvmaze.com", "  Dark & Co  "),
        "https://api.tvmaze.com/search/shows?q=Dark%20%26%20Co"
    );
    assert_eq!(
        episodes_url_with_base("https://api.tvmaze.com", 17861),
        "https://api.tvmaze.com/shows/17861/episodes"
    );
    assert!(search_url("Dark").ends_with("/search/shows?q=Dark"));
    assert!(episodes_url(42).ends_with("/shows/42/episodes"));
}
