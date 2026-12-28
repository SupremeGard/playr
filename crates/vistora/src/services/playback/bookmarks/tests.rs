use serde_json::json;

use super::*;

fn key(target: &str) -> BookmarkSourceKey {
    bookmark_source_key(Some(target)).expect("canonical bookmark source key")
}

#[test]
fn source_keys_canonicalize_local_paths_and_file_urls() {
    assert_eq!(
        key("/library/Films/../Films/./Dune.mkv"),
        key("/library/Films/Dune.mkv"),
        "lexical normalization makes stable local keys"
    );
    assert_eq!(
        key("file:///library/Films/My%20Film.mkv"),
        key("/library/Films/My Film.mkv"),
        "file URLs share the local path identity"
    );
    assert_ne!(
        key("/library/Films/Dune.mkv"),
        key("/library/Shows/Dune.mkv"),
        "different local paths stay isolated"
    );
    assert_eq!(key("/library/Dune.mkv").as_str(), "local:/library/Dune.mkv");
    assert_eq!(
        key("relative/./clip.mp4").as_str(),
        "local:relative/clip.mp4"
    );
    assert_eq!(key(".").as_str(), "local:.");
}

#[test]
fn source_keys_use_torrent_identity_and_ignore_trackers() {
    let hex = "0123456789abcdef0123456789abcdef01234567";
    let base32 = "AERUKZ4JVPG66AJDIVTYTK6N54ASGRLH";
    assert_eq!(
        key(&format!(
            "magnet:?xt=urn:btih:{hex}&dn=My+Flim&tr=udp%3A%2F%2Ftracker.example%3A80"
        )),
        key(&format!("magnet:?xt=urn:btih:{hex}&tr=other")),
        "tracker and display parameters do not change torrent identity"
    );
    assert_eq!(
        key(&format!("magnet:?xt=urn:btih:{hex}&dn=One")),
        key(&format!(
            "magnet:?XT=URN:BTIH:{}&dn=Two",
            hex.to_ascii_uppercase()
        )),
        "hash case and parameter order are canonical"
    );
    assert_eq!(
        key(&format!("magnet:?xt=urn:btih:{base32}")).as_str(),
        format!("torrent:{hex}"),
        "base32 and hex representations share one torrent identity"
    );
    assert_eq!(
        key(&format!("magnet:?xt=urn%3Abtih%3A{hex}")).as_str(),
        format!("torrent:{hex}"),
        "percent-encoded xt values decode"
    );
    assert_ne!(
        key(&format!("magnet:?xt=urn:btih:{hex}")),
        key("magnet:?xt=urn:btih:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
    );
    assert_eq!(
        key("magnet:?dn=NoHash").as_str(),
        "torrent:magnet:?dn=NoHash",
        "malformed magnet fallback remains isolated"
    );
}

#[test]
fn source_keys_canonicalize_stream_urls_and_reject_missing_sources() {
    assert_eq!(
        key("HTTPS://Example.COM:443/Shows/Episode.MKV?token=AbC#t=12").as_str(),
        "stream:https://example.com/Shows/Episode.MKV?token=AbC"
    );
    assert_eq!(
        key("http://EXAMPLE.com:80/live.m3u8"),
        key("http://example.com/live.m3u8")
    );
    assert_ne!(
        key("https://example.com/live?token=one"),
        key("https://example.com/live?token=two"),
        "query distinguishes streams"
    );
    assert_eq!(bookmark_source_key(None), None);
    assert_eq!(bookmark_source_key(Some("   ")), None);
    assert_eq!(bookmark_source_key(Some(" /tmp/a\nb ")), None);
    assert_eq!(
        key("file:///library/Films/Dune.mkv"),
        key("/library/Films/Dune.mkv"),
        "local path and file URL identities match"
    );
}

#[test]
fn keys_hash_overlong_sources_deterministically_without_collapsing_them() {
    let long_prefix = format!("/library/{}/", "a".repeat(MAX_BOOKMARK_KEY_CHARS * 2));
    let first = key(&format!("{long_prefix}x"));
    let second = key(&format!("{long_prefix}y"));
    let with_parent = format!("{long_prefix}sub/../x");
    assert!(first.as_str().starts_with("local-hash:"));
    assert_eq!(first.as_str().len(), "local-hash:".len() + 32);
    assert!(first.as_str().chars().count() <= MAX_BOOKMARK_KEY_CHARS);
    assert_eq!(
        key(&with_parent),
        first,
        "parent segments normalize before hashing"
    );
    assert_ne!(first, second, "distinct long paths stay isolated");
    assert_eq!(
        BookmarkSourceKey::parse(first.as_str()),
        Some(first.clone()),
        "generated hashed keys parse canonically"
    );
    let mut store = BookmarkStore::default();
    assert!(matches!(
        store.add(&first, 5.0, None, 1),
        BookmarkAddOutcome::Added { .. }
    ));
    let recovered = BookmarkStore::from_json_value(Some(&store.to_json_value()));
    assert_eq!(
        recovered.for_source(&first).len(),
        1,
        "hashed overlong source keys round-trip through settings JSON"
    );
    assert_eq!(
        BookmarkSourceKey::parse("local-hash:0123456789ABCDEF0123456789ABCDEF")
            .map(|key| key.as_str().to_string()),
        Some("local-hash:0123456789abcdef0123456789abcdef".to_string()),
        "hash keys canonicalize hex case"
    );
    let stream = key(&format!(
        "https://example.com/{}",
        "segment/".repeat(MAX_BOOKMARK_KEY_CHARS)
    ));
    assert!(stream.as_str().starts_with("stream-hash:"));
    let torrent = key(&format!(
        "magnet:?dn={}",
        "x".repeat(MAX_BOOKMARK_KEY_CHARS * 2)
    ));
    assert!(torrent.as_str().starts_with("torrent-hash:"));
}

#[test]
fn keys_reject_malformed_junk_and_canonicalize_loaded_keys() {
    let canonical = key("/library/Film.mkv");
    assert_eq!(
        BookmarkSourceKey::parse("local: /library/./Film.mkv"),
        Some(canonical.clone()),
        "whitespace and ./ canonicalize to the stored key"
    );
    assert_eq!(
        BookmarkSourceKey::parse("local:/library/Other/../Film.mkv"),
        Some(canonical.clone()),
        "parent segments canonicalize to the stored key"
    );
    assert_eq!(
        BookmarkSourceKey::parse("stream:HTTPS://Example.COM:443/Film.MKV?q=1#frag"),
        Some(key("https://example.com/Film.MKV?q=1"))
    );
    let hash = "0123456789abcdef0123456789abcdef01234567";
    assert_eq!(
        BookmarkSourceKey::parse(&format!("torrent:{}", hash.to_ascii_uppercase())),
        Some(key(&format!("magnet:?xt=urn:btih:{hash}")))
    );
    assert_eq!(
        BookmarkSourceKey::parse(&format!("torrent:magnet:?xt=urn:btih:{hash}")),
        Some(key(&format!("magnet:?xt=urn:btih:{hash}")))
    );
    for invalid in [
        "",
        "   ",
        "film.mkv",
        "unknown:/film",
        "local:",
        "local:   ",
        "local:/a\nb",
        "torrent: ",
        "torrent:zzz",
        "torrent:",
        "stream:not-a-url",
        "stream://example.com/x",
        "local-hash:",
        "local-hash:xyz",
        "local-hash:0123",
        "local-hash:0123456789abcdef0123456789abcdef0",
        "torrent-hash:0123456789abcdef0123456789abcdeg",
        "other-hash:0123456789abcdef0123456789abcdef",
    ] {
        assert_eq!(
            BookmarkSourceKey::parse(invalid),
            None,
            "invalid stored key {invalid:?} is refused"
        );
    }
    let too_long = format!("local:{}", "x".repeat(MAX_BOOKMARK_KEY_CHARS + 1));
    assert_eq!(BookmarkSourceKey::parse(&too_long), None);
}

#[test]
fn source_keys_normalize_windows_and_unc_paths_consistently() {
    assert_eq!(
        key("file:///C:/Users/Viewer/Film.mkv"),
        key("C:/Users/Viewer/Film.mkv"),
        "Windows file URLs match drive paths"
    );
    assert_eq!(
        key("file:///C:/Users/Viewer/Film.mkv").as_str(),
        "local:C:/Users/Viewer/Film.mkv"
    );
    assert_eq!(
        key("file:///c:/Users/../Viewer/Film.mkv"),
        key("c:\\Viewer\\Film.mkv"),
        "drive letter case, backslashes, and parent segments normalize"
    );
    assert_eq!(
        key("file://localhost/C:/Users/Film.mkv"),
        key("C:/Users/Film.mkv")
    );
    assert_eq!(
        key("file://server/share/Film.mkv"),
        key("\\\\SERVER\\share\\Film.mkv"),
        "UNC file URLs and backslash UNC paths share one normalizer"
    );
    assert_eq!(
        key("file://server/share/Film.mkv").as_str(),
        "local://server/share/Film.mkv"
    );
    assert_eq!(
        key("file://server/share/./Sub/../Film.mkv"),
        key("\\\\server\\share\\Film.mkv")
    );
    assert_ne!(
        key("file://server/share/Film.mkv"),
        key("file://other/share/Film.mkv"),
        "UNC server identity stays isolated"
    );
    assert_eq!(
        key("file://localhost/library/Film.mkv"),
        key("/library/Film.mkv")
    );
}

#[test]
fn add_uses_chapter_or_generated_label_dedupes_sorts_and_removes() {
    let local = key("/library/Film.mkv");
    let mut store = BookmarkStore::default();
    let BookmarkAddOutcome::Added {
        bookmark: first,
        index: first_index,
    } = store.add(&local, 30.0, Some("  Opening\nChapter  "), 10)
    else {
        panic!("first bookmark adds");
    };
    assert_eq!(first_index, 0);
    assert_eq!(first.label, "Opening Chapter");
    assert_eq!(first.created_at_unix_secs, 10);

    let BookmarkAddOutcome::Added {
        bookmark: second,
        index: second_index,
    } = store.add(&local, 10.0, None, 11)
    else {
        panic!("second bookmark adds");
    };
    assert_eq!(second_index, 0, "sorted by position");
    assert_eq!(second.label, "Bookmark 1");
    let list = store.for_source(&local);
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].position_secs, 10.0);
    assert_eq!(list[1].position_secs, 30.0);

    let duplicate = store.add(&local, 30.8, Some("Other"), 12);
    assert_eq!(
        duplicate,
        BookmarkAddOutcome::Duplicate {
            bookmark: first.clone(),
            index: 1
        },
        "positions within the dedupe window reuse the existing bookmark"
    );
    assert_eq!(store.for_source(&local).len(), 2);

    let BookmarkAddOutcome::Added {
        bookmark: third,
        index: 1,
    } = store.add(&local, 20.0, None, 13)
    else {
        panic!("third bookmark adds");
    };
    assert_eq!(third.label, "Bookmark 2");
    assert_eq!(store.for_source(&local)[1].label, "Bookmark 2");

    let removed = store.remove(&local, 1).expect("remove middle bookmark");
    assert_eq!(removed.label, "Bookmark 2");
    assert_eq!(store.for_source(&local).len(), 2);
    assert_eq!(store.remove(&local, 99), None);
    assert_eq!(store.remove(&local, 0).map(|b| b.position_secs), Some(10.0));
    assert_eq!(store.remove(&local, 0).map(|b| b.position_secs), Some(30.0));
    assert!(!store.has_source(&local), "empty sources are pruned");
    assert!(store.is_empty());
}

