use std::collections::HashSet;
use std::rc::Rc;

use gpui_kit::component::input::InputState;
use gpui_kit::{App, Entity, FocusHandle, Window};

use crate::components::filter_bar::{DeletePresetHandler, SavePresetHandler, SetFiltersHandler};
use crate::components::poster_card::{OpenHandler, PlayHandler, WatchlistHandler};
use crate::components::states::LoadState;
use crate::services::MediaRef;
use crate::services::catalog_service::{CatalogFilters, ExploreSource, FilterPreset, PagedCatalog};

pub(crate) type SetSourceHandler = Rc<dyn Fn(ExploreSource, &mut Window, &mut App)>;

pub(crate) type LoadMoreHandler = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) type ToggleFiltersHandler = Rc<dyn Fn(&mut Window, &mut App)>;

pub(crate) struct RemoteExplore<'a> {
    pub catalog: &'a PagedCatalog,
    pub state: &'a LoadState,
    pub loading_more: bool,
    pub load_error: Option<&'a str>,
    pub has_key: bool,
}

pub(crate) struct ExploreRenderInputs<'a> {
    pub library: &'a [MediaRef],
    pub library_state: &'a LoadState,
    pub filters: CatalogFilters,
    pub watched_keys: &'a HashSet<String>,
    pub presets: &'a [FilterPreset],
    pub preset_name_input: &'a Entity<InputState>,
    pub on_save_preset: &'a SavePresetHandler,
    pub on_delete_preset: &'a DeletePresetHandler,
    pub viewport_width: f32,
    pub watchlisted: &'a dyn Fn(&str) -> bool,
    pub on_open: OpenHandler,
    pub on_toggle_watchlist: WatchlistHandler,
    pub query_input: &'a Entity<InputState>,
    pub filters_focus: &'a FocusHandle,
    pub on_set_filters: SetFiltersHandler,
    pub source: ExploreSource,
    pub remote: &'a RemoteExplore<'a>,
    pub on_set_source: SetSourceHandler,
    pub on_load_more: LoadMoreHandler,
    pub filters_visible: bool,
    pub on_toggle_filters: &'a ToggleFiltersHandler,
    pub on_play: PlayHandler,
}
