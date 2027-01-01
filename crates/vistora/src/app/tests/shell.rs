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
fn grid_columns_budget_responsive_page_content_width() {
    use crate::components::poster_card::POSTER_WIDTH_REMS;
    use crate::theme::{REM_BASE_PX, page_padding_rems};

    let columns = |viewport: f32| {
        grid_columns(
            gpui_kit::px(viewport),
            gpui_kit::px(REM_BASE_PX),
            page_padding_rems(viewport),
            POSTER_WIDTH_REMS,
        )
    };
    assert_eq!(columns(1440.), 6);
    assert_eq!(columns(1280.), 5);
    assert_eq!(columns(1100.), 4);
    assert_eq!(columns(1099.), 5);
    assert_eq!(columns(820.), 3);
    assert_eq!(columns(642.), 3);
    assert_eq!(columns(641.), 3);
    assert_eq!(columns(626.), 3);
    assert_eq!(columns(625.), 2);
    assert_eq!(columns(600.), 2);
    assert_eq!(columns(424.), 2);
    assert_eq!(columns(423.), 1);
    assert_eq!(columns(390.), 1);
    assert_eq!(columns(200.), 1);
    assert_eq!(columns(2400.), 8);
}

#[test]
fn search_compact_grid_fills_responsive_page_content_width() {
    use crate::components::poster_card::POSTER_WIDTH_COMPACT_REMS;
    use crate::theme::{REM_BASE_PX, page_padding_rems};

    let columns = |viewport: f32| {
        grid_columns(
            gpui_kit::px(viewport),
            gpui_kit::px(REM_BASE_PX),
            page_padding_rems(viewport),
            POSTER_WIDTH_COMPACT_REMS,
        )
    };
    assert_eq!(columns(390.), 2);
    assert_eq!(columns(323.), 1);
    assert_eq!(columns(820.), 5);
    assert_eq!(columns(1280.), 7);
    assert_eq!(columns(1440.), 8);
    assert_eq!(columns(2400.), 8);
}

#[test]
fn grid_columns_follow_tv_shows_padding_and_compact_width() {
    use crate::components::poster_card::{POSTER_WIDTH_COMPACT_REMS, POSTER_WIDTH_REMS};
    use crate::theme::{REM_BASE_PX, is_narrow, page_padding_rems};

    let columns = |viewport: f32| {
        let card_width_rems = if is_narrow(viewport) {
            POSTER_WIDTH_COMPACT_REMS
        } else {
            POSTER_WIDTH_REMS
        };
        grid_columns(
            gpui_kit::px(viewport),
            gpui_kit::px(REM_BASE_PX),
            page_padding_rems(viewport),
            card_width_rems,
        )
    };
    assert_eq!(columns(1440.), 6);
    assert_eq!(columns(1280.), 5);
    assert_eq!(columns(820.), 3);
    assert_eq!(columns(390.), 2);
}

#[test]
fn poster_grid_fits_responsive_content_at_base_and_zoom_150() {
    use crate::app_helpers::POSTER_GRID_GAP_REMS;
    use crate::components::poster_card::{POSTER_WIDTH_COMPACT_REMS, POSTER_WIDTH_REMS};
    use crate::theme::{REM_BASE_PX, is_narrow, page_padding_rems};

    struct Case {
        viewport: f32,
        card_width_rems: f32,
    }

    assert_eq!(
        (POSTER_WIDTH_REMS + POSTER_GRID_GAP_REMS) * REM_BASE_PX,
        202.0
    );
    assert_eq!(
        (POSTER_WIDTH_COMPACT_REMS + POSTER_GRID_GAP_REMS) * REM_BASE_PX,
        152.0
    );

    for rem in [REM_BASE_PX, 24.0] {
        for viewport in [390., 626., 820., 1280., 1440.] {
            let padding_rems = page_padding_rems(viewport);
            let full = Case {
                viewport,
                card_width_rems: POSTER_WIDTH_REMS,
            };
            let search = Case {
                viewport,
                card_width_rems: POSTER_WIDTH_COMPACT_REMS,
            };
            let tv_card_width_rems = if is_narrow(viewport) {
                POSTER_WIDTH_COMPACT_REMS
            } else {
                POSTER_WIDTH_REMS
            };
            let tv = Case {
                viewport,
                card_width_rems: tv_card_width_rems,
            };
            for (label, case) in [("full", full), ("search", search), ("tv", tv)] {
                let columns = grid_columns(
                    gpui_kit::px(case.viewport),
                    gpui_kit::px(rem),
                    padding_rems,
                    case.card_width_rems,
                );
                let content = case.viewport - padding_rems * 2.0 * rem;
                let count = u8::try_from(columns).map_or(0.0, f32::from);
                let row_width =
                    count * case.card_width_rems * rem + (count - 1.0) * POSTER_GRID_GAP_REMS * rem;
                let next_width = row_width + (case.card_width_rems + POSTER_GRID_GAP_REMS) * rem;
                assert!(
                    row_width <= content + 0.001,
                    "{label} {viewport}px at {rem}px rem: {columns} cards ({row_width}px) overflow {content}px"
                );
                if columns < 8 {
                    assert!(
                        next_width > content + 0.001,
                        "{label} {viewport}px at {rem}px rem: next card ({next_width}px) fits {content}px"
                    );
                }
            }
        }
    }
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
