use super::*;
use crate::services::player_html::player_html_path;
use playr::backend::temp_names::player_html_name;

#[test]
fn direct_search_label_maps_each_target_kind_to_its_structured_kind() {
    use crate::services::library_service::TargetKind;

    assert_eq!(
        crate::state::search_state::direct_search_label(TargetKind::Magnet),
        Some(("Stream", MediaKind::ExternalRef)),
        "magnet direct hits are unstructured external refs"
    );
    assert_eq!(
        crate::state::search_state::direct_search_label(TargetKind::LocalFile),
        Some(("Local Library", MediaKind::LocalVideo)),
        "local-file direct hits are local videos"
    );
    assert_eq!(
        crate::state::search_state::direct_search_label(TargetKind::DirectMedia),
        Some(("Stream", MediaKind::ExternalRef)),
        "direct-media hits are unstructured external refs"
    );
    assert_eq!(
        crate::state::search_state::direct_search_label(TargetKind::WebPage),
        Some(("Stream", MediaKind::Generic)),
        "web-page direct hits carry no structured kind"
    );
    assert_eq!(
        crate::state::search_state::direct_search_label(TargetKind::Title),
        None,
        "plain title searches are not direct targets"
    );
}

#[test]
fn player_html_path_is_unique_per_play() {
    assert_eq!(player_html_name(7, 42, 3), "vistora-player-7-42-3.html");
    let first = player_html_path();
    let second = player_html_path();
    assert_ne!(first, second);
    for path in [&first, &second] {
        let leaf = path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
        assert!(
            leaf.starts_with(&format!("vistora-player-{}-", std::process::id()))
                && std::path::Path::new(&leaf)
                    .extension()
                    .is_some_and(|ext| ext == "html"),
            "{leaf}"
        );
    }
}

#[test]
fn grid_columns_budgets_content_width() {
    assert_eq!(grid_columns(gpui_kit::px(1280.)), 4);
    assert_eq!(grid_columns(gpui_kit::px(600.)), 2);
    assert_eq!(grid_columns(gpui_kit::px(200.)), 2);
    assert_eq!(grid_columns(gpui_kit::px(2400.)), 8);
}

#[test]
fn search_debounce_fires_only_for_the_latest_revision_with_a_query() {
    assert!(search_debounce_should_fire(7, 7, false));
    assert!(!search_debounce_should_fire(7, 8, false));
    assert!(!search_debounce_should_fire(7, 9, false));
    assert!(!search_debounce_should_fire(7, 7, true));
    assert_eq!(SEARCH_DEBOUNCE, Duration::from_millis(300));
}

#[test]
fn audio_only_targets_are_recognised_by_extension() {
    for target in [
        "/home/u/song.mp3",
        "track.FLAC?token=1",
        "https://cdn.example.com/a.opus",
        "/music/album.m4a",
    ] {
        assert!(is_audio_only_target(target), "{target:?}");
    }
    for target in [
        "/films/morphology.mp4",
        "Sintel",
        "https://x.test/movie.mkv",
    ] {
        assert!(!is_audio_only_target(target), "{target:?}");
    }
}

#[test]
fn chrome_hides_when_idle_unless_embedding_is_unavailable() {
    let idle = CHROME_IDLE_HIDE + Duration::from_secs(1);
    let fresh = Duration::from_millis(10);
    assert!(!chrome_visible(true, idle));
    assert!(chrome_visible(true, fresh));
    assert!(chrome_visible(true, Duration::from_millis(2900)));
    assert!(!chrome_visible(
        true,
        CHROME_IDLE_HIDE + Duration::from_millis(1)
    ));
    assert!(chrome_visible(false, idle));
}

#[test]
fn open_player_menu_keeps_chrome_visible_past_the_idle_timeout() {
    let idle = CHROME_IDLE_HIDE + Duration::from_secs(1);
    assert!(!player_chrome_desired(true, idle, false));
    assert!(player_chrome_desired(true, idle, true));
    assert!(player_chrome_desired(
        true,
        Duration::from_millis(10),
        false
    ));
    assert!(player_chrome_desired(false, idle, false));
    assert!(
        player_chrome_desired(false, idle, true),
        "an unembeddable player always keeps chrome"
    );
}

#[test]
fn extra_shortcut_key_mapping_covers_gpui_and_js_key_names() {
    use super::{PlayerKeyAction, player_key_action};
    for key in ["up", "ArrowUp"] {
        assert_eq!(
            player_key_action(key),
            Some(PlayerKeyAction::VolumeUp),
            "{key}"
        );
    }
    for key in ["down", "ArrowDown"] {
        assert_eq!(
            player_key_action(key),
            Some(PlayerKeyAction::VolumeDown),
            "{key}"
        );
    }
    for key in ["comma", ",", "<", "period", ".", ">"] {
        assert_eq!(
            player_key_action(key),
            Some(PlayerKeyAction::CycleSpeed),
            "{key}"
        );
    }
    for key in ["n", "N"] {
        assert_eq!(
            player_key_action(key),
            Some(PlayerKeyAction::NextEpisode),
            "{key}"
        );
    }
    for key in ["p", "P"] {
        assert_eq!(
            player_key_action(key),
            Some(PlayerKeyAction::PrevEpisode),
            "{key}"
        );
    }
    for digit in 1..=9_u32 {
        assert_eq!(
            player_key_action(&digit.to_string()),
            Some(PlayerKeyAction::Digit(digit)),
            "{digit}"
        );
    }
    for key in ["0", "x", "", "f", "m", "escape", "space"] {
        assert_eq!(player_key_action(key), None, "{key}");
    }
}

