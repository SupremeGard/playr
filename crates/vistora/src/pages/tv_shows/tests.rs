use super::{is_tv_kind, series_slug, tv_rows};
use crate::services::{MediaKind, MediaRef};

#[test]
fn tv_kind_filter_excludes_movies_and_audio() {
    assert!(is_tv_kind(MediaKind::Series));
    assert!(is_tv_kind(MediaKind::Season));
    assert!(is_tv_kind(MediaKind::Episode));
    assert!(!is_tv_kind(MediaKind::Movie));
    assert!(!is_tv_kind(MediaKind::LocalVideo));
    assert!(!is_tv_kind(MediaKind::ExternalRef));
    assert!(!is_tv_kind(MediaKind::LocalAudio));
    let rows = vec![
        MediaRef {
            id: "show".to_string(),
            kind: MediaKind::Series,
            ..MediaRef::default()
        },
        MediaRef {
            id: "film".to_string(),
            kind: MediaKind::Movie,
            ..MediaRef::default()
        },
    ];
    let filtered: Vec<String> = tv_rows(&rows).into_iter().map(|row| row.id).collect();
    assert_eq!(filtered, ["show"]);
}

#[test]
fn series_slug_is_stable_and_domain_derived() {
    assert_eq!(series_slug("Signal Lost"), "signal-lost");
    assert_eq!(series_slug("Dark"), "dark");
    assert_eq!(series_slug("!!!"), "rail");
}
