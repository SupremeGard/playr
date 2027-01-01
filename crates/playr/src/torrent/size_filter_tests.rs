use serde_json::json;

use super::*;

#[test]
fn yts_parse_skips_oversized_movies_and_keeps_under_cap() {
    let cap = crate::media_limit::MAX_REMOTE_VIDEO_BYTES;
    let value = json!({"data": {"movies": [{
        "title": "Sintel",
        "year": 2010,
        "torrents": [
            {"hash": "A1", "quality": "2160p", "seeds": 10,
             "size_bytes": 78_300_000_000u64},
            {"hash": "A2", "quality": "1080p", "seeds": 9,
             "size_bytes": 1_400_000_000u64},
            {"hash": "A3", "quality": "1080p", "seeds": 8, "size_bytes": cap},
            {"hash": "A4", "quality": "1080p", "seeds": 7, "size_bytes": cap + 1},
            {"hash": "A5", "quality": "720p", "seeds": 6,
             "size_bytes": "1400000000"},
            {"hash": "A6", "quality": "720p", "seeds": 5,
             "size_bytes": "78300000000"}
        ]
    }]}});
    let hits = parse_yts_movies(&value);
    let seeds: Vec<i64> = hits.iter().map(|hit| hit.seeds).collect();
    assert_eq!(seeds, [9, 8, 6], "{hits:?}");
}

#[test]
fn yts_parse_falls_back_to_size_text() {
    let value = json!({"data": {"movies": [{
        "title": "The Odyssey",
        "year": 2026,
        "torrents": [
            {"hash": "B1", "quality": "2160p", "seeds": 4, "size": "78.3 GB"},
            {"hash": "B2", "quality": "1080p", "seeds": 3, "size": "1.4 GB"},
            {"hash": "B3", "quality": "1080p", "seeds": 2,
             "size_bytes": "bad", "size": "78.3 GB"},
            {"hash": "B4", "quality": "1080p", "seeds": 1,
             "size_bytes": "bad", "size": "1.4 GB"},
            {"hash": "B5", "quality": "480p", "seeds": 0, "size": "unknown"},
            {"hash": "B6", "quality": "720p", "seeds": 6, "size": "30 GiB"}
        ]
    }]}});
    let hits = parse_yts_movies(&value);
    let seeds: Vec<i64> = hits.iter().map(|hit| hit.seeds).collect();
    assert_eq!(seeds, [3, 1, 0, 6], "{hits:?}");
}
