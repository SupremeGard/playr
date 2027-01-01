mod overlays;
mod page_shell;
mod page_views;

use super::app::PageHandlers;
use super::app_helpers::StatusMessage;
use super::components;

pub(crate) struct HeaderOverlays {
    pub(crate) search: Option<gpui_kit::AnyElement>,
    pub(crate) profile_menu: Option<gpui_kit::AnyElement>,
    pub(crate) notifications: Option<gpui_kit::AnyElement>,
    pub(crate) status: Option<gpui_kit::AnyElement>,
}

#[derive(Clone, Copy)]
pub(super) struct PageGrid {
    pub(super) viewport_width: f32,
    pub(super) columns: usize,
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent transient header-panel flags mirror the shell controller state"
)]
pub(crate) struct HeaderOverlayInputs<'a> {
    pub(crate) handlers: &'a PageHandlers,
    pub(crate) on_select: components::sidebar::SelectHandler,
    pub(crate) on_notifications: components::topbar::NotificationsHandler,
    pub(crate) viewport_width: f32,
    pub(crate) padding_rems: f32,
    pub(crate) search_focused: bool,
    pub(crate) profile_menu_open: bool,
    pub(crate) no_vpn: bool,
    pub(crate) notifications_open: bool,
    pub(crate) status: Option<StatusMessage>,
    pub(crate) show_overlays: bool,
}
