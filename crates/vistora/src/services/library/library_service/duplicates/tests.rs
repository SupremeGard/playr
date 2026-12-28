use std::time::SystemTime;

use super::super::duplicate_types::{DuplicateClassification, DuplicateGroup, DuplicateMember};
use super::super::hashing::HashCache;
use super::{clean_title_for_lookup, duplicate_summary, group_duplicates};
use crate::services::{MediaKind, MediaRef};

fn dup_ref(
    path: &str,
    title: &str,
    year: Option<i64>,
    kind: MediaKind,
    added_at: Option<SystemTime>,
) -> MediaRef {
    MediaRef {
        id: path.to_string(),
        title: title.to_string(),
        year,
        kind,
        source_label: "Local Library".to_string(),
        play_target: Some(path.to_string()),
        added_at,
        ..MediaRef::default()
    }
}

fn sizes_of(pairs: &[(&str, u64)]) -> std::collections::BTreeMap<String, u64> {
    pairs
        .iter()
        .map(|(path, size)| ((*path).to_string(), *size))
        .collect()
}

fn empty_hashes() -> HashCache {
    HashCache::new()
}

#[test]
fn issue62_clean_title_for_lookup_cuts_at_year_and_quality() {
    assert_eq!(
        clean_title_for_lookup("Batman.1989.AIUP.2160p.BluRay.60FPS"),
        "Batman"
    );
    assert_eq!(clean_title_for_lookup("Sintel"), "Sintel");
    assert_eq!(
        clean_title_for_lookup("Sintel.2010.1080p.WEBRip.x264-GROUP"),
        "Sintel"
    );
}

#[test]
fn issue62_exact_same_size_group_is_likely_duplicate_and_ordered() {
    let items = vec![
        dup_ref(
            "/lib/b/Sintel (2010).mkv",
            "Sintel (2010)",
            Some(2010),
            MediaKind::LocalVideo,
            None,
        ),
        dup_ref(
            "/lib/c/Sintel 2010 720p.mkv",
            "Sintel 2010 720p",
            Some(2010),
            MediaKind::LocalVideo,
            None,
        ),
        dup_ref(
            "/lib/a/Sintel.2010.1080p.BluRay.x264.mkv",
            "Sintel.2010.1080p.BluRay.x264",
            Some(2010),
            MediaKind::LocalVideo,
            None,
        ),
    ];
    let sizes = sizes_of(&[
        ("/lib/a/Sintel.2010.1080p.BluRay.x264.mkv", 100),
        ("/lib/b/Sintel (2010).mkv", 100),
        ("/lib/c/Sintel 2010 720p.mkv", 50),
    ]);
    let groups = group_duplicates(&items, &sizes, &empty_hashes());
    assert_eq!(groups.len(), 1, "release-name variants of one film group");
    let group = &groups[0];
    assert_eq!(group.normalized_title, "sintel");
    assert_eq!(group.display_title, "Sintel");
    assert_eq!(group.year, Some(2010));
    assert_eq!(
        group.classification,
        DuplicateClassification::LikelyDuplicate,
        "shared (title, year, size) pair flags likely duplicate"
    );
    let paths: Vec<&str> = group.members.iter().map(DuplicateMember::path).collect();
    assert_eq!(
        paths,
        [
            "/lib/a/Sintel.2010.1080p.BluRay.x264.mkv",
            "/lib/b/Sintel (2010).mkv",
            "/lib/c/Sintel 2010 720p.mkv",
        ],
        "size desc, then path asc"
    );
    assert_eq!(group.members[0].size, Some(100));
    assert_eq!(group.members[2].size, Some(50));
}

