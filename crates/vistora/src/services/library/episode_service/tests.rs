use super::*;
use helpers::view_art;

mod grouping;
mod media_ref;
mod navigation;
mod thumbnails;

fn info(season: u32, episode: u32, name: Option<&str>) -> EpisodeInfo {
    EpisodeInfo {
        season,
        episode,
        name: name.map(str::to_string),
        image: None,
        runtime: None,
        airdate: None,
    }
}

fn info_art(
    season: u32,
    episode: u32,
    name: Option<&str>,
    image: Option<&str>,
    runtime: Option<u32>,
) -> EpisodeInfo {
    EpisodeInfo {
        season,
        episode,
        name: name.map(str::to_string),
        image: image.map(str::to_string),
        runtime,
        airdate: None,
    }
}

fn view(season: u32, episode: u32, title: Option<&str>, watched: bool) -> EpisodeView {
    EpisodeView {
        season,
        episode,
        title: title.map(str::to_string),
        watched,
        image: None,
        runtime: None,
    }
}

fn season_group(season: u32, episodes: Vec<EpisodeView>) -> SeasonEpisodes {
    SeasonEpisodes { season, episodes }
}

fn series(seasons: Vec<SeasonEpisodes>) -> SeriesEpisodes {
    SeriesEpisodes {
        show_name: "Show".to_string(),
        show_id: 42,
        poster_url: None,
        seasons,
    }
}

fn next(season: u32, episode: u32, title: Option<&str>) -> NextEpisode {
    NextEpisode {
        season,
        episode,
        title: title.map(str::to_string),
    }
}

#[cfg(test)]
mod helpers {
    use super::*;

    pub(super) fn view_art(
        season: u32,
        episode: u32,
        title: Option<&str>,
        watched: bool,
        image: Option<&str>,
        runtime: Option<u32>,
    ) -> EpisodeView {
        EpisodeView {
            season,
            episode,
            title: title.map(str::to_string),
            watched,
            image: image.map(str::to_string),
            runtime,
        }
    }
}
