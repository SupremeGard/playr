use serde_json::json;

use super::*;

const YTS_RESPONSE: &str = r#"{
        "status": "ok",
        "data": {"movie_count": 1, "movies": [{
            "id": 62245, "title": "Sintel", "title_english": "Sintel",
            "title_long": "Sintel (2010)", "year": 2010,
            "torrents": [
                {"hash": "A779FA758F2229586EEBC2E5960EB32FE5659596", "quality": "720p", "seeds": 39, "peers": 8},
                {"hash": "B779FA758F2229586EEBC2E5960EB32FE5659596", "quality": "1080p", "seeds": 120, "peers": 9}
            ]
        }]}
    }"#;

#[test]
fn yts_url_targets_the_movie_api() {
    let url = yts_search_url("night of the living dead", 10);
    assert!(
        url.starts_with("https://yts.pw/api/v2/list_movies.json?"),
        "{url}"
    );
    assert!(
        url.contains("query_term=night%20of%20the%20living%20dead"),
        "{url}"
    );
    assert!(url.contains("sort_by=seeds"), "{url}");
}

#[test]
fn yts_magnet_is_built_from_the_hash_with_trackers() {
    let magnet = magnet_from_hash("A779FA758F2229586EEBC2E5960EB32FE5659596", "Sintel (2010)");
    assert!(
        magnet.starts_with("magnet:?xt=urn:btih:a779fa758f2229586eebc2e5960eb32fe5659596"),
        "{magnet}"
    );
    assert!(magnet.contains("&dn=Sintel%20%282010%29"), "{magnet}");
    assert!(
        magnet.contains("&tr=udp%3A%2F%2Fopen.demonii.com%3A1337%2Fannounce"),
        "{magnet}"
    );
    assert!(
        magnet.contains("&tr=udp%3A%2F%2Ftracker.dler.org%3A6969%2Fannounce"),
        "{magnet}"
    );
    assert!(
        !magnet.contains("coppersurfer"),
        "dead trackers must not be advertised: {magnet}"
    );
}

#[test]
fn yts_response_becomes_one_hit_per_torrent_variant() {
    let value: Value = serde_json::from_str(YTS_RESPONSE).expect("fixture parses");
    let hits = parse_yts_movies(&value);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].title, "Sintel");
    assert_eq!(hits[0].year, Some(2010));
    assert_eq!(hits[0].quality, Some(720));
    assert_eq!(hits[0].seeds, 39);
    assert_eq!(hits[1].quality, Some(1080));
    assert_eq!(hits[0].source_name, None);
    assert_eq!(hits[0].describe(), "Sintel (2010) [720p · YTS · 39 seeds]");
    assert!(matches!(
        &hits[0].source,
        HitSource::Magnet {
            engine: Engine::Yts,
            ..
        }
    ));
}

#[test]
fn yts_movies_with_blocked_genres_are_skipped() {
    let value = json!({"data": {"movies": [
        {"title": "Clean Film", "year": 2020, "genres": ["Drama", "Comedy"],
         "torrents": [{"hash": "AAAA", "quality": "720p", "seeds": 1}]},
        {"title": "Shady Film", "year": 2020, "genres": ["Drama", "Porn"],
         "torrents": [{"hash": "BBBB", "quality": "720p", "seeds": 99}]},
        {"title": "Genreless Film", "year": 2020,
         "torrents": [{"hash": "CCCC", "quality": "720p", "seeds": 2}]}
    ]}});
    let hits = parse_yts_movies(&value);
    let titles: Vec<&str> = hits.iter().map(|hit| hit.title.as_str()).collect();
    assert_eq!(titles, ["Clean Film", "Genreless Film"], "{hits:?}");
    assert!(yts_genres_blocked(&value["data"]["movies"][1]));
    assert!(!yts_genres_blocked(&value["data"]["movies"][0]));
    assert!(!yts_genres_blocked(&json!({})));
    assert!(!yts_genres_blocked(&json!({"genres": "Porn"})));
}

#[test]
fn yts_empty_response_is_no_hits_not_an_error() {
    let empty = json!({"status": "ok", "data": {"movie_count": 0}});
    assert_eq!(parse_yts_movies(&empty).len(), 0);
}

