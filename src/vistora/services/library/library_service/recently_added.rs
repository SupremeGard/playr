//! Recently-added ordering for local library items.

use std::cmp::Ordering;

use crate::vistora::services::MediaRef;

/// Items ordered for Home's "Recently added" row: most recent file
/// modified time first ([`MediaRef::added_at`], captured at scan time —
/// see that field's docs for the mtime-vs-indexed semantics), ties
/// broken by path ascending, items with no timestamp last (also by
/// path). Pure: reads only fields already captured by the background
/// scan, so it is safe (and cheap) on the render path, and it does not
/// mutate `items` — the caller's path-sorted order (Explore/Library)
/// is unchanged.
#[must_use]
pub(crate) fn recently_added(items: &[MediaRef]) -> Vec<&MediaRef> {
    fn path_key(media: &MediaRef) -> &str {
        // For local refs both the play target and the id are the file
        // path; prefer the play target, fall back to the id.
        media.play_target.as_deref().unwrap_or(&media.id)
    }
    let mut ordered: Vec<&MediaRef> = items.iter().collect();
    ordered.sort_by(|a, b| match (a.added_at, b.added_at) {
        (Some(a_time), Some(b_time)) => b_time
            .cmp(&a_time)
            .then_with(|| path_key(a).cmp(path_key(b))),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => path_key(a).cmp(path_key(b)),
    });
    ordered
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use super::recently_added;
    use crate::vistora::services::MediaRef;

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
        // Input order is untouched (Explore keeps the path-sorted vec).
        assert_eq!(items[0].id, "/lib/A-old.mkv");
    }

    #[test]
    fn recently_added_handles_empty_input() {
        let items: Vec<MediaRef> = Vec::new();
        assert_eq!(recently_added(&items), Vec::<&MediaRef>::new());
    }
}
