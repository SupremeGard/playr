#[cfg(feature = "vistora-tests")]
use super::*;

#[cfg(feature = "vistora-tests")]
pub(super) fn explore_test_media(id: &str, title: &str) -> MediaRef {
    MediaRef {
        id: id.to_string(),
        title: title.to_string(),
        ..MediaRef::default()
    }
}

#[cfg(feature = "vistora-tests")]
pub(super) fn search_state_fixture(cx: &mut gpui_kit::TestAppContext) -> super::ShellSearchState {
    use gpui_kit::AppContext as _;

    struct FixtureView;
    impl gpui_kit::Render for FixtureView {
        fn render(
            &mut self,
            _window: &mut gpui_kit::Window,
            _cx: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            gpui_kit::div()
        }
    }

    let mut created = None;
    let _handle = cx.open_window(
        gpui_kit::size(gpui_kit::px(320.), gpui_kit::px(240.)),
        |window, cx| {
            let view = cx.new(|_| FixtureView);
            created = Some(cx.new(|cx| super::InputState::new(window, cx)));
            gpui_kit::base::Root::new(view, window, cx)
        },
    );
    let input = created.expect("window builder ran");
    super::ShellSearchState {
        input,
        state: super::SearchState::Idle,
        results: Vec::new(),
        revision: 0,
        recent: Vec::new(),
        cancel: std::sync::Arc::new(super::AtomicBool::new(false)),
    }
}
