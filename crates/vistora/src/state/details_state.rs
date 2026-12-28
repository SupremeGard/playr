use super::super::services::diagnostics_service::Diagnostics;
use super::super::services::episode_service::{
    self, SeriesEpisodes, autoplay_episode_coords, episode_nav_flags_from_list,
};
use super::super::services::{MediaKind, MediaRef};

#[derive(Clone)]
pub(crate) enum EpisodesState {
    Idle,
    Loading,
    Ready(SeriesEpisodes),
    Failed(String),
}

#[derive(Clone, Copy)]
pub(crate) struct EpisodeRenderData<'a> {
    pub(crate) resume_positions: &'a std::collections::HashMap<String, u64>,
    pub(crate) thumbnails: &'a std::collections::HashMap<(u32, u32), std::path::PathBuf>,
}

#[derive(Clone)]
pub(crate) struct DetailsSnapshot {
    pub(crate) selected: Option<MediaRef>,
    pub(crate) selected_resume_positions: std::collections::HashMap<String, u64>,
    pub(crate) episode_thumbnails: std::collections::HashMap<(u32, u32), std::path::PathBuf>,
    pub(crate) local_copy: Option<String>,
    pub(crate) episodes_state: EpisodesState,
}

pub(crate) struct DetailsState {
    pub(crate) selected: Option<MediaRef>,
    pub(crate) selected_resume_positions: std::collections::HashMap<String, u64>,
    pub(crate) episode_thumbnails: std::collections::HashMap<(u32, u32), std::path::PathBuf>,
    pub(crate) local_copy: Option<String>,
    pub(crate) episodes_state: EpisodesState,
    pub(crate) diagnostics: Option<Diagnostics>,
}

#[derive(Debug, PartialEq)]
pub(crate) enum LoadedNeighbour {
    NotLoaded,
    NoNeighbour,
    Neighbour(Box<MediaRef>),
}

pub(crate) fn loaded_series_for<'a>(
    episodes_state: &'a EpisodesState,
    selected: Option<&MediaRef>,
    media: &MediaRef,
) -> Option<&'a SeriesEpisodes> {
    let EpisodesState::Ready(series) = episodes_state else {
        return None;
    };
    let loaded_for_series = series
        .show_name
        .trim()
        .eq_ignore_ascii_case(media.title.trim())
        || selected.is_some_and(|selected| selected.title == media.title);
    loaded_for_series.then_some(series)
}

impl DetailsState {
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

    #[must_use]
    pub(crate) fn snapshot(&self) -> DetailsSnapshot {
        DetailsSnapshot {
            selected: self.selected.clone(),
            selected_resume_positions: self.selected_resume_positions.clone(),
            episode_thumbnails: self.episode_thumbnails.clone(),
            local_copy: self.local_copy.clone(),
            episodes_state: self.episodes_state.clone(),
        }
    }

    pub(crate) fn restore(&mut self, snapshot: DetailsSnapshot) {
        self.selected = snapshot.selected;
        self.selected_resume_positions = snapshot.selected_resume_positions;
        self.episode_thumbnails = snapshot.episode_thumbnails;
        self.local_copy = snapshot.local_copy;
        self.episodes_state = snapshot.episodes_state;
    }

    pub(crate) const fn episode_render_data(&self) -> EpisodeRenderData<'_> {
        EpisodeRenderData {
            resume_positions: &self.selected_resume_positions,
            thumbnails: &self.episode_thumbnails,
        }
    }

    #[must_use]
    pub(crate) fn loaded_series_for_media(&self, media: &MediaRef) -> Option<&SeriesEpisodes> {
        let selected = self.selected.as_ref()?;
        if selected.id != media.id && selected.title != media.title {
            return None;
        }
        loaded_series_for(&self.episodes_state, self.selected.as_ref(), media)
    }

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
                episode_service::episode_media_ref(media, season, episode),
            )),
            None => LoadedNeighbour::NoNeighbour,
        }
    }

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

    pub(crate) fn apply_local_copy(&mut self, title: &str, found: Option<String>) -> bool {
        let Some(selected) = self.selected.as_mut() else {
            return false;
        };
        if selected.title != title {
            return false;
        }
        if let Some(path) = found.as_deref()
            && selected.play_target.is_none()
            && !matches!(
                selected.kind,
                MediaKind::Series | MediaKind::Season | MediaKind::Episode
            )
        {
            selected.play_target = Some(path.to_string());
        }
        self.local_copy = found;
        true
    }
}

#[cfg(test)]
mod tests;
