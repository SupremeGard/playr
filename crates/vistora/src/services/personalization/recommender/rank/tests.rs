use std::collections::HashSet;

use super::super::super::super::ratings_service::RatingValue;
use super::super::super::super::visibility_service::{Visibility, VisibilityPolicy};
use super::super::super::super::{ExternalIds, MediaKind, MediaRef};
use super::super::signals::{
    RatingSignal, Recommendation, RecommendationCategory, WatchedSignal, WatchlistSignal,
};
use super::categorize::*;
use super::evidence::*;
use super::scoring::*;
use super::*;
use helpers::watched65;

mod episodes;
mod pipeline;
mod scoring;

fn genre_vec(names: &[&str]) -> Vec<String> {
    names.iter().map(ToString::to_string).collect()
}

fn watched(title: &str, kind: MediaKind, genres: &[&str]) -> WatchedSignal {
    WatchedSignal {
        title: title.to_string(),
        tmdb_id: None,
        genres: genre_vec(genres),
        kind,
        play_count: 0,
        played_at: 0,
        episode_label: None,
    }
}

fn candidate(title: &str, kind: MediaKind, genres: &[&str]) -> MediaRef {
    MediaRef {
        id: format!("cand-{title}"),
        title: title.to_string(),
        kind,
        genres: genre_vec(genres),
        ..MediaRef::default()
    }
}

fn titles(recs: &[Recommendation]) -> Vec<&str> {
    recs.iter().map(|rec| rec.item.title.as_str()).collect()
}

fn rating65(title: &str, genres: &[&str], value: RatingValue) -> RatingSignal {
    RatingSignal {
        id: format!("rate-{title}"),
        title: title.to_string(),
        tmdb_id: None,
        genres: genre_vec(genres),
        kind: MediaKind::Movie,
        episode_label: None,
        value,
    }
}

fn episode_candidate(
    series: &str,
    episode_label: &str,
    genres: &[&str],
    id_suffix: &str,
) -> MediaRef {
    let mut media = candidate(series, MediaKind::Episode, genres);
    media.id = format!("ep-{id_suffix}");
    media.episode_label = Some(episode_label.to_string());
    media
}

#[cfg(test)]
mod helpers {
    use super::*;

    pub(super) fn watched65(
        title: &str,
        kind: MediaKind,
        genres: &[&str],
        play_count: u32,
        played_at: u64,
        episode_label: Option<&str>,
    ) -> WatchedSignal {
        WatchedSignal {
            title: title.to_string(),
            tmdb_id: None,
            genres: genre_vec(genres),
            kind,
            play_count,
            played_at,
            episode_label: episode_label.map(ToString::to_string),
        }
    }
}
