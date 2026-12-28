use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::super::super::services::{
    MediaRef, ProfileContext, library_service, query_translation, search_service,
    visibility_service,
};
use super::enrichment::visibility_policy;

pub(crate) struct TitleSearchJob {
    pub(crate) query: String,
    pub(crate) ctx: ProfileContext,
    pub(crate) revision: u64,
    pub(crate) cancel: Arc<AtomicBool>,
    pub(crate) quality_cap: Option<u32>,
    pub(crate) settings_dirs: Vec<String>,
    pub(crate) safe_filter: bool,
}

#[must_use]
pub(crate) fn run_title_search_local_with_cancel(
    query: &str,
    safe_filter: bool,
    settings_dirs: &[String],
    cancelled: Option<&AtomicBool>,
) -> Vec<MediaRef> {
    if search_phase_cancelled(cancelled) {
        return Vec::new();
    }
    let structured = query_translation::translate(query, &query_translation::genre_vocab());
    let mut local = library_service::search_local_structured(settings_dirs, &structured, query);
    if search_phase_cancelled(cancelled) {
        return Vec::new();
    }
    visibility_service::retain_visible_media_refs(&mut local, visibility_policy(safe_filter));
    local
}

fn search_phase_cancelled(cancelled: Option<&AtomicBool>) -> bool {
    cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed))
}

pub(crate) fn run_title_search_catalog(
    query: &str,
    quality_cap: Option<u32>,
    safe_filter: bool,
    cancelled: &AtomicBool,
) -> super::super::super::services::error::Result<Vec<MediaRef>> {
    if cancelled.load(Ordering::Relaxed) {
        return Ok(Vec::new());
    }
    let structured = query_translation::translate(query, &query_translation::genre_vocab());
    let mut catalog = search_service::search_catalog_structured(
        &structured,
        query,
        quality_cap,
        !safe_filter,
        cancelled,
    )?;
    if cancelled.load(Ordering::Relaxed) {
        return Ok(Vec::new());
    }
    visibility_service::retain_visible_media_refs(&mut catalog, visibility_policy(safe_filter));
    Ok(catalog)
}

#[derive(Debug)]
pub(crate) enum CatalogResolution {
    PublishReady(Vec<MediaRef>),
    KeepLocal(Vec<MediaRef>),
    Fail {
        message: String,
        core_hits: Vec<MediaRef>,
    },
}

pub(crate) fn resolve_title_catalog(
    local: Vec<MediaRef>,
    had_local: bool,
    catalog: super::super::super::services::error::Result<Vec<MediaRef>>,
) -> CatalogResolution {
    match catalog {
        Ok(catalog) => {
            let catalog_non_empty = !catalog.is_empty();
            let merged = merge_core_search_results(local, catalog);
            if !had_local || catalog_non_empty {
                CatalogResolution::PublishReady(merged)
            } else {
                CatalogResolution::KeepLocal(merged)
            }
        }
        Err(error) => {
            if had_local {
                CatalogResolution::KeepLocal(local)
            } else {
                CatalogResolution::Fail {
                    message: error.to_string(),
                    core_hits: local,
                }
            }
        }
    }
}

#[must_use]
pub(crate) fn merge_core_search_results(
    local: Vec<MediaRef>,
    catalog: Vec<MediaRef>,
) -> Vec<MediaRef> {
    query_translation::merge_search_results(local, catalog, Vec::new())
}
