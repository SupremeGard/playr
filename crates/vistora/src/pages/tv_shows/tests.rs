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

    use gpui_kit::base::{Root, h_flex, v_flex};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, InteractiveElement as _, IntoElement, ParentElement as _, Render,
        Styled as _, TestAppContext, TestSupportExt as _, Window, div, px, size,
    };

    use super::super::inputs::TvCardHandlers;
    use super::super::rails::recent_episodes_rail;
    use crate::components::episode_card::{
        EPISODE_HEIGHT_FACTOR, EPISODE_WIDTH_NARROW_REMS, EPISODE_WIDTH_REMS, EpisodeCard,
    };
    use crate::components::poster_card::{OpenHandler, PlayHandler, WatchlistHandler};
    use crate::components::states::{SkeletonShape, skeleton_dims, skeleton_row};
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

    struct RecentEpisodesShapeHarness {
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

    impl Render for RecentEpisodesShapeHarness {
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
                        .id("tv-episode-skeleton-actual")
                        .test_support()
                        .children(recent_episodes_rail(&[], true, self.narrow, &handlers, cx)),
                )
                .child(
                    v_flex()
                        .id("tv-episode-chrome-reference")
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
                    "tv-loaded-episode",
                    "Loaded Episode",
                    width_rems,
                ))
        }
    }

    #[gpui_kit::test]
    fn recent_episodes_loading_skeleton_matches_loaded_episode_dimensions(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::apply(cx);
        });
        for narrow in [false, true] {
            let handle = cx.open_window(size(px(1800.), px(700.)), |window, cx| {
                let view = cx.new(|_| RecentEpisodesShapeHarness { narrow });
                Root::new(view, window, cx)
            });
            cx.run_until_parked();
            cx.update_window(handle.into(), |_, window, cx| {
                window.render_frame(cx);
                let rem = window.rem_size().as_f32();
                let actual = window.find("tv-episode-skeleton-actual").bounds();
                let chrome = window.find("tv-episode-chrome-reference").bounds();
                let loaded = window.find("episode-card-tv-loaded-episode").bounds();
                let count = f32::from(
                    u8::try_from(skeleton_dims(narrow).0).expect("skeleton card count fits u8"),
                );
                let gap = 0.75 * rem;
                let loaded_width = loaded.size.width.as_f32();
                let expected_row_width = count * loaded_width + (count - 1.0) * gap;
                assert!(
                    (actual.size.width.as_f32() - expected_row_width).abs() < 1.0,
                    "TV episode skeleton row width {} matches {count} loaded EpisodeCards ({loaded_width}px) and gaps ({expected_row_width}px)",
                    actual.size.width.as_f32()
                );
                let card_height = actual.size.height.as_f32() - chrome.size.height.as_f32();
                let expected_height = loaded_width * EPISODE_HEIGHT_FACTOR;
                assert!(
                    (card_height - expected_height).abs() < 1.0,
                    "TV episode skeleton card height {card_height} matches loaded EpisodeCard artwork height {expected_height}"
                );
            })
            .expect("render TV episode skeleton shape");
        }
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

#[cfg(feature = "vistora-tests")]
mod page_header_tests {
    use gpui_kit::base::Root;
    use gpui_kit::base::{StyledExt as _, h_flex, v_flex};
    use gpui_kit::component::ActiveTheme as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AnyElement, App, AppContext as _, Context, InteractiveElement as _, IntoElement,
        ParentElement as _, Render, Role, StatefulInteractiveElement as _, Styled as _,
        TestAppContext, TestSupportExt as _, Window, div, px, relative, rems, size,
    };

    use super::super::render::page_header;
    use crate::theme::FONT_DISPLAY;

    fn reference_page_header(subtitle: &str, cx: &mut App) -> AnyElement {
        v_flex()
            .gap(rems(0.375))
            .child(
                div()
                    .text_xs()
                    .font_semibold()
                    .text_color(cx.theme().primary)
                    .child("BROWSE"),
            )
            .child(
                div()
                    .id("reference-tv-shows-heading")
                    .role(Role::Heading)
                    .aria_label("TV shows")
                    .test_support()
                    .font_family(FONT_DISPLAY)
                    .text_size(rems(2.5))
                    .font_bold()
                    .line_height(relative(1.05))
                    .text_color(cx.theme().foreground)
                    .child("TV shows"),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(subtitle.to_string()),
            )
            .into_any_element()
    }

    struct HeaderHarness;

    impl Render for HeaderHarness {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            h_flex()
                .items_start()
                .gap_4()
                .child(
                    v_flex()
                        .id("tv-header-actual")
                        .test_support()
                        .child(page_header(2, 3, cx)),
                )
                .child(v_flex().id("tv-header-reference").test_support().child(
                    reference_page_header("2 series, 3 episodes in your library.", cx),
                ))
        }
    }

    #[gpui_kit::test]
    fn tv_shows_header_keeps_id_and_matches_reference_geometry(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            crate::theme::apply(cx);
        });
        let handle = cx.open_window(size(px(900.), px(400.)), |window, cx| {
            let view = cx.new(|_| HeaderHarness);
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let heading = window.find("tv-shows-heading");
            assert!(heading.visible(), "tv-shows-heading is visible");
            assert_eq!(heading.label(), Some("TV shows"));
            assert_eq!(heading.role(), Some(Role::Heading));
            let actual = window.find("tv-header-actual").bounds();
            let reference = window.find("tv-header-reference").bounds();
            assert!(
                actual.size.width.as_f32() > 0.0
                    && actual.size.width.as_f32() < 900.0
                    && actual.size.height.as_f32() > 0.0,
                "TV shows header renders an intrinsic non-empty block"
            );
            assert_eq!(
                actual.size.width.as_f32(),
                reference.size.width.as_f32(),
                "TV shows header width matches reference"
            );
            assert_eq!(
                actual.size.height.as_f32(),
                reference.size.height.as_f32(),
                "TV shows header height matches reference"
            );
            let reference_heading = window.find("reference-tv-shows-heading").bounds();
            assert_eq!(
                heading.bounds().size.width.as_f32(),
                reference_heading.size.width.as_f32(),
                "tv-shows-heading width matches reference"
            );
            assert_eq!(
                heading.bounds().size.height.as_f32(),
                reference_heading.size.height.as_f32(),
                "tv-shows-heading height matches reference"
            );
            assert_eq!(
                heading.bounds().origin.x.as_f32() - actual.origin.x.as_f32(),
                reference_heading.origin.x.as_f32() - reference.origin.x.as_f32(),
                "tv-shows-heading left offset matches reference"
            );
            assert_eq!(
                heading.bounds().origin.y.as_f32() - actual.origin.y.as_f32(),
                reference_heading.origin.y.as_f32() - reference.origin.y.as_f32(),
                "tv-shows-heading top offset matches reference"
            );
        })
        .expect("update_window failed");
    }
}
