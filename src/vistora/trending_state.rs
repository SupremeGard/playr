//! Trending/popular catalog rows (issue #84 slices 11/13: extracted
//! from `VistoraView`; load_trending spawn stays in app.rs).

use super::components::states::LoadState;
use super::services::MediaRef;

/// Trending-catalog state (issue #84 slice 11: extracted verbatim
/// from VistoraView; GPUI-spawning trending load methods stay on
/// the shell for now).
#[derive(Debug)]
#[allow(
    clippy::struct_field_names,
    reason = "field names extracted verbatim from VistoraView (issue #84 slice 11)"
)]
pub(crate) struct TrendingState {
    pub(crate) trending_movies: Vec<MediaRef>,
    pub(crate) trending_tv: Vec<MediaRef>,
    pub(crate) popular_movies: Vec<MediaRef>,
    pub(crate) popular_tv: Vec<MediaRef>,
    /// Catalog-row load lifecycle (#56): `Loading` from view creation
    /// until the TMDB fetch (or its API-key early return) completes, so
    /// Home can show honest skeleton rows instead of silently empty
    /// sections.
    pub(crate) trending_state: LoadState,
}

impl TrendingState {
    /// Apply a finished trending load (issue #84): assign the four
    /// catalog rows in load order and mark the load ready. The shell
    /// bumps the pool revision after applying (issue #82), so the
    /// summaries/enriched caches recompute.
    pub(crate) fn apply_trending(
        &mut self,
        movies: Vec<MediaRef>,
        tv: Vec<MediaRef>,
        popular_movies: Vec<MediaRef>,
        popular_tv: Vec<MediaRef>,
    ) {
        self.trending_movies = movies;
        self.trending_tv = tv;
        self.popular_movies = popular_movies;
        self.popular_tv = popular_tv;
        self.trending_state = LoadState::Ready;
    }
}
