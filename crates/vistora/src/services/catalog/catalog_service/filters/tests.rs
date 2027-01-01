use super::super::super::super::MediaRef;
use super::super::test_support::{ids, media, rich};
use super::*;
use super::{SeedPreset, YearPreset};

mod filtering;
mod presets_and_issues;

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
