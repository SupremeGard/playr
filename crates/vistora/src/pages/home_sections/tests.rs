use super::merge_trending;
use crate::services::MediaRef;

fn media(id: &str) -> MediaRef {
    MediaRef {
        id: id.to_string(),
        title: id.to_string(),
        ..MediaRef::default()
    }
}

#[test]
fn merge_trending_interleaves_movies_and_tv_and_dedups() {
    let movies = vec![media("m1"), media("m2")];
    let tv = vec![media("t1"), media("m1"), media("t2")];
    let ids: Vec<String> = merge_trending(&movies, &tv)
        .into_iter()
        .map(|item| item.id)
        .collect();
    assert_eq!(ids, ["m1", "t1", "m2", "t2"]);
    assert_eq!(merge_trending(&[], &[]).len(), 0);
}

#[test]
fn merge_trending_handles_one_side_and_caps_at_limit() {
    let movies: Vec<MediaRef> = (0..20).map(|i| media(&format!("m{i}"))).collect();
    let merged = merge_trending(&movies, &[]);
    assert_eq!(merged.len(), super::TRENDING_LIMIT);
    assert_eq!(merged[0].id, "m0");
    let tv = vec![media("t1")];
    assert_eq!(merge_trending(&[], &tv).len(), 1);
}
