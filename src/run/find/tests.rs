use super::*;
use crate::search::{HitSource, prefer_episode};

#[test]
fn episode_preference_is_a_stable_partition() {
    let hit = |season: Option<u32>, episode: Option<u32>, end: Option<u32>| Hit {
        title: format!("show-{season:?}-{episode:?}-{end:?}"),
        year: None,
        downloads: 0,
        seeds: 0,
        quality: None,
        season,
        episode,
        episode_end: end,
        is_pack: false,
        source_name: None,
        source: HitSource::Archive {
            identifier: "x".to_string(),
        },
    };
    let mut hits = vec![
        hit(Some(1), Some(2), None),
        hit(Some(1), Some(3), None),
        hit(None, None, None),
        hit(Some(1), Some(3), Some(4)),
    ];
    prefer_episode(&mut hits, Some(1), Some(3));
    assert_eq!(hits[0].episode, Some(3));
    assert_eq!(hits[0].episode_end, None);
    assert_eq!(hits[1].episode_end, Some(4));
    assert_eq!(hits[2].episode, Some(2));
    assert_eq!(hits[3].season, None);

    let mut hits = vec![hit(None, None, None), hit(Some(2), Some(1), None)];
    prefer_episode(&mut hits, None, None);
    assert_eq!(hits[0].season, None);
    prefer_episode(&mut hits, Some(2), None);
    assert_eq!(hits[0].season, Some(2));
}

#[test]
fn episode_preference_surfaces_episode_hits_over_packs_in_tiers() {
    let hit = |title: &str,
               season: Option<u32>,
               episode: Option<u32>,
               end: Option<u32>,
               is_pack: bool| Hit {
        title: title.to_string(),
        year: None,
        downloads: 0,
        seeds: 0,
        quality: None,
        season,
        episode,
        episode_end: end,
        is_pack,
        source_name: None,
        source: HitSource::Archive {
            identifier: "x".to_string(),
        },
    };
    let fixture = || {
        vec![
            hit("S05 pack", Some(5), None, None, true),
            hit("S01 pack", Some(1), None, None, true),
            hit("S01E02 exact", Some(1), Some(2), None, false),
            hit("S01E02-E03 range", Some(1), Some(2), Some(3), false),
            hit("S01-S05 pack", Some(1), None, Some(5), true),
            hit("movie", None, None, None, false),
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
}

#[test]
fn effective_subtitle_prefers_explicit_cli_lang_over_memory() {
    let remembered = SubtitlePref::Lang("en".to_string());
    assert_eq!(
        effective_subtitle(Some("fr"), None, Some(&remembered)),
        (Some("fr".to_string()), None)
    );
}

#[test]
fn effective_subtitle_prefers_explicit_cli_pick_over_memory() {
    let remembered = SubtitlePref::Lang("en".to_string());
    assert_eq!(
        effective_subtitle(None, Some(2), Some(&remembered)),
        (None, Some(2))
    );
    assert_eq!(
        effective_subtitle(None, Some(0), Some(&remembered)),
        (None, Some(0))
    );
}

#[test]
fn effective_subtitle_applies_remembered_lang_only_when_cli_is_silent() {
    let remembered = SubtitlePref::Lang("en".to_string());
    assert_eq!(
        effective_subtitle(None, None, Some(&remembered)),
        (Some("en".to_string()), None)
    );
}

#[test]
fn effective_subtitle_applies_remembered_none_as_pick_zero() {
    assert_eq!(
        effective_subtitle(None, None, Some(&SubtitlePref::None)),
        (None, Some(0))
    );
}

#[test]
fn effective_subtitle_without_memory_or_cli_is_unchanged() {
    assert_eq!(effective_subtitle(None, None, None), (None, None));
}

#[test]
fn effective_subtitle_explicit_lang_wins_over_remembered_none() {
    assert_eq!(
        effective_subtitle(Some("fr"), None, Some(&SubtitlePref::None)),
        (Some("fr".to_string()), None)
    );
    assert_eq!(
        effective_subtitle(Some("fr"), Some(2), Some(&SubtitlePref::None)),
        (Some("fr".to_string()), Some(2))
    );
}
