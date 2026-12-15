//! Details/episodes state (issue #84 slices 11/27/29: extracted
//! from `VistoraView`; GPUI-spawning details/episodes fetch
//! methods stay in app.rs).

use super::player_shell_state::{
    autoplay_episode_coords, autoplay_episode_media_ref, episode_nav_flags_from_list,
    loaded_series_for,
};
use super::services::diagnostics_service::Diagnostics;
use super::services::episode_service::{self, SeriesEpisodes};
use super::services::{MediaKind, MediaRef};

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
    /// the loaded list or the failure message. Returns whether the
    /// title still matches the selection; a mismatch leaves the
    /// state untouched.
    pub(crate) fn apply_episodes_result(
        &mut self,
        title: &str,
        result: Result<SeriesEpisodes, super::services::error::ServiceError>,
        poster: Option<std::path::PathBuf>,
    ) -> bool {
        if self
            .selected
            .as_ref()
            .is_some_and(|selected| selected.title == title)
        {
            if poster.is_some() {
                if let Some(selected) = self.selected.as_mut() {
                    if selected.poster_path.is_none() {
                        selected.poster_path = poster;
                    }
                }
            }
            self.episodes_state = match result {
                Ok(series) => EpisodesState::Ready(series),
                Err(error) => EpisodesState::Failed(error.to_string()),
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
    /// [`super::app::VistoraView::maybe_spawn_episode_nav_flag_resolve`]).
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
