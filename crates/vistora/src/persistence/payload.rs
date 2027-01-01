use std::time::Duration;

use super::super::services::downloads_service::DownloadEntry;
use super::super::services::history_service::{HistoryEntry, ViewingResumeUpdate};
use super::super::services::profile::settings_service::UserSettings;
use super::super::services::ratings_service::RatingChange;
use super::super::services::watchlist_service::WatchlistChange;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum StateFile {
    Settings,
    SearchRecents,
    CommandRecents,
    Watchlist,
    Ratings,
    History,
    ViewingResume,
    Downloads,
}

impl StateFile {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::SearchRecents => "search recents",
            Self::CommandRecents => "command recents",
            Self::Watchlist => "watchlist",
            Self::Ratings => "ratings",
            Self::History => "history",
            Self::ViewingResume => "viewing resume",
            Self::Downloads => "downloads",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum PersistErrorReport {
    #[default]
    Silent,
    Watchlist,
    Rating,
    SettingsForm,
    Downloads,
    Flush,
}

pub(super) const DEFAULT_FLUSH_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub(crate) enum PersistPayload {
    Settings(Box<UserSettings>),
    SearchRecents(Vec<String>),
    CommandRecents(Vec<String>),
    Watchlist(Vec<WatchlistChange>),
    Ratings(Vec<RatingChange>),
    History(Vec<HistoryEntry>),
    ViewingResume(Vec<ViewingResumeUpdate>),
    Downloads(Vec<DownloadEntry>),
}

impl PersistPayload {
    pub(super) const fn state_file(&self) -> StateFile {
        match self {
            Self::Settings(_) => StateFile::Settings,
            Self::SearchRecents(_) => StateFile::SearchRecents,
            Self::CommandRecents(_) => StateFile::CommandRecents,
            Self::Watchlist(_) => StateFile::Watchlist,
            Self::Ratings(_) => StateFile::Ratings,
            Self::History(_) => StateFile::History,
            Self::ViewingResume(_) => StateFile::ViewingResume,
            Self::Downloads(_) => StateFile::Downloads,
        }
    }

    pub(super) fn merge(self, newer: Self) -> Self {
        match (self, newer) {
            (Self::Watchlist(mut older), Self::Watchlist(new)) => {
                older.extend(new);
                Self::Watchlist(older)
            }
            (Self::Ratings(mut older), Self::Ratings(new)) => {
                older.extend(new);
                Self::Ratings(older)
            }
            (Self::History(mut older), Self::History(new)) => {
                older.extend(new);
                Self::History(older)
            }
            (Self::ViewingResume(mut older), Self::ViewingResume(new)) => {
                older.extend(new);
                Self::ViewingResume(older)
            }
            (_, newer) => newer,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FlushMode {
    Write,
    Drop,
}