#[test]
fn labels_are_sanitized_and_positions_validated() {
    let local = key("/library/Film.mkv");
    let mut store = BookmarkStore::default();
    for (position, chapter, expected) in [
        (0.0, Some("  \t\n "), "Bookmark 1"),
        (3.0, Some("A\u{0000}B\tC"), "A B C"),
        (-1.0, Some("Negative"), ""),
        (f64::NAN, Some("NaN"), ""),
        (f64::INFINITY, Some("Inf"), ""),
    ] {
        let outcome = store.add(&local, position, chapter, 1);
        if expected.is_empty() {
            assert_eq!(outcome, BookmarkAddOutcome::InvalidPosition, "{position}");
        } else {
            let BookmarkAddOutcome::Added { bookmark, .. } = outcome else {
                panic!("expected add for {position}");
            };
            assert_eq!(bookmark.label, expected);
            assert_eq!(bookmark.position_secs.round(), position.round());
        }
    }
    let long = "x".repeat(MAX_BOOKMARK_LABEL_CHARS + 25);
    let BookmarkAddOutcome::Added { bookmark, .. } = store.add(&local, 100.0, Some(&long), 2)
    else {
        panic!("long label add");
    };
    assert_eq!(bookmark.label.chars().count(), MAX_BOOKMARK_LABEL_CHARS);
    assert_eq!(sanitize_bookmark_position(1.23456), Some(1.235));
    assert_eq!(sanitize_bookmark_position(0.0), Some(0.0));
    assert_eq!(
        sanitize_bookmark_position(f64::MAX),
        None,
        "overflow after millisecond scaling is rejected"
    );
    assert_eq!(
        sanitize_bookmark_label("  two\nlines  "),
        Some("two lines".to_string())
    );
    assert_eq!(sanitize_bookmark_label("\u{0007}"), None);
}

