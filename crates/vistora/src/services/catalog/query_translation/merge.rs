use std::collections::HashSet;

use super::super::super::MediaRef;
use super::super::super::catalog_service::effective_id;
use super::super::super::library_service::{DuplicateKindFamily, clean_title_for_lookup};

use super::SearchGroup;

#[must_use]
pub(crate) fn merge_search_results(
    local: Vec<MediaRef>,
    catalog: Vec<MediaRef>,
    tmdb: Vec<MediaRef>,
) -> Vec<MediaRef> {
    fn title_key(media: &MediaRef) -> (String, Option<i64>, DuplicateKindFamily) {
        let cleaned = clean_title_for_lookup(&media.title);
        let mut normalized = playr::backend::normalize(&cleaned);
        if normalized.is_empty() {
            normalized = playr::backend::normalize(&media.title);
        }
        if let Some(label) = &media.episode_label {
            normalized.push(' ');
            normalized.push_str(&playr::backend::normalize(label));
        }
        (
            normalized,
            media.year,
            DuplicateKindFamily::from_media(media),
        )
    }

    let mut out: Vec<MediaRef> = Vec::new();
    let mut seen_ids: HashSet<String> = HashSet::new();
    let mut seen_titles: Vec<(usize, String, Option<i64>, DuplicateKindFamily)> = Vec::new();
    for (source_index, source) in [local, catalog, tmdb].into_iter().enumerate() {
        for media in source {
            if !seen_ids.insert(effective_id(&media)) {
                continue;
            }
            let (title, year, family) = title_key(&media);
            let cross_source_duplicate =
                seen_titles
                    .iter()
                    .any(|(seen_source, seen_title, seen_year, seen_family)| {
                        *seen_source != source_index
                            && *seen_family == family
                            && *seen_title == title
                            && (*seen_year == year || seen_year.is_none() || year.is_none())
                    });
            if cross_source_duplicate {
                continue;
            }
            seen_titles.push((source_index, title, year, family));
            out.push(media);
        }
    }
    out
}

#[must_use]
pub(crate) fn group_search_results(results: &[MediaRef]) -> Vec<SearchGroup> {
    const LABELS: [&str; 3] = ["Local", "Stream", "Catalog"];
    let mut buckets: [Vec<MediaRef>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for media in results {
        let index = match media.source_label.trim() {
            "Local Library" => 0,
            "Stream" => 1,
            _ => 2,
        };
        buckets[index].push(media.clone());
    }
    LABELS
        .into_iter()
        .zip(buckets)
        .filter(|(_, items)| !items.is_empty())
        .map(|(label, items)| SearchGroup { label, items })
        .collect()
}
