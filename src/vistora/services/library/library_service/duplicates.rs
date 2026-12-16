//! Duplicate grouping, classification summaries, and stale hash pruning.

use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::time::SystemTime;

use crate::vistora::services::MediaRef;

use super::duplicate_types::{
    DuplicateClassification, DuplicateGroup, DuplicateHashState, DuplicateKindFamily,
    DuplicateMember, DuplicateSummary,
};
use super::hashing::HashCache;
use super::media_ref::parse_year;

/// Strip release-name noise ("Batman.1989.<quality...>") down to a title
/// TMDB can match: cut at the first year or quality/codec token.
///
/// Moved here from `app.rs` (issue #62, verbatim) so the poster
/// enrichment lookup and duplicate grouping share ONE title-cleaning
/// implementation instead of growing a parallel one. The release
/// parser's `clean_title` is deliberately not used here: it removes
/// season/episode spans, which would merge distinct episodes of one
/// series into a single candidate group, while this helper preserves
/// episode tokens (`Show.S01E01` stays distinct from `Show.S01E02`)
/// in raw titles. Since issue #63 local titles are already clean, the
/// duplicate key additionally appends the ref's `episode_label` (see
/// [`group_duplicates`]) to keep episodes distinct.
pub(crate) fn clean_title_for_lookup(title: &str) -> String {
    const STOP_TOKENS: &[&str] = &[
        "480p", "720p", "1080p", "2160p", "bluray", "brrip", "webrip", "hdrip", "bdrip", "x264",
        "x265", "hevc", "av1", "hdr", "dts", "aac", "proper", "repack", "amzn", "nf",
    ];
    let cleaned: String = title
        .chars()
        .map(|c| if c == '.' || c == '_' { ' ' } else { c })
        .collect();
    let mut kept: Vec<&str> = Vec::new();
    for token in cleaned.split_whitespace() {
        let lower = token.to_ascii_lowercase();
        let bare = lower.trim_matches(|c: char| !c.is_alphanumeric());
        let is_year = bare.len() == 4 && bare.bytes().all(|b| b.is_ascii_digit());
        if is_year || STOP_TOKENS.contains(&lower.as_str()) {
            break;
        }
        kept.push(token);
    }
    let joined = kept.join(" ");
    if joined.is_empty() {
        title.trim().to_string()
    } else {
        joined
    }
}

/// Count groups by classification (issue #62). Pure.
#[must_use]
pub(crate) fn duplicate_summary(groups: &[DuplicateGroup]) -> DuplicateSummary {
    let mut summary = DuplicateSummary {
        groups: groups.len(),
        ..DuplicateSummary::default()
    };
    for group in groups {
        match group.classification {
            DuplicateClassification::LikelyDuplicate => summary.likely_duplicates += 1,
            DuplicateClassification::ExactDuplicate => summary.exact_duplicates += 1,
            DuplicateClassification::Variants => summary.variants += 1,
        }
        summary.files += group.members.len();
    }
    summary
}

/// The path identifying a local ref: its play target, else its id
/// (for scan refs both are the file path). Pure.
pub(super) fn local_path(media: &MediaRef) -> &str {
    media.play_target.as_deref().unwrap_or(&media.id)
}

/// Normalized grouping key for one title (issue #62):
/// [`clean_title_for_lookup`] strips the trailing year/quality tail
/// local refs still carry, then [`crate::util::normalize`] folds
/// case/punctuation/whitespace. Pure.
fn duplicate_title_key(title: &str) -> String {
    let cleaned = clean_title_for_lookup(title);
    let normalized = crate::util::normalize(&cleaned);
    if normalized.is_empty() {
        crate::util::normalize(title)
    } else {
        normalized
    }
}

/// Whether `media` may enter duplicate grouping (issue #62): it must
/// look like a local file ref — a `Local Library` ref, or a
/// path-as-id-and-target ref (a watchlist snapshot of a local file).
/// Catalog/stream/title-shaped refs never group, whatever the caller
/// passes in. Pure.
fn is_duplicate_candidate(media: &MediaRef) -> bool {
    if local_path(media).is_empty() {
        return false;
    }
    media.source_label == "Local Library"
        || media
            .play_target
            .as_deref()
            .is_some_and(|target| target == media.id)
}

/// Size for `media` from the scan-supplied map (issue #62), trying its
/// path then its id (the scan keys the map by id, which for local
/// refs is the same string). Pure.
fn size_for(media: &MediaRef, sizes: &BTreeMap<String, u64>) -> Option<u64> {
    sizes
        .get(local_path(media))
        .or_else(|| sizes.get(&media.id))
        .copied()
}

