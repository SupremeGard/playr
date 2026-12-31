use std::path::PathBuf;

use super::featured::featured_meta;
use super::*;
use crate::services::MediaKind;

fn item(position: Option<u64>, completed: Option<bool>, kind: &str) -> HistoryItem {
    HistoryItem {
        title: "Title".to_string(),
        kind: MediaKind::from_legacy_label(kind).unwrap_or(MediaKind::Generic),
        episode_label: None,
        position_secs: position,
        played_at: 0,
        tmdb_id: None,
        genres: Vec::new(),
        duration_secs: None,
        completed,
        watched_secs: 0,
        play_count: 0,
    }
}

fn named(
    title: &str,
    kind: &str,
    position: Option<u64>,
    duration: Option<u64>,
    play_count: u32,
) -> HistoryItem {
    let mut row = item(position, None, kind);
    row.title = title.to_string();
    row.duration_secs = duration;
    row.play_count = play_count;
    row
}

#[test]
fn tracked_entries_sublabel_pluralizes() {
    assert_eq!(tracked_entries_sub(1), "Across 1 tracked entry");
    assert_eq!(tracked_entries_sub(3), "Across 3 tracked entries");
}

#[test]
fn featured_meta_shows_compact_episode_code_before_year_and_genres() {
    let media = MediaRef {
        title: "The O.C.".to_string(),
        episode_label: Some("S01E02".to_string()),
        year: Some(2003),
        genres: vec!["Drama".to_string()],
        ..MediaRef::default()
    };
    assert_eq!(featured_meta(&media), ["S01E02", "2003", "Drama"]);
    let movie = MediaRef {
        title: "Harbor Light".to_string(),
        year: Some(2024),
        ..MediaRef::default()
    };
    assert_eq!(featured_meta(&movie), ["2024"]);
}

#[test]
fn enriched_media_carries_history_resume_facts_and_identity() {
    let mut row = item(Some(54), None, "movie");
    row.duration_secs = Some(600);
    let media = enriched_media(&row, &[]);
    assert_eq!(media.resume_position_secs, Some(54));
    assert_eq!(media.progress, Some(0.09));
    assert_eq!(media.source_label, "History");
    assert_eq!(media.play_target.as_deref(), Some("Title"));
}

#[test]
fn enriched_media_cleans_release_title_and_preserves_raw_play_target() {
    let mut row = item(None, Some(true), "movie");
    row.title = "Spider-Man.No.Way.Home.2021.1080p".to_string();
    let media = enriched_media(&row, &[]);
    assert_eq!(media.title, "Spider-Man No Way Home");
    assert_eq!(media.play_target.as_deref(), Some(row.title.as_str()));
}

#[test]
fn enriched_media_omits_resume_for_completed_and_near_end_rows() {
    let mut completed = item(Some(6), Some(true), "movie");
    completed.duration_secs = Some(6);
    let media = enriched_media(&completed, &[]);
    assert_eq!(media.resume_position_secs, None);
    assert_eq!(media.progress, None);

    let mut near_end = item(Some(596), None, "movie");
    near_end.duration_secs = Some(600);
    let media = enriched_media(&near_end, &[]);
    assert_eq!(media.resume_position_secs, None);
    assert_eq!(media.progress, None);
}

#[test]
fn enriched_media_keeps_episode_kind_label_and_target() {
    let mut row = item(None, Some(true), "episode");
    row.title = "Signal.Lost.S01E02.1080p".to_string();
    row.episode_label = Some("S01E02".to_string());
    let media = enriched_media(&row, &[]);
    assert_eq!(media.kind, MediaKind::Episode);
    assert_eq!(media.episode_label.as_deref(), Some("S01E02"));
    assert_eq!(media.play_target.as_deref(), Some(row.title.as_str()));
    assert_eq!(media.source_label, "History");
}

