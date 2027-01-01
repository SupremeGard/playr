use serde_json::Value;

use super::tests_support::{episode, movie};
use super::*;

#[test]
fn json_shape_carries_version_and_entries() {
    let mut history = History::default();
    history.record(movie("Sintel", 1_700_000_000));
    history.record(episode("Dark", 1, 2, 1_700_000_060));
    let value = history.to_json_value();
    let text = serde_json::to_string_pretty(&value).expect("value serializes");
    let expected: Value = serde_json::from_str(
        "{\n  \"entries\": [\n    {\n      \"kind\": \"movie\",\n      \"play_count\": 1,\n      \"played_at\": 1700000000,\n      \"title\": \"Sintel\"\n    },\n    {\n      \"episode\": 2,\n      \"kind\": \"episode\",\n      \"play_count\": 1,\n      \"played_at\": 1700000060,\n      \"season\": 1,\n      \"title\": \"Dark\"\n    }\n  ],\n  \"version\": 1\n}",
    )
    .expect("expected shape parses");
    assert_eq!(
        serde_json::from_str::<Value>(&text).expect("output parses"),
        expected
    );
    assert_eq!(History::from_json_value(&value), history);
    assert_eq!(History::from_json_str(&text), history);
}

#[test]
fn position_roundtrips_and_old_files_without_it_load() {
    let mut with_pos = History::default();
    with_pos.record(movie("Sintel", 100).with_position(Some(3723)));
    let text = with_pos.to_json_str();
    assert!(text.contains("\"position_secs\":3723"), "{text}");
    assert_eq!(History::from_json_str(&text), with_pos);
    assert_eq!(
        History::from_json_str(&text).entries[0].position_secs,
        Some(3723)
    );

    let mut without = History::default();
    without.record(movie("Sintel", 100));
    let text = without.to_json_str();
    assert!(!text.contains("position_secs"), "{text}");
    assert_eq!(History::from_json_str(&text), without);

    let old = History::from_json_str(
        r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":10},{"title":"Dark","kind":"movie","played_at":20,"position_secs":null}]}"#,
    );
    assert_eq!(old.entries.len(), 2);
    assert_eq!(old.entries[0].position_secs, None);
    assert_eq!(old.entries[1].position_secs, None);
}

#[test]
fn position_is_not_part_of_the_dedup_key() {
    let mut history = History::default();
    history.record(movie("Sintel", 100).with_position(Some(10)));
    history.record(movie("Sintel", 200).with_position(Some(3723)));
    assert_eq!(history.entries.len(), 1);
    assert_eq!(history.entries[0].position_secs, Some(3723));
    let entry = HistoryEntry::now_with_position("Sintel", HistoryKind::Movie, None, None, Some(5));
    assert_eq!(entry.position_secs, Some(5));
}

#[test]
fn subtitle_pref_roundtrips_each_variant_and_omits_when_absent() {
    assert_eq!(movie("Sintel", 100).subtitle_pref, None);
    assert_eq!(episode("Dark", 1, 1, 100).subtitle_pref, None);
    assert_eq!(
        HistoryEntry::now("Sintel", HistoryKind::Movie, None, None).subtitle_pref,
        None
    );

    let mut lang = History::default();
    lang.record(
        movie("Sintel", 100).with_subtitle_pref(Some(SubtitlePref::Lang("en".to_string()))),
    );
    let text = lang.to_json_str();
    assert!(text.contains("\"subtitle_pref\":\"en\""), "{text}");
    assert_eq!(History::from_json_str(&text), lang);

    let mut none_pref = History::default();
    none_pref.record(movie("Sintel", 100).with_subtitle_pref(Some(SubtitlePref::None)));
    let text = none_pref.to_json_str();
    assert!(text.contains("\"subtitle_pref\":\"none\""), "{text}");
    let loaded = History::from_json_str(&text);
    assert_eq!(loaded, none_pref);
    assert_eq!(loaded.entries[0].subtitle_pref, Some(SubtitlePref::None));

    let mut without = History::default();
    without.record(movie("Sintel", 100));
    let text = without.to_json_str();
    assert!(!text.contains("subtitle_pref"), "{text}");
    assert_eq!(History::from_json_str(&text), without);

    let old = History::from_json_str(
        r#"{"version":1,"entries":[{"title":"Sintel","kind":"movie","played_at":10},{"title":"Dark","kind":"movie","played_at":20,"subtitle_pref":null}]}"#,
    );
    assert_eq!(old.entries.len(), 2);
    assert_eq!(old.entries[0].subtitle_pref, None);
    assert_eq!(old.entries[1].subtitle_pref, None);
}