#[test]
fn episode_hits_carry_season_and_describe_shows_it() {
    let hit = Hit {
        title: "Breaking Bad S01E02 1080p WEBRip".to_string(),
        year: None,
        downloads: 0,
        seeds: 77,
        quality: Some(1080),
        season: Some(1),
        episode: Some(2),
        episode_end: None,
        is_pack: false,
        source_name: None,
        source: HitSource::Magnet {
            magnet: "magnet:?xt=urn:btih:abc".to_string(),
            engine: Engine::Knaben,
        },
    };
    assert_eq!((hit.season, hit.episode), (Some(1), Some(2)));
    assert_eq!(
        hit.describe(),
        "Breaking Bad S01E02 1080p WEBRip [1080p · Knaben · 77 seeds]"
    );

    let mut bare = hit.clone();
    bare.title = "Breaking Bad 1080p WEBRip".to_string();
    assert_eq!(
        bare.describe(),
        "Breaking Bad 1080p WEBRip S01E02 [1080p · Knaben · 77 seeds]"
    );
}

#[test]
fn healthy_exact_match_ranks_first_and_cap_is_respected() {
    let hit = |title: &str, seeds: i64, quality: u32| Hit {
        title: title.to_string(),
        year: None,
        downloads: 0,
        seeds,
        quality: Some(quality),
        season: None,
        episode: None,
        episode_end: None,
        is_pack: false,
        source_name: None,
        source: HitSource::Magnet {
            magnet: "magnet:?xt=urn:btih:deadbeef".to_string(),
            engine: Engine::Yts,
        },
    };
    let mut hits = vec![
        hit("Sintel Trailer 1080p", 9000, 1080),
        hit("Sintel 2010 2160p", 5, 2160),
        hit("Sintel", 120, 1080),
        hit("Sintel 2010 720p", 300, 720),
    ];
    rank(&mut hits, "sintel");
    assert_eq!(hits[0].title, "Sintel");
    assert_eq!(hits[1].quality, Some(2160));
    assert_eq!(hits[2].seeds, 300);
    assert_eq!(hits[3].title, "Sintel Trailer 1080p");

    apply_quality_cap(&mut hits, Height::new(720));
    assert!(hits.iter().all(|h| h.quality == Some(720)), "{hits:?}");
}

#[test]
fn seeded_dvdrip_does_not_outrank_hd() {
    assert_eq!(
        crate::release::parse("Billu Barber 2009 Dv Drip X264 AAC-Wanxsz").quality,
        Some(480)
    );
    let rip = Hit {
        title: "Billu Barber 2009 Dv Drip X264 AAC-Wanxsz".to_string(),
        year: Some(2009),
        downloads: 0,
        seeds: 9000,
        quality: crate::release::parse("Billu Barber 2009 Dv Drip X264 AAC-Wanxsz").quality,
        season: None,
        episode: None,
        episode_end: None,
        is_pack: false,
        source_name: None,
        source: HitSource::Magnet {
            magnet: "magnet:?xt=urn:btih:deadbeef".to_string(),
            engine: Engine::Knaben,
        },
    };
    let hd = Hit {
        title: "Billu 2009 1080p BluRay x264".to_string(),
        year: Some(2009),
        downloads: 0,
        seeds: 3,
        quality: Some(1080),
        season: None,
        episode: None,
        episode_end: None,
        is_pack: false,
        source_name: None,
        source: HitSource::Magnet {
            magnet: "magnet:?xt=urn:btih:cafebabe".to_string(),
            engine: Engine::Knaben,
        },
    };
    let mut hits = vec![rip, hd];
    rank(&mut hits, "billu");
    assert_eq!(hits[0].quality, Some(1080), "{hits:?}");
    assert_eq!(hits[1].quality, Some(480), "{hits:?}");
}

#[test]
fn cap_above_every_hit_is_ignored() {
    let mut hits = vec![Hit {
        title: "Sintel".to_string(),
        year: None,
        downloads: 0,
        seeds: 1,
        quality: Some(2160),
        season: None,
        episode: None,
        episode_end: None,
        is_pack: false,
        source_name: None,
        source: HitSource::Magnet {
            magnet: "magnet:?xt=urn:btih:deadbeef".to_string(),
            engine: Engine::Yts,
        },
    }];
    apply_quality_cap(&mut hits, Height::new(720));
    assert_eq!(hits.len(), 1);
}

proptest::proptest! {
    #[test]
    fn release_parser_never_panics_on_arbitrary_text(text in ".*") {
        let _ = crate::release::parse(&text).quality;
        let _ = crate::release::parse(&text).year;
    }
}