#[test]
fn issue62_distinct_titles_years_and_kinds_never_merge() {
    let items = vec![
        dup_ref(
            "/lib/a/Sintel (2010).mkv",
            "Sintel (2010)",
            Some(2010),
            MediaKind::LocalVideo,
            None,
        ),
        dup_ref(
            "/lib/b/Sintel (2010) copy.mkv",
            "Sintel (2010)",
            Some(2010),
            MediaKind::LocalVideo,
            None,
        ),
        dup_ref(
            "/lib/c/Other (2010).mkv",
            "Other (2010)",
            Some(2010),
            MediaKind::LocalVideo,
            None,
        ),
        dup_ref(
            "/lib/d/Sintel (2022).mkv",
            "Sintel (2022)",
            Some(2022),
            MediaKind::LocalVideo,
            None,
        ),
        dup_ref(
            "/lib/e/Sintel (2010).mkv",
            "Sintel (2010)",
            Some(2010),
            MediaKind::Episode,
            None,
        ),
    ];
    let sizes = sizes_of(&[
        ("/lib/a/Sintel (2010).mkv", 100),
        ("/lib/b/Sintel (2010) copy.mkv", 100),
        ("/lib/c/Other (2010).mkv", 100),
        ("/lib/d/Sintel (2022).mkv", 100),
        ("/lib/e/Sintel (2010).mkv", 100),
    ]);
    let groups = group_duplicates(&items, &sizes, &empty_hashes());
    assert_eq!(
        groups.len(),
        1,
        "only the same title+year+family pair groups"
    );
    assert_eq!(groups[0].members.len(), 2);
    assert_eq!(groups[0].year, Some(2010));
}

#[test]
fn issue62_episode_codes_keep_distinct_episodes_apart() {
    let items = vec![
        dup_ref(
            "/lib/a/Show.S01E01.1080p.mkv",
            "Show.S01E01.1080p",
            None,
            MediaKind::Episode,
            None,
        ),
        dup_ref(
            "/lib/b/Show.S01E01.720p.mkv",
            "Show.S01E01.720p",
            None,
            MediaKind::Episode,
            None,
        ),
        dup_ref(
            "/lib/c/Show.S01E02.1080p.mkv",
            "Show.S01E02.1080p",
            None,
            MediaKind::Episode,
            None,
        ),
    ];
    let sizes = sizes_of(&[
        ("/lib/a/Show.S01E01.1080p.mkv", 10),
        ("/lib/b/Show.S01E01.720p.mkv", 10),
        ("/lib/c/Show.S01E02.1080p.mkv", 10),
    ]);
    let groups = group_duplicates(&items, &sizes, &empty_hashes());
    assert_eq!(groups.len(), 1, "only the E01 copies group");
    assert_eq!(groups[0].normalized_title, "show s01e01");
    assert_eq!(groups[0].members.len(), 2);
}

#[test]
fn issue62_year_none_joins_single_known_year_but_not_ambiguous_years() {
    let items = vec![
        dup_ref(
            "/lib/a/Alpha (2001).mkv",
            "Alpha (2001)",
            Some(2001),
            MediaKind::LocalVideo,
            None,
        ),
        dup_ref(
            "/lib/b/Alpha.mkv",
            "Alpha",
            None,
            MediaKind::LocalVideo,
            None,
        ),
    ];
    let sizes = sizes_of(&[("/lib/a/Alpha (2001).mkv", 10), ("/lib/b/Alpha.mkv", 10)]);
    let groups = group_duplicates(&items, &sizes, &empty_hashes());
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].year, Some(2001));
    assert_eq!(groups[0].members.len(), 2);

    let items = vec![
        dup_ref(
            "/lib/a/Alpha (2001).mkv",
            "Alpha (2001)",
            Some(2001),
            MediaKind::LocalVideo,
            None,
        ),
        dup_ref(
            "/lib/b/Alpha (2003).mkv",
            "Alpha (2003)",
            Some(2003),
            MediaKind::LocalVideo,
            None,
        ),
        dup_ref(
            "/lib/c/Alpha.mkv",
            "Alpha",
            None,
            MediaKind::LocalVideo,
            None,
        ),
        dup_ref(
            "/lib/d/Alpha copy.mkv",
            "Alpha",
            None,
            MediaKind::LocalVideo,
            None,
        ),
    ];
    let sizes = sizes_of(&[
        ("/lib/a/Alpha (2001).mkv", 10),
        ("/lib/b/Alpha (2003).mkv", 10),
        ("/lib/c/Alpha.mkv", 10),
        ("/lib/d/Alpha copy.mkv", 10),
    ]);
    let groups = group_duplicates(&items, &sizes, &empty_hashes());
    assert_eq!(groups.len(), 1, "only the unknown-year pair groups");
    assert_eq!(groups[0].year, None);
    assert_eq!(groups[0].members.len(), 2);
    assert!(
        groups[0]
            .members
            .iter()
            .all(|member| member.path().starts_with("/lib/c/")
                || member.path().starts_with("/lib/d/"))
    );
}

