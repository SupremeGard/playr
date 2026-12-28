use super::super::ProfileContext;
use super::super::error::{Result, ServiceError};
use super::super::metadata_resolution;
use super::library_service::{LocalEpisodeMap, local_series_display_title};
use crate::services::{MediaKind, MediaRef, artwork_service, episode_label};
use playr::backend::tvmaze::{EpisodeInfo, episodes, next_after, search_show};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EpisodeView {
    pub season: u32,
    pub episode: u32,
    pub title: Option<String>,
    pub watched: bool,
    pub image: Option<String>,
    pub runtime: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SeasonEpisodes {
    pub season: u32,
    pub episodes: Vec<EpisodeView>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SeriesEpisodes {
    pub show_name: String,
    pub show_id: u64,
    pub poster_url: Option<String>,
    pub seasons: Vec<SeasonEpisodes>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NextEpisode {
    pub season: u32,
    pub episode: u32,
    pub title: Option<String>,
}

#[must_use]
pub(crate) fn episode_media_ref(media: &MediaRef, season: u32, episode: u32) -> MediaRef {
    let mut episode_media = media.clone();
    episode_media.episode_label = Some(episode_label::episode_code(season, episode));
    let keeps_pack_magnet = matches!(media.kind, MediaKind::Series | MediaKind::Season)
        && media
            .play_target
            .as_deref()
            .is_some_and(playr::backend::media::is_magnet);
    if !keeps_pack_magnet {
        episode_media.play_target = Some(format!("{} s{season:02}e{episode:02}", media.title));
    }
    episode_media
}

#[must_use]
pub(crate) fn autoplay_episode_coords(media: &MediaRef) -> Option<(u32, u32)> {
    if !matches!(
        media.kind,
        MediaKind::Series | MediaKind::Season | MediaKind::Episode
    ) {
        return None;
    }
    episode_label::episode_coords(media.episode_label.as_deref()?)
}

#[must_use]
pub(crate) fn playable_episode_media(
    local_episodes: Option<&LocalEpisodeMap>,
    media: &MediaRef,
    season: u32,
    episode: u32,
) -> MediaRef {
    if let Some(local) = local_episodes.and_then(|episodes| episodes.get(&(season, episode))) {
        return local.clone();
    }
    metadata_resolution::resolve_metadata_episode(media, season, episode)
        .unwrap_or_else(|| episode_media_ref(media, season, episode))
}

#[must_use]
pub(crate) fn local_episode_series(
    media: &MediaRef,
    local_episodes: &LocalEpisodeMap,
    watched: &[(u32, u32)],
) -> SeriesEpisodes {
    let show_name = local_series_display_title(media);
    let show_key = playr::backend::normalize(&show_name);
    let views = local_episodes
        .iter()
        .map(|(&(season, episode), local)| {
            let title = local.title.trim();
            let title = (!title.is_empty() && playr::backend::normalize(title) != show_key)
                .then(|| title.to_string());
            EpisodeView {
                season,
                episode,
                title,
                watched: watched.contains(&(season, episode)),
                image: None,
                runtime: None,
            }
        })
        .collect();
    SeriesEpisodes {
        show_name,
        show_id: 0,
        poster_url: None,
        seasons: group_views(views),
    }
}

pub(crate) fn episode_nav_flags_from_list(
    series: &SeriesEpisodes,
    season: u32,
    episode: u32,
) -> (bool, bool) {
    (
        next_after_episode(series, season, episode).is_some(),
        prev_before_episode(series, season, episode).is_some(),
    )
}

struct ShowAndEpisodes {
    name: String,
    id: u64,
    image: Option<String>,
    episodes: Vec<EpisodeInfo>,
}

fn load_show_and_episodes(title: &str) -> Result<ShowAndEpisodes> {
    let show = search_show(title)
        .map_err(|error| ServiceError::External(error.to_string()))?
        .ok_or_else(|| ServiceError::NotFound(format!("No TVMaze match for \"{title}\"")))?;
    let episodes = episodes(show.id).map_err(|error| ServiceError::External(error.to_string()))?;
    Ok(ShowAndEpisodes {
        name: show.name,
        id: show.id,
        image: show.image,
        episodes,
    })
}

fn load_episodes_parts(
    title: &str,
    watched: &[(u32, u32)],
) -> Result<(ShowAndEpisodes, SeriesEpisodes)> {
    let loaded = load_show_and_episodes(title)?;
    let series = SeriesEpisodes {
        show_name: loaded.name.clone(),
        show_id: loaded.id,
        poster_url: loaded.image.clone(),
        seasons: group_episodes(&loaded.episodes, watched),
    };
    Ok((loaded, series))
}

pub(crate) fn load_episodes(
    ctx: &ProfileContext,
    title: &str,
    watched: &[(u32, u32)],
) -> Result<SeriesEpisodes> {
    let (loaded, series) = load_episodes_parts(title, watched)?;
    warm_episode_artwork(ctx, &loaded.episodes);
    Ok(series)
}

pub(crate) fn load_episodes_metadata(
    title: &str,
    watched: &[(u32, u32)],
) -> Result<SeriesEpisodes> {
    load_episodes_parts(title, watched).map(|(_, series)| series)
}

fn warm_episode_artwork(ctx: &ProfileContext, infos: &[EpisodeInfo]) {
    for info in infos {
        if let Some(image) = &info.image {
            let _ = artwork_service::fetch(ctx, image);
        }
    }
}

pub(crate) fn cached_episode_thumbnails(
    series: &SeriesEpisodes,
) -> std::collections::HashMap<(u32, u32), std::path::PathBuf> {
    let mut thumbnails = std::collections::HashMap::new();
    for season in &series.seasons {
        for episode in &season.episodes {
            if let Some(path) = episode.image.as_deref().and_then(artwork_service::cached) {
                thumbnails.insert((episode.season, episode.episode), path);
            }
        }
    }
    thumbnails
}

#[must_use]
pub(crate) fn show_poster_url(title: &str) -> Option<String> {
    search_show(title)
        .ok()
        .flatten()
        .and_then(|show| show.image)
}

pub(crate) fn next_episode(
    _ctx: &ProfileContext,
    title: &str,
    season: u32,
    episode: u32,
) -> Result<Option<(u32, u32)>> {
    let loaded = load_show_and_episodes(title)?;
    Ok(next_after(&loaded.episodes, season, episode))
}

pub(crate) type NeighborEpisodes = (Option<(u32, u32)>, Option<(u32, u32)>);

pub(crate) fn episode_neighbors(
    _ctx: &ProfileContext,
    title: &str,
    season: u32,
    episode: u32,
) -> Result<NeighborEpisodes> {
    let loaded = load_show_and_episodes(title)?;
    let next = next_after(&loaded.episodes, season, episode);
    let prev = prev_coord_before(
        loaded
            .episodes
            .iter()
            .map(|info| (info.season, info.episode)),
        season,
        episode,
    );
    Ok((next, prev))
}

#[must_use]
pub(crate) fn next_after_episode(
    series: &SeriesEpisodes,
    season: u32,
    episode: u32,
) -> Option<(u32, u32)> {
    series
        .seasons
        .iter()
        .flat_map(|season_group| season_group.episodes.iter())
        .map(|episode_view| (episode_view.season, episode_view.episode))
        .filter(|candidate| *candidate > (season, episode))
        .min()
}

#[must_use]
fn prev_coord_before(
    coords: impl IntoIterator<Item = (u32, u32)>,
    season: u32,
    episode: u32,
) -> Option<(u32, u32)> {
    coords
        .into_iter()
        .filter(|candidate| *candidate < (season, episode))
        .max()
}

#[must_use]
pub(crate) fn prev_before_episode(
    series: &SeriesEpisodes,
    season: u32,
    episode: u32,
) -> Option<(u32, u32)> {
    prev_coord_before(
        series
            .seasons
            .iter()
            .flat_map(|season_group| season_group.episodes.iter())
            .map(|episode_view| (episode_view.season, episode_view.episode)),
        season,
        episode,
    )
}

#[must_use]
pub(crate) fn season_label(season: u32) -> String {
    if season == 0 {
        "Specials".to_string()
    } else {
        format!("Season {season}")
    }
}

#[must_use]
pub(crate) fn next_unwatched(series: &SeriesEpisodes) -> Option<NextEpisode> {
    let mut unwatched: Vec<&EpisodeView> = series
        .seasons
        .iter()
        .flat_map(|season| season.episodes.iter())
        .filter(|episode| !episode.watched)
        .collect();
    unwatched.sort_by_key(|episode| (episode.season, episode.episode));
    let next = unwatched
        .iter()
        .find(|episode| episode.season >= 1)
        .or_else(|| unwatched.first())?;
    Some(NextEpisode {
        season: next.season,
        episode: next.episode,
        title: next.title.clone(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SeasonProgress {
    pub season: u32,
    pub watched: usize,
    pub total: usize,
}

impl SeasonProgress {
    #[must_use]
    #[cfg(test)]
    pub const fn unwatched(self) -> usize {
        self.total - self.watched
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg(test)]
pub(crate) struct SeriesProgress {
    pub seasons: Vec<SeasonProgress>,
    pub watched: usize,
    pub total: usize,
}

#[must_use]
pub(crate) fn season_progress(season: &SeasonEpisodes) -> SeasonProgress {
    SeasonProgress {
        season: season.season,
        watched: season
            .episodes
            .iter()
            .filter(|episode| episode.watched)
            .count(),
        total: season.episodes.len(),
    }
}

#[must_use]
#[cfg(test)]
pub(crate) fn series_progress(series: &SeriesEpisodes) -> SeriesProgress {
    let seasons: Vec<SeasonProgress> = series.seasons.iter().map(season_progress).collect();
    SeriesProgress {
        watched: seasons.iter().map(|p| p.watched).sum(),
        total: seasons.iter().map(|p| p.total).sum(),
        seasons,
    }
}

#[must_use]
#[cfg(test)]
pub(crate) fn unwatched_count(series: &SeriesEpisodes) -> usize {
    series
        .seasons
        .iter()
        .map(|s| season_progress(s).unwatched())
        .sum()
}

#[must_use]
fn group_views(mut views: Vec<EpisodeView>) -> Vec<SeasonEpisodes> {
    views.sort_by_key(|view| (view.season, view.episode));
    let mut seasons: Vec<SeasonEpisodes> = Vec::new();
    for view in views {
        let season = view.season;
        match seasons.last_mut() {
            Some(current) if current.season == season => current.episodes.push(view),
            _ => seasons.push(SeasonEpisodes {
                season,
                episodes: vec![view],
            }),
        }
    }
    seasons
}

#[must_use]
fn group_episodes(infos: &[EpisodeInfo], watched: &[(u32, u32)]) -> Vec<SeasonEpisodes> {
    let mut views: Vec<EpisodeView> = infos
        .iter()
        .map(|info| EpisodeView {
            season: info.season,
            episode: info.episode,
            title: info.name.clone(),
            watched: false,
            image: info.image.clone(),
            runtime: info.runtime,
        })
        .collect();
    mark_watched(&mut views, watched);
    group_views(views)
}

fn mark_watched(views: &mut [EpisodeView], watched: &[(u32, u32)]) {
    for view in views.iter_mut() {
        view.watched = watched.contains(&(view.season, view.episode));
    }
}

#[cfg(test)]
mod tests;
