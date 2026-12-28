use super::*;

#[test]
fn title_hit_ordering_uses_canonical_episode_tiers_and_skips_conflicts() {
    let mut hits = vec![
        test_hit("zero exact", &test_magnet('a'), 0, Some(2), Some(3)),
        test_hit("seeded exact", &test_magnet('b'), 10, Some(2), Some(3)),
        test_hit_shape(
            "range zero",
            &test_magnet('c'),
            0,
            (Some(2), Some(2)),
            (Some(4), false),
        ),
        test_hit_shape(
            "range seeded",
            &test_magnet('d'),
            5,
            (Some(2), Some(3)),
            (Some(4), false),
        ),
        test_hit_shape(
            "matching pack",
            &test_magnet('e'),
            0,
            (Some(2), None),
            (None, true),
        ),
        test_hit_shape(
            "covering pack seeded",
            &test_magnet('f'),
            7,
            (Some(1), None),
            (Some(2), true),
        ),
        test_hit(
            "wrong episode seeded",
            &test_magnet('g'),
            99,
            Some(2),
            Some(4),
        ),
        test_hit_shape(
            "wrong season pack",
            &test_magnet('h'),
            99,
            (Some(3), None),
            (None, true),
        ),
        test_hit(
            "wrong season single",
            &test_magnet('i'),
            50,
            Some(3),
            Some(3),
        ),
    ];
    order_title_hits(&mut hits, Some(2), Some(3));
    let titles: Vec<&str> = hits.iter().map(|hit| hit.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "seeded exact",
            "zero exact",
            "range seeded",
            "range zero",
            "matching pack",
            "covering pack seeded",
        ],
        "canonical exact/range/pack tiers sort first, seeded lead within a tier, conflicting hits are dropped"
    );
}

#[test]
fn title_hit_ordering_deprioritizes_zero_seed_hits_within_episode_tier() {
    let mut hits = vec![
        test_hit("zero exact 1", &test_magnet('a'), 0, Some(1), Some(2)),
        test_hit("seeded exact 1", &test_magnet('b'), 10, Some(1), Some(2)),
        test_hit("zero exact 2", &test_magnet('c'), 0, Some(1), Some(2)),
        test_hit("seeded exact 2", &test_magnet('d'), 5, Some(1), Some(2)),
    ];
    order_title_hits(&mut hits, Some(1), Some(2));
    let titles: Vec<&str> = hits.iter().map(|hit| hit.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "seeded exact 1",
            "seeded exact 2",
            "zero exact 1",
            "zero exact 2"
        ],
        "seeded hits lead within the requested tier, preserving stable order"
    );

    let mut all_zero = vec![
        test_hit("first", &test_magnet('a'), 0, Some(1), Some(2)),
        test_hit("second", &test_magnet('b'), 0, Some(1), Some(2)),
    ];
    order_title_hits(&mut all_zero, Some(1), Some(2));
    let titles: Vec<&str> = all_zero.iter().map(|hit| hit.title.as_str()).collect();
    assert_eq!(
        titles,
        ["first", "second"],
        "no seeded alternative leaves stable order unchanged"
    );
}

#[test]
fn title_hits_skip_conflicting_episode_and_season_before_attempt() {
    let mut hits = vec![
        test_hit("Exact", &test_magnet('a'), 0, Some(2), Some(3)),
        test_hit("Wrong Episode", &test_magnet('b'), 100, Some(2), Some(4)),
        test_hit_shape(
            "Wrong Season Pack",
            &test_magnet('c'),
            100,
            (Some(3), None),
            (None, true),
        ),
        test_hit(
            "Wrong Season Episode",
            &test_magnet('d'),
            100,
            Some(3),
            Some(3),
        ),
    ];
    order_title_hits(&mut hits, Some(2), Some(3));
    let titles: Vec<&str> = hits.iter().map(|hit| hit.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Exact"],
        "wrong episode and wrong season hits are removed before serving"
    );
    let candidates = serve_candidates(None, hits);
    let mut progress = AttemptProgress::default();
    let mut attempted = Vec::new();
    let outcome = run_attempt_sequence(
        candidates,
        &mut progress,
        &ServeCancel::new(),
        attempt_infohash,
        |candidate| -> AttemptOutcome<String> {
            match candidate {
                ServeCandidate::PreferredMagnet(_) => unreachable!("no preferred magnet"),
                ServeCandidate::Hit(hit) => {
                    attempted.push(hit.title);
                    AttemptOutcome::Retry("exact failed".to_string())
                }
            }
        },
    );
    assert_eq!(
        attempted,
        ["Exact"],
        "conflicting hits never reach the attempt loop or choose_file fallback"
    );
    assert_eq!(outcome.accepted, None);
}

