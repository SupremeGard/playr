use super::PlayerUiState;
use crate::services::playback::subtitle_search_service::SubtitleSearchResult;

pub(crate) const DEFAULT_SUBTITLE_SEARCH_LANGUAGE: &str = "en";
pub(crate) const FIND_SUBTITLES_LABEL: &str = "Find subtitles online";
pub(crate) const FIND_SUBTITLES_ROW_LABEL: &str = "Find subtitles online…";
pub(crate) const SUBTITLE_SEARCH_PANEL_LABEL: &str = "Find subtitles online";
pub(crate) const SUBTITLE_SEARCH_BACK_LABEL: &str = "Back to audio & subtitles";
pub(crate) const SUBTITLE_SEARCH_CLOSE_LABEL: &str = "Close find subtitles";
pub(crate) const SUBTITLE_SEARCH_SETTINGS_LABEL: &str = "Open Settings";
pub(crate) const SUBTITLE_SEARCH_SUBMIT_LABEL: &str = "Search";
pub(crate) const SUBTITLE_SEARCH_RETRY_LABEL: &str = "Try again";
pub(crate) const SUBTITLE_SEARCH_CANCEL_LABEL: &str = "Cancel";
pub(crate) const SUBTITLE_SEARCH_KEY_MISSING_MESSAGE: &str = "Add an OpenSubtitles API key in Settings or set PLAYR_VISTORA_OPENSUBTITLES_KEY to search online.";
pub(crate) const SUBTITLE_SEARCH_EMPTY_MESSAGE: &str =
    "No subtitles found. Try a different title or language.";
pub(crate) const SUBTITLE_SEARCH_IDLE_HINT: &str = "Search OpenSubtitles by title and language.";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum SubtitleSearchPhase {
    KeyMissing,
    #[default]
    Idle,
    Searching,
    Results(Vec<SubtitleSearchResult>),
    Empty,
    Downloading {
        file_name: String,
    },
    Failed {
        message: String,
    },
}

impl SubtitleSearchPhase {
    pub(crate) const fn is_busy(&self) -> bool {
        matches!(self, Self::Searching | Self::Downloading { .. })
    }

    pub(crate) const fn is_key_missing(&self) -> bool {
        matches!(self, Self::KeyMissing)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SubtitleSearchUi {
    pub(crate) open: bool,
    pub(crate) query: String,
    pub(crate) language: String,
    pub(crate) phase: SubtitleSearchPhase,
}

impl PlayerUiState {
    pub(crate) fn open_subtitle_search(
        &mut self,
        default_language: Option<&str>,
        key_available: bool,
    ) {
        self.subtitle_search.open = true;
        self.subtitle_search.query = self.title.clone();
        self.subtitle_search.language = default_language
            .map(str::trim)
            .filter(|language| !language.is_empty() && !language.eq_ignore_ascii_case("none"))
            .unwrap_or(DEFAULT_SUBTITLE_SEARCH_LANGUAGE)
            .to_string();
        self.subtitle_search.phase = if key_available {
            SubtitleSearchPhase::Idle
        } else {
            SubtitleSearchPhase::KeyMissing
        };
        self.subtitle_search_note = None;
    }

    pub(crate) fn close_subtitle_search(&mut self) {
        self.subtitle_search.open = false;
        self.subtitle_search.phase = SubtitleSearchPhase::Idle;
    }

    pub(crate) fn reset_subtitle_search(&mut self) {
        self.subtitle_search = SubtitleSearchUi::default();
    }

    pub(crate) fn begin_subtitle_search(&mut self, query: String, language: String) {
        self.subtitle_search.query = query;
        self.subtitle_search.language = language;
        self.subtitle_search.phase = SubtitleSearchPhase::Searching;
        self.subtitle_search_note = None;
    }

    pub(crate) fn apply_subtitle_search_results(&mut self, results: Vec<SubtitleSearchResult>) {
        self.subtitle_search.phase = if results.is_empty() {
            SubtitleSearchPhase::Empty
        } else {
            SubtitleSearchPhase::Results(results)
        };
    }

    pub(crate) fn fail_subtitle_search(&mut self, message: String) {
        self.subtitle_search.phase = SubtitleSearchPhase::Failed { message };
    }

    pub(crate) fn begin_subtitle_download(&mut self, file_name: String) {
        self.subtitle_search.phase = SubtitleSearchPhase::Downloading { file_name };
    }

    pub(crate) fn finish_subtitle_download(&mut self, note: String) {
        self.subtitle_search.open = false;
        self.subtitle_search.phase = SubtitleSearchPhase::Idle;
        self.subtitle_search_note = Some(note);
    }

    pub(crate) const fn subtitle_search_results(&self) -> Option<&[SubtitleSearchResult]> {
        match &self.subtitle_search.phase {
            SubtitleSearchPhase::Results(results) => Some(results.as_slice()),
            _ => None,
        }
    }
}
