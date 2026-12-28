use super::*;
use crate::services::history_service::HistoryItem;

const NOW: u64 = 1_773_144_000;
const DEC_2025: u64 = 1_765_800_000;
const JAN_2026: u64 = 1_768_478_400;
const MAR_2025: u64 = 1_741_608_000;
const FUTURE: u64 = NOW + 86_400;

fn item(title: &str, kind: &str, played_at: u64) -> HistoryItem {
    HistoryItem {
        title: title.to_string(),
        kind: MediaKind::from_legacy_label(kind).unwrap_or(MediaKind::Generic),
        episode_label: None,
        position_secs: None,
        played_at,
        tmdb_id: None,
        genres: Vec::new(),
        duration_secs: None,
        completed: None,
        watched_secs: 0,
        play_count: 0,
    }
}

#[test]
fn empty_history_yields_honest_zero_snapshot() {
    let stats = compute(&[], NOW);
    assert_eq!(stats.total_watched_secs, 0);
    assert_eq!(stats.total_entries, 0);
    assert_eq!(stats.tracked_entries, 0);
    assert_eq!(stats.untracked_entries, 0);
    assert_eq!(stats.total_plays_tracked, 0);
    assert_eq!(stats.unique_titles_played, 0);
    assert_eq!(stats.movies_completed, 0);
    assert_eq!(stats.episodes_completed, 0);
    assert_eq!(stats.series_in_progress, Vec::<String>::new());
    assert_eq!(stats.top_genres, Vec::<(String, u64)>::new());
    assert_eq!(stats.yearly_activity, Vec::<ActivityBucket>::new());
    assert_eq!(stats.most_watched, Vec::<MostWatchedTitle>::new());
    assert_eq!(stats.avg_completion_pct, None);
    assert_eq!(stats.monthly_activity.len(), 12);
    assert_eq!(stats.monthly_activity[0].label, "2025-04");
    assert_eq!(stats.monthly_activity[0].count, 0);
    assert_eq!(stats.monthly_activity[11].label, "2026-03");
    assert_eq!(stats.monthly_activity[11].count, 0);
}

#[test]
fn totals_split_tracked_from_untracked_legacy_entries() {
    let mut tracked_a = item("Alpha", "movie", JAN_2026);
    tracked_a.watched_secs = 3600;
    tracked_a.play_count = 3;
    let mut tracked_b = item("Beta", "movie", JAN_2026);
    tracked_b.watched_secs = 600;
    tracked_b.play_count = 1;
    let legacy = item("Old Film", "movie", DEC_2025);
    let mut legacy_watched = item("Old Series Ep", "episode", DEC_2025);
    legacy_watched.watched_secs = 120;
    let stats = compute(&[tracked_a, tracked_b, legacy, legacy_watched], NOW);
    assert_eq!(stats.total_entries, 4);
    assert_eq!(stats.tracked_entries, 2);
    assert_eq!(stats.untracked_entries, 2);
    assert_eq!(stats.total_plays_tracked, 4);
    assert_eq!(stats.total_watched_secs, 3600 + 600 + 120);
    assert_eq!(stats.unique_titles_played, 4);
}

#[test]
fn completions_split_movies_and_episodes_via_the_shared_rule() {
    let mut movie_flag = item("M1", "movie", JAN_2026);
    movie_flag.completed = Some(true);
    let mut movie_position = item("M2", "movie", JAN_2026);
    movie_position.position_secs = Some(5400);
    movie_position.duration_secs = Some(5400);
    let mut episode_flag = item("S", "episode", JAN_2026);
    episode_flag.completed = Some(true);
    let mut episode_position = item("S", "episode", JAN_2026);
    episode_position.position_secs = Some(2700);
    episode_position.duration_secs = Some(2700);
    episode_position.completed = Some(false);
    let mut halfway = item("M3", "movie", JAN_2026);
    halfway.position_secs = Some(100);
    halfway.duration_secs = Some(5400);
    let unknown = item("M4", "movie", JAN_2026);
    let stats = compute(
        &[
            movie_flag,
            movie_position,
            episode_flag,
            episode_position,
            halfway,
            unknown,
        ],
        NOW,
    );
    assert_eq!(stats.movies_completed, 2);
    assert_eq!(stats.episodes_completed, 2);
}

