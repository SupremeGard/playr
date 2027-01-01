use crate::services::{MediaKind, MediaRef};

pub(super) fn media(
    id: &str,
    title: &str,
    year: Option<i64>,
    kind: &str,
    quality: Option<u32>,
    seeds: i64,
) -> MediaRef {
    MediaRef {
        id: id.to_string(),
        title: title.to_string(),
        year,
        kind: MediaKind::from_legacy_label(kind).unwrap_or(MediaKind::Generic),
        source_label: "Catalog".to_string(),
        quality,
        seeds,
        episode_label: None,
        play_target: None,
        poster_path: None,
        backdrop_path: None,
        overview: String::new(),
        rating: None,
        genres: Vec::new(),
        cast: Vec::new(),
        ..MediaRef::default()
    }
}

pub(super) fn ids(items: &[MediaRef]) -> Vec<&str> {
    items.iter().map(|item| item.id.as_str()).collect()
}

pub(super) fn rich(id: &str, title: &str) -> MediaRef {
    let mut item = media(id, title, Some(2020), "movie", None, 0);
    item.overview = "A synopsis.".to_string();
    item.rating = Some(8.0);
    item.genres = vec!["Drama".to_string()];
    item
}
