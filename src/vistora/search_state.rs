//! Search submit + recents state (issue #84 slices 4/15: extracted
//! from VistoraView; GPUI submit/debounce methods stay on the
//! shell in app.rs).

use gpui_kit::component::input::InputState;
use gpui_kit::Entity;

use super::pages::search::SearchState;
use super::services::search_recents;
use super::services::MediaRef;

/// Search submit + recents state (issue #84 slice 4: extracted
/// verbatim from VistoraView; submit/debounce GPUI methods stay
/// on the shell for now).
#[derive(Debug)]
pub(crate) struct ShellSearchState {
    /// Retained search input entity (was `VistoraView::search`).
    pub(crate) input: Entity<InputState>,
    /// Search lifecycle (was `search_state`).
    pub(crate) state: SearchState,
    /// Latest search hits (was `search_results`).
    pub(crate) results: Vec<MediaRef>,
    /// Stale-completion guard for debounced/submitted searches
    /// (was `search_revision`).
    pub(crate) revision: u64,
    /// Recently submitted queries, most recent first (bounded in
    /// `search_recents`); loaded once at construction and persisted on
    /// every submit.
    pub(crate) recent: Vec<String>,
}

/// Outcome of [`ShellSearchState::apply_search_result`] (issue #84).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SearchApplied {
    Stale,
    Ready,
    Failed,
}

impl ShellSearchState {
    /// Bump the search revision (stale-completion guard) and return
    /// the new revision. Saturating: the guard only needs monotonicity.
    pub(crate) const fn bump_revision(&mut self) -> u64 {
        self.revision = self.revision.saturating_add(1);
        self.revision
    }

    /// Reset to idle: no search state and no results. The shell bumps
    /// the pool revision and notifies.
    pub(crate) fn reset_to_idle(&mut self) {
        self.state = SearchState::Idle;
        self.results.clear();
    }

    /// Record a query in recents via [`search_recents::record_explicit`];
    /// returns whether the list changed.
    pub(crate) fn record_explicit(&mut self, query: &str, explicit: bool) -> bool {
        search_recents::record_explicit(&mut self.recent, query, explicit)
    }

    /// Clear every recorded recent via [`search_recents::clear`];
    /// returns whether anything was dropped.
    pub(crate) fn clear_recents(&mut self) -> bool {
        search_recents::clear(&mut self.recent)
    }

    /// Replace the recorded recents (issue #84): the shell installs
    /// the persisted list on PIN unlock and after a storage import.
    pub(crate) fn set_recents(&mut self, recents: Vec<String>) {
        self.recent = recents;
    }

    /// Apply a direct-target result (issue #76): one synthetic hit for
    /// the classified target plus the `Ready` state. The shell bumps
    /// the pool revision, runs the close-player check, switches to the
    /// Search page, and notifies.
    pub(crate) fn apply_direct_result(&mut self, query: String, label: &str, item_kind: &str) {
        self.results = vec![MediaRef {
            id: query.clone(),
            title: query.clone(),
            year: None,
            kind_label: item_kind.to_string(),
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

    /// Begin a title search: state `Loading` for `query` and clear any
    /// previous results. The shell bumps the pool revision, runs the
    /// close-player check, and spawns the search.
    pub(crate) fn begin_loading(&mut self, query: String) {
        self.state = SearchState::Loading { query };
        self.results.clear();
    }

    /// Apply a finished title search (issue #84): a stale `revision`
    /// (a newer edit or submit intervened) changes nothing; otherwise
    /// `Ok` installs the hits and the `Ready` state, and `Err` states
    /// the failure (results unchanged). The shell bumps the pool
    /// revision on `Ready` and notifies on `Ready`/`Failed`.
    pub(crate) fn apply_search_result(
        &mut self,
        revision: u64,
        query: String,
        kind: String,
        result: super::services::error::Result<Vec<MediaRef>>,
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
}
