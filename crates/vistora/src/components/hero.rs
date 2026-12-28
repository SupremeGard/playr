mod background;
mod content;
mod dots;
mod layout;
mod render;
mod rotation;

pub(crate) use layout::HeroInputs;
pub(crate) use render::render;

use crate::services::history_service::is_resumable_position;

pub(crate) const REDUCE_MOTION_ENV: &str = "VISTORA_REDUCE_MOTION";

#[must_use]
pub(crate) fn env_sets_reduce_motion(value: Option<&str>) -> bool {
    let Some(value) = value.map(str::trim).filter(|value| !value.is_empty()) else {
        return false;
    };
    !matches!(
        value.to_ascii_lowercase().as_str(),
        "0" | "false" | "off" | "no"
    )
}

#[must_use]
pub(crate) const fn rotation_allowed(app_reduce_motion: bool, env_reduce_motion: bool) -> bool {
    !app_reduce_motion && !env_reduce_motion
}

#[must_use]
pub(crate) fn hero_play_label(position_secs: Option<u64>) -> &'static str {
    if position_secs.is_some_and(is_resumable_position) {
        "Resume"
    } else {
        "Play"
    }
}

#[must_use]
const fn next_auto_slide(
    index: usize,
    slide_count: usize,
    paused: bool,
    auto_rotate: bool,
) -> Option<usize> {
    if !auto_rotate || paused || slide_count <= 1 {
        return None;
    }
    Some((index + 1) % slide_count)
}

#[cfg(test)]
mod tests;
