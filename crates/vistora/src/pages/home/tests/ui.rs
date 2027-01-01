use std::cell::RefCell;
use std::rc::Rc;

use gpui_kit::base::{Root, h_flex, v_flex};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled as _, TestAppContext, TestSupportExt as _, Window, div, px, size,
};

use super::super::*;
use super::{in_progress_item, media};
use crate::components::episode_card::{
    EPISODE_HEIGHT_FACTOR, EPISODE_WIDTH_NARROW_REMS, EPISODE_WIDTH_REMS, EpisodeCard,
};
use crate::components::poster_card::{OpenHandler, PlayHandler, WatchlistHandler, poster_card};
use crate::components::states::{SkeletonShape, skeleton_dims, skeleton_row};
use crate::pages::home_sections::{HomeEpisodesInputs, local_episodes_section};
use crate::state::home_state::{HeroSlide, HomeDerivations};

#[derive(Default)]
struct Calls {
    played: Vec<String>,
    opened: Vec<String>,
    watched: Vec<String>,
}

struct HomeHarness {
    history: Vec<HistoryItem>,
    library: Vec<MediaRef>,
    derivations: HomeDerivations,
    calls: Rc<RefCell<Calls>>,
}

impl HomeHarness {
    fn new(calls: Rc<RefCell<Calls>>) -> Self {
        let first = MediaRef {
            title: "First Film".to_string(),
            resume_position_secs: Some(600),
            progress: Some(600.0 / 3600.0),
            genres: vec!["Drama".to_string()],
            year: Some(2024),
            play_target: Some("First Film".to_string()),
            ..media("First Film", &["Drama"])
        };
        let second = MediaRef {
            title: "Second Show".to_string(),
            kind: MediaKind::Episode,
            episode_label: Some("S01E02".to_string()),
            resume_position_secs: Some(60),
            progress: Some(60.0 / 3600.0),
            play_target: Some("Second Show".to_string()),
            ..media("Second Show", &["Drama"])
        };
        let episode = MediaRef {
            title: "Episode Show".to_string(),
            kind: MediaKind::Episode,
            episode_label: Some("S02E03".to_string()),
            year: Some(2024),
            play_target: Some("Episode Show".to_string()),
            ..media("Episode Show", &[])
        };
        let history = vec![
            in_progress_item("First Film", Some(600), Some(3600)),
            in_progress_item("Second Show", Some(60), Some(3600)),
        ];
        let library = vec![media("Movie", &["Drama"]), episode.clone()];
        let derivations = HomeDerivations {
            hero_slides: vec![
                HeroSlide {
                    media: first.clone(),
                    eyebrow: "Continue watching".to_string(),
                },
                HeroSlide {
                    media: second.clone(),
                    eyebrow: "Continue watching".to_string(),
                },
            ],
            continue_items: vec![first, second],
            recommended_items: Vec::new(),
            recently_added_movies: vec![media("Movie", &["Drama"])],
            recently_added_episodes: vec![episode],
            watchlist_empty: true,
            ratings_empty: true,
        };
        Self {
            history,
            library,
            derivations,
            calls,
        }
    }
}

impl Render for HomeHarness {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let calls = Rc::clone(&self.calls);
        let on_open: OpenHandler = {
            let calls = Rc::clone(&calls);
            Rc::new(move |media, _, _| calls.borrow_mut().opened.push(media.title))
        };
        let on_play: PlayHandler = {
            let calls = Rc::clone(&calls);
            Rc::new(move |media, _, _| calls.borrow_mut().played.push(media.title))
        };
        let on_toggle_watchlist: WatchlistHandler = {
            let calls = Rc::clone(&calls);
            Rc::new(move |media, _, _| calls.borrow_mut().watched.push(media.title))
        };
        let on_collection: CollectionActionHandler = Rc::new(|_, _, _| {});
        let on_navigate: SelectHandler = Rc::new(|_, _, _| {});
        let watchlisted = |_id: &str| false;
        let collection_summaries: Vec<CollectionSummary> = Vec::new();
        let trending_movies: Vec<MediaRef> = Vec::new();
        let trending_tv: Vec<MediaRef> = Vec::new();
        let popular_tv: Vec<MediaRef> = Vec::new();
        let inputs = HomeRenderInputs {
            history: &self.history,
            history_loading: false,
            library: &self.library,
            trending_movies: &trending_movies,
            trending_tv: &trending_tv,
            popular_tv: &popular_tv,
            trending_loading: false,
            library_loading: false,
            has_tmdb_key: false,
            viewport_width: 1280.,
            env_reduce_motion: false,
            watchlisted: &watchlisted,
            derivations: &self.derivations,
            collection_summaries: &collection_summaries,
            on_collection: &on_collection,
            on_open,
            on_toggle_watchlist,
            on_play,
            on_navigate,
        };
        div()
            .size_full()
            .child(super::super::render(&inputs, window, cx).into_any_element())
    }
}