#[test]
fn limits_bound_per_source_and_total_sources() {
    let local = key("/library/Film.mkv");
    let mut store = BookmarkStore::default();
    for index in 0..MAX_BOOKMARKS_PER_SOURCE {
        let position = f64::from(u32::try_from(index).expect("index fits")) * 5.0;
        assert!(
            matches!(
                store.add(&local, position, None, 1),
                BookmarkAddOutcome::Added { .. }
            ),
            "index {index} within per-source limit"
        );
    }
    assert_eq!(
        store.add(&local, 999_999.0, None, 1),
        BookmarkAddOutcome::LimitReached {
            limit: MAX_BOOKMARKS_PER_SOURCE
        }
    );
    assert_eq!(store.for_source(&local).len(), MAX_BOOKMARKS_PER_SOURCE);

    let mut many = BookmarkStore::default();
    for index in 0..MAX_BOOKMARK_SOURCES {
        let source = key(&format!("/library/Film-{index}.mkv"));
        assert!(
            matches!(
                many.add(&source, 1.0, None, 1),
                BookmarkAddOutcome::Added { .. }
            ),
            "source {index} within total source limit"
        );
    }
    let overflow = key("/library/Overflow.mkv");
    assert_eq!(
        many.add(&overflow, 1.0, None, 1),
        BookmarkAddOutcome::LimitReached {
            limit: MAX_BOOKMARK_SOURCES
        }
    );
    assert_eq!(many.source_count(), MAX_BOOKMARK_SOURCES);
}

