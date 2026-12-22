use std::cmp::Ordering;

use crate::services::MediaRef;

fn path_key(media: &MediaRef) -> &str {
    media.play_target.as_deref().unwrap_or(&media.id)
}

fn recently_added_cmp(a: &MediaRef, b: &MediaRef) -> Ordering {
    match (a.added_at, b.added_at) {
        (Some(a_time), Some(b_time)) => b_time
            .cmp(&a_time)
            .then_with(|| path_key(a).cmp(path_key(b))),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => path_key(a).cmp(path_key(b)),
    }
}

#[cfg(test)]
#[must_use]
pub(crate) fn recently_added(items: &[MediaRef]) -> Vec<&MediaRef> {
    let mut ordered: Vec<&MediaRef> = items.iter().collect();
    ordered.sort_by(|a, b| recently_added_cmp(a, b));
    ordered
}

#[must_use]
pub(crate) fn recently_added_top(items: &[MediaRef], limit: usize) -> Vec<&MediaRef> {
    fn indexed_cmp(a: &(usize, &MediaRef), b: &(usize, &MediaRef)) -> Ordering {
        recently_added_cmp(a.1, b.1).then_with(|| a.0.cmp(&b.0))
    }
    if limit == 0 {
        return Vec::new();
    }
    let mut indexed: Vec<(usize, &MediaRef)> = items.iter().enumerate().collect();
    if indexed.len() > limit {
        indexed.select_nth_unstable_by(limit - 1, indexed_cmp);
        indexed.truncate(limit);
    }
    indexed.sort_by(indexed_cmp);
    indexed.into_iter().map(|(_, media)| media).collect()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::{recently_added, recently_added_top};
    use crate::services::MediaRef;

    fn ref_at(path: &str, added_at: Option<SystemTime>) -> MediaRef {
        MediaRef {
            id: path.to_string(),
            title: path.to_string(),
            play_target: Some(path.to_string()),
            added_at,
            ..MediaRef::default()
        }
    }

    fn at_secs(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    #[test]
    fn recently_added_sorts_by_mtime_desc_path_tiebreak_missing_last() {
        let items = vec![
            ref_at("/lib/A-old.mkv", Some(at_secs(100))),
            ref_at("/lib/Y-missing.mkv", None),
            ref_at("/lib/M-mid.mkv", Some(at_secs(200))),
            ref_at("/lib/Z-new.mkv", Some(at_secs(300))),
            ref_at("/lib/D-missing.mkv", None),
            ref_at("/lib/C-tie.mkv", Some(at_secs(200))),
            ref_at("/lib/B-tie.mkv", Some(at_secs(200))),
        ];
        let ordered: Vec<&str> = recently_added(&items)
            .iter()
            .map(|media| media.id.as_str())
            .collect();
        assert_eq!(
            ordered,
            [
                "/lib/Z-new.mkv",
                "/lib/B-tie.mkv",
                "/lib/C-tie.mkv",
                "/lib/M-mid.mkv",
                "/lib/A-old.mkv",
                "/lib/D-missing.mkv",
                "/lib/Y-missing.mkv",
            ]
        );
        assert_eq!(items[0].id, "/lib/A-old.mkv");
    }

    #[test]
    fn recently_added_top_matches_the_full_sort_prefix() {
        let mut items = vec![
            ref_at("/lib/A-old.mkv", Some(at_secs(100))),
            ref_at("/lib/Y-missing.mkv", None),
            ref_at("/lib/M-mid.mkv", Some(at_secs(200))),
            ref_at("/lib/Z-new.mkv", Some(at_secs(300))),
            ref_at("/lib/D-missing.mkv", None),
            ref_at("/lib/C-tie.mkv", Some(at_secs(200))),
            ref_at("/lib/B-tie.mkv", Some(at_secs(200))),
        ];
        for index in 0..20 {
            let mut equal = ref_at("/lib/same.mkv", Some(at_secs(50)));
            equal.title = format!("Equal {index:02}");
            items.push(equal);
        }
        let full: Vec<&MediaRef> = recently_added(&items);
        for limit in [0, 1, 7, 16, items.len(), items.len() + 5] {
            let top: Vec<&MediaRef> = recently_added_top(&items, limit);
            let prefix: Vec<&MediaRef> = full.iter().copied().take(limit).collect();
            assert_eq!(top, prefix, "top {limit} must be the full-sort prefix");
        }
        assert_eq!(recently_added_top(&[], 16), Vec::<&MediaRef>::new());
    }

    #[test]
    fn recently_added_handles_empty_input() {
        let items: Vec<MediaRef> = Vec::new();
        assert_eq!(recently_added(&items), Vec::<&MediaRef>::new());
    }
}
