mod groups;
mod presets;
mod primary;
#[cfg(test)]
mod tests;

use gpui_kit::component::button::Button;
use gpui_kit::component::input::InputState;
use gpui_kit::{App, Entity, FocusHandle, Styled as _, rems};

use crate::components::controls::chip;
use crate::components::filter_bar::{DeletePresetHandler, SavePresetHandler, SetFiltersHandler};
use crate::services::catalog_service::{CatalogFilters, ExploreSource, FilterPreset};
use crate::theme::{REM_BASE_PX, page_padding_rems};

use super::explore::{SetSourceHandler, ToggleFiltersHandler};

pub(crate) use presets::advanced_filters;
pub(crate) use primary::primary_controls;

const FILTERS_PANEL_WIDTH_REMS: f32 = 27.0;
const FILTERS_PANEL_MAX_HEIGHT_REMS: f32 = 30.0;
const FILTERS_PANEL_NARROW_MAX_HEIGHT_REMS: f32 = 36.0;
const FILTERS_CHIP_HEIGHT_REMS: f32 = 2.0;
const FILTERS_CHIP_PADDING_REMS: f32 = 0.75;

#[must_use]
pub(crate) fn filters_panel_width_rems(viewport_width: f32, narrow: bool) -> f32 {
    let available =
        (viewport_width / REM_BASE_PX - 2.0 * page_padding_rems(viewport_width)).max(16.0);
    if narrow {
        available
    } else {
        FILTERS_PANEL_WIDTH_REMS.min(available)
    }
}

pub(crate) struct PrimaryControlsInputs<'a> {
    pub(crate) source: ExploreSource,
    pub(crate) filters: &'a CatalogFilters,
    pub(crate) available_genres: &'a [String],
    pub(crate) query_input: &'a Entity<InputState>,
    pub(crate) filters_focus: &'a FocusHandle,
    pub(crate) presets: &'a [FilterPreset],
    pub(crate) preset_name_input: &'a Entity<InputState>,
    pub(crate) on_save_preset: &'a SavePresetHandler,
    pub(crate) on_delete_preset: &'a DeletePresetHandler,
    pub(crate) viewport_width: f32,
    pub(crate) filters_visible: bool,
    pub(crate) active_filter_count: usize,
    pub(crate) on_set_source: &'a SetSourceHandler,
    pub(crate) on_set_filters: &'a SetFiltersHandler,
    pub(crate) on_toggle_filters: &'a ToggleFiltersHandler,
}

pub(crate) struct AdvancedFiltersInputs<'a> {
    pub(crate) filters: &'a CatalogFilters,
    pub(crate) presets: &'a [FilterPreset],
    pub(crate) preset_name_input: &'a Entity<InputState>,
    pub(crate) available_genres: &'a [String],
    pub(crate) on_set_filters: &'a SetFiltersHandler,
    pub(crate) on_save_preset: &'a SavePresetHandler,
    pub(crate) on_delete_preset: &'a DeletePresetHandler,
    pub(crate) on_toggle_filters: &'a ToggleFiltersHandler,
    pub(crate) width_rems: f32,
    pub(crate) max_height_rems: f32,
}

struct FilterChipSpec {
    id: String,
    label: String,
    selected: bool,
    next: CatalogFilters,
}

fn filter_chip(spec: FilterChipSpec, on_set: &SetFiltersHandler, cx: &mut App) -> Button {
    let handler = on_set.clone();
    let next = spec.next;
    chip(
        spec.id,
        spec.label,
        spec.selected,
        move |_, window, cx| handler(next.clone(), window, cx),
        cx,
    )
    .h(rems(FILTERS_CHIP_HEIGHT_REMS))
    .px(rems(FILTERS_CHIP_PADDING_REMS))
}
