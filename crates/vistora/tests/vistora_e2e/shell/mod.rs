mod chrome;
mod inline;
mod navigation;
mod palette;
mod responsive;
mod search;

pub(crate) use self::chrome::{
    desktop_shell_navigation_flow, header_search_flow, narrow_shell_flow,
    sidebar_and_notifications_flow,
};
pub(crate) use self::inline::{inline_search_flow, phone_search_flow, search_via_palette_flow};
pub(crate) use self::navigation::shell_navigation_and_avatar_menus;
pub(crate) use self::palette::{
    narrow_tiled_palette_keeps_player_video_height, palette_escape_and_click,
    palette_open_filter_enter,
};
pub(crate) use self::responsive::narrow_resize_flow;
pub(crate) use self::search::{
    search_task_handles_bounded_and_debounce_canceled, search_width_and_header_controls_flow,
};
