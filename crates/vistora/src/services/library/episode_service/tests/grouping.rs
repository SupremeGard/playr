use super::*;

#[test]
fn groups_unsorted_input_by_season_in_order() {
    let infos = vec![
        info(2, 1, Some("Back")),
        info(1, 2, Some("The Fire")),
        info(1, 1, Some("Pilot")),
        info(2, 2, None),
        info(0, 1, Some("Special")),
    ];
    assert_eq!(
        group_episodes(&infos, &[]),
        vec![
            SeasonEpisodes {
                season: 0,
                episodes: vec![view(0, 1, Some("Special"), false)],
            },
            SeasonEpisodes {
                season: 1,
                episodes: vec![
                    view(1, 1, Some("Pilot"), false),
                    view(1, 2, Some("The Fire"), false),
                ],
            },
            SeasonEpisodes {
                season: 2,
                episodes: vec![view(2, 1, Some("Back"), false), view(2, 2, None, false),],
            },
        ]
    );
}

#[test]
fn group_episodes_carries_image_and_runtime_through() {
    let infos = vec![
        info_art(
            1,
            2,
            Some("The Fire"),
            Some("https://img.example.com/ep2-medium.jpg"),
            Some(44),
        ),
        info_art(1, 1, Some("Pilot"), None, None),
        info_art(
            2,
            1,
            Some("Back"),
            Some("https://img.example.com/s2e1-original.jpg"),
            Some(51),
        ),
    ];
    let grouped = group_episodes(&infos, &[(1, 1)]);
    assert_eq!(
        grouped,
        vec![
            SeasonEpisodes {
                season: 1,
                episodes: vec![
                    view_art(1, 1, Some("Pilot"), true, None, None),
                    view_art(
                        1,
                        2,
                        Some("The Fire"),
                        false,
                        Some("https://img.example.com/ep2-medium.jpg"),
                        Some(44),
                    ),
                ],
            },
            SeasonEpisodes {
                season: 2,
                episodes: vec![view_art(
                    2,
                    1,
                    Some("Back"),
                    false,
                    Some("https://img.example.com/s2e1-original.jpg"),
                    Some(51),
                )],
            },
        ]
    );
}

#[test]
fn marks_only_listed_coordinates_watched() {
    let infos = vec![
        info(1, 1, Some("Pilot")),
        info(1, 2, Some("The Fire")),
        info(1, 3, Some("Manhunt")),
    ];
    let grouped = group_episodes(&infos, &[(1, 1), (1, 3), (9, 9)]);
    assert_eq!(
        grouped,
        vec![SeasonEpisodes {
            season: 1,
            episodes: vec![
                view(1, 1, Some("Pilot"), true),
                view(1, 2, Some("The Fire"), false),
                view(1, 3, Some("Manhunt"), true),
            ],
        }]
    );
}

#[test]
fn mark_watched_sets_and_clears_flags() {
    let mut views = vec![
        view(1, 1, Some("Pilot"), false),
        view(1, 2, Some("The Fire"), true),
        view(2, 1, None, true),
    ];
    mark_watched(&mut views, &[(1, 1), (2, 1)]);
    assert_eq!(
        views,
        vec![
            view(1, 1, Some("Pilot"), true),
            view(1, 2, Some("The Fire"), false),
            view(2, 1, None, true),
        ]
    );
    mark_watched(&mut views, &[]);
    assert!(views.iter().all(|view| !view.watched));
}

#[test]
fn empty_input_groups_to_no_seasons() {
    assert_eq!(group_episodes(&[], &[(1, 1)]), Vec::<SeasonEpisodes>::new());
    assert_eq!(group_episodes(&[], &[]), Vec::<SeasonEpisodes>::new());
}

#[test]
fn season_labels_specials_and_numbered_seasons() {
    assert_eq!(season_label(0), "Specials");
    assert_eq!(season_label(1), "Season 1");
    assert_eq!(season_label(12), "Season 12");
}
