//! Details/episodes state (issue #84 slices 11/27/29: extracted
//! from `VistoraView`; GPUI-spawning details/episodes fetch
//! methods stay in app.rs).

use super::super::player_shell::{
    autoplay_episode_coords, autoplay_episode_media_ref, episode_nav_flags_from_list,
    loaded_series_for,
};
use super::super::services::diagnostics_service::Diagnostics;
use super::super::services::episode_service::{self, SeriesEpisodes};
use super::super::services::{MediaKind, MediaRef};

/// Episode-list lifecycle for the currently selected series.
#[derive(Clone)]
pub(crate) enum EpisodesState {
    Idle,
    Loading,
    Ready(SeriesEpisodes),
    Failed(String),
}

/// Details-cluster state (issue #84 slice 11: extracted verbatim
/// from VistoraView; GPUI-spawning details/episodes fetch methods
/// stay on the shell for now).
pub(crate) struct DetailsState {
    pub(crate) selected: Option<MediaRef>,
    /// Resume positions for the selected title, keyed as in
    /// `history_service::resume_positions_from_items`: precomputed in
    /// `open_details`, refreshed when a history load completes, and
    /// read-only during rendering (issue #82) — rendering must not
    /// load history from disk.
    pub(crate) selected_resume_positions: std::collections::HashMap<String, u64>,
    /// Cached episode stills for the loaded series, keyed by
    /// `(season, episode)`: resolved once at episodes-load
    /// completion (issue #82) so rendering never stats the artwork
    /// cache. Episodes without a cache hit are absent.
    pub(crate) episode_thumbnails: std::collections::HashMap<(u32, u32), std::path::PathBuf>,
    pub(crate) local_copy: Option<String>,
    pub(crate) episodes_state: EpisodesState,
    pub(crate) diagnostics: Option<Diagnostics>,
}

/// Outcome of [`DetailsState::loaded_neighbour`] (issue #84).
#[derive(Debug, PartialEq)]
pub(crate) enum LoadedNeighbour {
    /// No loaded list matches this media (resolve in background).
    NotLoaded,
    /// A matching list is loaded but has no episode on that side.
    NoNeighbour,
    /// The verified neighbouring episode ref.
    Neighbour(Box<MediaRef>),
}

impl DetailsState {
    /// Empty details state (the shell's boot construction): no
    /// selection, no resume map or thumbnails, episodes idle.
    pub(crate) fn new() -> Self {
        Self {
            selected: None,
            selected_resume_positions: std::collections::HashMap::new(),
            episode_thumbnails: std::collections::HashMap::new(),
            local_copy: None,
            episodes_state: EpisodesState::Idle,
            diagnostics: None,
        }
    }

