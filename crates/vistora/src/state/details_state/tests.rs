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

mod enrichment;
mod episodes;
mod open;