#[test]
fn series_in_progress_mixed_included_completed_only_excluded() {
    let mut dark1 = item("Dark", "episode", 100);
    dark1.completed = Some(true);
    let mut dark2 = item("Dark", "episode", 200);
    dark2.position_secs = Some(2700);
    dark2.duration_secs = Some(2700);
    dark2.completed = Some(true);
    let mut mixed1 = item("Mixed", "episode", 100);
    mixed1.completed = Some(true);
    let mut mixed2 = item("Mixed", "episode", 300);
    mixed2.position_secs = Some(600);
    mixed2.duration_secs = Some(2700);
    let fresh_early = item("Fresh", "episode", 100);
    let fresh_late = item("FRESH", "episode", 200);
    let mut pos_done = item("PosDone", "episode", 100);
    pos_done.position_secs = Some(2800);
    pos_done.duration_secs = Some(2700);
    let mut fresh_movie = item("Fresh", "movie", 400);
    fresh_movie.position_secs = Some(10);
    let stats = compute(
        &[
            dark1,
            dark2,
            mixed1,
            mixed2,
            fresh_early,
            fresh_late,
            pos_done,
            fresh_movie,
        ],
        NOW,
    );
    assert_eq!(stats.series_in_progress, ["FRESH", "Mixed"]);
}

#[test]
fn top_genres_weighted_by_play_count_with_legacy_weight_one() {
    let mut a = item("A", "movie", JAN_2026);
    a.play_count = 3;
    a.genres = vec!["Drama".to_string(), "Sci-Fi".to_string()];
    let mut b = item("B", "movie", JAN_2026);
    b.play_count = 1;
    b.genres = vec!["Drama".to_string()];
    let mut legacy = item("C", "movie", JAN_2026);
    legacy.genres = vec![
        "Drama".to_string(),
        "Comedy".to_string(),
        "drama".to_string(),
        "  ".to_string(),
    ];
    let mut d = item("D", "movie", JAN_2026);
    d.play_count = 2;
    d.genres = vec!["Comedy".to_string(), "Action".to_string()];
    let stats = compute(&[a, b, legacy, d], NOW);
    assert_eq!(
        stats.top_genres,
        [
            ("Drama".to_string(), 5),
            ("Comedy".to_string(), 3),
            ("Sci-Fi".to_string(), 3),
            ("Action".to_string(), 2),
        ]
    );
}

#[test]
fn top_genres_capped_at_eight_with_name_tiebreak() {
    let history: Vec<HistoryItem> = (1..=10)
        .map(|i| {
            let mut entry = item(&format!("T{i:02}"), "movie", JAN_2026);
            entry.play_count = 1;
            entry.genres = vec![format!("Genre{i:02}")];
            entry
        })
        .collect();
    let stats = compute(&history, NOW);
    assert_eq!(stats.top_genres.len(), 8);
    assert_eq!(stats.top_genres[0], ("Genre01".to_string(), 1));
    assert_eq!(stats.top_genres[7], ("Genre08".to_string(), 1));
}

#[test]
fn monthly_and_yearly_activity_cross_year_boundary() {
    let mut jan_a = item("A", "movie", JAN_2026);
    jan_a.play_count = 5;
    let jan_b = item("B", "movie", JAN_2026 + 3600);
    let dec = item("C", "movie", DEC_2025);
    let current = item("D", "movie", NOW);
    let old = item("E", "movie", MAR_2025);
    let future = item("F", "movie", FUTURE);
    let stats = compute(&[jan_a, jan_b, dec, current, old, future], NOW);
    assert_eq!(stats.monthly_activity.len(), 12);
    let by_label: HashMap<&str, u64> = stats
        .monthly_activity
        .iter()
        .map(|bucket| (bucket.label.as_str(), bucket.count))
        .collect();
    assert_eq!(by_label["2025-12"], 1);
    assert_eq!(by_label["2026-01"], 2);
    assert_eq!(by_label["2026-03"], 1);
    assert_eq!(by_label["2025-04"], 0);
    assert!(
        !by_label.contains_key("2025-03"),
        "2025-03 is outside the 12-month window"
    );
    assert_eq!(
        stats.yearly_activity,
        [
            ActivityBucket {
                label: "2025".to_string(),
                count: 2,
            },
            ActivityBucket {
                label: "2026".to_string(),
                count: 3,
            },
        ]
    );
}

#[test]
fn month_key_extracts_utc_year_and_month() {
    assert_eq!(month_key(0), (1970, 1));
    assert_eq!(month_key(1_767_225_600), (2026, 1));
    assert_eq!(month_key(1_768_435_200), (2026, 1));
    assert_eq!(month_key(NOW), (2026, 3));
    assert_eq!(month_key(1_767_225_599), (2025, 12));
}