#[test]
fn enriched_media_uses_matching_library_poster_and_keeps_history_resume() {
    let mut row = item(Some(54), None, "movie");
    row.title = "Harbor Light".to_string();
    row.duration_secs = Some(600);
    let poster = PathBuf::from("/tmp/harbor-light-poster.png");
    let library_media = MediaRef {
        id: "library-harbor".to_string(),
        title: "Harbor Light".to_string(),
        kind: MediaKind::Movie,
        poster_path: Some(poster.clone()),
        year: Some(2024),
        rating: Some(8.1),
        genres: vec!["Drama".to_string()],
        ..MediaRef::default()
    };
    let media = enriched_media(&row, &[&library_media]);
    assert_eq!(media.poster_path, Some(poster));
    assert_eq!(media.year, Some(2024));
    assert_eq!(media.resume_position_secs, Some(54));
    assert_eq!(media.play_target.as_deref(), Some("Harbor Light"));
    assert_eq!(media.source_label, "History");
}

#[test]
fn history_card_facts_show_kind_and_tracked_state() {
    let mut tracked = item(Some(54), None, "movie");
    tracked.play_count = 1;
    assert_eq!(history_card_facts(&tracked), ["movie", "1 play"]);
    tracked.play_count = 3;
    assert_eq!(history_card_facts(&tracked), ["movie", "3 plays"]);
    let untracked = item(None, None, "episode");
    assert_eq!(history_card_facts(&untracked), ["episode", "Not tracked"]);
}

#[test]
fn split_history_separates_tracked_and_untracked_without_reordering() {
    let rows = vec![
        named("Older One", "movie", None, None, 0),
        named("Tracked One", "movie", Some(30), Some(600), 2),
        named("Older Two", "episode", Some(10), Some(600), 0),
        named("Tracked Two", "episode", None, Some(600), 1),
    ];
    let (tracked, untracked) = split_history(&rows);
    assert_eq!(
        tracked
            .iter()
            .map(|row| row.title.as_str())
            .collect::<Vec<_>>(),
        ["Tracked One", "Tracked Two"]
    );
    assert_eq!(
        untracked
            .iter()
            .map(|row| row.title.as_str())
            .collect::<Vec<_>>(),
        ["Older One", "Older Two"]
    );
}

