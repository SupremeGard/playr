use proptest::prelude::*;

use super::*;

fn hit(identifier: &str, title: &str, downloads: i64) -> Hit {
    Hit {
        title: title.to_string(),
        year: None,
        downloads,
        seeds: 0,
        quality: None,
        season: None,
        episode: None,
        episode_end: None,
        is_pack: false,
        source_name: None,
        source: HitSource::Archive {
            identifier: identifier.to_string(),
        },
    }
}

#[test]
fn source_log_line_names_engine_and_resolved_url() {
    let resolved = Source {
        url: "https://vz.example.net/uuid/playlist.m3u8".to_string(),
        title: "Fixture Film".to_string(),
    };
    let archive = hit("sintel", "Sintel", 7);
    assert_eq!(
        archive.source_log_line(&resolved),
        "engine=Archive id=sintel url=https://vz.example.net/uuid/playlist.m3u8"
    );
    let mut magnet = hit("sintel", "Sintel", 7);
    magnet.source = HitSource::Magnet {
        magnet: "magnet:?xt=urn:btih:abc".to_string(),
        engine: Engine::Knaben,
    };
    let magnet_source = Source {
        url: "magnet:?xt=urn:btih:abc".to_string(),
        title: "Sintel".to_string(),
    };
    assert_eq!(
        magnet.source_log_line(&magnet_source),
        "engine=Knaben kind=magnet url=magnet:?xt=urn:btih:abc"
    );
}

#[test]
fn shared_agent_is_process_wide_singleton() {
    assert!(
        std::ptr::eq(shared_agent(), shared_agent()),
        "shared_agent() must return the same process-wide Agent (connection reuse)"
    );
}

#[test]
fn search_is_limited_to_curated_collections() {
    let url = search_url("avengers endgame", 40);
    assert!(url.contains("collection%3Afeature_films"), "{url}");
    assert!(url.contains("collection%3Aopen-film-trust"), "{url}");
    assert!(
        !url.contains("licenseurl"),
        "a self-declared licence must not be enough: {url}"
    );
}

#[test]
fn encodes_queries_and_keeps_path_slashes() {
    assert_eq!(
        percent_encode("night of the living dead", false),
        "night%20of%20the%20living%20dead"
    );
    assert_eq!(percent_encode("a/b(c).mp4", true), "a/b%28c%29.mp4");
    assert_eq!(percent_encode("a/b", false), "a%2Fb");
}

#[test]
fn episode_tiers_order_exact_range_pack_and_fallbacks() {
    let episode_hit = |title: &str,
                       season: Option<u32>,
                       episode: Option<u32>,
                       end: Option<u32>,
                       is_pack: bool| {
        let mut entry = hit(title, title, 0);
        entry.season = season;
        entry.episode = episode;
        entry.episode_end = end;
        entry.is_pack = is_pack;
        entry
    };
    let exact = episode_hit("exact", Some(1), Some(2), None, false);
    let range = episode_hit("range", Some(1), Some(1), Some(3), false);
    let season_pack = episode_hit("season pack", Some(1), None, None, true);
    let covering = episode_hit("covering pack", Some(1), None, Some(2), true);
    let multi_season = episode_hit("multi season", Some(1), None, Some(3), true);
    let wrong = episode_hit("wrong", Some(2), Some(2), None, false);

    assert_eq!(episode_tier(&exact, 1, Some(2)), 0);
    assert_eq!(episode_tier(&range, 1, Some(2)), 1);
    assert_eq!(episode_tier(&season_pack, 1, Some(2)), 2);
    assert_eq!(episode_tier(&covering, 1, Some(2)), 3);
    assert_eq!(episode_tier(&wrong, 1, Some(2)), 4);
    assert_eq!(episode_tier(&season_pack, 1, None), 0);
    assert_eq!(episode_tier(&covering, 1, None), 0);
    assert_eq!(episode_tier(&multi_season, 2, None), 1);
    assert_eq!(episode_tier(&wrong, 1, None), 2);

    let mut hits = vec![wrong, covering, season_pack, range, exact];
    prefer_episode(&mut hits, Some(1), Some(2));
    let titles: Vec<&str> = hits.iter().map(|entry| entry.title.as_str()).collect();
    assert_eq!(
        titles,
        ["exact", "range", "season pack", "covering pack", "wrong"]
    );
}

#[test]
fn exact_title_beats_a_popular_trailer() {
    let mut hits = vec![
        hit("trailer", "Sintel Trailer", 9000),
        hit("film", "Sintel", 10),
        hit("vodo", "Sintel / VODO / 138", 800),
    ];
    rank(&mut hits, "sintel");
    assert!(matches!(&hits[0].source, HitSource::Archive { identifier } if identifier == "film"));
    assert!(
        matches!(&hits[1].source, HitSource::Archive { identifier } if identifier == "trailer")
    );
}

fn percent_decode(encoded: &str) -> Vec<u8> {
    let bytes = encoded.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).expect("hex pair");
            decoded.push(u8::from_str_radix(hex, 16).expect("hex byte"));
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    decoded
}

proptest::proptest! {
    #[test]
    fn percent_encode_roundtrips(text in ".*", keep_slash in any::<bool>()) {
        let encoded = percent_encode(&text, keep_slash);
        prop_assert_eq!(percent_decode(&encoded), text.as_bytes().to_vec());
        if !keep_slash {
            prop_assert!(!encoded.contains('/'));
        }
        prop_assert!(encoded.is_ascii());
    }

    #[test]
    fn percent_encode_leaves_unreserved_untouched(text in "[A-Za-z0-9_.~-]*") {
        prop_assert_eq!(percent_encode(&text, false), text);
    }
}