#[test]
fn civil_conversion_handles_leap_days_and_century_rules() {
    assert_eq!(civil_from_unix_secs(0), (1970, 1, 1));
    assert_eq!(civil_from_unix_secs(86_399), (1970, 1, 1));
    assert_eq!(civil_from_unix_secs(86_400), (1970, 1, 2));
    assert_eq!(civil_from_unix_secs(1_709_208_000), (2024, 2, 29));
    assert_eq!(civil_from_unix_secs(1_709_294_400), (2024, 3, 1));
    assert_eq!(civil_from_unix_secs(951_825_600), (2000, 2, 29));
    assert_eq!(civil_from_unix_secs(4_107_499_200), (2100, 2, 28));
    assert_eq!(civil_from_unix_secs(4_107_585_600), (2100, 3, 1));
}

#[test]
fn leap_day_entry_buckets_into_february() {
    const MAR_2024: u64 = 1_709_294_400;
    let leap = item("Leap", "movie", 1_709_208_000);
    let stats = compute(&[leap], MAR_2024);
    let february = stats
        .monthly_activity
        .iter()
        .find(|bucket| bucket.label == "2024-02")
        .expect("2024-02 bucket present");
    assert_eq!(february.count, 1);
    assert_eq!(stats.yearly_activity.len(), 1);
    assert_eq!(stats.yearly_activity[0].label, "2024");
}

#[test]
fn avg_completion_clamps_watched_at_duration_and_needs_duration() {
    let mut half = item("Half", "movie", JAN_2026);
    half.duration_secs = Some(100);
    half.watched_secs = 50;
    let mut over = item("Over", "movie", JAN_2026);
    over.duration_secs = Some(200);
    over.watched_secs = 300;
    over.position_secs = Some(500);
    let mut quarter = item("Quarter", "movie", JAN_2026);
    quarter.duration_secs = Some(400);
    quarter.watched_secs = 100;
    let mut positioned = item("Positioned", "movie", JAN_2026);
    positioned.duration_secs = Some(100);
    positioned.watched_secs = 80;
    positioned.position_secs = Some(500);
    let mut unknown = item("Unknown", "movie", JAN_2026);
    unknown.watched_secs = 999;
    let mut zero_duration = item("Zero", "movie", JAN_2026);
    zero_duration.duration_secs = Some(0);
    zero_duration.watched_secs = 10;
    let stats = compute(
        &[half, over, quarter, positioned, unknown, zero_duration],
        NOW,
    );
    let avg = stats.avg_completion_pct.expect("duration-known entries");
    assert!((avg - 63.75).abs() < 1e-9, "avg was {avg}");
    let legacy = vec![item("Old", "movie", JAN_2026)];
    assert_eq!(compute(&legacy, NOW).avg_completion_pct, None);
}

#[test]
fn most_watched_groups_by_title_tracked_only_with_ties() {
    let mut gamma_a = item("Gamma", "episode", JAN_2026);
    gamma_a.play_count = 2;
    let mut gamma_b = item("gamma!", "episode", JAN_2026);
    gamma_b.play_count = 3;
    let mut beta = item("Beta", "movie", JAN_2026);
    beta.play_count = 2;
    let mut alpha = item("Alpha", "movie", JAN_2026);
    alpha.play_count = 2;
    let legacy = item("Legacy", "movie", JAN_2026);
    let mut echo = item("Echo", "movie", JAN_2026);
    echo.play_count = 1;
    let stats = compute(&[gamma_a, gamma_b, beta, alpha, legacy, echo], NOW);
    let ranked: Vec<(&str, u32)> = stats
        .most_watched
        .iter()
        .map(|entry| (entry.title.as_str(), entry.play_count))
        .collect();
    assert_eq!(
        ranked,
        [("gamma!", 5), ("Alpha", 2), ("Beta", 2), ("Echo", 1)]
    );
    assert_eq!(stats.unique_titles_played, 5);
}

#[test]
fn most_watched_capped_at_eight() {
    let history: Vec<HistoryItem> = (1..=10)
        .map(|i| {
            let mut entry = item(&format!("Title{i:02}"), "movie", JAN_2026);
            entry.play_count = 11 - i;
            entry
        })
        .collect();
    let stats = compute(&history, NOW);
    assert_eq!(stats.most_watched.len(), 8);
    assert_eq!(stats.most_watched[0].title, "Title01");
    assert_eq!(stats.most_watched[7].title, "Title08");
}

