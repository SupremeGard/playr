use clap::Parser as _;

use super::attempts::{
    AttemptOutcome, AttemptProgress, ServeCandidate, ServedDisposition, attempt_infohash,
    final_serve_outcome, remember_fallback, run_attempt_sequence, serve_candidates,
    served_disposition, served_route_with,
};
use super::requests::{
    PlayRequest, ServeCancel, ServeFailure, ServeFailureKind, ServeOutcome, ServeRoute,
    ServeTitleRequest, serve_title_query, serve_title_request_for_media, start_args,
    tv_episode_coordinates,
};
use super::serve::search_torrent_title_hits;
use super::title_hits::{order_title_hits, prepare_title_hits};
use super::{cli_for_request, serve_title};
use crate::services::{MediaKind, MediaRef};
use playr::backend::cli::Cli;

mod attempts;
mod requests;
mod title_matching;
mod title_ordering;

fn test_magnet(ch: char) -> String {
    format!("magnet:?xt=urn:btih:{}", ch.to_string().repeat(40))
}

fn test_hit(
    title: &str,
    magnet: &str,
    seeds: i64,
    season: Option<u32>,
    episode: Option<u32>,
) -> playr::backend::search::Hit {
    playr::backend::search::Hit {
        title: title.to_string(),
        year: None,
        downloads: 0,
        seeds,
        quality: None,
        season,
        episode,
        episode_end: None,
        is_pack: false,
        source_name: None,
        source: playr::backend::search::HitSource::Magnet {
            magnet: magnet.to_string(),
            engine: playr::backend::error::Engine::Knaben,
        },
    }
}

fn test_hit_with_dn(
    title: &str,
    ch: char,
    dn: &str,
    seeds: i64,
    episode: (Option<u32>, Option<u32>),
) -> playr::backend::search::Hit {
    let magnet = format!("{}&dn={dn}", test_magnet(ch));
    test_hit(title, &magnet, seeds, episode.0, episode.1)
}

fn test_archive_hit(title: &str, identifier: &str) -> playr::backend::search::Hit {
    let mut hit = test_hit(title, &test_magnet('a'), 0, None, None);
    hit.source = playr::backend::search::HitSource::Archive {
        identifier: identifier.to_string(),
    };
    hit
}

fn test_media(
    kind: MediaKind,
    title: &str,
    play_target: Option<&str>,
    episode_label: Option<&str>,
) -> MediaRef {
    MediaRef {
        title: title.to_string(),
        kind,
        source_label: "Stream".to_string(),
        episode_label: episode_label.map(ToString::to_string),
        play_target: play_target.map(ToString::to_string),
        ..MediaRef::default()
    }
}

fn test_hit_shape(
    title: &str,
    magnet: &str,
    seeds: i64,
    episode: (Option<u32>, Option<u32>),
    shape: (Option<u32>, bool),
) -> playr::backend::search::Hit {
    let mut hit = test_hit(title, magnet, seeds, episode.0, episode.1);
    hit.episode_end = shape.0;
    hit.is_pack = shape.1;
    hit
}
