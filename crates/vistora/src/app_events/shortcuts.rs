use std::rc::Rc;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{AnyElement, App, Context, Entity, Window, point, px};

use super::super::app::VistoraView;
use super::super::components::shortcuts_overlay::{
    ShortcutOverlayCloseHandler, ShortcutOverlayInputs, render as render_overlay,
};
use super::super::navigation::Page;
use super::super::services::playback::player_keymap::ShortcutAction;
use super::super::state::player_shortcuts::{chord_from_keystroke, shortcut_overlay_groups};

impl VistoraView {
    pub(crate) fn render_shortcuts_overlay(
        &self,
        viewport_height: f32,
        on_close: ShortcutOverlayCloseHandler,
        cx: &mut App,
    ) -> AnyElement {
        let groups = shortcut_overlay_groups(&self.settings_ctl.settings.shortcuts);
        render_overlay(
            &ShortcutOverlayInputs {
                groups: &groups,
                scroll: &self.shortcuts_overlay_scroll,
                focus: &self.shortcuts_overlay_focus,
                viewport_height,
                on_close,
            },
            cx,
        )
    }

    pub(crate) fn build_shortcuts_overlay_close_handler(
        entity: &Entity<Self>,
    ) -> ShortcutOverlayCloseHandler {
        let entity = entity.clone();
        Rc::new(move |window, cx| {
            entity.update(cx, |view, cx| {
                view.close_shortcuts_overlay(window, cx, true);
            });
        })
    }

    pub(crate) fn open_shortcuts_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shortcuts_overlay_open
            || self.profiles_ctl.pin_locked()
            || self.palette_ctl.palette.is_open()
            || window.has_active_sheet(cx)
        {
            return;
        }
        self.shortcuts_overlay_prior_focus = window.focused(cx);
        self.shortcuts_overlay_open = true;
        self.shortcuts_overlay_scroll
            .set_offset(point(px(0.), px(0.)));
        self.shortcuts_overlay_focus.focus(window, cx);
        cx.notify();
    }

    pub(crate) fn close_shortcuts_overlay(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        restore_focus: bool,
    ) {
        if !self.shortcuts_overlay_open {
            return;
        }
        self.shortcuts_overlay_open = false;
        let prior = self.shortcuts_overlay_prior_focus.take();
        if restore_focus {
            match prior {
                Some(handle) => handle.focus(window, cx),
                None => self.focus.focus(window, cx),
            }
        }
        cx.notify();
    }

    pub(crate) fn toggle_shortcuts_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shortcuts_overlay_open {
            self.close_shortcuts_overlay(window, cx, true);
        } else {
            self.open_shortcuts_overlay(window, cx);
        }
    }

    pub(crate) fn handle_shortcuts_overlay_key(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.shortcuts_overlay_open {
            return false;
        }
        if event.keystroke.key == "tab" {
            return false;
        }
        let Some(chord) = chord_from_keystroke(&event.keystroke) else {
            return true;
        };
        if chord.key == "escape"
            || self.settings_ctl.settings.shortcuts.resolve(&chord)
                == Some(ShortcutAction::ShowShortcuts)
        {
            self.close_shortcuts_overlay(window, cx, true);
            return true;
        }
        true
    }

    pub(crate) fn handle_shortcut_capture_key(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self
            .settings_ctl
            .shortcuts_editing
            .capture_action()
            .is_none()
        {
            return false;
        }
        if self.page != Page::Settings
            || self.profiles_ctl.pin_locked()
            || self.palette_ctl.palette.is_open()
            || window.has_active_sheet(cx)
            || window.has_focused_input(cx)
        {
            self.settings_ctl.cancel_shortcut_capture();
            cx.notify();
            return false;
        }
        let root_focused = matches!(window.focused(cx), Some(handle) if handle == self.focus);
        if !root_focused {
            self.settings_ctl.cancel_shortcut_capture();
            cx.notify();
            return false;
        }
        let key = event.keystroke.key.as_str();
        if matches!(
            key,
            "shift"
                | "control"
                | "ctrl"
                | "alt"
                | "option"
                | "cmd"
                | "command"
                | "platform"
                | "super"
                | "win"
                | "meta"
                | "fn"
                | "function"
        ) {
            return true;
        }
        let modifiers = event.keystroke.modifiers;
        if key == "escape" && !modifiers.modified() {
            self.settings_ctl.cancel_shortcut_capture();
            cx.notify();
            return true;
        }
        if let Some(chord) = chord_from_keystroke(&event.keystroke) {
            self.settings_ctl.apply_shortcut_chord(chord);
            cx.notify();
        }
        true
    }
}
