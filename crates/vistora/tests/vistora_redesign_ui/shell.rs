mod inline;
mod navigation;
mod responsive;
mod search;
mod settings;

pub(super) use inline::{inline_search_flow, legacy_search_via_palette_flow, phone_search_flow};
pub(super) use navigation::shell_navigation_and_avatar_menus;
pub(super) use responsive::narrow_resize_flow;
pub(super) use search::{
    search_task_handles_bounded_and_debounce_canceled, search_width_and_header_controls_flow,
};
pub(super) use settings::{settings_status_toast_flow, tmdb_key_snapshot_avoids_disk_reads};
