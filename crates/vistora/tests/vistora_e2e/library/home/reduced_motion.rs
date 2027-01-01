use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};

use crate::harness::fixture::Fixture;
use crate::harness::seed;
use crate::harness::support::{advance_clock, open_shell_window, set_process_env};

#[gpui_kit::test]
fn home_reduced_motion_flow(cx: &mut TestAppContext) {
    let mut fixture = Fixture::new(cx);
    let _library = fixture.seeded();
    let state_root = fixture.state();
    seed::select_profile(state_root, "seeded");
    let (handle, _view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("hero-dot-0").checked(), Some(true));
        assert_eq!(window.find("hero-dot-1").checked(), Some(false));
    })
    .expect("update_window failed");
    advance_clock(cx, Duration::from_secs(8));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("hero-dot-1").checked(),
            Some(true),
            "hero auto-rotates after 8s"
        );
    })
    .expect("update_window failed");

    cx.update(|cx| cx.set_reduce_motion(true));
    assert_hero_stays_on_first_slide(cx, "app reduced motion");
    cx.update(|cx| cx.set_reduce_motion(false));

    set_process_env("VISTORA_REDUCE_MOTION", Some("1"));
    assert_hero_stays_on_first_slide(cx, "env reduced motion");
    set_process_env("VISTORA_REDUCE_MOTION", None);
}

fn assert_hero_stays_on_first_slide(cx: &mut TestAppContext, context: &str) {
    let (handle, _view) = open_shell_window(cx);
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("hero-dot-0").checked(), Some(true), "{context}");
    })
    .expect("update_window failed");
    advance_clock(cx, Duration::from_secs(16));
    cx.update_window(handle.into(), |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("hero-dot-0").checked(),
            Some(true),
            "{context} suppresses hero rotation"
        );
        assert_eq!(
            window.find("hero-dot-1").checked(),
            Some(false),
            "{context}"
        );
    })
    .expect("update_window failed");
}
