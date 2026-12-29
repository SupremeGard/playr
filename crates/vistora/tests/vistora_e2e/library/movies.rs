mod empty;
mod explore;
mod explore_filters;
mod filters;
mod keyboard;
mod remote;
mod responsive;
mod seeded;
mod support;

use std::path::Path;

use gpui_kit::TestAppContext;

use self::empty::empty_and_no_key_flow;
use self::keyboard::keyboard_focus_flow;
use self::remote::remote_states_flow;
use self::responsive::responsive_layout_flow;
use self::seeded::seeded_movies_flow;

pub(crate) use self::explore::run as core_explore_flow;
pub use self::filters::filters_panel_flow;

pub fn movies_flow(cx: &mut TestAppContext, state_root: &Path, library_dir: &Path) {
    seeded_movies_flow(cx, state_root, library_dir);
    empty_and_no_key_flow(cx, state_root);
    remote_states_flow(cx, state_root);
    keyboard_focus_flow(cx, state_root);
    responsive_layout_flow(cx, state_root, library_dir);
}