#[gpui_kit::test]
fn home_hero_rotation_and_card_actions_reach_real_handlers(cx: &mut gpui_kit::TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
    });
    let calls = Rc::new(RefCell::new(Calls::default()));
    let mut harness: Option<Entity<HomeHarness>> = None;
    let handle = cx.open_window(size(px(1280.), px(2600.)), |window, cx| {
        let view = cx.new(|_| HomeHarness::new(Rc::clone(&calls)));
        harness = Some(view.clone());
        Root::new(view, window, cx)
    });
    assert!(harness.is_some(), "harness view was constructed");
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("poster-card-cand-Second Show").label(),
            Some("Open Second Show · S01E02"),
            "continue-watching episode cards include the episode code"
        );
        for id in [
            "hero-play",
            "hero-details",
            "hero-dot-0",
            "hero-dot-1",
            "poster-watchlist-cand-First Film",
            "poster-play-cand-First Film",
            "episode-watchlist-cand-Episode Show",
            "episode-play-cand-Episode Show",
        ] {
            assert!(window.find(id).visible(), "{id} should be visible");
        }
        window.click("hero-play", cx);
        window.render_frame(cx);
        window.click("hero-dot-1", cx);
        window.render_frame(cx);
        window.click("hero-play", cx);
        window.render_frame(cx);
        window.click("hero-details", cx);
        window.render_frame(cx);
        window.click("poster-watchlist-cand-First Film", cx);
        window.render_frame(cx);
        window.click("poster-play-cand-First Film", cx);
        window.render_frame(cx);
        window.click("episode-watchlist-cand-Episode Show", cx);
        window.render_frame(cx);
        window.click("episode-play-cand-Episode Show", cx);
    })
    .expect("update_window failed");
    let calls = calls.borrow();
    assert_eq!(
        calls.played,
        ["First Film", "Second Show", "First Film", "Episode Show"]
    );
    assert_eq!(calls.opened, ["Second Show"]);
    assert_eq!(calls.watched, ["First Film", "Episode Show"]);
}

struct MetadataHarness {
    movie: MediaRef,
    episode: MediaRef,
    calls: Rc<RefCell<Calls>>,
}

impl Render for MetadataHarness {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let calls = Rc::clone(&self.calls);
        let on_open: OpenHandler = {
            let calls = Rc::clone(&calls);
            Rc::new(move |media, _, _| calls.borrow_mut().opened.push(media.title))
        };
        let on_watch: WatchlistHandler = Rc::new(|_, _, _| {});
        let on_play: PlayHandler = {
            let calls = Rc::clone(&calls);
            Rc::new(move |media, _, _| calls.borrow_mut().played.push(media.title))
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                poster_card(self.movie.clone(), false, on_open.clone(), on_watch.clone())
                    .with_play(on_play.clone())
                    .into_any_element(),
            )
            .child(
                EpisodeCard::new(self.episode.clone(), false, on_open, on_watch)
                    .with_play(on_play)
                    .into_any_element(),
            )
    }
}

