use super::genre_vocab;
use super::{
    QueryKind, SearchGroup, StructuredQuery, group_search_results, merge_search_results, translate,
};
use crate::services::catalog_service::{CatalogFilters, KindFilter};
use crate::services::{MediaKind, MediaRef};

mod filters_and_merge;
mod translation;

fn vocab() -> Vec<String> {
    vec![
        "Science Fiction".to_string(),
        "Comedy".to_string(),
        "Action & Adventure".to_string(),
        "Drama".to_string(),
    ]
}

fn media(id: &str, title: &str, year: Option<i64>, kind: MediaKind, source: &str) -> MediaRef {
    MediaRef {
        id: id.to_string(),
        title: title.to_string(),
        year,
        kind,
        source_label: source.to_string(),
        play_target: Some(id.to_string()),
        ..MediaRef::default()
    }
}

fn local_ref(id: &str, title: &str, year: Option<i64>) -> MediaRef {
    media(id, title, year, MediaKind::LocalVideo, "Local Library")
}

fn tmdb_ref(id: i64, title: &str, year: Option<i64>, tv: bool) -> MediaRef {
    let kind = if tv {
        MediaKind::Series
    } else {
        MediaKind::Movie
    };
    let mut m = media(
        &format!("tmdb-{}-{id}", if tv { "tv" } else { "movie" }),
        title,
        year,
        kind,
        "Catalog",
    );
    m.external_ids.tmdb = Some(id.to_string());
    m
}
