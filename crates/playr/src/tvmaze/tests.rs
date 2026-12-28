use std::fs;
use std::sync::{Mutex, MutexGuard};

use proptest::prelude::*;
use serde_json::json;

use super::*;

const SEARCH_JSON: &str = r#"[
        {"score": 0.8814062, "show": {"id": 17861, "name": "Dark", "premiered": "2017-12-01", "image": {"medium": "https://example.com/dark-medium.jpg", "original": "https://example.com/dark-original.jpg"}}},
        {"score": 0.6744027, "show": {"id": 61315, "name": "Dark Matter", "premiered": "2024-05-08"}}
    ]"#;

const EPISODES_JSON: &str = r#"[
        {"id": 1, "name": "Pilot", "season": 1, "number": 1, "type": "regular", "airdate": "2013-06-24"},
        {"id": 2, "name": "The Fire", "season": 1, "number": 2, "type": "regular", "airdate": "2013-07-01"},
        {"id": 3, "name": "Manhunt", "season": 1, "number": 3, "type": "regular", "airdate": "2013-07-08"}
    ]"#;

fn ep(season: u32, episode: u32, name: Option<&str>) -> EpisodeInfo {
    EpisodeInfo {
        season,
        episode,
        name: name.map(str::to_string),
        image: None,
        runtime: None,
        airdate: None,
    }
}

#[cfg(test)]
mod hidden_helpers {
    use super::*;

    pub(super) fn ep_art(
        season: u32,
        episode: u32,
        name: Option<&str>,
        image: Option<&str>,
        runtime: Option<u32>,
        airdate: Option<&str>,
    ) -> EpisodeInfo {
        EpisodeInfo {
            season,
            episode,
            name: name.map(str::to_string),
            image: image.map(str::to_string),
            runtime,
            airdate: airdate.map(str::to_string),
        }
    }
}

use hidden_helpers::ep_art;

fn dark_episodes() -> Vec<EpisodeInfo> {
    vec![
        ep(1, 1, Some("Geheimnisse")),
        ep(1, 2, Some("Lügen")),
        ep(1, 3, Some("Gestern und Heute")),
        ep(2, 1, Some("Anfänge und Enden")),
        ep(2, 2, Some("Dunkle Materie")),
        ep(3, 8, Some("Das Paradies")),
    ]
}

mod cache;
mod properties;
mod search_episodes;
