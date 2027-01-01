use super::*;

proptest::proptest! {
    #[test]
    fn next_after_is_the_smallest_listed_episode_after_the_input(
        pairs in prop::collection::vec((0u32..4, 0u32..6), 0..20),
        input in (0u32..4, 0u32..6),
    ) {
        let mut episodes: Vec<EpisodeInfo> = pairs
            .iter()
            .map(|&(season, episode)| ep(season, episode, None))
            .collect();
        episodes.sort_by_key(|entry| (entry.season, entry.episode));
        episodes.dedup_by_key(|entry| (entry.season, entry.episode));

        let result = next_after(&episodes, input.0, input.1);
        let expected = episodes
            .iter()
            .map(|entry| (entry.season, entry.episode))
            .find(|candidate| *candidate > input);
        prop_assert_eq!(result, expected);
        if let Some(next) = result {
            prop_assert!(next > input);
            prop_assert!(episodes.iter().any(|entry| (entry.season, entry.episode) == next));
        }
        let _ = episode_title(&episodes, input.0, input.1);
    }

    #[test]
    fn parsers_never_panic_on_arbitrary_text(text in ".*") {
        if let Ok(value) = serde_json::from_str::<Value>(&text) {
            let _ = parse_show_search(&value);
            let _ = parse_episodes(&value);
        }
    }
}
