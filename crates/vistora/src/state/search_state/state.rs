use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::Entity;
use gpui_kit::component::input::InputState;

use super::super::super::services::search_recents;
use super::super::super::services::{MediaKind, MediaRef, display_title, library_service};
use super::enrichment::{SearchEnrichment, apply_poster_updates, filter_new_tmdb_rows};

/// Search lifecycle as the page sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchState {
    /// No search run yet.
    Idle,
    /// A search for `query` is in flight.
    Loading {
        /// Query being resolved.
        query: String,
    },
    /// Results are ready (possibly empty).
    Ready {
        /// Query that produced them.
        query: String,
        /// Classified kind of the raw input, for the header line.
        kind: String,
    },
    /// The backend reported an error.
    Failed {
        /// Query that failed.
        query: String,
        /// Backend error message.
        message: String,
    },
}

const MAGNET_FALLBACK_TITLE: &str = "Magnet link";

#[must_use]
fn direct_result_title(query: &str) -> String {
    if library_service::classify(query) != library_service::TargetKind::Magnet {
        return query.to_string();
    }
    display_title::clean_magnet_title(query).unwrap_or_else(|| MAGNET_FALLBACK_TITLE.to_string())
}

#[derive(Debug)]
pub(crate) struct ShellSearchState {
    pub(crate) input: Entity<InputState>,
    pub(crate) state: SearchState,
    pub(crate) results: Vec<MediaRef>,
    pub(crate) revision: u64,
    pub(crate) recent: Vec<String>,
    pub(crate) cancel: Arc<AtomicBool>,
}

pub(crate) const fn direct_search_label(
    kind: library_service::TargetKind,
) -> Option<(&'static str, MediaKind)> {
    match kind {
        library_service::TargetKind::Magnet | library_service::TargetKind::DirectMedia => {
            Some(("Stream", MediaKind::ExternalRef))
        }
        library_service::TargetKind::LocalFile => Some(("Local Library", MediaKind::LocalVideo)),
        library_service::TargetKind::WebPage => Some(("Stream", MediaKind::Generic)),
        library_service::TargetKind::Title => None,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SearchSubmitPlan {
    Empty,
    Direct {
        query: String,
        label: &'static str,
        kind: MediaKind,
    },
    Title {
        query: String,
    },
}

#[must_use]
pub(crate) fn plan_search_submit(raw: &str) -> SearchSubmitPlan {
    let query = raw.trim().to_string();
    if query.is_empty() {
        return SearchSubmitPlan::Empty;
    }
    match direct_search_label(library_service::classify(&query)) {
        Some((label, kind)) => SearchSubmitPlan::Direct { query, label, kind },
        None => SearchSubmitPlan::Title { query },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchApplied {
    Stale,
    Ready,
    Failed,
}

pub(crate) const TITLE_SEARCH_KIND: &str = "Title search · Local Library first, then catalog";

impl ShellSearchState {
    pub(crate) fn bump_revision(&mut self) -> u64 {
        self.cancel.store(true, Ordering::Relaxed);
        self.revision = self.revision.saturating_add(1);
        self.revision
    }

    pub(crate) fn reset_to_idle(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.state = SearchState::Idle;
        self.results.clear();
    }

    pub(crate) fn record_explicit(&mut self, query: &str, explicit: bool) -> bool {
        search_recents::record_explicit(&mut self.recent, query, explicit)
    }

    pub(crate) fn clear_recents(&mut self) -> bool {
        search_recents::clear(&mut self.recent)
    }

    pub(crate) fn set_recents(&mut self, recents: Vec<String>) {
        self.recent = recents;
    }

    pub(crate) fn apply_direct_result(&mut self, query: String, label: &str, kind: MediaKind) {
        let title = direct_result_title(&query);
        self.results = vec![MediaRef {
            id: query.clone(),
            title,
            year: None,
            kind,
            source_label: label.to_string(),
            quality: None,
            seeds: 0,
            episode_label: None,
            play_target: Some(query.clone()),
            poster_path: None,
            backdrop_path: None,
            overview: String::new(),
            rating: None,
            genres: Vec::new(),
            cast: Vec::new(),
            ..MediaRef::default()
        }];
        self.state = SearchState::Ready {
            query,
            kind: "Direct target".to_string(),
        };
    }

    pub(crate) fn begin_loading(&mut self, query: String) {
        self.cancel = Arc::new(AtomicBool::new(false));
        self.state = SearchState::Loading { query };
        self.results.clear();
    }

    #[must_use]
    pub(crate) fn cancel_token(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.cancel)
    }

    pub(crate) fn apply_search_result(
        &mut self,
        revision: u64,
        query: String,
        kind: String,
        result: super::super::super::services::error::Result<Vec<MediaRef>>,
    ) -> SearchApplied {
        if self.revision != revision {
            return SearchApplied::Stale;
        }
        match result {
            Ok(hits) => {
                self.results = hits;
                self.state = SearchState::Ready { query, kind };
                SearchApplied::Ready
            }
            Err(error) => {
                self.state = SearchState::Failed {
                    query,
                    message: error.to_string(),
                };
                SearchApplied::Failed
            }
        }
    }

    pub(crate) fn apply_search_failure(
        &mut self,
        revision: u64,
        query: String,
        message: String,
    ) -> SearchApplied {
        if self.revision != revision {
            return SearchApplied::Stale;
        }
        self.state = SearchState::Failed { query, message };
        SearchApplied::Failed
    }

    pub(crate) fn apply_search_enrichment(
        &mut self,
        revision: u64,
        enrichment: SearchEnrichment,
    ) -> SearchApplied {
        if self.revision != revision {
            return SearchApplied::Stale;
        }
        let failed_query = match &self.state {
            SearchState::Ready { .. } => None,
            SearchState::Failed { query, .. } => Some(query.clone()),
            _ => return SearchApplied::Stale,
        };
        let new_rows = filter_new_tmdb_rows(&self.results, enrichment.tmdb_rows);
        if let Some(query) = failed_query {
            if new_rows.is_empty() {
                return SearchApplied::Stale;
            }
            self.results = new_rows;
            apply_poster_updates(&mut self.results, enrichment.poster_updates);
            self.state = SearchState::Ready {
                query,
                kind: TITLE_SEARCH_KIND.to_string(),
            };
            return SearchApplied::Ready;
        }
        self.results.extend(new_rows);
        apply_poster_updates(&mut self.results, enrichment.poster_updates);
        SearchApplied::Ready
    }
}