#[test]
fn season_only_title_hits_drop_explicit_wrong_seasons_and_keep_packs() {
    let mut hits = vec![
        test_hit_shape(
            "Show.S03E01",
            &test_magnet('a'),
            0,
            (Some(3), Some(1)),
            (None, false),
        ),
        test_hit_shape(
            "Show.S03",
            &test_magnet('b'),
            0,
            (Some(3), None),
            (None, true),
        ),
        test_hit_shape(
            "Untagged Rest",
            &test_magnet('c'),
            0,
            (None, None),
            (None, false),
        ),
        test_hit_shape(
            "Show.S01-S05",
            &test_magnet('d'),
            0,
            (Some(1), None),
            (None, true),
        ),
        test_hit_shape(
            "Show.S02E01",
            &test_magnet('e'),
            100,
            (Some(2), Some(1)),
            (None, false),
        ),
        test_hit_shape(
            "Show.S02",
            &test_magnet('f'),
            100,
            (Some(2), None),
            (None, true),
        ),
        test_hit_shape(
            "Show.S01-S02",
            &test_magnet('g'),
            100,
            (Some(1), None),
            (None, true),
        ),
    ];
    order_title_hits(&mut hits, Some(3), None);
    let titles: Vec<&str> = hits.iter().map(|hit| hit.title.as_str()).collect();
    assert_eq!(
        titles,
        ["Show.S03E01", "Show.S03", "Show.S01-S05", "Untagged Rest"],
        "season-only requests drop explicit wrong seasons and order matching season hits, covering complete packs, then untagged rest"
    );
}

#[test]
fn episode_title_hits_retain_complete_and_untagged_fallbacks_last() {
    let mut hits = vec![
        test_hit_shape(
            "Show.S01-S05",
            &test_magnet('a'),
            0,
            (Some(1), None),
            (None, true),
        ),
        test_hit_shape(
            "Untagged Archive",
            &test_magnet('b'),
            0,
            (None, None),
            (None, false),
        ),
        test_hit(
            "Wrong Episode S02E04",
            &test_magnet('c'),
            100,
            Some(2),
            Some(4),
        ),
        test_hit_shape(
            "Wrong Range S02E04-E05",
            &test_magnet('d'),
            100,
            (Some(2), Some(4)),
            (Some(5), false),
        ),
        test_hit(
            "Wrong Season S01E03",
            &test_magnet('e'),
            100,
            Some(1),
            Some(3),
        ),
        test_hit_shape(
            "Wrong Season Pack S03",
            &test_magnet('f'),
            100,
            (Some(3), None),
            (None, true),
        ),
        test_hit_shape(
            "Wrong Range Not Covering S03-S04",
            &test_magnet('g'),
            100,
            (Some(3), None),
            (None, true),
        ),
        test_hit("Exact S02E03", &test_magnet('h'), 0, Some(2), Some(3)),
        test_hit_shape(
            "Range S02E02-E04",
            &test_magnet('i'),
            0,
            (Some(2), Some(2)),
            (Some(4), false),
        ),
        test_hit_shape(
            "Matching Pack S02",
            &test_magnet('j'),
            0,
            (Some(2), None),
            (None, true),
        ),
    ];
    order_title_hits(&mut hits, Some(2), Some(3));
    let titles: Vec<&str> = hits.iter().map(|hit| hit.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Exact S02E03",
            "Range S02E02-E04",
            "Matching Pack S02",
            "Show.S01-S05",
            "Untagged Archive",
        ],
        "complete multi-season packs and untagged hits stay as last-resort candidates while explicit conflicts are dropped"
    );
}