#[gpui_kit::test]
fn metadata_only_cards_hide_quick_play_and_open_details(cx: &mut gpui_kit::TestAppContext) {
    use crate::services::MediaKind;

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
    });
    let calls = Rc::new(RefCell::new(Calls::default()));
    let movie = MediaRef {
        id: "tmdb-movie-900".to_string(),
        title: "Metadata Movie".to_string(),
        kind: MediaKind::Movie,
        source_label: "Catalog".to_string(),
        play_target: None,
        ..MediaRef::default()
    };
    let episode = MediaRef {
        id: "tmdb-tv-901".to_string(),
        title: "Metadata Show".to_string(),
        kind: MediaKind::Series,
        episode_label: Some("S01E02".to_string()),
        source_label: "Catalog".to_string(),
        play_target: None,
        ..MediaRef::default()
    };
    let handle = cx.open_window(size(px(900.), px(700.)), |window, cx| {
        let view = cx.new(|_| MetadataHarness {
            movie,
            episode,
            calls: Rc::clone(&calls),
        });
        Root::new(view, window, cx)
    });
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .find_all(gpui_kit::ElementId::from("poster-play-tmdb-movie-900"))
                .is_empty(),
            "metadata-only movie card must not offer quick play"
        );
        assert!(
            window
                .find_all(gpui_kit::ElementId::from("episode-play-tmdb-tv-901"))
                .is_empty(),
            "metadata-only episode card must not offer quick play"
        );
        window.click("poster-card-tmdb-movie-900", cx);
        window.render_frame(cx);
        window.click("episode-card-tmdb-tv-901", cx);
        window.render_frame(cx);
    })
    .expect("update_window failed");
    let calls = calls.borrow();
    assert!(
        calls.played.is_empty(),
        "clicking metadata-only cards must never trigger play"
    );
    assert_eq!(
        calls.opened,
        ["Metadata Movie", "Metadata Show"],
        "both metadata-only cards open Details, including the episode label card"
    );
}

struct EpisodeSectionHarness {
    library_loading: bool,
    episodes: Vec<MediaRef>,
}

impl Render for EpisodeSectionHarness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let on_open: OpenHandler = Rc::new(|_, _, _| {});
        let on_toggle_watchlist: WatchlistHandler = Rc::new(|_, _, _| {});
        let on_play: PlayHandler = Rc::new(|_, _, _| {});
        let on_navigate: SelectHandler = Rc::new(|_, _, _| {});
        let watchlisted = |_id: &str| false;
        let inputs = HomeEpisodesInputs {
            library_loading: self.library_loading,
            episodes: &self.episodes,
            watchlisted: &watchlisted,
            on_open: &on_open,
            on_toggle_watchlist: &on_toggle_watchlist,
            on_play: &on_play,
            on_navigate: &on_navigate,
            narrow: false,
        };
        div()
            .size_full()
            .children(local_episodes_section(&inputs, cx))
    }
}

#[gpui_kit::test]
fn home_episode_section_loading_and_loaded_states_preserve_regions(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
    });
    let loading_handle = cx.open_window(size(px(1200.), px(900.)), |window, cx| {
        let view = cx.new(|_| EpisodeSectionHarness {
            library_loading: true,
            episodes: Vec::new(),
        });
        Root::new(view, window, cx)
    });
    cx.run_until_parked();
    cx.update_window(loading_handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .find("home-skeleton-recently-added-episodes")
                .visible(),
            "home episode loading skeleton is visible"
        );
        assert_eq!(
            window.find("home-skeleton-recently-added-episodes").label(),
            Some("Loading Recently added episodes")
        );
    })
    .expect("update_window failed");

    let episode = MediaRef {
        id: "ep-1".to_string(),
        kind: MediaKind::Episode,
        episode_label: Some("S01E01".to_string()),
        play_target: Some("Episode One".to_string()),
        ..media("Episode One", &[])
    };
    let loaded_handle = cx.open_window(size(px(1200.), px(900.)), |window, cx| {
        let view = cx.new(|_| EpisodeSectionHarness {
            library_loading: false,
            episodes: vec![episode],
        });
        Root::new(view, window, cx)
    });
    cx.run_until_parked();
    cx.update_window(loaded_handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window.find("home-rail-recent-episodes").visible(),
            "home episode rail track is visible"
        );
        assert_eq!(
            window.find("rail-recently-added-episodes-heading").label(),
            Some("Recently added episodes")
        );
        assert!(
            window.find("home-recent-episodes-see-all").visible(),
            "home episode see-all action is visible"
        );
        assert!(
            window.find("episode-card-ep-1").visible(),
            "home episode card is visible"
        );
        assert_eq!(
            window.find("episode-card-ep-1").label(),
            Some("Open Episode One")
        );
    })
    .expect("update_window failed");
}

