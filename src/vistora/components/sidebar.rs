//! Left navigation built on the standard `Sidebar` component, so keyboard
//! navigation (one Tab stop, arrows, Home/End, Enter/Space), focus and
//! selection states come from the component, not hand-rolled `div`s.

use std::rc::Rc;

use gpui_kit::component::sidebar::{
    Sidebar, SidebarGroup, SidebarHeader, SidebarMenu, SidebarMenuItem,
};
use gpui_kit::ParentElement as _;
use gpui_kit::{App, IntoElement, Window};

use crate::vistora::navigation::Page;

/// Navigation callback shared by every item (owned by the shell view).
pub type SelectHandler = Rc<dyn Fn(Page, &mut Window, &mut App)>;

/// Render the sidebar for `current`, grouped by section.
pub fn render(current: Page, collapsed: bool, on_select: SelectHandler) -> impl IntoElement {
    let mut sidebar = Sidebar::new("vistora-sidebar")
        .collapsed(collapsed)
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
    sidebar
}
