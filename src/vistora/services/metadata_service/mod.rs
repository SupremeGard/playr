//! TMDB metadata client (movies / TV), with no fake data.
//!
//! The API key comes from the persisted Settings value first, else the
//! environment (`TMDB_API_KEY`, falling back to `PLAYR_TMDB_API_KEY`); the
//! resolved key is cached in-process (see the cache notes at `api_key`).
//! When neither is set every network function is a
//! no-op: [`search`], [`trending`] and [`popular`] return an empty vector
//! and [`details`] returns `None`. Callers must render that as "no
//! metadata configured", never substitute placeholder titles.
//!
//! Successful TMDB responses are cached in memory (see the TTL-cache
//! notes at `LIST_TTL`): list results for `LIST_TTL`, details for
//! `DETAILS_TTL`, serving the stale entry when a refetch fails.
//!
//! All network functions are blocking; run them on a background executor.
//! Failures (transport, HTTP status, malformed JSON) are logged at
//! `debug!` and collapse to empty/`None` — they never panic and never
//! fabricate a result.

mod cache;
mod details;
mod model;
mod poster;
mod search;

pub(crate) use cache::has_api_key;
pub(crate) use cache::invalidate_api_key_cache;
pub(crate) use details::details;
pub(crate) use model::{genre_name, TmdbTitle};
pub(crate) use poster::wikipedia_poster_url;
pub(crate) use search::{
    popular, popular_page, search, search_person, search_with_year, trending, trending_page,
};
