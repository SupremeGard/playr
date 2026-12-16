//! Left navigation. Expanded mode uses the standard `Sidebar` component
//! (one Tab stop, arrows/Home/End/Enter keyboard model from the component):
//! a flat `SidebarMenu` at the frame's 148px width with no section headings
//! and no sidebar header (the wordmark lives in the global header, issue
//! #80 B7b frame stacking).
//!
//! Collapsed mode is a purpose-built icon rail instead: the component's
//! own collapsed rendering keeps large group spacing in its 48px lane
//! (icons scattered far apart, observed live), while a rail gives exact
//! control — fixed 48px lane, centered icon buttons, tooltips carrying
//! the canonical labels.

use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::base::v_flex;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::sidebar::{Sidebar, SidebarMenu, SidebarMenuItem};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Icon;
use gpui_kit::component::Selectable as _;
use gpui_kit::ParentElement as _;
use gpui_kit::{div, px, AnyElement, App, IntoElement, Styled as _, Window};

use crate::vistora::navigation::Page;

/// Navigation callback shared by every item (owned by the shell view).
pub(crate) type SelectHandler = Rc<dyn Fn(Page, &mut Window, &mut App)>;

/// Frame sidebar width (issue #80 B2/B6): the crate reads the expanded
/// width only as an absolute pixel length (`sidebar_expanded_width`,
/// gpui-component `sidebar/mod.rs`), so this must be `.w(px(148.))`.
const EXPANDED_WIDTH_PX: f32 = 148.;

/// Render the sidebar for `current`: one flat menu in `Page::SIDEBAR`
/// order (no `SidebarGroup` headings, no wordmark header — both moved
/// out by the B7b frame-stacking restructure).
pub(crate) fn render(
    current: Page,
    collapsed: bool,
    on_select: SelectHandler,
    cx: &mut App,
) -> AnyElement {
    if collapsed {
        return render_rail(current, on_select, cx);
    }
    let mut menu = SidebarMenu::new();
    for page in Page::SIDEBAR.iter().copied() {
        let handler = Rc::clone(&on_select);
        let active = current == page;
        let mut item = SidebarMenuItem::new(page.label())
            .id(page.id())
            .icon(page.icon())
            .active(active)
            // The visible label is the caps/short frame string; the
            // accessible name stays the canonical destination name
            // (B6 §5), as it was before the caps rename in B7a.
            .accessibility_label(page.canonical_label())
            .on_click(move |_, window, cx| handler(page, window, cx));
        if active {
            // Frame active mechanics (B2: marker +10px inset): the
            // crate draws no leading bar, and `SidebarMenu::child`
            // only accepts `SidebarMenuItem`s, so a per-item wrapper
            // element cannot be inserted without breaking the menu's
            // keyboard model. The in-menu levers are the item style
            // refinement (`refine_style` runs before the crate's
            // active colours, gpui-component `sidebar/menu.rs`):
            // a 2px primary left border as the leading bar (at the
            // pill edge, full row height — the frame's bar is an
            // inset 16px segment; accepted delta) and `pl` 18px
            // instead of the crate's `p_2` 8px, shifting icon+text
            // +10px when active exactly as the frame does.
            // Row height stays the crate's `h_7` (28px): the crate
            // applies `h_7` AFTER the refinement, so a 34px frame
            // height cannot be reached this way (accepted delta).
            item = item
                .border_l_2()
                .border_color(cx.theme().primary)
                .pl(px(18.));
        }
        menu = menu.child(item);
    }
    Sidebar::new("vistora-sidebar")
        .collapsed(false)
        .w(px(EXPANDED_WIDTH_PX))
        .child(menu)
        .into_any_element()
}

/// Collapsed icon rail: brand mark, then one icon button per destination
/// (tooltip carries the canonical label), section spacers between groups.
fn render_rail(current: Page, on_select: SelectHandler, cx: &mut App) -> AnyElement {
    let mut rail = v_flex()
        .w_12()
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
                // Default medium size (32px icon-only square): with the
                // rail's `px_2` the button exactly fills the 48px lane.
                .selected(current == page)
                .icon(page.icon())
                .tooltip(page.canonical_label())
                .accessibility_label(page.canonical_label())
                .on_click(move |_, window, cx| handler(page, window, cx)),
        );
    }

    rail.into_any_element()
}
