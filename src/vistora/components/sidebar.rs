//! Left navigation built on the standard `Sidebar` component, so keyboard
//! navigation (one Tab stop, arrows, Home/End, Enter/Space), focus and
//! selection states come from the component, not hand-rolled `div`s.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::sidebar::{
    Sidebar, SidebarGroup, SidebarHeader, SidebarMenu, SidebarMenuItem,
};
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::ParentElement as _;
use gpui_kit::{div, App, IntoElement, Styled as _, Window};

use crate::vistora::navigation::Page;

/// Navigation callback shared by every item (owned by the shell view).
pub type SelectHandler = Rc<dyn Fn(Page, &mut Window, &mut App)>;

/// Render the sidebar for `current`, grouped by section.
pub fn render(
    current: Page,
    collapsed: bool,
    on_select: SelectHandler,
    cx: &mut App,
) -> impl IntoElement {
    // `Sidebar` stores the header as an `AnyElement` and never forwards
    // `collapsed` to it, and `SidebarHeader` ignores its own flag, so the
    // brand mark must be chosen here: wordmark expanded, icon (centered in
    // the same lane as the menu icons) collapsed.
    let header = if collapsed {
        SidebarHeader::new().child(
            div().w_full().flex().justify_center().child(
                Icon::new(IconName::Clapperboard)
                    .size_4()
                    .text_color(cx.theme().primary),
            ),
        )
    } else {
        SidebarHeader::new().child("VISTORA")
    };
    let mut sidebar = Sidebar::new("vistora-sidebar")
        .collapsed(collapsed)
        .header(header);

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
    sidebar
}
