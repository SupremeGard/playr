use super::*;

#[test]
fn next_unwatched_is_none_for_empty_series() {
    let empty = series(vec![]);
    assert_eq!(next_unwatched(&empty), None);
    assert_eq!(unwatched_count(&empty), 0);
    let no_episodes = series(vec![season_group(1, vec![])]);
    assert_eq!(next_unwatched(&no_episodes), None);
    assert_eq!(unwatched_count(&no_episodes), 0);
}

#[test]
fn next_unwatched_is_none_when_all_watched() {
    let all_watched = series(vec![
        season_group(0, vec![view(0, 1, Some("Special"), true)]),
        season_group(
            1,
            vec![
                view(1, 1, Some("Pilot"), true),
                view(1, 2, Some("The Fire"), true),
            ],
        ),
    ]);
    assert_eq!(next_unwatched(&all_watched), None);
    assert_eq!(unwatched_count(&all_watched), 0);
}

#[test]
fn next_unwatched_is_first_unwatched_across_seasons() {
    let show = series(vec![
        season_group(
            1,
            vec![
                view(1, 1, Some("Pilot"), true),
                view(1, 2, Some("The Fire"), true),
            ],
        ),
        season_group(
            2,
            vec![
                view(2, 1, Some("Back"), false),
                view(2, 2, Some("Again"), false),
            ],
        ),
    ]);
    assert_eq!(next_unwatched(&show), Some(next(2, 1, Some("Back"))));
    assert_eq!(unwatched_count(&show), 2);
}

#[test]
fn next_unwatched_skips_specials_when_regular_unwatched_exists() {
    let show = series(vec![
        season_group(0, vec![view(0, 1, Some("Special"), false)]),
        season_group(
            1,
            vec![
                view(1, 1, Some("Pilot"), true),
                view(1, 2, Some("The Fire"), false),
            ],
        ),
    ]);
    assert_eq!(next_unwatched(&show), Some(next(1, 2, Some("The Fire"))));
    assert_eq!(unwatched_count(&show), 2);
}

#[test]
fn next_unwatched_falls_back_to_specials_only_series() {
    let show = series(vec![season_group(
        0,
        vec![
            view(0, 1, Some("Special"), true),
            view(0, 2, Some("Extra"), false),
            view(0, 3, Some("Later"), false),
        ],
    )]);
    assert_eq!(next_unwatched(&show), Some(next(0, 2, Some("Extra"))));
    assert_eq!(unwatched_count(&show), 2);
}

#[test]
fn next_unwatched_falls_back_to_specials_when_regular_all_watched() {
    let show = series(vec![
        season_group(0, vec![view(0, 1, Some("Special"), false)]),
        season_group(1, vec![view(1, 1, Some("Pilot"), true)]),
    ]);
    assert_eq!(next_unwatched(&show), Some(next(0, 1, Some("Special"))));
}

#[test]
fn next_unwatched_is_independent_of_unsorted_input() {
    let sorted = series(vec![
        season_group(
            1,
            vec![
                view(1, 1, Some("Pilot"), true),
                view(1, 2, Some("The Fire"), false),
            ],
        ),
        season_group(2, vec![view(2, 1, Some("Back"), false)]),
    ]);
    let unsorted = series(vec![
        season_group(2, vec![view(2, 1, Some("Back"), false)]),
        season_group(
            1,
            vec![
                view(1, 2, Some("The Fire"), false),
                view(1, 1, Some("Pilot"), true),
            ],
        ),
    ]);
    assert_eq!(next_unwatched(&unsorted), next_unwatched(&sorted));
    assert_eq!(
        next_unwatched(&unsorted),
        Some(next(1, 2, Some("The Fire")))
    );
    assert_eq!(unwatched_count(&unsorted), unwatched_count(&sorted));
}

#[test]
fn next_after_episode_is_verified_list_only() {
    let show = series(vec![
        season_group(
            1,
            vec![
                view(1, 1, Some("Pilot"), true),
                view(1, 3, Some("Manhunt"), false),
            ],
        ),
        season_group(2, vec![view(2, 1, Some("Back"), false)]),
    ]);
    assert_eq!(next_after_episode(&show, 1, 1), Some((1, 3)));
    assert_eq!(next_after_episode(&show, 1, 3), Some((2, 1)));
    assert_eq!(next_after_episode(&show, 2, 1), None);
    assert_eq!(next_after_episode(&show, 9, 9), None);
    assert_eq!(next_after_episode(&series(vec![]), 1, 1), None);
    let mut reversed = show.clone();
    reversed.seasons.reverse();
    assert_eq!(next_after_episode(&reversed, 1, 3), Some((2, 1)));
}

#[test]
fn next_after_episode_defers_specials_after_regular_episodes() {
    let show = series(vec![
        season_group(0, vec![view(0, 1, Some("Special"), false)]),
        season_group(1, vec![view(1, 1, Some("Pilot"), false)]),
    ]);
    assert_eq!(next_after_episode(&show, 1, 1), None);
    assert_eq!(next_after_episode(&show, 0, 1), Some((1, 1)));
}

