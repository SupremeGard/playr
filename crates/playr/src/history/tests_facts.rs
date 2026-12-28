use super::tests_support::movie;
use super::*;

#[test]
fn tmdb_id_and_genres_are_not_part_of_the_dedup_key() {
    let mut history = History::default();
    history.record(
        movie("Sintel", 100)
            .with_tmdb_id(Some("550".to_string()))
            .with_genres(vec!["Drama".to_string()]),
    );
    history.record(
        movie("Sintel", 200)
            .with_tmdb_id(Some("999".to_string()))
            .with_genres(vec!["Comedy".to_string()]),
    );
    assert_eq!(history.entries.len(), 1);
    assert_eq!(history.entries[0].tmdb_id.as_deref(), Some("999"));
    assert_eq!(history.entries[0].genres, ["Comedy"]);

    history.record(
        movie("Sintel", 50)
            .with_tmdb_id(Some("111".to_string()))
            .with_genres(vec!["Horror".to_string()]),
    );
    assert_eq!(history.entries.len(), 1);
    assert_eq!(history.entries[0].played_at, 200);
    assert_eq!(history.entries[0].tmdb_id.as_deref(), Some("999"));
}

#[test]
fn legacy_fixture_loads_with_unknown_play_facts_and_omits_them_on_save() {
    let old = History::from_json_str(
        r#"{"version":1,"entries":[
            {"title":"Sintel","kind":"movie","played_at":10},
            {"title":"Dark","kind":"episode","season":1,"episode":2,"played_at":20,
             "duration_secs":null,"completed":null,"watched_secs":null,"play_count":null}
        ]}"#,
    );
    assert_eq!(old.entries.len(), 2);
    for entry in &old.entries {
        assert_eq!(entry.duration_secs, None);
        assert_eq!(entry.completed, None);
        assert_eq!(entry.watched_secs, 0);
        assert_eq!(entry.play_count, 0);
    }
    let text = old.to_json_str();
    for key in ["duration_secs", "completed", "watched_secs", "play_count"] {
        assert!(!text.contains(key), "{key} in {text}");
    }
    assert_eq!(History::from_json_str(&text), old);
}

#[test]
fn play_facts_roundtrip_and_preserve_known_values() {
    let mut entry = movie("Sintel", 100)
        .with_duration_secs(Some(5400))
        .with_completed(Some(true))
        .with_watched_secs(5400);
    entry.play_count = 3;
    let mut history = History::default();
    history.entries.push(entry);
    let text = history.to_json_str();
    assert!(text.contains("\"duration_secs\":5400"), "{text}");
    assert!(text.contains("\"completed\":true"), "{text}");
    assert!(text.contains("\"watched_secs\":5400"), "{text}");
    assert!(text.contains("\"play_count\":3"), "{text}");
    assert_eq!(History::from_json_str(&text), history);
    assert_eq!(FORMAT_VERSION, 1);
}

#[test]
fn replay_increments_play_count_and_accumulates_watched_without_duplicating() {
    let mut history = History::default();
    history.record(
        movie("Sintel", 100)
            .with_duration_secs(Some(1000))
            .with_completed(Some(false))
            .with_watched_secs(100)
            .with_position(Some(100)),
    );
    assert_eq!(history.entries.len(), 1);
    assert_eq!(history.entries[0].play_count, 1);
    assert_eq!(history.entries[0].watched_secs, 100);

    history.record(
        movie("Sintel", 200)
            .with_duration_secs(Some(1000))
            .with_watched_secs(50)
            .with_position(Some(900)),
    );
    assert_eq!(history.entries.len(), 1);
    let entry = &history.entries[0];
    assert_eq!(entry.played_at, 200);
    assert_eq!(entry.position_secs, Some(900));
    assert_eq!(entry.play_count, 2);
    assert_eq!(entry.watched_secs, 150);
    assert_eq!(entry.duration_secs, Some(1000));
}

#[test]
fn legacy_entry_first_tracked_replay_counts_from_untracked_zero() {
    let mut history = History::from_json_str(
        r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":10}]}"#,
    );
    assert_eq!(history.entries[0].play_count, 0);
    history.record(movie("Sintel", 20).with_watched_secs(30));
    assert_eq!(history.entries.len(), 1);
    assert_eq!(history.entries[0].play_count, 1);
    assert_eq!(history.entries[0].watched_secs, 30);
}

#[test]
fn unknown_duration_and_completion_stay_absent_and_are_never_lost() {
    let mut history = History::default();
    history.record(movie("Sintel", 100).with_watched_secs(10));
    assert_eq!(history.entries[0].duration_secs, None);
    assert_eq!(history.entries[0].completed, None);

    history.record(
        movie("Sintel", 200)
            .with_duration_secs(Some(3600))
            .with_completed(Some(true)),
    );
    assert_eq!(history.entries[0].duration_secs, Some(3600));
    assert_eq!(history.entries[0].completed, Some(true));

    history.record(movie("Sintel", 300));
    assert_eq!(history.entries[0].duration_secs, Some(3600));
    assert_eq!(history.entries[0].completed, Some(true));
    assert_eq!(history.entries[0].play_count, 3);
}

#[test]
fn completed_true_survives_partial_replay_but_explicit_false_is_latest_known() {
    let mut history = History::default();
    history.record(movie("Sintel", 100).with_completed(Some(true)));
    history.record(movie("Sintel", 200).with_position(Some(42)));
    assert_eq!(history.entries[0].completed, Some(true));

    history.record(movie("Sintel", 300).with_completed(Some(false)));
    assert_eq!(history.entries[0].completed, Some(false));
}

#[test]
fn older_timestamp_replay_leaves_facts_and_entry_untouched() {
    let mut history = History::default();
    history.record(
        movie("Sintel", 200)
            .with_duration_secs(Some(3600))
            .with_watched_secs(90),
    );
    history.record(
        movie("Sintel", 50)
            .with_duration_secs(Some(9999))
            .with_watched_secs(5000),
    );
    assert_eq!(history.entries.len(), 1);
    assert_eq!(history.entries[0].played_at, 200);
    assert_eq!(history.entries[0].duration_secs, Some(3600));
    assert_eq!(history.entries[0].watched_secs, 90);
    assert_eq!(history.entries[0].play_count, 1);
}

#[test]
fn malformed_play_facts_skip_the_entry_but_siblings_survive() {
    let text = r#"{"version":1,"entries":[
        {"title":"Good Before","kind":"movie","played_at":10,"duration_secs":5400,"completed":true,"watched_secs":12,"play_count":2},
        {"title":"String Duration","kind":"movie","played_at":20,"duration_secs":"5400"},
        {"title":"String Completed","kind":"movie","played_at":30,"completed":"yes"},
        {"title":"Negative Watched","kind":"movie","played_at":40,"watched_secs":-1},
        {"title":"Float Watched","kind":"movie","played_at":50,"watched_secs":1.5},
        {"title":"Negative Count","kind":"movie","played_at":60,"play_count":-1},
        {"title":"Overflow Count","kind":"movie","played_at":70,"play_count":4294967296},
        {"title":"Good After","kind":"movie","played_at":80}
    ]}"#;
    let history = History::from_json_str(text);
    assert_eq!(history.entries.len(), 2);
    let good = &history.entries[0];
    assert_eq!(good.title, "Good Before");
    assert_eq!(good.duration_secs, Some(5400));
    assert_eq!(good.completed, Some(true));
    assert_eq!(good.watched_secs, 12);
    assert_eq!(good.play_count, 2);
    assert_eq!(history.entries[1].title, "Good After");
    assert_eq!(history.entries[1].play_count, 0);
}
