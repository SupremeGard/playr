mod enrichment;
#[cfg(feature = "vistora-tests")]
mod enrichment_test_hook;
mod jobs;
mod state;

#[cfg(all(test, feature = "vistora-tests"))]
pub(crate) use self::enrichment::SearchPosterUpdate;
#[cfg(test)]
pub(crate) use self::enrichment::exact_tmdb_poster;
pub(crate) use self::enrichment::{SearchEnrichment, enrich_title_search, visible_indexed_outcome};
pub(crate) use self::jobs::{
    CatalogResolution, TitleSearchJob, resolve_title_catalog, run_title_search_catalog,
    run_title_search_local_with_cancel,
};
pub(crate) use self::state::SearchApplied;
pub use self::state::SearchState;
#[cfg(test)]
pub(crate) use self::state::direct_search_label;
pub(crate) use self::state::{
    SearchSubmitPlan, ShellSearchState, TITLE_SEARCH_KIND, plan_search_submit,
};

#[cfg(test)]
mod test_support;
#[cfg(test)]
mod tests_enrichment;
#[cfg(test)]
#[cfg(feature = "vistora-tests")]
mod tests_state;

#[cfg(test)]
#[cfg(feature = "vistora-tests")]
use std::collections::HashMap;
#[cfg(test)]
use std::path::PathBuf;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(test)]
#[cfg(feature = "vistora-tests")]
use gpui_kit::component::input::InputState;

#[cfg(test)]
use super::super::services::{MediaKind, MediaRef, ProfileContext, metadata_service};

#[cfg(test)]
use self::enrichment::{enrich_posters_with, filter_new_tmdb_rows};
#[cfg(test)]
#[cfg(feature = "vistora-tests")]
use self::test_support::{explore_test_media, search_state_fixture};