/// The cached hash for `media` when its stamp still matches the
/// member's scan stamp exactly (size and mtime), else `None`
/// (issue #62). Pure.
pub(super) fn validated_hash(
    media: &MediaRef,
    size: Option<u64>,
    hashes: &HashCache,
) -> Option<String> {
    for key in [local_path(media), media.id.as_str()] {
        if let Some(entry) = hashes.get(key)
            && entry.size == size
            && entry.modified == media.added_at
        {
            return Some(entry.sha256.clone());
        }
    }
    None
}

/// Working record for one grouping candidate (issue #62).
struct MemberDraft {
    media: MediaRef,
    normalized_title: String,
    year: Option<i64>,
    family: DuplicateKindFamily,
    size: Option<u64>,
    sha256: Option<String>,
}

/// Group local library refs into duplicate candidates (issue #62).
///
/// Group key: `(normalized clean title, effective year, kind
/// family)`. The clean title is `duplicate_title_key` over the ref
/// title plus its `episode_label` when present (issue #63 made local
/// titles release-clean, which strips episode spans; the label keeps
/// distinct episodes distinct). The year is the ref's year (or the year parsed
/// from its title): members with an unknown year join the bucket of
/// the title/family partition's single known year when there is
/// exactly one; with zero known years they form the `None` bucket,
/// and with several (e.g. a remake pair) unknown-year members stay
/// in their own `None` bucket rather than being guessed into one.
///
/// Only partitions with at least two distinct paths are returned, so
/// distinct titles/years/kinds never merge. Within a group,
/// [`DuplicateClassification::ExactDuplicate`] requires a shared
/// validated content hash, [`DuplicateClassification::LikelyDuplicate`]
/// a shared known size, and everything else is
/// [`DuplicateClassification::Variants`]. Groups sort by
/// `(title, year, family)`; members by size descending (unknown
/// last), then path. Pure: reads only the refs, sizes, and hashes
/// passed in (no filesystem access), so it is safe on the render
/// path over the already moderation-filtered library vec. Grouping
/// only — no file is ever modified.
#[must_use]
pub(crate) fn group_duplicates(
    items: &[MediaRef],
    sizes: &BTreeMap<String, u64>,
    hashes: &HashCache,
) -> Vec<DuplicateGroup> {
    // Drafts, deduplicated by path (the scan already dedups, but a
    // repeated ref must never manufacture a "duplicate" of itself).
    let mut seen_paths: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut drafts: Vec<MemberDraft> = Vec::new();
    for media in items {
        if !is_duplicate_candidate(media) {
            continue;
        }
        let mut normalized_title = duplicate_title_key(&media.title);
        // Issue #63: local titles are now release-clean (episode spans
        // stripped), so keep distinct episodes distinct via the label.
        if let Some(label) = &media.episode_label {
            normalized_title.push(' ');
            normalized_title.push_str(&crate::util::normalize(label));
        }
        if normalized_title.is_empty() {
            continue;
        }
        let path = local_path(media).to_string();
        if !seen_paths.insert(path) {
            continue;
        }
        let size = size_for(media, sizes);
        drafts.push(MemberDraft {
            sha256: validated_hash(media, size, hashes),
            year: media.year.or_else(|| parse_year(&media.title)),
            family: DuplicateKindFamily::from_media(media),
            media: media.clone(),
            normalized_title,
            size,
        });
    }

    // Partition by (title, family), resolve unknown years inside the
    // partition, then sub-partition by effective year.
    let mut partitions: BTreeMap<(String, DuplicateKindFamily), Vec<MemberDraft>> = BTreeMap::new();
    for draft in drafts {
        partitions
            .entry((draft.normalized_title.clone(), draft.family))
            .or_default()
            .push(draft);
    }
    let mut groups: Vec<DuplicateGroup> = Vec::new();
    for ((normalized_title, family), members) in partitions {
        let mut known_years: Vec<i64> = members.iter().filter_map(|draft| draft.year).collect();
        known_years.sort_unstable();
        known_years.dedup();
        let only_known_year = (known_years.len() == 1).then(|| known_years[0]);
        let mut buckets: BTreeMap<Option<i64>, Vec<MemberDraft>> = BTreeMap::new();
        for draft in members {
            let effective_year = draft.year.map_or(only_known_year, Some);
            buckets.entry(effective_year).or_default().push(draft);
        }
        for (year, bucket) in buckets {
            if bucket.len() < 2 {
                continue;
            }
            groups.push(build_duplicate_group(
                normalized_title.clone(),
                family,
                year,
                bucket,
            ));
        }
    }
    groups.sort_by(|a, b| {
        (a.normalized_title.as_str(), a.year, a.kind_family).cmp(&(
            b.normalized_title.as_str(),
            b.year,
            b.kind_family,
        ))
    });
    groups
}

