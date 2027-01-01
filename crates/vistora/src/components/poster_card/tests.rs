use super::labels::card_title_with_episode;
use super::{
    card_subline, episode_resume_label, format_runtime_secs, media_from_title, play_button_label,
};
use crate::services::MediaRef;

#[test]
fn poster_card_dimensions_pin_design_sizes() {
    assert_eq!(super::POSTER_WIDTH_REMS, 11.875);
    assert_eq!(super::POSTER_WIDTH_COMPACT_REMS, 8.75);
    assert_eq!(super::POSTER_HEIGHT_FACTOR, 1.5);
}

#[test]
fn card_subline_shows_episode_code_before_resume_then_year_genre() {
    let mut media = MediaRef {
        title: "The O.C.".to_string(),
        year: Some(2014),
        genres: vec!["Comedy".to_string(), "Drama".to_string()],
        episode_label: Some("S03E02".to_string()),
        resume_position_secs: Some(546),
        ..MediaRef::default()
    };
    assert_eq!(card_subline(&media), "S03E02 · Resume at 09:06");
    assert_eq!(card_title_with_episode(&media), "The O.C. · S03E02");
    media.resume_position_secs = Some(3);
    assert_eq!(card_subline(&media), "S03E02");
    media.episode_label = None;
    assert_eq!(card_title_with_episode(&media), "The O.C.");
    assert_eq!(card_subline(&media), "2014 · Comedy");
    media.genres.clear();
    assert_eq!(card_subline(&media), "2014");
    let bare = MediaRef::default();
    assert_eq!(card_subline(&bare), "");
    let unavailable = MediaRef {
        year: Some(2024),
        available: false,
        ..MediaRef::default()
    };
    assert_eq!(card_subline(&unavailable), "2024 · Unavailable");
}

#[test]
fn play_button_label_resumes_only_above_three_seconds() {
    assert_eq!(play_button_label(None), "Play");
    assert_eq!(play_button_label(Some(0)), "Play");
    assert_eq!(play_button_label(Some(3)), "Play");
    assert_eq!(play_button_label(Some(4)), "Resume at 00:04");
    assert_eq!(play_button_label(Some(65)), "Resume at 01:05");
    assert_eq!(play_button_label(Some(3661)), "Resume at 1:01:01");
}

#[test]
fn episode_resume_label_is_empty_at_or_below_three_seconds() {
    assert_eq!(episode_resume_label(None), "");
    assert_eq!(episode_resume_label(Some(3)), "");
    assert_eq!(episode_resume_label(Some(83)), "Resume at 01:23");
}

#[test]
fn media_from_title_cleans_display_title_and_keeps_raw_identity_and_target() {
    let raw = "Spider.Man.No.Way.Home.2021.1080p";
    let media = media_from_title(raw, "History");
    assert_eq!(media.title, "Spider-Man No Way Home");
    assert_eq!(media.id, raw);
    assert_eq!(media.play_target.as_deref(), Some(raw));
}

#[test]
fn issue63_format_runtime_secs_under_and_over_an_hour() {
    assert_eq!(format_runtime_secs(45 * 60), "45 min");
    assert_eq!(format_runtime_secs(59 * 60 + 59), "59 min");
    assert_eq!(format_runtime_secs(60 * 60), "1h 0m");
    assert_eq!(format_runtime_secs(121 * 60), "2h 1m");
    assert_eq!(format_runtime_secs(0), "0 min");
}

#[cfg(feature = "vistora-tests")]
#[gpui_kit::test]
fn poster_new_badge_keeps_pill_inset_and_accessible_label(cx: &mut gpui_kit::TestAppContext) {
    use std::rc::Rc;

    use gpui_kit::base::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, IntoElement, ParentElement as _, Render, Role, Styled as _,
        Window, div, px, size,
    };

    use super::labels::{OpenHandler, WatchlistHandler};
    use super::poster_card;
    use crate::services::{MediaKind, MediaRef};

    struct BadgeHarness;

    impl Render for BadgeHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let media = MediaRef {
                id: "badge-film".to_string(),
                title: "Badge Film".to_string(),
                kind: MediaKind::Movie,
                rating: Some(8.5),
                ..MediaRef::default()
            };
            let on_open: OpenHandler = Rc::new(|_, _, _| {});
            let on_toggle: WatchlistHandler = Rc::new(|_, _, _| {});
            div()
                .p_4()
                .child(poster_card(media, false, on_open, on_toggle).with_new(true))
        }
    }

    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::theme::apply(cx);
    });
    let handle = cx.open_window(size(px(400.), px(600.)), |window, cx| {
        let view = cx.new(|_| BadgeHarness);
        Root::new(view, window, cx)
    });
    cx.run_until_parked();
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        let card = window.find("poster-card-badge-film").bounds();
        let badge = window.find("poster-new-badge-film");
        assert!(badge.visible());
        assert_eq!(badge.role(), Some(Role::Label));
        assert_eq!(badge.label(), Some("New"));
        let bounds = badge.bounds();
        let inset = px(0.625 * window.rem_size().as_f32());
        let left_inset = bounds.left() - card.left();
        let top_inset = bounds.top() - card.top();
        assert!(
            (left_inset - inset).abs() <= px(2.),
            "badge left inset {left_inset:?} stays close to rem inset {inset:?}"
        );
        assert!(
            (top_inset - inset).abs() <= px(2.),
            "badge top inset {top_inset:?} stays close to rem inset {inset:?}"
        );
        assert!(
            bounds.right() <= card.right() && bounds.bottom() <= card.bottom(),
            "badge sits inside card: badge={bounds:?} card={card:?}"
        );
    })
    .expect("render poster badge");
}