#[cfg(feature = "vistora-tests")]
mod ui {
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_kit::base::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, Context, IntoElement, Render, Window, div, px, size};

    use super::*;
    use crate::components::states::LoadState;

    #[derive(Default)]
    struct Calls {
        played: Vec<String>,
        opened: Vec<String>,
        watched: Vec<String>,
    }

    struct HistoryHarness {
        items: Vec<HistoryItem>,
        snapshot: StatsSnapshot,
        calls: Rc<RefCell<Calls>>,
    }

    impl HistoryHarness {
        fn new(items: Vec<HistoryItem>, calls: Rc<RefCell<Calls>>) -> Self {
            let tracked_entries = items.iter().filter(|item| item.play_count > 0).count();
            let total_plays_tracked = items
                .iter()
                .map(|item| u64::from(item.play_count))
                .sum::<u64>();
            let snapshot = StatsSnapshot {
                total_watched_secs: 60,
                total_entries: items.len(),
                tracked_entries,
                untracked_entries: items.len() - tracked_entries,
                total_plays_tracked,
                ..StatsSnapshot::default()
            };
            Self {
                items,
                snapshot,
                calls,
            }
        }
    }

    impl Render for HistoryHarness {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let viewport_width = window.viewport_size().width.as_f32();
            let calls = Rc::clone(&self.calls);
            let on_open: OpenHandler = {
                let calls = Rc::clone(&calls);
                Rc::new(move |media, _, _| calls.borrow_mut().opened.push(media.title.clone()))
            };
            let on_play: PlayHandler = {
                let calls = Rc::clone(&calls);
                Rc::new(move |media, _, _| calls.borrow_mut().played.push(media.title.clone()))
            };
            let on_toggle_watchlist: WatchlistHandler = {
                let calls = Rc::clone(&calls);
                Rc::new(move |media, _, _| calls.borrow_mut().watched.push(media.title.clone()))
            };
            let watchlisted = |_id: &str| false;
            let state = LoadState::Ready;
            let inputs = HistoryRenderInputs {
                items: &self.items,
                state: &state,
                continue_only: false,
                pool: &[],
                snapshot: &self.snapshot,
                viewport_width,
                watchlisted: &watchlisted,
                on_open,
                on_toggle_watchlist,
                on_play,
            };
            div()
                .size_full()
                .child(render(&inputs, cx).into_any_element())
        }
    }

    fn init_theme(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::apply(cx);
        });
    }

    #[gpui_kit::test]
    fn history_renders_cards_sections_and_wires_actions(cx: &mut gpui_kit::TestAppContext) {
        init_theme(cx);
        let calls = Rc::new(RefCell::new(Calls::default()));
        let items = vec![
            named("Harbor Light", "movie", Some(54), Some(600), 3),
            named("Old Thriller", "movie", None, Some(600), 0),
        ];
        let handle = cx.open_window(size(px(1000.), px(1400.)), |window, cx| {
            let view = cx.new(|_| HistoryHarness::new(items, Rc::clone(&calls)));
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            for id in [
                "history-section-tracked",
                "history-section-untracked",
                "poster-card-Harbor Light",
                "history-play-Harbor Light",
                "poster-card-Old Thriller",
                "history-play-Old Thriller",
            ] {
                assert!(window.find(id).visible(), "{id} should be visible");
            }
            window.click("history-play-Harbor Light", cx);
            window.render_frame(cx);
            window.click("poster-card-Harbor Light", cx);
            window.render_frame(cx);
            window.click("poster-watchlist-Harbor Light", cx);
            window.render_frame(cx);
            window.click("history-play-Old Thriller", cx);
            window.render_frame(cx);
        })
        .expect("update_window failed");
        let calls = calls.borrow();
        assert_eq!(calls.played, ["Harbor Light", "Old Thriller"]);
        assert_eq!(calls.opened, ["Harbor Light"]);
        assert_eq!(calls.watched, ["Harbor Light"]);
    }

    #[gpui_kit::test]
    fn history_narrow_grid_wraps_cards_inside_viewport(cx: &mut gpui_kit::TestAppContext) {
        init_theme(cx);
        let calls = Rc::new(RefCell::new(Calls::default()));
        let items = vec![
            named("Harbor Light", "movie", Some(54), Some(600), 3),
            named("Cozy Film", "movie", None, Some(600), 1),
        ];
        let handle = cx.open_window(size(px(390.), px(1600.)), |window, cx| {
            let view = cx.new(|_| HistoryHarness::new(items, Rc::clone(&calls)));
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let first = window.find("poster-card-Harbor Light").bounds();
            let second = window.find("poster-card-Cozy Film").bounds();
            let play = window.find("history-play-Harbor Light").bounds();
            for (label, bounds) in [
                ("first card", first),
                ("second card", second),
                ("play", play),
            ] {
                assert!(
                    bounds.left() >= px(0.) && bounds.right() <= px(390.),
                    "{label} stays inside narrow viewport: {bounds:?}"
                );
            }
            assert!(
                second.top() > first.top(),
                "cards wrap to the next row at narrow width: first={first:?} second={second:?}"
            );
        })
        .expect("update_window failed");
    }

    #[gpui_kit::test]
    fn history_page_uses_responsive_horizontal_padding(cx: &mut gpui_kit::TestAppContext) {
        use crate::theme::{REM_BASE_PX, page_padding_rems};

        init_theme(cx);
        let calls = Rc::new(RefCell::new(Calls::default()));
        let items = vec![named("Harbor Light", "movie", Some(54), Some(600), 3)];
        let handle = cx.open_window(size(px(1440.), px(1000.)), |window, cx| {
            let view = cx.new(|_| HistoryHarness::new(items, Rc::clone(&calls)));
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        for viewport in [1440., 820., 390.] {
            cx.simulate_window_resize(handle.into(), size(px(viewport), px(1000.)));
            cx.update_window(handle.into(), |_, window, cx| {
                window.render_frame(cx);
                let padding = px(page_padding_rems(viewport) * REM_BASE_PX);
                let section = window.find("history-section-tracked").bounds();
                assert!(
                    (section.left() - padding).abs() <= px(0.5),
                    "history left inset at {viewport}px: {section:?} expected {padding:?}"
                );
                assert!(
                    (section.right() - (px(viewport) - padding)).abs() <= px(0.5),
                    "history right inset at {viewport}px: {section:?} expected {:?}",
                    px(viewport) - padding
                );
            })
            .expect("update_window failed");
        }
    }
}
