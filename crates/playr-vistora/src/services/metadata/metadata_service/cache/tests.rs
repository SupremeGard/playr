use std::time::{Duration, Instant};

use super::super::model::TmdbTitle;
use super::api_key::*;
use super::ttl::*;
use super::*;

mod flights;
mod keys;
mod ttl_cap;
mod ttl_core;

fn sample_title(id: i64) -> TmdbTitle {
    TmdbTitle {
        id,
        media_type: "movie".to_string(),
        title: format!("Title {id}"),
        year: Some(2000),
        overview: String::new(),
        poster_url: None,
        backdrop_url: None,
        rating: 7.0,
        genre_ids: vec![28],
        cast: Vec::new(),
    }
}

fn details_key(id: i64) -> CacheKey {
    CacheKey::Details {
        media_type: "movie",
        id,
    }
}
