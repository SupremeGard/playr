use super::{is_tv_kind, series_slug, tv_rows};
use crate::services::{MediaKind, MediaRef};

#[test]
fn tv_kind_filter_excludes_movies_and_audio() {
    assert!(is_tv_kind(MediaKind::Series));
    assert!(is_tv_kind(MediaKind::Season));
    assert!(is_tv_kind(MediaKind::Episode));
    assert!(!is_tv_kind(MediaKind::Movie));
    assert!(!is_tv_kind(MediaKind::LocalVideo));
    assert!(!is_tv_kind(MediaKind::ExternalRef));
    assert!(!is_tv_kind(MediaKind::LocalAudio));
    let rows = vec![
        MediaRef {
            id: "show".to_string(),
            kind: MediaKind::Series,
            ..MediaRef::default()
        },
        MediaRef {
            id: "film".to_string(),
            kind: MediaKind::Movie,
            ..MediaRef::default()
        },
    ];
    let filtered: Vec<String> = tv_rows(&rows).into_iter().map(|row| row.id).collect();
    assert_eq!(filtered, ["show"]);
}

#[test]
fn series_slug_is_stable_and_domain_derived() {
    assert_eq!(series_slug("Signal Lost"), "signal-lost");
    assert_eq!(series_slug("Dark"), "dark");
    assert_eq!(series_slug("!!!"), "rail");
}

#[cfg(feature = "vistora-tests")]
mod recent_episodes_rail_tests {
    use std::rc::Rc;

    use gpui_kit::base::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, Window, div, px, size,
    };

    use super::super::inputs::TvCardHandlers;
    use super::super::rails::recent_episodes_rail;
    use crate::components::poster_card::{OpenHandler, PlayHandler, WatchlistHandler};
    use crate::services::{MediaKind, MediaRef};

    struct RecentEpisodesHarness {
        library: Vec<MediaRef>,
        loading: bool,
    }

    impl Render for RecentEpisodesHarness {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let watchlisted = |_id: &str| false;
            let on_open: OpenHandler = Rc::new(|_, _, _| {});
            let on_toggle_watchlist: WatchlistHandler = Rc::new(|_, _, _| {});
            let on_play: PlayHandler = Rc::new(|_, _, _| {});
            let handlers = TvCardHandlers {
                columns: 4,
                watchlisted: &watchlisted,
                on_open: &on_open,
                on_toggle_watchlist: &on_toggle_watchlist,
                on_play: &on_play,
            };
            let rail = recent_episodes_rail(&self.library, self.loading, false, &handlers, cx);
            div().size_full().children(rail)
        }
    }

    fn open_harness(
        cx: &mut TestAppContext,
        library: Vec<MediaRef>,
        loading: bool,
    ) -> gpui_kit::WindowHandle<Root> {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::apply(cx);
        });
        cx.open_window(size(px(1280.), px(900.)), |window, cx| {
            let view = cx.new(|_| RecentEpisodesHarness { library, loading });
            Root::new(view, window, cx)
        })
    }

    #[gpui_kit::test]
    fn recent_episodes_loading_uses_shared_skeleton_region(cx: &mut TestAppContext) {
        let handle = open_harness(cx, Vec::new(), true);
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.find("tv-shows-skeleton-recent-episodes").visible(),
                "recent episodes skeleton region is visible"
            );
            assert_eq!(
                window.find("tv-shows-skeleton-recent-episodes").label(),
                Some("Loading Recently added episodes")
            );
        })
        .expect("update_window failed");
    }

    #[gpui_kit::test]
    fn recent_episodes_loaded_uses_episode_rail(cx: &mut TestAppContext) {
        let library = vec![MediaRef {
            id: "ep-1".to_string(),
            title: "Episode One".to_string(),
            kind: MediaKind::Episode,
            episode_label: Some("S01E01".to_string()),
            play_target: Some("Episode One".to_string()),
            ..MediaRef::default()
        }];
        let handle = open_harness(cx, library, false);
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            assert!(
                window.find("tv-shows-rail-recent-episodes").visible(),
                "recent episodes rail track is visible"
            );
            assert_eq!(
                window.find("rail-recently-added-episodes-heading").label(),
                Some("Recently added episodes")
            );
            assert!(
                window.find("episode-card-ep-1").visible(),
                "episode card is visible"
            );
            assert_eq!(
                window.find("episode-card-ep-1").label(),
                Some("Open Episode One")
            );
        })
        .expect("update_window failed");
    }
}
