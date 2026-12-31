use gpui_kit::component::Sizable as _;
use gpui_kit::component::tab::{Tab, TabBar};
use gpui_kit::{
    App, InteractiveElement as _, IntoElement, ParentElement as _, ScrollHandle, Styled as _,
    TestSupportExt as _, div, point, px,
};

use crate::state::settings_form_state::{SettingsNavigationState, SettingsTab};

use super::SettingsHandler;

pub(super) fn activate_tab(cx: &mut App, tab: SettingsTab, page_scroll: Option<&ScrollHandle>) {
    if SettingsNavigationState::active_tab(cx) == tab {
        return;
    }
    if let Some(page_scroll) = page_scroll {
        page_scroll.set_offset(point(px(0.), px(0.)));
    }
    SettingsNavigationState::set_active_tab(cx, tab);
    SettingsNavigationState::reveal_tab(cx, tab);
    cx.refresh_windows();
}

pub(super) fn render_tabs(
    active: SettingsTab,
    page_scroll: &ScrollHandle,
    on_leave_shortcuts: SettingsHandler,
    cx: &mut App,
) -> impl IntoElement {
    let tabs = SettingsTab::ALL.into_iter().map(|tab| {
        let page_scroll = page_scroll.clone();
        let on_leave_shortcuts = on_leave_shortcuts.clone();
        Tab::new()
            .label(tab.label())
            .aria_label(tab.label())
            .on_click(move |_, window, cx| {
                if active == tab {
                    return;
                }
                if active == SettingsTab::Shortcuts && tab != SettingsTab::Shortcuts {
                    on_leave_shortcuts(window, cx);
                }
                activate_tab(cx, tab, Some(&page_scroll));
            })
    });
    let tab_scroll = SettingsNavigationState::tab_scroll(cx);
    div().id("settings-tabs").test_support().w_full().child(
        TabBar::new("settings-tabs")
            .pill()
            .small()
            .w_full()
            .track_scroll(&tab_scroll)
            .selected_index(active.index())
            .children(tabs),
    )
}
