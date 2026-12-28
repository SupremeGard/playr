use super::super::super::super::MediaRef;
use super::*;
use super::{SeedPreset, YearPreset};
use helpers::media;

mod filtering;
mod presets_and_issues;

fn ids(items: &[MediaRef]) -> Vec<&str> {
    items.iter().map(|item| item.id.as_str()).collect()
}

fn shelf() -> Vec<MediaRef> {
    vec![
        media("a", "Bravo", Some(2001), "movie", Some(720), 10),
        media("b", "alpha", Some(2020), "series", Some(1080), 50),
        media("c", "Charlie", None, "movie", None, 0),
        media("d", "delta", Some(1999), "series", Some(480), 5),
        media("e", "Echo", Some(2020), "podcast", Some(1080), 50),
    ]
}

fn with_query(query: &str) -> CatalogFilters {
    CatalogFilters {
        query: query.to_string(),
        ..CatalogFilters::default()
    }
}

fn rich(id: &str, title: &str) -> MediaRef {
    let mut item = media(id, title, Some(2020), "movie", None, 0);
    item.overview = "A synopsis.".to_string();
    item.rating = Some(8.0);
    item.genres = vec!["Drama".to_string()];
    item
}

#[cfg(test)]
mod helpers {
    use super::*;

    pub(super) fn media(
        id: &str,
        title: &str,
        year: Option<i64>,
        kind: &str,
        quality: Option<u32>,
        seeds: i64,
    ) -> MediaRef {
        use crate::services::MediaKind;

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
}