#[test]
fn prev_before_episode_is_verified_list_only() {
    let show = series(vec![
        season_group(
            1,
            vec![
                view(1, 1, Some("Pilot"), true),
                view(1, 3, Some("Manhunt"), false),
            ],
        ),
        season_group(2, vec![view(2, 1, Some("Back"), false)]),
    ]);
    assert_eq!(prev_before_episode(&show, 1, 3), Some((1, 1)));
    assert_eq!(prev_before_episode(&show, 1, 2), Some((1, 1)));
    assert_eq!(prev_before_episode(&show, 2, 1), Some((1, 3)));
    assert_eq!(prev_before_episode(&show, 1, 1), None);
    assert_eq!(prev_before_episode(&show, 0, 9), None);
    assert_eq!(prev_before_episode(&series(vec![]), 1, 1), None);
    let mut reversed = show.clone();
    reversed.seasons.reverse();
    assert_eq!(prev_before_episode(&reversed, 2, 1), Some((1, 3)));
}

#[test]
fn prev_before_episode_mirrors_specials_ordering() {
    let show = series(vec![
        season_group(0, vec![view(0, 1, Some("Special"), false)]),
        season_group(1, vec![view(1, 1, Some("Pilot"), false)]),
    ]);
    assert_eq!(prev_before_episode(&show, 1, 1), Some((0, 1)));
    assert_eq!(prev_before_episode(&show, 0, 1), None);
}

#[test]
fn next_unwatched_passes_title_none_through() {
    let show = series(vec![season_group(
        1,
        vec![view(1, 1, Some("Pilot"), true), view(1, 2, None, false)],
    )]);
    assert_eq!(next_unwatched(&show), Some(next(1, 2, None)));
}

#[test]
fn unwatched_count_includes_specials_and_all_seasons() {
    let show = series(vec![
        season_group(
            0,
            vec![
                view(0, 1, Some("Special"), false),
                view(0, 2, Some("Extra"), true),
            ],
        ),
        season_group(
            1,
            vec![
                view(1, 1, Some("Pilot"), false),
                view(1, 2, Some("The Fire"), false),
            ],
        ),
        season_group(2, vec![view(2, 1, Some("Back"), true)]),
    ]);
    assert_eq!(unwatched_count(&show), 3);
}

#[test]
fn season_progress_counts_watched_and_total_per_season_and_overall() {
    type ProgressCase = (
        &'static str,
        SeriesEpisodes,
        Vec<(u32, usize, usize)>,
        (usize, usize),
    );
    let cases: Vec<ProgressCase> = vec![
        ("empty series", series(vec![]), vec![], (0, 0)),
        (
            "empty season group",
            series(vec![season_group(1, vec![])]),
            vec![(1, 0, 0)],
            (0, 0),
        ),
        (
            "all watched incl numbered specials",
            series(vec![
                season_group(
                    0,
                    vec![
                        view(0, 1, Some("Special"), true),
                        view(0, 2, Some("Extra"), true),
                    ],
                ),
                season_group(
                    1,
                    vec![
                        view(1, 1, Some("Pilot"), true),
                        view(1, 2, Some("The Fire"), true),
                    ],
                ),
            ]),
            vec![(0, 2, 2), (1, 2, 2)],
            (4, 4),
        ),
        (
            "partial across seasons incl specials",
            series(vec![
                season_group(
                    0,
                    vec![
                        view(0, 1, Some("Special"), true),
                        view(0, 2, Some("Extra"), false),
                    ],
                ),
                season_group(
                    1,
                    vec![
                        view(1, 1, Some("Pilot"), true),
                        view(1, 2, Some("The Fire"), false),
                        view(1, 3, Some("Manhunt"), false),
                    ],
                ),
                season_group(2, vec![view(2, 1, Some("Back"), false)]),
            ]),
            vec![(0, 1, 2), (1, 1, 3), (2, 0, 1)],
            (2, 6),
        ),
    ];
    for (case, show, expected_seasons, expected_overall) in cases {
        let progress = series_progress(&show);
        let seasons: Vec<(u32, usize, usize)> = progress
            .seasons
            .iter()
            .map(|p| (p.season, p.watched, p.total))
            .collect();
        assert_eq!(seasons, expected_seasons, "case: {case}");
        assert_eq!(
            (progress.watched, progress.total),
            expected_overall,
            "case: {case}"
        );
        assert_eq!(
            unwatched_count(&show),
            progress.total - progress.watched,
            "case: {case}"
        );
        for (season, expected) in show.seasons.iter().zip(&progress.seasons) {
            assert_eq!(season_progress(season), *expected, "case: {case}");
            assert_eq!(expected.unwatched(), expected.total - expected.watched);
        }
    }
}