#[test]
fn json_roundtrip_isolates_sources_and_recovers_malformed_entries() {
    let local = key("/library/Film.mkv");
    let torrent = key("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567");
    let stream = key("https://example.com/live.m3u8?x=1");
    let mut store = BookmarkStore::default();
    assert!(matches!(
        store.add(&local, 42.0, Some("Opening"), 100),
        BookmarkAddOutcome::Added { .. }
    ));
    assert!(matches!(
        store.add(&torrent, 10.0, None, 101),
        BookmarkAddOutcome::Added { .. }
    ));
    assert!(matches!(
        store.add(&stream, 5.0, Some("Scene"), 102),
        BookmarkAddOutcome::Added { .. }
    ));

    let value = store.to_json_value();
    assert_eq!(
        value["local:/library/Film.mkv"][0]["label"],
        json!("Opening")
    );
    assert!(
        value
            .get("torrent:0123456789abcdef0123456789abcdef01234567")
            .is_some()
    );
    assert_eq!(
        BookmarkStore::from_json_value(Some(&value)),
        store,
        "valid store round-trips"
    );
    assert_eq!(
        BookmarkStore::from_json_value(Some(&value))
            .for_source(&local)
            .len(),
        1,
        "different source identities stay isolated"
    );

    let malformed = json!({
        "local:/library/Film.mkv": [
            {"position_secs": 20.0, "label": "  Scene\tone  ", "created_at_unix_secs": 5},
            {"position_secs": 20.5, "label": "Duplicate Window"},
            {"position_secs": -3.0, "label": "Negative"},
            {"position_secs": "not a number", "label": "Bad"},
            {"position_secs": 9.0},
            {"position_secs": 8.0, "label": ""},
            "not an object",
            {"position_secs": 30.0, "label": "Last", "created_at_unix_secs": -4},
            {"position_secs": 30.2, "label": "Near Last"},
            {"position_secs": 60.0, "label": "End"}
        ],
        "bad-key": [{"position_secs": 1.0, "label": "Ignored"}],
        "stream:https://example.com/live": "not an array",
        "torrent:zzz": null
    });
    let recovered = BookmarkStore::from_json_value(Some(&malformed));
    let list = recovered.for_source(&local);
    assert_eq!(
        list.len(),
        3,
        "malformed rows and near duplicates are dropped"
    );
    assert_eq!(list[0].position_secs, 20.0);
    assert_eq!(list[0].label, "Scene one");
    assert_eq!(list[0].created_at_unix_secs, 5);
    assert_eq!(list[1].position_secs, 30.0);
    assert_eq!(list[1].created_at_unix_secs, 0);
    assert_eq!(list[2].position_secs, 60.0);
    assert_eq!(recovered.source_count(), 1);
    assert!(BookmarkStore::from_json_value(Some(&json!([]))).is_empty());
    assert!(BookmarkStore::from_json_value(None).is_empty());
}

