//! Left navigation. Expanded mode uses the standard `Sidebar` component
//! (one Tab stop, arrows/Home/End/Enter keyboard model from the component).
//!
//! Collapsed mode is a purpose-built icon rail instead: the component's
//! own collapsed rendering keeps large group spacing in its 48px lane
//! (icons scattered far apart, observed live), while a rail gives exact
//! control — fixed 56px lane, centered icon buttons, tooltips carrying
//! the labels.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::v_flex;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::sidebar::{
    Sidebar, SidebarGroup, SidebarHeader, SidebarMenu, SidebarMenuItem,
};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::component::Selectable as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::ParentElement as _;
use gpui_kit::{div, AnyElement, App, IntoElement, Styled as _, Window};

use crate::vistora::navigation::Page;

/// Navigation callback shared by every item (owned by the shell view).
pub type SelectHandler = Rc<dyn Fn(Page, &mut Window, &mut App)>;

/// Render the sidebar for `current`, grouped by section.
pub fn render(
    current: Page,
    collapsed: bool,
    on_select: SelectHandler,
    cx: &mut App,
) -> AnyElement {
    if collapsed {
        return render_rail(current, on_select, cx);
    }
    let mut sidebar = Sidebar::new("vistora-sidebar")
        .collapsed(false)
        .header(SidebarHeader::new().child("VISTORA"));
    for section in ["Discover", "Your Space", "Library", "Settings"] {
        let mut menu = SidebarMenu::new();
        for page in Page::SIDEBAR
            .iter()
            .copied()
            .filter(|page| page.section() == section)
        {
            let handler = Rc::clone(&on_select);
            let item = SidebarMenuItem::new(page.label())
                .id(page.id())
                .icon(page.icon())
                .active(current == page)
                .on_click(move |_, window, cx| handler(page, window, cx));
            menu = menu.child(item);
        }
        sidebar = sidebar.child(SidebarGroup::new(section).child(menu));
    }
    sidebar.into_any_element()
}

/// Collapsed icon rail: brand mark, then one icon button per destination
/// (tooltip carries the label), section spacers between groups.
fn render_rail(current: Page, on_select: SelectHandler, cx: &mut App) -> AnyElement {
    let mut rail = v_flex()
        .w_16()
        .h_full()
        .flex_shrink_0()
        .items_center()
        .gap_1()
        .px_2()
        .py_3()
        .bg(cx.theme().sidebar)
        .border_r_1()
        .border_color(cx.theme().sidebar_border)
        .child(
            div().pb_3().child(
                Icon::new(IconName::Clapperboard)
                    .size_5()
                    .text_color(cx.theme().primary),
            ),
        );

    let mut previous_section: Option<&str> = None;
    for page in Page::SIDEBAR.iter().copied() {
        if Some(page.section()) != previous_section {
            if previous_section.is_some() {
                rail = rail.child(div().h_3());
            }
            previous_section = Some(page.section());
        }
        let handler = Rc::clone(&on_select);
        rail = rail.child(
            Button::new(format!("rail-{}", page.id()))
                .ghost()
                .small()
                .selected(current == page)
                .icon(page.icon())
                .tooltip(page.label())
                .on_click(move |_, window, cx| handler(page, window, cx)),
        );
    }

    rail.into_any_element()
}