#[test]
fn subtitle_pref_none_spelling_is_the_no_subtitles_pref_not_a_language() {
    let history = History::from_json_str(
        r#"{"version":1,"entries":[
            {"title":"A","kind":"movie","played_at":10,"subtitle_pref":"NoNe"},
            {"title":"B","kind":"movie","played_at":20,"subtitle_pref":" none "},
            {"title":"C","kind":"movie","played_at":30,"subtitle_pref":"EN"},
            {"title":"D","kind":"movie","played_at":40,"subtitle_pref":" Pt-Br "}
        ]}"#,
    );
    assert_eq!(history.entries.len(), 4);
    assert_eq!(history.entries[0].subtitle_pref, Some(SubtitlePref::None));
    assert_eq!(history.entries[1].subtitle_pref, Some(SubtitlePref::None));
    assert_eq!(
        history.entries[2].subtitle_pref,
        Some(SubtitlePref::Lang("en".to_string()))
    );
    assert_eq!(
        history.entries[3].subtitle_pref,
        Some(SubtitlePref::Lang("pt-br".to_string()))
    );
    for entry in &history.entries[..2] {
        assert_ne!(
            entry.subtitle_pref,
            Some(SubtitlePref::Lang("none".to_string()))
        );
    }
}

#[test]
fn malformed_subtitle_pref_skips_the_entry_but_siblings_survive() {
    let text = r#"{"version":1,"entries":[
        {"title":"Good Before","kind":"movie","played_at":10,"subtitle_pref":"en"},
        {"title":"Number","kind":"movie","played_at":20,"subtitle_pref":42},
        {"title":"Empty","kind":"movie","played_at":30,"subtitle_pref":""},
        {"title":"Blank","kind":"movie","played_at":35,"subtitle_pref":"  "},
        {"title":"Object","kind":"movie","played_at":40,"subtitle_pref":{"lang":"en"}},
        {"title":"Array","kind":"movie","played_at":45,"subtitle_pref":["en"]},
        {"title":"Bool","kind":"movie","played_at":50,"subtitle_pref":true},
        {"title":"Good After","kind":"movie","played_at":60,"subtitle_pref":"none"}
    ]}"#;
    let history = History::from_json_str(text);
    assert_eq!(
        history.entries,
        vec![
            movie("Good Before", 10).with_subtitle_pref(Some(SubtitlePref::Lang("en".to_string()))),
            movie("Good After", 60).with_subtitle_pref(Some(SubtitlePref::None)),
        ]
    );
}

#[test]
fn subtitle_pref_is_not_part_of_the_dedup_key_and_latest_replacement_carries_it() {
    let mut history = History::default();
    history.record(
        movie("Sintel", 100).with_subtitle_pref(Some(SubtitlePref::Lang("en".to_string()))),
    );
    history.record(movie("Sintel", 200).with_subtitle_pref(Some(SubtitlePref::None)));
    assert_eq!(history.entries.len(), 1);
    assert_eq!(history.entries[0].subtitle_pref, Some(SubtitlePref::None));

    history
        .record(movie("Sintel", 50).with_subtitle_pref(Some(SubtitlePref::Lang("fr".to_string()))));
    assert_eq!(history.entries.len(), 1);
    assert_eq!(history.entries[0].played_at, 200);
    assert_eq!(history.entries[0].subtitle_pref, Some(SubtitlePref::None));
}