#[test]
fn json_load_canonicalizes_keys_and_merges_duplicate_sources() {
    let local = key("/library/Film.mkv");
    let raw = json!({
        "local: /library/./Film.mkv": [
            {"position_secs": 10.0, "label": "One", "created_at_unix_secs": 1}
        ],
        "local:/library/Film.mkv": [
            {"position_secs": 50.0, "label": "Two", "created_at_unix_secs": 2}
        ],
        "local:/library/Sub/../Film.mkv": [
            {"position_secs": 10.4, "label": "Near duplicate"}
        ],
        "torrent:0123456789ABCDEF0123456789ABCDEF01234567": [
            {"position_secs": 5.0, "label": "Torrent"}
        ],
        "stream:HTTPS://Example.COM:443/Live?q=1#frag": [
            {"position_secs": 7.0, "label": "Stream"}
        ]
    });
    let recovered = BookmarkStore::from_json_value(Some(&raw));
    assert_eq!(
        recovered.source_count(),
        3,
        "noncanonical local keys merge into one canonical source"
    );
    let list = recovered.for_source(&local);
    assert_eq!(list.len(), 2, "near-duplicate canonical rows dedupe");
    assert_eq!(list[0].position_secs, 10.0);
    assert_eq!(list[0].label, "One");
    assert_eq!(list[1].position_secs, 50.0);
    assert_eq!(list[1].label, "Two");
    let torrent = key("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567");
    assert_eq!(recovered.for_source(&torrent).len(), 1);
    let stream = key("https://example.com/Live?q=1");
    assert_eq!(recovered.for_source(&stream).len(), 1);
    assert_eq!(
        recovered.to_json_value()["local:/library/Film.mkv"][0]["label"],
        json!("One"),
        "canonical keys are written back"
    );
}

#[test]
fn sanitized_store_enforces_bounds_and_clears_empty_sources() {
    let local = key("/library/Film.mkv");
    let mut oversized = Vec::new();
    for index in 0..(MAX_BOOKMARKS_PER_SOURCE + 5) {
        oversized.push(json!({
            "position_secs": f64::from(u32::try_from(index).expect("fits")) * 5.0,
            "label": format!("Bookmark {index}")
        }));
    }
    let mut raw = Map::new();
    raw.insert(
        "local:/library/Film.mkv".to_string(),
        Value::Array(oversized),
    );
    for index in 0..(MAX_BOOKMARK_SOURCES + 5) {
        raw.insert(
            format!("local:/library/Other-{index}.mkv"),
            json!([{"position_secs": 1.0, "label": "One"}]),
        );
    }
    let cleaned = BookmarkStore::from_json_value(Some(&Value::Object(raw)));
    assert!(cleaned.source_count() <= MAX_BOOKMARK_SOURCES);
    assert!(cleaned.for_source(&local).len() <= MAX_BOOKMARKS_PER_SOURCE);
    assert!(
        cleaned
            .to_json_value()
            .as_object()
            .is_some_and(|object| !object.is_empty())
    );
    let mut empty = BookmarkStore::default();
    let empty_key = key("/library/Empty.mkv");
    assert_eq!(
        empty.add(&empty_key, 1.0, Some("  "), 1),
        BookmarkAddOutcome::Added {
            bookmark: Bookmark {
                position_secs: 1.0,
                label: "Bookmark 1".to_string(),
                created_at_unix_secs: 1,
            },
            index: 0
        }
    );
    assert_eq!(empty.sanitized().for_source(&empty_key).len(), 1);
}