#[test]
fn all_legacy_history_is_labelled_by_the_counts() {
    let mut episode = item("Old Series", "episode", DEC_2025);
    episode.episode_label = Some("S01E01".to_string());
    episode.genres = vec!["Drama".to_string()];
    let mut movie = item("Old Film", "movie", JAN_2026);
    movie.genres = vec!["Drama".to_string(), "Comedy".to_string()];
    let stats = compute(&[episode, movie], NOW);
    assert_eq!(stats.tracked_entries, 0);
    assert_eq!(stats.untracked_entries, 2);
    assert_eq!(stats.total_plays_tracked, 0);
    assert_eq!(stats.total_watched_secs, 0);
    assert_eq!(stats.movies_completed, 0);
    assert_eq!(stats.episodes_completed, 0);
    assert_eq!(stats.avg_completion_pct, None);
    assert_eq!(stats.most_watched, Vec::<MostWatchedTitle>::new());
    assert_eq!(
        stats.top_genres,
        [("Drama".to_string(), 2), ("Comedy".to_string(), 1)]
    );
    assert_eq!(stats.series_in_progress, ["Old Series"]);
    assert_eq!(stats.yearly_activity.len(), 2);
}

#[test]
fn corrupt_inputs_never_panic_and_saturate() {
    let mut huge_a = item("Huge", "movie", JAN_2026);
    huge_a.watched_secs = u64::MAX;
    huge_a.play_count = u32::MAX;
    huge_a.duration_secs = Some(100);
    huge_a.position_secs = Some(u64::MAX);
    let mut huge_b = item("Huge", "movie", JAN_2026);
    huge_b.watched_secs = u64::MAX;
    huge_b.play_count = u32::MAX;
    let mut blank = item("   ", "movie", JAN_2026);
    blank.play_count = 7;
    blank.genres = vec!["Drama".to_string()];
    let mut far_future = item("Future", "movie", u64::MAX);
    far_future.play_count = 1;
    let stats = compute(&[huge_a, huge_b, blank, far_future.clone()], NOW);
    assert_eq!(stats.total_watched_secs, u64::MAX);
    assert_eq!(stats.total_plays_tracked, 2 * u64::from(u32::MAX) + 7 + 1);
    assert_eq!(stats.unique_titles_played, 2);
    assert!(
        stats
            .most_watched
            .iter()
            .all(|entry| !entry.title.trim().is_empty())
    );
    let at_max = compute(&[far_future], u64::MAX);
    assert_eq!(at_max.monthly_activity.len(), 12);
    assert_eq!(at_max.monthly_activity[11].count, 1);
}

#[test]
fn stats_are_scoped_to_the_passed_slice_only() {
    let mut profile_a = item("Alpha Film", "movie", JAN_2026);
    profile_a.watched_secs = 3600;
    profile_a.play_count = 2;
    profile_a.completed = Some(true);
    let mut profile_b = item("Beta Film", "movie", JAN_2026);
    profile_b.watched_secs = 60;
    profile_b.play_count = 1;
    let a = compute(&[profile_a], NOW);
    let b = compute(&[profile_b], NOW);
    assert_eq!(a.total_watched_secs, 3600);
    assert_eq!(a.movies_completed, 1);
    assert_eq!(a.unique_titles_played, 1);
    assert_eq!(b.total_watched_secs, 60);
    assert_eq!(b.movies_completed, 0);
    assert_eq!(
        a.most_watched.first().map(|entry| entry.title.as_str()),
        Some("Alpha Film")
    );
    assert_eq!(
        b.most_watched.first().map(|entry| entry.title.as_str()),
        Some("Beta Film")
    );
    assert_eq!(compute(&[], NOW).total_entries, 0);
}

#[test]
fn tracked_duration_formatting_floors_to_whole_units() {
    assert_eq!(format_tracked_duration(0), "0 s");
    assert_eq!(format_tracked_duration(45), "45 s");
    assert_eq!(format_tracked_duration(59), "59 s");
    assert_eq!(format_tracked_duration(60), "1 m");
    assert_eq!(format_tracked_duration(125), "2 m");
    assert_eq!(format_tracked_duration(3600), "1 h");
    assert_eq!(format_tracked_duration(3723), "1 h 2 m");
    assert_eq!(format_tracked_duration(5400), "1 h 30 m");
    assert_eq!(format_tracked_duration(90_061), "25 h 1 m");
}
