use super::super::services::MediaRef;
use super::load_state::LoadState;

#[derive(Debug)]
#[expect(
    clippy::struct_field_names,
    reason = "the `trending_` prefix groups the trending rows with their shared load state alongside the paired `popular_` rows"
)]
pub(crate) struct TrendingState {
    pub(crate) trending_movies: Vec<MediaRef>,
    pub(crate) trending_tv: Vec<MediaRef>,
    pub(crate) popular_movies: Vec<MediaRef>,
    pub(crate) popular_tv: Vec<MediaRef>,
    pub(crate) trending_state: LoadState,
}

impl TrendingState {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trending_apply_trending_assigns_rows_and_marks_ready() {
        let mut state = super::TrendingState {
            trending_movies: Vec::new(),
            trending_tv: Vec::new(),
            popular_movies: Vec::new(),
            popular_tv: Vec::new(),
            trending_state: super::LoadState::Loading,
        };
        let row = |id: &str| MediaRef {
            id: id.to_string(),
            ..MediaRef::default()
        };

        state.apply_trending(
            vec![row("movie-1")],
            vec![row("tv-1"), row("tv-2")],
            vec![row("popular-movie-1")],
            vec![row("popular-tv-1"), row("popular-tv-2")],
        );

        assert_eq!(
            state.trending_movies.len(),
            1,
            "apply assigns the trending movies"
        );
        assert_eq!(
            state.trending_movies[0].id, "movie-1",
            "apply installs the trending movie rows"
        );
        assert_eq!(state.trending_tv.len(), 2, "apply assigns the trending TV");
        assert_eq!(
            state.trending_tv[1].id, "tv-2",
            "apply installs the trending TV rows"
        );
        assert_eq!(
            state.popular_movies.len(),
            1,
            "apply assigns the popular movies"
        );
        assert_eq!(
            state.popular_movies[0].id, "popular-movie-1",
            "apply installs the popular movie rows"
        );
        assert_eq!(state.popular_tv.len(), 2, "apply assigns the popular TV");
        assert_eq!(
            state.popular_tv[1].id, "popular-tv-2",
            "apply installs the popular TV rows"
        );
        assert_eq!(
            state.trending_state,
            super::LoadState::Ready,
            "apply marks the trending load ready"
        );
    }
}
