use gpui_kit::{KeyBinding, actions};

pub use crate::state::navigation_state::Page;

actions!(
    vistora,
    [
        Quit,
        FocusPalette,
        PlayerSeekBack,
        PlayerSeekForward,
        PlayerFullscreen,
        PlayerMute,
        PlayerVolumeUp,
        PlayerVolumeDown,
        PlayerCycleSpeed,
        PlayerNextEpisode,
        PlayerPrevEpisode,
        PlayerToggleInfo,
        PlayerBack
    ]
);

pub(crate) const CONTEXT: &str = "Vistora";

pub(crate) const PALETTE_CONTEXT: &str = "VistoraPalette";

/// Register global keybindings. Must run after `gpui_kit::init` and before
/// any `cx.set_menus` call.
pub fn bind_keys(cx: &mut gpui_kit::App) {
    let (quit, palette) = if cx.platform_info().is_mac() {
        ("cmd-q", "cmd-k")
    } else {
        ("ctrl-q", "ctrl-k")
    };
    cx.bind_keys([
        KeyBinding::new(quit, Quit, Some(CONTEXT)),
        KeyBinding::new(palette, FocusPalette, Some(CONTEXT)),
        KeyBinding::new(
            palette,
            FocusPalette,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(palette, FocusPalette, Some(PALETTE_CONTEXT)),
    ]);
    cx.bind_keys([
        KeyBinding::new(
            "left",
            PlayerSeekBack,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "right",
            PlayerSeekForward,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "f",
            PlayerFullscreen,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new("m", PlayerMute, Some(crate::pages::player::PLAYER_CONTEXT)),
        KeyBinding::new(
            "i",
            PlayerToggleInfo,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "escape",
            PlayerBack,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "up",
            PlayerVolumeUp,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "down",
            PlayerVolumeDown,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            ",",
            PlayerCycleSpeed,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            ".",
            PlayerCycleSpeed,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "shift-,",
            PlayerCycleSpeed,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "shift-.",
            PlayerCycleSpeed,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "n",
            PlayerNextEpisode,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
        KeyBinding::new(
            "p",
            PlayerPrevEpisode,
            Some(crate::pages::player::PLAYER_CONTEXT),
        ),
    ]);
}

#[cfg(all(test, feature = "vistora-tests"))]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::base::Root;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, FocusHandle, InteractiveElement as _, IntoElement, Render,
        Styled as _, TestAppContext, Window, div, px, size,
    };

    use super::*;

    struct ShortcutHarness {
        focus: FocusHandle,
        hits: Rc<Cell<u32>>,
    }

    impl Render for ShortcutHarness {
        fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .track_focus(&self.focus)
                .key_context(crate::pages::player::PLAYER_CONTEXT)
                .on_action(cx.listener(|this, _: &PlayerToggleInfo, _window, cx| {
                    this.hits.set(this.hits.get() + 1);
                    cx.notify();
                }))
        }
    }

    #[test]
    fn i_key_binding_dispatches_player_toggle_info_in_player_context() {
        let mut cx = TestAppContext::single();
        cx.update(|cx| {
            gpui_kit::init(cx);
            bind_keys(cx);
        });
        let hits = Rc::new(Cell::new(0));
        let hits_for_view = Rc::clone(&hits);
        let mut view_slot = None;
        let handle = cx.open_window(size(px(640.), px(480.)), |window, cx| {
            let view = cx.new(|cx| ShortcutHarness {
                focus: cx.focus_handle(),
                hits: hits_for_view,
            });
            view_slot = Some(view.clone());
            Root::new(view, window, cx)
        });
        cx.run_until_parked();
        let view = view_slot.expect("shortcut harness constructed");
        cx.update_window(handle.into(), |_, window, cx| {
            window.render_frame(cx);
            let focus = view.read(cx).focus.clone();
            focus.focus(window, cx);
            window.press("i", cx);
            window.render_frame(cx);
            assert_eq!(hits.get(), 1, "pressing i dispatches PlayerToggleInfo");
        })
        .expect("shortcut dispatch window update");
    }
}
