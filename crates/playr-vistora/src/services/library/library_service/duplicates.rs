use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::time::SystemTime;

use crate::services::MediaRef;

use super::duplicate_types::{
    DuplicateClassification, DuplicateGroup, DuplicateHashState, DuplicateKindFamily,
    DuplicateMember, DuplicateSummary,
};
use super::hashing::HashCache;
use super::media_ref::parse_year;

pub(crate) fn clean_title_for_lookup(title: &str) -> String {
    crate::services::display_title::clean_title_keeping_episodes(title)
}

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

pub(super) fn local_path(media: &MediaRef) -> &str {
    media.play_target.as_deref().unwrap_or(&media.id)
}

fn duplicate_title_key(title: &str) -> String {
    let cleaned = clean_title_for_lookup(title);
    let normalized = playr::backend::normalize(&cleaned);
    if normalized.is_empty() {
        playr::backend::normalize(title)
    } else {
        normalized
    }
}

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

fn size_for(media: &MediaRef, sizes: &BTreeMap<String, u64>) -> Option<u64> {
    sizes
        .get(local_path(media))
        .or_else(|| sizes.get(&media.id))
        .copied()
}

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

struct MemberDraft {
    media: MediaRef,
    normalized_title: String,
    year: Option<i64>,
    family: DuplicateKindFamily,
    size: Option<u64>,
    sha256: Option<String>,
}

#[must_use]
pub(crate) fn group_duplicates(
    items: &[MediaRef],
    sizes: &BTreeMap<String, u64>,
    hashes: &HashCache,
) -> Vec<DuplicateGroup> {
    let mut seen_paths: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut drafts: Vec<MemberDraft> = Vec::new();
    for media in items {
        if !is_duplicate_candidate(media) {
            continue;
        }
        let mut normalized_title = duplicate_title_key(&media.title);
        if let Some(label) = &media.episode_label {
            normalized_title.push(' ');
            normalized_title.push_str(&playr::backend::normalize(label));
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
mod tests;
