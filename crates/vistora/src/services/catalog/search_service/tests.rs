use super::to_media_ref;
use playr::backend::error::Engine;
use playr::backend::search::{Hit, HitSource, prefer_episode};

fn hit(source: HitSource) -> Hit {
    Hit {
        title: "Sintel".to_string(),
        year: Some(2010),
        downloads: 0,
        seeds: 0,
        quality: None,
        season: None,
        episode: None,
        episode_end: None,
        is_pack: false,
        source,
        source_name: None,
    }
}

#[test]
fn archive_hits_get_the_title_as_play_target() {
    let archive = to_media_ref(&hit(HitSource::Archive {
        identifier: "sintel".to_string(),
    }));
    assert_eq!(archive.play_target.as_deref(), Some("Sintel"));
    assert_eq!(archive.source_label, "Catalog");
}

#[test]
fn archive_hit_populates_archive_id_and_movie_kind() {
    use crate::services::MediaKind;

    let archive = to_media_ref(&hit(HitSource::Archive {
        identifier: "sintel-2010".to_string(),
    }));
    assert_eq!(archive.external_ids.archive.as_deref(), Some("sintel-2010"));
    assert_eq!(archive.external_ids.infohash, None);
    assert_eq!(archive.external_ids.tmdb, None);
    assert_eq!(archive.kind, MediaKind::Movie);
}

#[test]
fn magnet_movie_hit_is_external_ref_with_infohash() {
    use crate::services::MediaKind;

    let hash = "a779fa758f2229586eebc2e5960eb32fe5659596";
    let magnet = to_media_ref(&hit(HitSource::Magnet {
        magnet: format!("magnet:?xt=urn:btih:{hash}&dn=Sintel"),
        engine: Engine::Yts,
    }));
    assert_eq!(magnet.kind, MediaKind::ExternalRef);
    assert_eq!(magnet.external_ids.infohash.as_deref(), Some(hash));
}

#[test]
fn pack_and_episode_hits_become_season_and_episode() {
    use crate::services::MediaKind;

    let mut pack = hit(HitSource::Magnet {
        magnet: "magnet:?xt=urn:btih:abc".to_string(),
        engine: Engine::Yts,
    });
    pack.season = Some(1);
    pack.is_pack = true;
    let pack = to_media_ref(&pack);
    assert_eq!(pack.kind, MediaKind::Season);
    assert_eq!(pack.episode_label.as_deref(), Some("S01"));

    let mut episode = hit(HitSource::Magnet {
        magnet: "magnet:?xt=urn:btih:abc".to_string(),
        engine: Engine::Yts,
    });
    episode.season = Some(2);
    episode.episode = Some(3);
    let episode = to_media_ref(&episode);
    assert_eq!(episode.kind, MediaKind::Episode);
    assert_eq!(episode.episode_label.as_deref(), Some("S02E03"));
}

#[test]
fn infohash_from_magnet_extracts_btih_param() {
    use super::infohash_from_magnet;

    assert_eq!(
        infohash_from_magnet("magnet:?xt=urn:btih:ABC123&dn=Sintel&tr=udp://x"),
        Some("ABC123".to_string())
    );
    assert_eq!(
        infohash_from_magnet("magnet:?dn=Sintel&xt=urn:btih:DEF456"),
        Some("DEF456".to_string())
    );
    assert_eq!(
        infohash_from_magnet("magnet:?xt=URN:BTIH:abc&dn=x"),
        Some("abc".to_string())
    );
    assert_eq!(infohash_from_magnet("magnet:?dn=Sintel"), None);
    assert_eq!(infohash_from_magnet("magnet:?xt=urn:btih:&dn=x"), None);
    assert_eq!(infohash_from_magnet("Sintel"), None);
}

fn tier_hit(
    title: &str,
    season: Option<u32>,
    episode: Option<u32>,
    end: Option<u32>,
    is_pack: bool,
) -> Hit {
    Hit {
        title: title.to_string(),
        year: None,
        downloads: 0,
        seeds: 0,
        quality: None,
        season,
        episode,
        episode_end: end,
        is_pack,
        source: HitSource::Archive {
            identifier: "x".to_string(),
        },
        source_name: None,
    }
}

