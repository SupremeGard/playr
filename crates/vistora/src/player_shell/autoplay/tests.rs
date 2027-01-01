use std::time::Duration;

use crate::state::player_ui_state::PlayerUiState;

use super::super::player_shell_state_fixture;
use super::*;
fn player_ui_with_up_next_card(episode_label: &str) -> PlayerUiState {
    PlayerUiState {
        up_next: Some(UpNextCard {
            title: "Dark".to_string(),
            episode_label: Some(episode_label.to_string()),
            remaining_secs: 5,
        }),
        ..Default::default()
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

mod state;
mod up_next;
