mod header;
mod local;
mod remote;
mod render;
mod types;

pub(crate) use render::render;
pub(crate) use types::{
    ExploreRenderInputs, LoadMoreHandler, RemoteExplore, SetSourceHandler, ToggleFiltersHandler,
};

use crate::services::catalog_service::ExploreSource;
use crate::theme::{REM_BASE_PX, page_padding_rems};

const MOVIES_MIN_CARD_WIDTH_PX: f32 = 170.;
const MOVIES_GRID_GAP_REMS: f32 = 0.875;
const MOVIES_GRID_ROW_GAP_REMS: f32 = 1.25;
const MOVIES_MAX_COLUMNS: usize = 10;
const RECENT_NEW_LIMIT: usize = 2;

pub(crate) const fn source_button_id(source: ExploreSource) -> &'static str {
    match source {
        ExploreSource::Library => "explore-source-library",
        ExploreSource::Trending => "explore-source-trending",
        ExploreSource::Popular => "explore-source-popular",
    }
}

#[must_use]
pub(crate) fn movies_grid_columns(viewport_width: f32) -> usize {
    let content_px = (viewport_width - page_padding_rems(viewport_width) * 2.0 * REM_BASE_PX)
        .max(MOVIES_MIN_CARD_WIDTH_PX);
    let gap_px = MOVIES_GRID_GAP_REMS * REM_BASE_PX;
    let mut columns = 1usize;
    let mut needed = MOVIES_MIN_CARD_WIDTH_PX;
    while columns < MOVIES_MAX_COLUMNS && needed + gap_px + MOVIES_MIN_CARD_WIDTH_PX <= content_px {
        needed += gap_px + MOVIES_MIN_CARD_WIDTH_PX;
        columns += 1;
    }
    columns.clamp(2, MOVIES_MAX_COLUMNS)
}

#[must_use]
pub(crate) fn movies_card_width_rems(viewport_width: f32) -> f32 {
    let content_px = (viewport_width - page_padding_rems(viewport_width) * 2.0 * REM_BASE_PX)
        .max(MOVIES_MIN_CARD_WIDTH_PX);
    let columns = movies_grid_columns(viewport_width);
    let count = u8::try_from(columns).map_or(1.0, f32::from);
    let gap_px = MOVIES_GRID_GAP_REMS * REM_BASE_PX;
    let card_px = ((content_px - gap_px * (count - 1.0)) / count).max(80.0);
    card_px / REM_BASE_PX
}

#[cfg(test)]
use header::{library_subtitle, remote_subtitle};

#[cfg(test)]
mod tests;
