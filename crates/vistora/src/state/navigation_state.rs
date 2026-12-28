use std::collections::VecDeque;

use gpui_kit::{Pixels, Point};

use super::super::services::command_palette::PaletteDestination;
use super::details_state::DetailsSnapshot;

const MAX_HISTORY_DEPTH: usize = 16;

/// Top-level destinations, in primary navigation order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    /// Cinematic dashboard.
    Home,
    /// Catalog browsing with filters.
    Explore,
    /// TV shows: local series + TMDB trending/popular TV.
    TvShows,
    /// Universal search.
    Search,
    /// Saved titles.
    Watchlist,
    /// Resume points.
    ContinueWatching,
    /// Full watch history.
    History,
    /// Background downloads and completed files.
    Downloads,
    /// Watch statistics derived from playback facts.
    Statistics,
    /// Local files.
    Library,
    /// Preferences and diagnostics.
    Settings,
    /// Title details for the currently selected item.
    Details,
    /// One manual collection's detail view (reached by
    /// opening a collection card — collections are listed on Home and
    /// the Library page).
    Collection,
    /// Embedded in-app playback for the currently playing item.
    Player,
}

impl From<PaletteDestination> for Page {
    fn from(destination: PaletteDestination) -> Self {
        match destination {
            PaletteDestination::Home => Self::Home,
            PaletteDestination::Explore => Self::Explore,
            PaletteDestination::TvShows => Self::TvShows,
            PaletteDestination::Search => Self::Search,
            PaletteDestination::Watchlist => Self::Watchlist,
            PaletteDestination::ContinueWatching => Self::ContinueWatching,
            PaletteDestination::History => Self::History,
            PaletteDestination::Downloads => Self::Downloads,
            PaletteDestination::Statistics => Self::Statistics,
            PaletteDestination::Library => Self::Library,
            PaletteDestination::Settings => Self::Settings,
        }
    }
}

#[derive(Clone)]
pub(crate) struct NavEntry {
    pub(crate) page: Page,
    pub(crate) scroll_offset: Point<Pixels>,
    pub(crate) details: Option<DetailsSnapshot>,
    pub(crate) collection_id: Option<String>,
}

impl NavEntry {
    #[must_use]
    pub(crate) fn back_label(&self) -> String {
        let destination = match self.page {
            Page::Home | Page::Player => "Home".to_string(),
            Page::Explore => "Movies".to_string(),
            Page::TvShows => "TV shows".to_string(),
            Page::Search => "Search".to_string(),
            Page::Watchlist => "My list".to_string(),
            Page::ContinueWatching => "Continue Watching".to_string(),
            Page::History => "History".to_string(),
            Page::Downloads => "Downloads".to_string(),
            Page::Statistics => "Activity".to_string(),
            Page::Library => "Local library".to_string(),
            Page::Settings => "Settings".to_string(),
            Page::Details => self
                .details
                .as_ref()
                .and_then(|details| details.selected.as_ref())
                .map_or_else(
                    || "Details".to_string(),
                    |media| format!("details for {}", media.title),
                ),
            Page::Collection => "Collection".to_string(),
        };
        format!("Back to {destination}")
    }
}

#[derive(Default)]
pub(crate) struct NavigationHistory {
    entries: VecDeque<NavEntry>,
}

impl NavigationHistory {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn push(&mut self, entry: NavEntry) {
        if self.entries.len() >= MAX_HISTORY_DEPTH {
            self.entries.pop_front();
        }
        self.entries.push_back(entry);
    }

    pub(crate) fn pop(&mut self) -> Option<NavEntry> {
        self.entries.pop_back()
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    #[must_use]
    pub(crate) fn last(&self) -> Option<&NavEntry> {
        self.entries.back()
    }

    #[cfg(test)]
    #[must_use]
    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn back_labels_name_the_origin_surface() {
        let entry = |page| NavEntry {
            page,
            scroll_offset: Point::default(),
            details: None,
            collection_id: None,
        };
        assert_eq!(entry(Page::Home).back_label(), "Back to Home");
        assert_eq!(entry(Page::Explore).back_label(), "Back to Movies");
        assert_eq!(entry(Page::TvShows).back_label(), "Back to TV shows");
        assert_eq!(entry(Page::Search).back_label(), "Back to Search");
        assert_eq!(entry(Page::Watchlist).back_label(), "Back to My list");
        assert_eq!(
            entry(Page::ContinueWatching).back_label(),
            "Back to Continue Watching"
        );
        assert_eq!(entry(Page::History).back_label(), "Back to History");
        assert_eq!(entry(Page::Downloads).back_label(), "Back to Downloads");
        assert_eq!(entry(Page::Library).back_label(), "Back to Local library");
        assert_eq!(entry(Page::Collection).back_label(), "Back to Collection");
        assert_eq!(entry(Page::Details).back_label(), "Back to Details");
    }

    #[test]
    fn palette_downloads_destination_maps_to_downloads_page() {
        assert_eq!(Page::from(PaletteDestination::Downloads), Page::Downloads);
    }

    #[test]
    fn history_is_lifo_and_bounded() {
        let entry = |page| NavEntry {
            page,
            scroll_offset: Point::default(),
            details: None,
            collection_id: None,
        };
        let mut history = NavigationHistory::new();
        assert!(history.is_empty());
        assert!(history.pop().is_none());
        history.push(entry(Page::Home));
        history.push(entry(Page::Explore));
        assert_eq!(history.last().map(|entry| entry.page), Some(Page::Explore));
        assert_eq!(history.pop().map(|entry| entry.page), Some(Page::Explore));
        assert_eq!(history.pop().map(|entry| entry.page), Some(Page::Home));
        assert!(history.is_empty());
        for index in 0..MAX_HISTORY_DEPTH + 2 {
            history.push(entry(if index % 2 == 0 {
                Page::Home
            } else {
                Page::Explore
            }));
        }
        assert_eq!(history.last().map(|entry| entry.page), Some(Page::Explore));
        history.clear();
        assert!(history.is_empty());
    }
}
