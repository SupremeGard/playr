use gpui_kit::component::input::InputState;
use gpui_kit::{Entity, FocusHandle};

use super::super::services::MediaRef;
use super::super::services::catalog_service::{CatalogFilters, ExploreSource, PagedCatalog};
use super::load_state::LoadState;

#[derive(Debug)]
pub(crate) struct ExploreState {
    pub(crate) explore_query: Entity<InputState>,
    pub(crate) filter_preset_name: Entity<InputState>,
    pub(crate) catalog_filters: CatalogFilters,
    pub(crate) explore_source: ExploreSource,
    pub(crate) explore_filters_visible: bool,
    pub(crate) explore_filters_focus: FocusHandle,
    pub(crate) explore_catalog: PagedCatalog,
    pub(crate) explore_remote_state: LoadState,
    pub(crate) explore_loading_more: bool,
    pub(crate) explore_load_error: Option<String>,
    pub(crate) explore_generation: u64,
    pub(crate) search_filters: CatalogFilters,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FetchApplied {
    Stale,
    Complete,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LoadMorePlan {
    FirstPage,
    Next(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FetchGate {
    NotRemote,
    NoKey,
    Begin { generation: u64, reset: bool },
}

impl ExploreState {
    pub(crate) fn load_more_plan(&self, has_key: bool) -> Option<LoadMorePlan> {
        if !self.can_load_more() || !has_key {
            return None;
        }
        if self.explore_catalog.is_empty() {
            return Some(LoadMorePlan::FirstPage);
        }
        if !self.explore_catalog.has_next() && self.explore_load_error.is_none() {
            return None;
        }
        Some(LoadMorePlan::Next(self.next_page()))
    }

    pub(crate) fn begin_remote_fetch(&mut self, has_key: bool, load_more: bool) -> FetchGate {
        if !self.explore_source.is_remote() {
            return FetchGate::NotRemote;
        }
        if !has_key {
            self.note_no_api_key();
            return FetchGate::NoKey;
        }
        let (generation, reset) = self.begin_fetch(load_more);
        FetchGate::Begin { generation, reset }
    }

    pub(crate) fn begin_fetch(&mut self, load_more: bool) -> (u64, bool) {
        self.explore_generation += 1;
        let generation = self.explore_generation;
        if load_more {
            self.explore_loading_more = true;
            (generation, false)
        } else {
            self.explore_loading_more = false;
            self.explore_remote_state = LoadState::Loading;
            self.explore_catalog.reset();
            self.explore_load_error = None;
            (generation, true)
        }
    }

    pub(crate) fn apply_fetch_outcome(
        &mut self,
        generation: u64,
        result: Result<(Vec<MediaRef>, u32, u32), ()>,
    ) -> FetchApplied {
        if self.explore_generation != generation {
            return FetchApplied::Stale;
        }
        self.explore_loading_more = false;
        self.explore_remote_state = LoadState::Ready;
        if let Ok((items, total_pages, fetched_page)) = result {
            self.explore_load_error = None;
            self.explore_catalog
                .append_page(fetched_page, total_pages, items);
            FetchApplied::Complete
        } else {
            self.explore_load_error =
                Some("TMDB could not be reached. Check your connection and try again.".to_string());
            FetchApplied::Failed
        }
    }

    pub(crate) fn note_no_api_key(&mut self) {
        self.explore_generation += 1;
        self.explore_remote_state = LoadState::Ready;
        self.explore_loading_more = false;
        self.explore_load_error = None;
        self.explore_catalog.reset();
    }

    pub(crate) fn can_load_more(&self) -> bool {
        self.explore_source.is_remote()
            && !self.explore_loading_more
            && self.explore_remote_state != LoadState::Loading
    }

    pub(crate) fn next_page(&self) -> u32 {
        self.explore_catalog
            .next_page()
            .unwrap_or_else(|| self.explore_catalog.page() + 1)
    }

    pub(crate) fn switch_source(&mut self, source: ExploreSource) -> bool {
        let changed = self.explore_source != source;
        self.explore_source = source;
        if !source.is_remote() {
            self.explore_generation += 1;
            self.explore_loading_more = false;
            self.explore_remote_state = LoadState::Ready;
            self.explore_load_error = None;
        }
        changed
    }
}

#[cfg(test)]
mod tests;