#[test]
fn episode_tiers_mirror_the_cli_ranking() {
    let fixture = || {
        vec![
            tier_hit("S05 pack", Some(5), None, None, true),
            tier_hit("S01 pack", Some(1), None, None, true),
            tier_hit("S01E02 exact", Some(1), Some(2), None, false),
            tier_hit("S01E02-E03 range", Some(1), Some(2), Some(3), false),
            tier_hit("S01-S05 pack", Some(1), None, Some(5), true),
            tier_hit("movie", None, None, None, false),
        ]
    };
    let titles = |hits: &[Hit]| hits.iter().map(|hit| hit.title.clone()).collect::<Vec<_>>();

    let mut hits = fixture();
    prefer_episode(&mut hits, Some(1), Some(2));
    assert_eq!(
        titles(&hits),
        [
            "S01E02 exact",
            "S01E02-E03 range",
            "S01 pack",
            "S01-S05 pack",
            "S05 pack",
            "movie",
        ]
    );

    let mut hits = fixture();
    prefer_episode(&mut hits, Some(1), None);
    assert_eq!(
        titles(&hits),
        [
            "S01 pack",
            "S01E02 exact",
            "S01E02-E03 range",
            "S01-S05 pack",
            "S05 pack",
            "movie",
        ]
    );

    let mut hits = vec![
        tier_hit("movie", None, None, None, false),
        tier_hit("S02E01", Some(2), Some(1), None, false),
    ];
    prefer_episode(&mut hits, None, None);
    assert_eq!(titles(&hits), ["movie", "S02E01"]);
}

#[test]
fn magnet_hits_keep_the_magnet_as_play_target() {
    let magnet = to_media_ref(&hit(HitSource::Magnet {
        magnet: "magnet:?xt=urn:btih:abc".to_string(),
        engine: Engine::Yts,
    }));
    assert_eq!(
        magnet.play_target.as_deref(),
        Some("magnet:?xt=urn:btih:abc")
    );
}

#[test]
fn release_hit_cleans_display_title_and_keeps_target_and_facts() {
    use crate::services::MediaKind;

    let raw_title =
        "The O.C. Season 01 S01 (1080p WEB-DL x265 HEVC EAC3 Dolby Digital Plus) NoGroup";
    let mut raw = hit(HitSource::Magnet {
        magnet: "magnet:?xt=urn:btih:abc".to_string(),
        engine: Engine::Knaben,
    });
    raw.title = raw_title.to_string();
    raw.season = Some(1);
    raw.is_pack = true;
    raw.quality = Some(1080);
    raw.seeds = 2;
    let media = to_media_ref(&raw);
    assert_eq!(media.title, "The O.C.");
    assert_eq!(media.kind, MediaKind::Season);
    assert_eq!(media.episode_label.as_deref(), Some("S01"));
    assert_eq!(media.quality, Some(1080));
    assert_eq!(media.seeds, 2);
    assert_eq!(
        media.play_target.as_deref(),
        Some("magnet:?xt=urn:btih:abc")
    );
    assert!(
        media.id.contains(raw_title),
        "stable raw id stays derived from the release"
    );
}

#[test]
fn archive_release_hits_keep_raw_title_as_play_target() {
    let raw_title =
        "The O.C. Season 01 S01 (1080p WEB-DL x265 HEVC EAC3 Dolby Digital Plus) NoGroup";
    let mut raw = hit(HitSource::Archive {
        identifier: "the-o-c-s01".to_string(),
    });
    raw.title = raw_title.to_string();
    raw.season = Some(1);
    raw.is_pack = true;
    let media = to_media_ref(&raw);
    assert_eq!(media.title, "The O.C.");
    assert_eq!(media.play_target.as_deref(), Some(raw_title));
}

#[test]
fn movie_release_cleans_title_while_keeping_year_quality_and_group_removed() {
    let mut raw = hit(HitSource::Magnet {
        magnet: "magnet:?xt=urn:btih:def".to_string(),
        engine: Engine::Yts,
    });
    raw.title = "Sintel.2010.1080p.WEBRip.x264-GROUP".to_string();
    raw.year = Some(2010);
    raw.quality = Some(1080);
    let media = to_media_ref(&raw);
    assert_eq!(media.title, "Sintel");
    assert_eq!(media.year, Some(2010));
    assert_eq!(media.quality, Some(1080));
    assert_eq!(
        media.play_target.as_deref(),
        Some("magnet:?xt=urn:btih:def")
    );
}
