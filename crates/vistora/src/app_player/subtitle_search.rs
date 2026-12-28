use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::{AppContext as _, Context, Window};

use super::super::app::VistoraView;
use super::super::navigation::Page;
use super::super::player_backend::PlayerCapability;
use super::super::services::playback::player_subtitle;
use super::super::services::playback::subtitle_search_service::{
    self, DownloadedSubtitle, SubtitleSearchClient, SubtitleSearchError, SubtitleSearchRequest,
    SubtitleSearchResult,
};
use super::super::state::player_ui_state::SubtitleSearchPhase;

struct SubtitleDownloadFinish {
    generation: u64,
    result: SubtitleSearchResult,
    outcome: Result<DownloadedSubtitle, SubtitleSearchError>,
}

impl VistoraView {
    pub(crate) fn open_player_subtitle_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .player_ctl
            .backend
            .capabilities()
            .supports(PlayerCapability::SubtitleSearch)
            || !self.player_ctl.ui.can_embed
        {
            return;
        }
        self.player_ctl.cancel_subtitle_search();
        let key_available = subtitle_search_service::resolve_api_key(
            self.settings_ctl.settings.opensubtitles_api_key.as_deref(),
        )
        .is_some();
        self.player_ctl.ui.open_subtitle_search(
            self.settings_ctl.settings.subtitle_lang.as_deref(),
            key_available,
        );
        let query = self.player_ctl.ui.subtitle_search.query.clone();
        let language = self.player_ctl.ui.subtitle_search.language.clone();
        if let Some(input) = self.player_ctl.subtitle_search_title_input.clone() {
            input.update(cx, |state, cx| state.set_value(query, window, cx));
        }
        if let Some(input) = self.player_ctl.subtitle_search_language_input.clone() {
            input.update(cx, |state, cx| state.set_value(language, window, cx));
        }
        self.focus_player_subtitle_search_field(window, cx);
        self.sync_player_menu(cx);
        cx.notify();
    }

    pub(crate) fn close_player_subtitle_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.player_ctl.cancel_subtitle_search();
        self.player_ctl.ui.close_subtitle_search();
        self.focus.focus(window, cx);
        self.sync_player_menu(cx);
        cx.notify();
    }

    pub(crate) fn cancel_player_subtitle_search(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.player_ctl.ui.subtitle_search.phase.is_busy()
            || !self.player_ctl.ui.subtitle_search.open
        {
            return;
        }
        self.player_ctl.cancel_subtitle_search();
        self.player_ctl.ui.subtitle_search.phase = SubtitleSearchPhase::Idle;
        self.focus_player_subtitle_search_field(window, cx);
        self.sync_player_menu(cx);
        cx.notify();
    }

    pub(crate) fn reset_player_subtitle_search(&mut self) {
        self.player_ctl.reset_subtitle_search();
    }

    pub(crate) fn start_player_subtitle_search(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.player_ctl.ui.subtitle_search.open {
            return;
        }
        let query = self
            .player_ctl
            .subtitle_search_title_input
            .as_ref()
            .map_or_else(
                || self.player_ctl.ui.subtitle_search.query.clone(),
                |input| input.read(cx).value().trim().to_string(),
            );
        let language = self
            .player_ctl
            .subtitle_search_language_input
            .as_ref()
            .map_or_else(
                || self.player_ctl.ui.subtitle_search.language.clone(),
                |input| input.read(cx).value().trim().to_string(),
            );
        self.player_ctl.ui.subtitle_search.query.clone_from(&query);
        self.player_ctl
            .ui
            .subtitle_search
            .language
            .clone_from(&language);
        let language_filter =
            match SubtitleSearchRequest::new(&query, Some(language.as_str()), None) {
                Ok(request) => request.language,
                Err(error) => {
                    self.player_ctl.ui.fail_subtitle_search(error.to_string());
                    self.sync_player_menu(cx);
                    cx.notify();
                    return;
                }
            };
        let client = match SubtitleSearchClient::from_settings(
            self.settings_ctl.settings.opensubtitles_api_key.as_deref(),
            self.player_ctl.subtitle_search_base_url_override.as_deref(),
        ) {
            Ok(client) => client,
            Err(error) => {
                self.apply_player_subtitle_search_start_error(error, cx);
                return;
            }
        };
        let (generation, cancel) = self.begin_subtitle_search_request();
        self.player_ctl.ui.begin_subtitle_search(query, language);
        let play_target = self
            .player_ctl
            .player_media
            .as_ref()
            .and_then(|media| media.play_target.clone());
        let query_for_task = self.player_ctl.ui.subtitle_search.query.clone();
        let cancel_for_task = Arc::clone(&cancel);
        let task = cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_spawn(async move {
                    let movie_hash =
                        subtitle_search_service::local_media_hash(play_target.as_deref());
                    let request = SubtitleSearchRequest {
                        query: query_for_task,
                        language: language_filter,
                        movie_hash,
                    };
                    client.search(&request, cancel_for_task.as_ref())
                })
                .await;
            let _ = this.update_in(cx, move |view, window, cx| {
                view.finish_player_subtitle_search(generation, outcome, window, cx);
            });
        });
        self.player_ctl.subtitle_search_task = Some(task);
        self.sync_player_menu(cx);
        cx.notify();
    }

    pub(crate) fn download_player_subtitle_result(
        &mut self,
        index: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.player_ctl.ui.subtitle_search.open {
            return;
        }
        let Some(result) = self
            .player_ctl
            .ui
            .subtitle_search_results()
            .and_then(|results| results.get(index))
            .cloned()
        else {
            return;
        };
        let client = match SubtitleSearchClient::from_settings(
            self.settings_ctl.settings.opensubtitles_api_key.as_deref(),
            self.player_ctl.subtitle_search_base_url_override.as_deref(),
        ) {
            Ok(client) => client,
            Err(error) => {
                self.apply_player_subtitle_search_start_error(error, cx);
                return;
            }
        };
        let (generation, cancel) = self.begin_subtitle_search_request();
        self.player_ctl
            .ui
            .begin_subtitle_download(result.file_name.clone());
        let cancel_for_task = Arc::clone(&cancel);
        let result_for_task = result.clone();
        let result_for_finish = result;
        let task = cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_spawn(async move {
                    client.download(&result_for_task, cancel_for_task.as_ref())
                })
                .await;
            let _ = this.update_in(cx, move |view, window, cx| {
                view.finish_player_subtitle_download(
                    SubtitleDownloadFinish {
                        generation,
                        result: result_for_finish,
                        outcome,
                    },
                    window,
                    cx,
                );
            });
        });
        self.player_ctl.subtitle_search_task = Some(task);
        self.sync_player_menu(cx);
        cx.notify();
    }

    pub(crate) fn open_player_subtitle_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.navigate_to_page(Page::Settings, window, cx);
    }

    fn focus_player_subtitle_search_field(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.player_ctl.ui.subtitle_search.phase.is_key_missing()
            && let Some(input) = self.player_ctl.subtitle_search_title_input.as_ref()
        {
            let handle = gpui_kit::Focusable::focus_handle(input.read(cx), cx);
            handle.focus(window, cx);
            return;
        }
        self.focus.focus(window, cx);
    }

    fn begin_subtitle_search_request(&mut self) -> (u64, Arc<AtomicBool>) {
        if let Some(cancel) = self.player_ctl.subtitle_search_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        self.player_ctl.subtitle_search_task = None;
        let generation = self.player_ctl.subtitle_search_generation.wrapping_add(1);
        self.player_ctl.subtitle_search_generation = generation;
        let cancel = Arc::new(AtomicBool::new(false));
        self.player_ctl.subtitle_search_cancel = Some(Arc::clone(&cancel));
        (generation, cancel)
    }

    fn apply_player_subtitle_search_start_error(
        &mut self,
        error: SubtitleSearchError,
        cx: &mut Context<Self>,
    ) {
        if matches!(error, SubtitleSearchError::MissingApiKey) {
            self.player_ctl.ui.subtitle_search.phase = SubtitleSearchPhase::KeyMissing;
        } else {
            self.player_ctl.ui.fail_subtitle_search(error.to_string());
        }
        self.sync_player_menu(cx);
        cx.notify();
    }

    fn finish_player_subtitle_search(
        &mut self,
        generation: u64,
        outcome: Result<Vec<SubtitleSearchResult>, SubtitleSearchError>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.player_ctl.subtitle_search_is_current(generation) {
            return;
        }
        self.player_ctl.subtitle_search_cancel = None;
        if !self.player_ctl.ui.subtitle_search.open {
            return;
        }
        match outcome {
            Ok(results) => self.player_ctl.ui.apply_subtitle_search_results(results),
            Err(SubtitleSearchError::NoResults) => {
                self.player_ctl.ui.apply_subtitle_search_results(Vec::new());
            }
            Err(SubtitleSearchError::MissingApiKey) => {
                self.player_ctl.ui.subtitle_search.phase = SubtitleSearchPhase::KeyMissing;
            }
            Err(SubtitleSearchError::Cancelled) => {
                self.player_ctl.ui.subtitle_search.phase = SubtitleSearchPhase::Idle;
            }
            Err(error) => self.player_ctl.ui.fail_subtitle_search(error.to_string()),
        }
        self.sync_player_menu(cx);
        cx.notify();
    }

    fn finish_player_subtitle_download(
        &mut self,
        finish: SubtitleDownloadFinish,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let SubtitleDownloadFinish {
            generation,
            result,
            outcome,
        } = finish;
        if !self.player_ctl.subtitle_search_is_current(generation) {
            if let Ok(downloaded) = outcome {
                player_subtitle::cleanup_player_subtitle_file(&downloaded.path);
            }
            return;
        }
        self.player_ctl.subtitle_search_cancel = None;
        if !self.player_ctl.ui.subtitle_search.open {
            if let Ok(downloaded) = outcome {
                player_subtitle::cleanup_player_subtitle_file(&downloaded.path);
            }
            return;
        }
        let downloaded = match outcome {
            Ok(downloaded) => downloaded,
            Err(SubtitleSearchError::MissingApiKey) => {
                self.player_ctl.ui.subtitle_search.phase = SubtitleSearchPhase::KeyMissing;
                self.sync_player_menu(cx);
                cx.notify();
                return;
            }
            Err(SubtitleSearchError::Cancelled) => {
                self.player_ctl.ui.subtitle_search.phase = SubtitleSearchPhase::Idle;
                self.sync_player_menu(cx);
                cx.notify();
                return;
            }
            Err(error) => {
                self.player_ctl.ui.fail_subtitle_search(error.to_string());
                self.sync_player_menu(cx);
                cx.notify();
                return;
            }
        };
        if self.load_subtitle_path(&downloaded.path, cx) {
            let tracked = self.player_ctl.tracked_player_subtitle_path.as_deref();
            if tracked != Some(downloaded.path.as_path())
                && player_subtitle::is_managed_temp_path(&downloaded.path)
            {
                player_subtitle::cleanup_player_subtitle_file(&downloaded.path);
            }
            let note = format!("Loaded “{}” from OpenSubtitles", result.file_name);
            self.player_ctl.ui.finish_subtitle_download(note.clone());
            self.player_ctl.subtitle_search_task = None;
            self.focus.focus(window, cx);
            self.set_status(note, cx);
        } else {
            let message = self.player_ctl.ui.subtitle_note.clone().unwrap_or_default();
            player_subtitle::cleanup_player_subtitle_file(&downloaded.path);
            self.player_ctl.ui.fail_subtitle_search(message);
        }
        self.sync_player_menu(cx);
        cx.notify();
    }
}