struct EpisodeSkeletonShapeHarness {
    narrow: bool,
}

fn loaded_episode_card(id: &str, title: &str, width_rems: f32) -> EpisodeCard {
    let media = MediaRef {
        id: id.to_string(),
        title: title.to_string(),
        ..MediaRef::default()
    };
    let open: OpenHandler = Rc::new(|_, _, _| {});
    let watchlist: WatchlistHandler = Rc::new(|_, _, _| {});
    EpisodeCard::new(media, false, open, watchlist).with_width_rems(width_rems)
}

impl Render for EpisodeSkeletonShapeHarness {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let on_open: OpenHandler = Rc::new(|_, _, _| {});
        let on_toggle_watchlist: WatchlistHandler = Rc::new(|_, _, _| {});
        let on_play: PlayHandler = Rc::new(|_, _, _| {});
        let on_navigate: SelectHandler = Rc::new(|_, _, _| {});
        let watchlisted = |_id: &str| false;
        let inputs = HomeEpisodesInputs {
            library_loading: true,
            episodes: &[],
            watchlisted: &watchlisted,
            on_open: &on_open,
            on_toggle_watchlist: &on_toggle_watchlist,
            on_play: &on_play,
            on_navigate: &on_navigate,
            narrow: self.narrow,
        };
        let width_rems = if self.narrow {
            EPISODE_WIDTH_NARROW_REMS
        } else {
            EPISODE_WIDTH_REMS
        };
        h_flex()
            .items_start()
            .gap_4()
            .child(
                v_flex()
                    .id("home-episode-skeleton-actual")
                    .test_support()
                    .children(local_episodes_section(&inputs, cx)),
            )
            .child(
                v_flex()
                    .id("home-episode-chrome-reference")
                    .test_support()
                    .child(skeleton_row(
                        "Recently added episodes",
                        SkeletonShape::Episode,
                        0,
                        self.narrow,
                        cx,
                    )),
            )
            .child(loaded_episode_card(
                "home-loaded-episode",
                "Loaded Episode",
                width_rems,
            ))
    }
}

#[gpui_kit::test]
fn home_episode_loading_skeleton_matches_loaded_episode_dimensions(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
    });
    for narrow in [false, true] {
        let handle = cx.open_window(size(px(1800.), px(700.)), |window, cx| {
            let view = cx.new(|_| EpisodeSkeletonShapeHarness { narrow });
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let rem = window.rem_size().as_f32();
            let actual = window.find("home-episode-skeleton-actual").bounds();
            let chrome = window.find("home-episode-chrome-reference").bounds();
            let loaded = window
                .find("episode-card-home-loaded-episode")
                .bounds();
            let count = f32::from(
                u8::try_from(skeleton_dims(narrow).0).expect("skeleton card count fits u8"),
            );
            let gap = 0.75 * rem;
            let loaded_width = loaded.size.width.as_f32();
            let expected_row_width = count * loaded_width + (count - 1.0) * gap;
            assert!(
                (actual.size.width.as_f32() - expected_row_width).abs() < 1.0,
                "home episode skeleton row width {} matches {count} loaded EpisodeCards ({loaded_width}px) and gaps ({expected_row_width}px)",
                actual.size.width.as_f32()
            );
            let card_height = actual.size.height.as_f32() - chrome.size.height.as_f32();
            let expected_height = loaded_width * EPISODE_HEIGHT_FACTOR;
            assert!(
                (card_height - expected_height).abs() < 1.0,
                "home episode skeleton card height {card_height} matches loaded EpisodeCard artwork height {expected_height}"
            );
        })
        .expect("render home episode skeleton shape");
    }
}