#[test]
fn external_handoff_closes_player_only_when_launch_proceeds() {
    assert!(external_handoff_should_close_player(true, true, false));
    assert!(!external_handoff_should_close_player(false, true, false));
    assert!(!external_handoff_should_close_player(true, false, false));
    assert!(!external_handoff_should_close_player(false, false, false));
    assert!(!external_handoff_should_close_player(true, true, true));
}

#[test]
fn resolve_player_return_page_keeps_origin_and_falls_back_home() {
    use super::resolve_player_return_page;
    use crate::navigation::Page;
    assert_eq!(
        resolve_player_return_page(Some(Page::Explore)),
        Page::Explore
    );
    assert_eq!(
        resolve_player_return_page(Some(Page::Details)),
        Page::Details
    );
    assert_eq!(resolve_player_return_page(Some(Page::Search)), Page::Search);
    assert_eq!(resolve_player_return_page(Some(Page::Home)), Page::Home);
    assert_eq!(
        resolve_player_return_page(Some(Page::Collection)),
        Page::Collection
    );
    assert_eq!(resolve_player_return_page(None), Page::Home);
    assert_eq!(resolve_player_return_page(Some(Page::Player)), Page::Home);
}

#[test]
fn close_player_records_every_integrated_kind_but_not_external_only() {
    assert!(close_player_should_record_history(true, false, 0.0));
    assert!(close_player_should_record_history(true, true, 120.0));
    assert!(close_player_should_record_history(false, true, 120.0));
    assert!(!close_player_should_record_history(false, true, 0.0));
    assert!(!close_player_should_record_history(false, false, 120.0));
    assert!(!close_player_should_record_history(false, false, 0.0));
}

#[test]
fn player_ctl_apply_seek_drag_disabled_clears_drag_and_enabled_seeks() {
    use super::{SeekDragEvent, apply_seek_drag};
    let mut ui = PlayerUiState {
        seek_drag: Some(crate::state::player_ui_state::SeekDragState {
            down_fraction: 0.25,
            preview_fraction: Some(0.5),
        }),
        ..PlayerUiState::default()
    };
    assert_eq!(ui.duration_secs, 0.0);
    assert_eq!(
        apply_seek_drag(&mut ui, SeekDragEvent::Move(Some(0.75))),
        None
    );
    assert_eq!(ui.seek_drag, None);
    ui.duration_secs = 120.0;
    ui.position_secs = 0.0;
    assert_eq!(
        apply_seek_drag(&mut ui, SeekDragEvent::Down(Some(0.5))),
        Some(60.0)
    );
    assert_eq!(ui.position_secs, 60.0);
    assert!(ui.seek_drag.is_some());
    assert_eq!(
        apply_seek_drag(&mut ui, SeekDragEvent::Move(Some(0.75))),
        None
    );
    assert_eq!(ui.position_secs, 60.0);
    assert_eq!(
        ui.seek_drag.map(|drag| drag.preview_fraction),
        Some(Some(0.75))
    );
}

#[test]
fn outgoing_facts_record_only_after_a_session_actually_began() {
    assert!(should_record_outgoing_facts(true, false, true, 120.0));
    assert!(should_record_outgoing_facts(true, true, false, 0.0));
    assert!(!should_record_outgoing_facts(false, true, true, 120.0));
    assert!(!should_record_outgoing_facts(false, false, true, 120.0));
    assert!(!should_record_outgoing_facts(true, false, true, 0.0));
    assert!(!should_record_outgoing_facts(true, false, false, 120.0));
}

#[test]
fn mini_player_shows_only_for_a_live_session_off_the_player_page() {
    use super::mini_player_should_show;
    use crate::navigation::Page;
    for page in [
        Page::Home,
        Page::Explore,
        Page::Search,
        Page::Watchlist,
        Page::ContinueWatching,
        Page::History,
        Page::Statistics,
        Page::Library,
        Page::Settings,
        Page::Details,
        Page::Collection,
    ] {
        assert!(mini_player_should_show(true, page), "{page:?}");
    }
    assert!(!mini_player_should_show(true, Page::Player));
    for page in [Page::Home, Page::Player, Page::Details] {
        assert!(!mini_player_should_show(false, page), "{page:?}");
    }
}

#[test]
fn navigation_away_closes_player_only_without_a_live_session() {
    use super::navigation_away_should_close_player;
    use crate::navigation::Page;
    for target in [Page::Home, Page::Explore, Page::Search, Page::Details] {
        assert!(
            !navigation_away_should_close_player(true, target),
            "{target:?}"
        );
    }
    for target in [Page::Home, Page::Explore, Page::Search, Page::Details] {
        assert!(
            navigation_away_should_close_player(false, target),
            "{target:?}"
        );
    }
    assert!(!navigation_away_should_close_player(false, Page::Player));
    assert!(!navigation_away_should_close_player(true, Page::Player));
}