#[test]
fn issue62_same_title_different_sizes_are_variants_and_groups_sort() {
    let items = vec![
        dup_ref(
            "/lib/z/Bravo (2002).mkv",
            "Bravo (2002)",
            Some(2002),
            MediaKind::LocalVideo,
            None,
        ),
        dup_ref(
            "/lib/y/Bravo.2002.720p.mkv",
            "Bravo.2002.720p",
            Some(2002),
            MediaKind::LocalVideo,
            None,
        ),
        dup_ref(
            "/lib/b/Alpha (2001).mkv",
            "Alpha (2001)",
            Some(2001),
            MediaKind::LocalVideo,
            None,
        ),
        dup_ref(
            "/lib/a/Alpha (2001).mkv",
            "Alpha (2001)",
            Some(2001),
            MediaKind::LocalVideo,
            None,
        ),
    ];
    let sizes = sizes_of(&[
        ("/lib/z/Bravo (2002).mkv", 100),
        ("/lib/b/Alpha (2001).mkv", 10),
        ("/lib/a/Alpha (2001).mkv", 10),
    ]);
    let groups = group_duplicates(&items, &sizes, &empty_hashes());
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].normalized_title, "alpha", "groups sorted by key");
    assert_eq!(groups[1].normalized_title, "bravo");
    assert_eq!(
        groups[1].classification,
        DuplicateClassification::Variants,
        "no shared size => variants, never likely"
    );
    assert_eq!(groups[1].members[1].size, None, "unknown sizes sort last");

    let summary = duplicate_summary(&groups);
    assert_eq!(summary.groups, 2);
    assert_eq!(summary.likely_duplicates, 1);
    assert_eq!(summary.variants, 1);
    assert_eq!(summary.files, 4);
    assert_eq!(
        summary.line(),
        "2 groups \u{b7} 1 likely duplicate \u{b7} 1 variant"
    );
    assert_eq!(
        duplicate_summary(&[]).line(),
        "0 groups \u{b7} 0 likely duplicates"
    );
}

#[test]
fn issue62_same_path_twice_is_not_a_duplicate_group() {
    let one = dup_ref(
        "/lib/a/Solo (2000).mkv",
        "Solo (2000)",
        Some(2000),
        MediaKind::LocalVideo,
        None,
    );
    let items = vec![one.clone(), one];
    let sizes = sizes_of(&[("/lib/a/Solo (2000).mkv", 10)]);
    assert_eq!(
        group_duplicates(&items, &sizes, &empty_hashes()),
        [] as [DuplicateGroup; 0]
    );
}

#[test]
fn clean_title_preserves_initialisms_and_title_punctuation() {
    assert_eq!(clean_title_for_lookup("The O.C."), "The O.C.");
    assert_eq!(
        clean_title_for_lookup("Spider-Man No Way Home (2021)"),
        "Spider-Man No Way Home"
    );
    assert_eq!(
        clean_title_for_lookup("Dune.Part.Two.2024.1080p"),
        "Dune Part Two"
    );
}

#[test]
fn clean_title_cuts_at_year_and_quality_tokens() {
    assert_eq!(
        clean_title_for_lookup("Batman.1989.AIUP.2160p.BluRay.60FPS"),
        "Batman"
    );
    assert_eq!(
        clean_title_for_lookup("Batman Begins 2005 Bluray IMAX 2160p"),
        "Batman Begins"
    );
    assert_eq!(clean_title_for_lookup("Sintel"), "Sintel");
    assert_eq!(
        clean_title_for_lookup("Spiderman No Way Home (2021)"),
        "Spiderman No Way Home"
    );
    assert_eq!(clean_title_for_lookup("  "), "  ".trim());
}