/// Assemble one [`DuplicateGroup`] from a same-key bucket of drafts:
/// hash-match states, classification, display title, member order
/// (issue #62). Pure.
fn build_duplicate_group(
    normalized_title: String,
    family: DuplicateKindFamily,
    year: Option<i64>,
    bucket: Vec<MemberDraft>,
) -> DuplicateGroup {
    let display_title = bucket
        .iter()
        .min_by_key(|draft| local_path(&draft.media))
        .map_or_else(String::new, |draft| {
            let cleaned = clean_title_for_lookup(&draft.media.title);
            if cleaned.trim().is_empty() {
                draft.media.title.clone()
            } else {
                cleaned
            }
        });

    let mut hash_counts: BTreeMap<String, usize> = BTreeMap::new();
    for draft in &bucket {
        if let Some(hash) = &draft.sha256 {
            *hash_counts.entry(hash.clone()).or_default() += 1;
        }
    }
    let mut size_counts: BTreeMap<u64, usize> = BTreeMap::new();
    for draft in &bucket {
        if let Some(size) = draft.size {
            *size_counts.entry(size).or_default() += 1;
        }
    }

    let mut members: Vec<DuplicateMember> = bucket
        .into_iter()
        .map(|draft| {
            let hash_state = match &draft.sha256 {
                Some(hash) if hash_counts.get(hash).copied().unwrap_or(0) >= 2 => {
                    DuplicateHashState::ExactMatch(hash.clone())
                }
                Some(hash) => DuplicateHashState::Hashed(hash.clone()),
                None => DuplicateHashState::NotHashed,
            };
            DuplicateMember {
                media: draft.media,
                size: draft.size,
                hash_state,
            }
        })
        .collect();
    members.sort_by(|a, b| {
        let by_size = match (a.size, b.size) {
            (Some(a_size), Some(b_size)) => b_size.cmp(&a_size),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        };
        by_size.then_with(|| a.path().cmp(b.path()))
    });

    let classification = if members
        .iter()
        .any(|member| matches!(member.hash_state, DuplicateHashState::ExactMatch(_)))
    {
        DuplicateClassification::ExactDuplicate
    } else if size_counts.values().any(|count| *count >= 2) {
        DuplicateClassification::LikelyDuplicate
    } else {
        DuplicateClassification::Variants
    };

    DuplicateGroup {
        normalized_title,
        display_title,
        year,
        kind_family: family,
        classification,
        members,
    }
}

/// Drop every hash-cache entry whose `(size, mtime)` stamp no longer
/// matches a current library member, or whose file is gone from the
/// library (issue #62). Called when a scan completes so the
/// in-memory cache stays bounded by the live library. Pure.
pub(crate) fn prune_stale_hashes(
    hashes: &mut HashCache,
    items: &[MediaRef],
    sizes: &BTreeMap<String, u64>,
) {
    let mut stamps: BTreeMap<String, (Option<u64>, Option<SystemTime>)> = BTreeMap::new();
    for media in items {
        let stamp = (size_for(media, sizes), media.added_at);
        stamps.insert(local_path(media).to_string(), stamp);
        stamps.insert(media.id.clone(), stamp);
    }
    hashes.retain(|path, entry| {
        stamps
            .get(path)
            .is_some_and(|(size, modified)| entry.size == *size && entry.modified == *modified)
    });
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use super::super::duplicate_types::{DuplicateClassification, DuplicateGroup, DuplicateMember};
    use super::super::hashing::HashCache;
    use super::{clean_title_for_lookup, duplicate_summary, group_duplicates};
    use crate::vistora::services::{MediaKind, MediaRef};

    // ---- Issue #62: duplicate grouping (grouping only) ----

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
        // Moved from app.rs verbatim for reuse by duplicate grouping.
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
        // Exactly one known year for the title: unknown-year copies
        // join that bucket.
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

        // Two known years: unknown-year copies stay in their own
        // None bucket (never merged into a guessed year).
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
        // Bravo's second copy has no known size (absent from the map).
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
}