    /// The precomputed episode render data for the Details page
    /// (issue #82): borrowed views of the stored resume map and
    /// thumbnail map, built by the shell before rendering.
    pub(crate) const fn episode_render_data(
        &self,
    ) -> super::super::pages::details::EpisodeRenderData<'_> {
        super::super::pages::details::EpisodeRenderData {
            resume_positions: &self.selected_resume_positions,
            thumbnails: &self.episode_thumbnails,
        }
    }

    /// Open `media` on the details page (issue #84): install it as
    /// the selection with its precomputed resume positions, clear any
    /// stale local copy, and start the episodes load only for a
    /// series. Page navigation and notification stay on the shell.
    pub(crate) fn open(
        &mut self,
        media: &MediaRef,
        resume_positions: std::collections::HashMap<String, u64>,
    ) {
        self.selected = Some(media.clone());
        self.selected_resume_positions = resume_positions;
        self.episode_thumbnails.clear();
        self.local_copy = None;
        self.episodes_state = if matches!(
            media.kind,
            MediaKind::Series | MediaKind::Season | MediaKind::Episode
        ) {
            EpisodesState::Loading
        } else {
            EpisodesState::Idle
        };
    }

    /// Merge TMDB enrichment into the selection when it still has
    /// id `selected_id` (issue #84): only non-empty overview/cast/
    /// genres and present rating/poster/backdrop replace the stored
    /// fields. Returns whether the merge applied; the caller
    /// notifies on `true`.
    pub(crate) fn apply_enrichment(&mut self, selected_id: &str, enriched: MediaRef) -> bool {
        let Some(selected) = self.selected.as_mut() else {
            return false;
        };
        if selected.id != selected_id {
            return false;
        }
        if !enriched.overview.is_empty() {
            selected.overview = enriched.overview;
        }
        if !enriched.cast.is_empty() {
            selected.cast = enriched.cast;
        }
        if !enriched.genres.is_empty() {
            selected.genres = enriched.genres;
        }
        if enriched.rating.is_some() {
            selected.rating = enriched.rating;
        }
        if enriched.poster_path.is_some() {
            selected.poster_path = enriched.poster_path;
        }
        if enriched.backdrop_path.is_some() {
            selected.backdrop_path = enriched.backdrop_path;
        }
        true
    }

    /// Apply a finished episodes load for the selected title
    /// (issue #84): fill a missing poster from `poster`, then store
    /// the loaded list (with its pre-resolved episode thumbnails,
    /// issue #82) or the failure message. Returns whether the
    /// title still matches the selection; a mismatch leaves the
    /// state untouched.
    pub(crate) fn apply_episodes_result(
        &mut self,
        title: &str,
        result: Result<SeriesEpisodes, super::super::services::error::ServiceError>,
        poster: Option<std::path::PathBuf>,
        thumbnails: std::collections::HashMap<(u32, u32), std::path::PathBuf>,
    ) -> bool {
        if self
            .selected
            .as_ref()
            .is_some_and(|selected| selected.title == title)
        {
            if poster.is_some()
                && let Some(selected) = self.selected.as_mut()
                && selected.poster_path.is_none()
            {
                selected.poster_path = poster;
            }
            self.episodes_state = match result {
                Ok(series) => {
                    self.episode_thumbnails = thumbnails;
                    EpisodesState::Ready(series)
                }
                Err(error) => {
                    self.episode_thumbnails.clear();
                    EpisodesState::Failed(error.to_string())
                }
            };
            true
        } else {
            false
        }
    }

    /// The verified neighbour of `media` in the already-loaded
    /// episode list (#84 slice 29): the next (`next == true`) or
    /// previous listed episode via `episode_service`, wrapped in
    /// [`autoplay_episode_media_ref`]. `NotLoaded` when `media`
    /// has no verifiable coordinates or no loaded list matches this
    /// series (the caller falls back to resolving in the
    /// background); `NoNeighbour` when a matching list is loaded but
    /// has no episode on that side (the caller states it directly
    /// instead of resolving again).
    pub(crate) fn loaded_neighbour(&self, media: &MediaRef, next: bool) -> LoadedNeighbour {
        let Some(coords) = autoplay_episode_coords(media) else {
            return LoadedNeighbour::NotLoaded;
        };
        let Some(series) = loaded_series_for(&self.episodes_state, self.selected.as_ref(), media)
        else {
            return LoadedNeighbour::NotLoaded;
        };
        let target = if next {
            episode_service::next_after_episode(series, coords.0, coords.1)
        } else {
            episode_service::prev_before_episode(series, coords.0, coords.1)
        };
        match target {
            Some((season, episode)) => LoadedNeighbour::Neighbour(Box::new(
                autoplay_episode_media_ref(media, season, episode),
            )),
            None => LoadedNeighbour::NoNeighbour,
        }
    }

    /// `(has_next, has_prev)` for `media` from the already-loaded
    /// verified episode list (issue #36); `(false, false)` for movies,
    /// label-less plays, target-less series, or when no verified list
    /// for the series is loaded (the background resolve may fill the
    /// flags in after session start — see
    /// [`super::super::app::VistoraView::maybe_spawn_episode_nav_flag_resolve`]).
    pub(crate) fn episode_nav_flags(&self, media: &MediaRef) -> (bool, bool) {
        if media.play_target.is_none() {
            return (false, false);
        }
        let Some(coords) = autoplay_episode_coords(media) else {
            return (false, false);
        };
        loaded_series_for(&self.episodes_state, self.selected.as_ref(), media)
            .map_or((false, false), |series| {
                episode_nav_flags_from_list(series, coords.0, coords.1)
            })
    }

    /// Store the local-library lookup result when it still belongs
    /// to the selected title (issue #84). Returns whether it applied.
    pub(crate) fn apply_local_copy(&mut self, title: &str, found: Option<String>) -> bool {
        if self
            .selected
            .as_ref()
            .is_some_and(|selected| selected.title == title)
        {
            self.local_copy = found;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn details_state_fixture(selected: Option<MediaRef>) -> super::DetailsState {
        super::DetailsState {
            selected,
            selected_resume_positions: std::collections::HashMap::new(),
            episode_thumbnails: std::collections::HashMap::new(),
            local_copy: Some("stale".to_string()),
            episodes_state: super::EpisodesState::Idle,
            diagnostics: None,
        }
    }
    fn autoplay_series_ref(episode_label: Option<&str>) -> MediaRef {
        MediaRef {
            id: "tmdb-tv-1".to_string(),
            title: "Dark".to_string(),
            kind: MediaKind::Series,
            episode_label: episode_label.map(str::to_string),
            play_target: Some("Dark".to_string()),
            ..MediaRef::default()
        }
    }
    #[test]
    fn details_open_series_installs_selection_resume_and_loading() {
        let mut state = details_state_fixture(None);
        let media = MediaRef {
            id: "tmdb-tv-1".to_string(),
            title: "Dark".to_string(),
            kind: MediaKind::Series,
            ..MediaRef::default()
        };

        state.open(
            &media,
            std::collections::HashMap::from([(String::new(), 42)]),
        );

        assert_eq!(
            state.selected.as_ref(),
            Some(&media),
            "open installs the opened media as the selection"
        );
        assert_eq!(
            state.selected_resume_positions.get(""),
            Some(&42),
            "open stores the precomputed resume positions"
        );
        assert_eq!(state.local_copy, None, "open clears any stale local copy");
        assert!(
            matches!(state.episodes_state, super::EpisodesState::Loading),
            "open starts the episodes load for a series"
        );
    }
    #[test]
    fn details_open_movie_installs_selection_and_idle() {
        let mut state = details_state_fixture(None);
        let media = MediaRef {
            id: "tmdb-movie-1".to_string(),
            title: "Film".to_string(),
            kind: MediaKind::Movie,
            ..MediaRef::default()
        };

        state.open(
            &media,
            std::collections::HashMap::from([(String::new(), 42)]),
        );

        assert_eq!(
            state.selected.as_ref(),
            Some(&media),
            "open installs the opened movie as the selection"
        );
        assert_eq!(
            state.selected_resume_positions.get(""),
            Some(&42),
            "open stores the precomputed resume positions"
        );
        assert_eq!(state.local_copy, None, "open clears any stale local copy");
        assert!(
            matches!(state.episodes_state, super::EpisodesState::Idle),
            "open leaves episodes idle for a movie"
        );
    }
    #[test]
    fn details_open_serves_resume_positions_without_loading_the_history_file() {
        use crate::vistora::services::history_service::{HistoryItem, resume_positions_from_items};
        use crate::vistora::services::{ProfileContext, corrupt_backups};

        // (issue #82) The Details render path must never invoke the
        // history loader: seed a corrupt history file where the loader
        // would quarantine it, then drive the exact preparation the
        // shell runs before rendering (pure map from the in-memory
        // snapshot + open). The file must stay byte-identical with no
        // quarantine backup, and the opened state must serve the
        // precomputed map.
        let dir = tempfile::tempdir().expect("tempdir");
        let ctx = ProfileContext::with_state_root(None, Some(dir.path().to_path_buf()));
        let history_path = ctx.history_path();
        let history_dir = history_path.parent().expect("history parent");
        std::fs::create_dir_all(history_dir).expect("history dir");
        let garbage = b"corrupt history {{{";
        std::fs::write(&history_path, garbage).expect("seed corrupt history");

        let items = vec![HistoryItem {
            title: "Film".to_string(),
            kind: MediaKind::Movie,
            episode_label: None,
            position_secs: Some(42),
            played_at: 100,
            tmdb_id: None,
            genres: Vec::new(),
            duration_secs: Some(600),
            completed: None,
            watched_secs: 0,
            play_count: 1,
        }];
        let resume_positions = resume_positions_from_items(&items, "Film");
        let mut state = details_state_fixture(None);
        let media = MediaRef {
            id: "tmdb-movie-1".to_string(),
            title: "Film".to_string(),
            kind: MediaKind::Movie,
            ..MediaRef::default()
        };

        state.open(&media, resume_positions);

        assert_eq!(
            state.selected_resume_positions.get(""),
            Some(&42),
            "the opened details state serves the precomputed resume map"
        );
        assert_eq!(
            std::fs::read(&history_path).expect("read seeded history"),
            garbage,
            "preparing details must not load (and thus quarantine) the history file"
        );
        assert!(
            corrupt_backups(history_dir, "history.json").is_empty(),
            "no quarantine backup may appear from the details data path"
        );
    }
    #[test]
    fn details_apply_enrichment_merges_only_non_empty_and_present_fields() {
        let mut state = details_state_fixture(Some(MediaRef {
            id: "tmdb-movie-1".to_string(),
            title: "Film".to_string(),
            overview: "old overview".to_string(),
            cast: vec!["Old Cast".to_string()],
            genres: vec!["Old Genre".to_string()],
            rating: Some(1.0),
            poster_path: Some(std::path::PathBuf::from("/old-poster.jpg")),
            backdrop_path: Some(std::path::PathBuf::from("/old-backdrop.jpg")),
            ..MediaRef::default()
        }));
        let enriched = MediaRef {
            id: "tmdb-movie-1".to_string(),
            title: "Film".to_string(),
            overview: String::new(),
            cast: vec!["New Cast".to_string()],
            genres: Vec::new(),
            rating: Some(8.5),
            poster_path: None,
            backdrop_path: Some(std::path::PathBuf::from("/new-backdrop.jpg")),
            ..MediaRef::default()
        };

        assert!(
            state.apply_enrichment("tmdb-movie-1", enriched),
            "matching enrichment applies"
        );

        let selected = state
            .selected
            .as_ref()
            .expect("the selection stays installed");
        assert_eq!(
            selected.overview, "old overview",
            "empty enriched overview keeps the stored overview"
        );
        assert_eq!(
            selected.cast,
            vec!["New Cast".to_string()],
            "non-empty enriched cast replaces the stored cast"
        );
        assert_eq!(
            selected.genres,
            vec!["Old Genre".to_string()],
            "empty enriched genres keep the stored genres"
        );
        assert_eq!(
            selected.rating,
            Some(8.5),
            "present enriched rating replaces the stored rating"
        );
        assert_eq!(
            selected.poster_path,
            Some(std::path::PathBuf::from("/old-poster.jpg")),
            "missing enriched poster keeps the stored poster"
        );
        assert_eq!(
            selected.backdrop_path,
            Some(std::path::PathBuf::from("/new-backdrop.jpg")),
            "present enriched backdrop replaces the stored backdrop"
        );
    }
    #[test]
    fn details_apply_enrichment_mismatched_id_leaves_selection_unchanged() {
        let mut state = details_state_fixture(Some(MediaRef {
            id: "tmdb-movie-1".to_string(),
            title: "Film".to_string(),
            overview: "old overview".to_string(),
            rating: Some(1.0),
            ..MediaRef::default()
        }));
        let before = state.selected.clone();
        let enriched = MediaRef {
            id: "tmdb-movie-2".to_string(),
            title: "Other".to_string(),
            overview: "new overview".to_string(),
            cast: vec!["New Cast".to_string()],
            rating: Some(8.5),
            ..MediaRef::default()
        };

        assert!(
            !state.apply_enrichment("tmdb-movie-2", enriched),
            "enrichment for another id does not apply"
        );
        assert_eq!(
            state.selected, before,
            "mismatched enrichment leaves the selection unchanged"
        );
    }
    #[test]
    fn details_apply_enrichment_without_selection_returns_false() {
        let mut state = details_state_fixture(None);

        assert!(
            !state.apply_enrichment(
                "tmdb-movie-1",
                MediaRef {
                    id: "tmdb-movie-1".to_string(),
                    overview: "new overview".to_string(),
                    ..MediaRef::default()
                }
            ),
            "enrichment without a selection does not apply"
        );
        assert_eq!(
            state.selected, None,
            "enrichment without a selection installs nothing"
        );
    }
    #[test]
    fn details_apply_episodes_result_ok_sets_poster_and_ready() {
        let mut state = details_state_fixture(Some(MediaRef {
            id: "tmdb-tv-1".to_string(),
            title: "Dark".to_string(),
            kind: MediaKind::Series,
            ..MediaRef::default()
        }));
        state.episodes_state = super::EpisodesState::Loading;
        let series = crate::vistora::services::episode_service::SeriesEpisodes {
            show_name: "Dark".to_string(),
            show_id: 1,
            poster_url: None,
            seasons: Vec::new(),
        };
        let expected = series.clone();

        assert!(
            state.apply_episodes_result(
                "Dark",
                Ok(series),
                Some(std::path::PathBuf::from("/tmp/poster.jpg")),
                std::collections::HashMap::from([(
                    (1, 2),
                    std::path::PathBuf::from("/tmp/thumb-1-2.jpg")
                )]),
            ),
            "episodes result for the selected title applies"
        );

        let selected = state
            .selected
            .as_ref()
            .expect("the selection stays installed");
        assert_eq!(
            selected.poster_path,
            Some(std::path::PathBuf::from("/tmp/poster.jpg")),
            "a missing poster is filled from the episodes result"
        );
        assert!(
            matches!(&state.episodes_state, super::EpisodesState::Ready(ready) if ready == &expected),
            "episodes result stores the loaded series"
        );
        assert_eq!(
            state.episode_thumbnails.get(&(1, 2)),
            Some(&std::path::PathBuf::from("/tmp/thumb-1-2.jpg")),
            "the pre-resolved thumbnails are stored for render"
        );
    }
    #[test]
    fn details_apply_episodes_result_err_sets_failed() {
        let mut state = details_state_fixture(Some(MediaRef {
            id: "tmdb-tv-1".to_string(),
            title: "Dark".to_string(),
            kind: MediaKind::Series,
            ..MediaRef::default()
        }));
        state.episodes_state = super::EpisodesState::Loading;

        assert!(
            state.apply_episodes_result(
                "Dark",
                Err(crate::vistora::services::error::ServiceError::External(
                    "boom".to_string(),
                )),
                None,
                std::collections::HashMap::new(),
            ),
            "episodes failure for the selected title applies"
        );
        assert!(
            matches!(&state.episodes_state, super::EpisodesState::Failed(message) if message == "boom"),
            "episodes failure stores the error message"
        );
    }
    #[test]
    fn details_apply_episodes_result_title_mismatch_leaves_state_unchanged() {
        let mut state = details_state_fixture(Some(MediaRef {
            id: "tmdb-tv-1".to_string(),
            title: "Dark".to_string(),
            kind: MediaKind::Series,
            ..MediaRef::default()
        }));
        state.episodes_state = super::EpisodesState::Loading;
        let series = crate::vistora::services::episode_service::SeriesEpisodes {
            show_name: "Other".to_string(),
            show_id: 2,
            poster_url: None,
            seasons: Vec::new(),
        };

        assert!(
            !state.apply_episodes_result(
                "Other",
                Ok(series),
                Some(std::path::PathBuf::from("/tmp/poster.jpg")),
                std::collections::HashMap::new(),
            ),
            "episodes result for another title does not apply"
        );
        assert!(
            matches!(state.episodes_state, super::EpisodesState::Loading),
            "mismatched episodes result leaves the episodes state unchanged"
        );
        let selected = state
            .selected
            .as_ref()
            .expect("the selection stays installed");
        assert_eq!(
            selected.poster_path, None,
            "mismatched episodes result does not set a poster"
        );
    }
    #[test]
    fn details_apply_local_copy_match_sets_and_mismatch_keeps() {
        let mut state = details_state_fixture(Some(MediaRef {
            id: "tmdb-movie-1".to_string(),
            title: "Film".to_string(),
            ..MediaRef::default()
        }));

        assert!(
            !state.apply_local_copy("Other", Some("/other.mkv".to_string())),
            "local copy for another title does not apply"
        );
        assert_eq!(
            state.local_copy,
            Some("stale".to_string()),
            "mismatched local copy leaves the stored copy unchanged"
        );

        assert!(
            state.apply_local_copy("Film", Some("/film.mkv".to_string())),
            "local copy for the selected title applies"
        );
        assert_eq!(
            state.local_copy,
            Some("/film.mkv".to_string()),
            "matching local copy replaces the stored copy"
        );
    }
    #[test]
    fn details_loaded_neighbour_next_and_prev_from_loaded_list() {
        use crate::vistora::services::episode_service::{
            EpisodeView, SeasonEpisodes, SeriesEpisodes,
        };
        let view = |season: u32, episode: u32| EpisodeView {
            season,
            episode,
            title: None,
            watched: false,
            image: None,
            runtime: None,
        };
        let series = SeriesEpisodes {
            show_name: "Dark".to_string(),
            show_id: 1,
            poster_url: None,
            seasons: vec![SeasonEpisodes {
                season: 1,
                episodes: vec![view(1, 1), view(1, 2)],
            }],
        };
        let mut state = details_state_fixture(Some(autoplay_series_ref(Some("S01E01"))));
        state.episodes_state = super::EpisodesState::Ready(series);

        let first = autoplay_series_ref(Some("S01E01"));
        let LoadedNeighbour::Neighbour(next) = state.loaded_neighbour(&first, true) else {
            panic!("next neighbour is listed");
        };
        assert_eq!(next.title, "Dark", "neighbour keeps the clean series title");
        assert_eq!(
            next.episode_label.as_deref(),
            Some("S01E02"),
            "next neighbour carries the following episode label"
        );
        assert_eq!(
            next.play_target.as_deref(),
            Some("Dark s01e02"),
            "next neighbour carries the sxxexx play target"
        );
        assert_eq!(
            state.loaded_neighbour(&first, false),
            LoadedNeighbour::NoNeighbour,
            "no listed episode before the first"
        );

        let second = autoplay_series_ref(Some("S01E02"));
        let LoadedNeighbour::Neighbour(prev) = state.loaded_neighbour(&second, false) else {
            panic!("prev neighbour is listed");
        };
        assert_eq!(
            prev.episode_label.as_deref(),
            Some("S01E01"),
            "prev neighbour carries the preceding episode label"
        );
        assert_eq!(
            prev.play_target.as_deref(),
            Some("Dark s01e01"),
            "prev neighbour carries the sxxexx play target"
        );
        assert_eq!(
            state.loaded_neighbour(&second, true),
            LoadedNeighbour::NoNeighbour,
            "no listed episode after the last"
        );
    }
    #[test]
    fn details_loaded_neighbour_none_without_loaded_matching_series() {
        use crate::vistora::services::episode_service::{
            EpisodeView, SeasonEpisodes, SeriesEpisodes,
        };
        let media = autoplay_series_ref(Some("S01E01"));
        // No loaded list at all (the fixture stays Idle).
        let state = details_state_fixture(Some(media.clone()));
        assert_eq!(
            state.loaded_neighbour(&media, true),
            LoadedNeighbour::NotLoaded,
            "no loaded series yields no next neighbour"
        );
        assert_eq!(
            state.loaded_neighbour(&media, false),
            LoadedNeighbour::NotLoaded,
            "no loaded series yields no prev neighbour"
        );
        // Loaded list for a different series, and the selection does
        // not match the media title either.
        let series = SeriesEpisodes {
            show_name: "Dark".to_string(),
            show_id: 1,
            poster_url: None,
            seasons: vec![SeasonEpisodes {
                season: 1,
                episodes: vec![EpisodeView {
                    season: 1,
                    episode: 2,
                    title: None,
                    watched: false,
                    image: None,
                    runtime: None,
                }],
            }],
        };
        let mut state = details_state_fixture(Some(media.clone()));
        state.episodes_state = super::EpisodesState::Ready(series);
        let mut other = autoplay_series_ref(Some("S01E01"));
        other.title = "Other".to_string();
        assert_eq!(
            state.loaded_neighbour(&other, true),
            LoadedNeighbour::NotLoaded,
            "loaded list for another series yields no neighbour"
        );
        // A movie has no verifiable episode coordinates.
        let mut movie = autoplay_series_ref(Some("S01E01"));
        movie.kind = MediaKind::Movie;
        assert_eq!(
            state.loaded_neighbour(&movie, true),
            LoadedNeighbour::NotLoaded,
            "movie media yields no neighbour"
        );
    }
    #[test]
    fn details_episode_nav_flags_movie_and_targetless_yield_none() {
        let state = details_state_fixture(None);
        let mut movie = autoplay_series_ref(Some("S01E01"));
        movie.kind = MediaKind::Movie;
        assert_eq!(
            state.episode_nav_flags(&movie),
            (false, false),
            "a movie has no episode nav flags"
        );
        let mut no_target = autoplay_series_ref(Some("S01E01"));
        no_target.play_target = None;
        assert_eq!(
            state.episode_nav_flags(&no_target),
            (false, false),
            "a target-less series has no episode nav flags"
        );
    }
    #[test]
    fn details_episode_nav_flags_from_loaded_list() {
        use crate::vistora::services::episode_service::{
            EpisodeView, SeasonEpisodes, SeriesEpisodes,
        };
        let view = |season: u32, episode: u32| EpisodeView {
            season,
            episode,
            title: None,
            watched: false,
            image: None,
            runtime: None,
        };
        let series = SeriesEpisodes {
            show_name: "Dark".to_string(),
            show_id: 1,
            poster_url: None,
            seasons: vec![SeasonEpisodes {
                season: 1,
                episodes: vec![view(1, 1), view(1, 2)],
            }],
        };
        let mut state = details_state_fixture(Some(autoplay_series_ref(Some("S01E01"))));
        state.episodes_state = super::EpisodesState::Ready(series);

        assert_eq!(
            state.episode_nav_flags(&autoplay_series_ref(Some("S01E01"))),
            (true, false),
            "the first listed episode has only a next flag"
        );
        assert_eq!(
            state.episode_nav_flags(&autoplay_series_ref(Some("S01E02"))),
            (false, true),
            "the last listed episode has only a previous flag"
        );
    }
}