#[test]
fn tmdb_id_and_genres_roundtrip_and_omit_when_absent() {
    assert_eq!(movie("Sintel", 100).tmdb_id, None);
    assert_eq!(movie("Sintel", 100).genres, [] as [String; 0]);
    assert_eq!(episode("Dark", 1, 1, 100).tmdb_id, None);
    assert_eq!(episode("Dark", 1, 1, 100).genres, [] as [String; 0]);
    assert_eq!(
        HistoryEntry::now("Sintel", HistoryKind::Movie, None, None).tmdb_id,
        None
    );

    let mut with_meta = History::default();
    with_meta.record(
        movie("Sintel", 100)
            .with_tmdb_id(Some("550".to_string()))
            .with_genres(vec!["Drama".to_string(), "Comedy".to_string()]),
    );
    let text = with_meta.to_json_str();
    assert!(text.contains("\"tmdb_id\":\"550\""), "{text}");
    assert!(text.contains("\"genres\":[\"Drama\",\"Comedy\"]"), "{text}");
    assert_eq!(History::from_json_str(&text), with_meta);

    let mut without = History::default();
    without.record(movie("Sintel", 100));
    let text = without.to_json_str();
    assert!(!text.contains("tmdb_id"), "{text}");
    assert!(!text.contains("genres"), "{text}");
    assert_eq!(History::from_json_str(&text), without);
}

#[test]
fn pre_change_v1_fixture_loads_with_none_tmdb_and_empty_genres() {
    let old = History::from_json_str(
        r#"{"version":1,"entries":[
            {"title":"Sintel","kind":"movie","played_at":10},
            {"title":"Dark","kind":"episode","season":1,"episode":2,"played_at":20,"tmdb_id":null,"genres":null}
        ]}"#,
    );
    assert_eq!(old.entries.len(), 2);
    assert_eq!(old.entries[0].tmdb_id, None);
    assert_eq!(old.entries[0].genres, [] as [String; 0]);
    assert_eq!(old.entries[1].tmdb_id, None);
    assert_eq!(old.entries[1].genres, [] as [String; 0]);
    let mut expected = serde_json::Map::new();
    expected.insert("kind".to_string(), Value::String("movie".to_string()));
    expected.insert("played_at".to_string(), Value::from(10));
    expected.insert("title".to_string(), Value::String("Sintel".to_string()));
    assert_eq!(old.entries[0].to_json_value(), Value::Object(expected));
}

#[test]
fn new_fields_keep_v1_top_level_shape_for_old_readers() {
    let mut history = History::default();
    history.record(
        movie("Sintel", 100)
            .with_tmdb_id(Some("550".to_string()))
            .with_genres(vec!["Drama".to_string()]),
    );
    let value = history.to_json_value();
    assert!(has_supported_shape(&value));
    let object = value.as_object().expect("history is an object");
    let mut top_keys: Vec<&str> = object.keys().map(String::as_str).collect();
    top_keys.sort_unstable();
    assert_eq!(top_keys, ["entries", "version"]);
    assert_eq!(object.get("version"), Some(&Value::from(FORMAT_VERSION)));
    assert_eq!(FORMAT_VERSION, 1);
    let entries = object
        .get("entries")
        .and_then(Value::as_array)
        .expect("entries");
    let old_entry = entries[0].as_object().expect("entry object");
    assert_eq!(
        old_entry.get("title"),
        Some(&Value::String("Sintel".to_string()))
    );
    assert_eq!(
        old_entry.get("kind"),
        Some(&Value::String("movie".to_string()))
    );
    assert_eq!(old_entry.get("played_at"), Some(&Value::from(100)));
}

#[test]
fn malformed_tmdb_id_or_genres_skips_the_entry_but_siblings_survive() {
    let text = r#"{"version":1,"entries":[
        {"title":"Good Before","kind":"movie","played_at":10,"tmdb_id":"550","genres":["Drama"]},
        {"title":"Numeric Id","kind":"movie","played_at":20,"tmdb_id":550},
        {"title":"String Genres","kind":"movie","played_at":30,"genres":"Drama"},
        {"title":"Numeric Genre","kind":"movie","played_at":40,"genres":["Drama",7]},
        {"title":"Object Genres","kind":"movie","played_at":50,"genres":{"name":"Drama"}},
        {"title":"Good After","kind":"movie","played_at":60}
    ]}"#;
    let history = History::from_json_str(text);
    assert_eq!(
        history.entries,
        vec![
            movie("Good Before", 10)
                .with_tmdb_id(Some("550".to_string()))
                .with_genres(vec!["Drama".to_string()]),
            movie("Good After", 60),
        ]
    );
}
