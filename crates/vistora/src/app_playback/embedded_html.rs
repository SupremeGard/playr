use std::path::{Path, PathBuf};

use gpui_kit::{AppContext as _, Context, Window};

use super::super::app::VistoraView;
use super::super::app_helpers::{is_same_play_request, seeded_player_ui};
use super::super::app_remux::EmbeddedOpenArgs;
use super::super::navigation::Page;
use super::super::player_backend::{
    PlayerCapability, SurfaceKind, SurfaceOpenOutcome, SurfaceOpenRequest, SurfaceSource,
};
use super::super::player_shell::serve_generation_is_current;
use super::super::services::MediaRef;
use super::super::services::history_service::is_resumable_position;
use super::super::services::playback_decision::{FallbackReason, PlaybackMode};
use super::super::services::player_html::{
    self, cleanup_player_html_file, player_html_path, write_player_html,
};
use super::super::services::player_subtitle;
use super::super::services::player_subtitle::cleanup_player_subtitle_file;
use super::super::services::stream_format_service::{self, SubtitleTrack, file_url_for_path};
use super::super::state::player_ui_state::PlayerUiState;

struct EmbeddedOpenRequest {
    media: MediaRef,
    subtitle_lang: Option<String>,
    subtitle_error: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct EmbeddedOpenSeed {
    pub(super) audio_seed_pending: bool,
    pub(super) speed: f32,
}

struct EmbeddedOpenCompletion {
    generation: u64,
    request: EmbeddedOpenRequest,
    audio_seed_pending: bool,
    speed: f32,
    html_path: PathBuf,
    write_error: Option<String>,
}

struct EmbeddedDirectOpen {
    generation: u64,
    request: EmbeddedOpenRequest,
    source_url: String,
    subtitle_url: Option<String>,
    audio_seed_pending: bool,
    speed: f32,
}

struct EmbeddedOpenTail {
    request: EmbeddedOpenRequest,
    audio_seed_pending: bool,
    speed: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EmbeddedOpenDisposition {
    StaleCleanup,
    StaleNothingToClean,
    ShowError,
    Open,
}

pub(super) const fn embedded_open_disposition(
    captured_generation: u64,
    current_generation: u64,
    write_failed: bool,
) -> EmbeddedOpenDisposition {
    if !serve_generation_is_current(captured_generation, current_generation) {
        if write_failed {
            EmbeddedOpenDisposition::StaleNothingToClean
        } else {
            EmbeddedOpenDisposition::StaleCleanup
        }
    } else if write_failed {
        EmbeddedOpenDisposition::ShowError
    } else {
        EmbeddedOpenDisposition::Open
    }
}

impl VistoraView {
    pub(crate) fn spawn_open_embedded_player_url(
        &mut self,
        args: EmbeddedOpenArgs<'_>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let seed = self.seed_embedded_open(&args, cx);
        self.spawn_open_embedded_player_url_after_seed(args, seed, cx);
    }

    pub(super) fn seed_embedded_open(
        &mut self,
        args: &EmbeddedOpenArgs<'_>,
        cx: &mut Context<Self>,
    ) -> EmbeddedOpenSeed {
        let (audio_seed_pending, speed) = self.seed_embedded_player_ui(
            args.media,
            args.subtitle_track.as_ref(),
            args.subtitle_error.as_ref(),
            cx,
        );
        self.page = Page::Player;
        self.sync_player_menu(cx);
        cx.notify();
        EmbeddedOpenSeed {
            audio_seed_pending,
            speed,
        }
    }

    pub(super) fn spawn_open_embedded_player_url_after_seed(
        &mut self,
        args: EmbeddedOpenArgs<'_>,
        open_seed: EmbeddedOpenSeed,
        cx: &mut Context<Self>,
    ) {
        let generation = self.player_ctl.serve_generation;
        let request = EmbeddedOpenRequest {
            media: args.media.clone(),
            subtitle_lang: args.subtitle_lang,
            subtitle_error: args.subtitle_error,
        };
        self.replace_tracked_player_subtitle(args.subtitle_temp_path, cx);
        let audio_seed_pending = open_seed.audio_seed_pending;
        let playback_rate = open_seed.speed;
        if self.player_ctl.backend.capabilities().surface == SurfaceKind::DirectMedia {
            Self::spawn_direct_media_open(
                EmbeddedDirectOpen {
                    generation,
                    request,
                    source_url: args.source_url.to_string(),
                    subtitle_url: args.subtitle_track.as_ref().map(|track| track.src.clone()),
                    audio_seed_pending,
                    speed: playback_rate,
                },
                cx,
            );
            return;
        }
        let html = stream_format_service::build_embed_html_with_subtitles(
            &args.media.title,
            args.source_url,
            stream_format_service::mime_for(args.source_url),
            args.subtitle_track.as_ref(),
        );
        let html_path = player_html_path();
        let write_path = html_path.clone();
        let task = cx.spawn(async move |this, cx| {
            let write_error = cx
                .background_spawn(async move {
                    #[cfg(feature = "vistora-tests")]
                    if let Some(error) = super::embedded_html_test_hook::write_error_override() {
                        return Some(error);
                    }
                    match write_player_html(&write_path, &html) {
                        Ok(()) => None,
                        Err(error) => Some(error.to_string()),
                    }
                })
                .await;
            let failed_for_update = write_error.clone();
            let path_for_update = html_path.clone();
            let updated = this.update_in(cx, move |view, window, cx| {
                view.finish_embedded_open(
                    EmbeddedOpenCompletion {
                        generation,
                        request,
                        audio_seed_pending,
                        speed: playback_rate,
                        html_path: path_for_update,
                        write_error: failed_for_update,
                    },
                    window,
                    cx,
                );
            });
            if updated.is_err() && write_error.is_none() {
                cx.background_spawn(async move { cleanup_player_html_file(&html_path) })
                    .await;
            }
        });
        task.detach();
    }

    fn spawn_direct_media_open(direct: EmbeddedDirectOpen, cx: &mut Context<Self>) {
        let task = cx.spawn(async move |this, cx| {
            let updated = this.update_in(cx, move |view, window, cx| {
                view.finish_direct_media_open(direct, window, cx);
            });
            if updated.is_err() {
                tracing::debug!("direct media open completion ignored because the view closed");
            }
        });
        task.detach();
    }

    fn finish_direct_media_open(
        &mut self,
        direct: EmbeddedDirectOpen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let EmbeddedDirectOpen {
            generation,
            request,
            source_url,
            subtitle_url,
            audio_seed_pending,
            speed,
        } = direct;
        if !serve_generation_is_current(generation, self.player_ctl.serve_generation) {
            return;
        }
        let source = SurfaceSource::Media {
            url: &source_url,
            subtitle_url: subtitle_url.as_deref(),
        };
        if !self.ensure_embedded_webview(&request.media, source, window, cx) {
            return;
        }
        self.set_preview_source(&source_url, cx);
        self.finish_embedded_open_tail(
            EmbeddedOpenTail {
                request,
                audio_seed_pending,
                speed,
            },
            window,
            cx,
        );
    }

    fn finish_embedded_open(
        &mut self,
        completion: EmbeddedOpenCompletion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let EmbeddedOpenCompletion {
            generation,
            request,
            audio_seed_pending,
            speed,
            html_path,
            write_error,
        } = completion;
        match embedded_open_disposition(
            generation,
            self.player_ctl.serve_generation,
            write_error.is_some(),
        ) {
            EmbeddedOpenDisposition::StaleCleanup => {
                Self::spawn_player_html_cleanup(html_path, cx);
                return;
            }
            EmbeddedOpenDisposition::StaleNothingToClean => return,
            EmbeddedOpenDisposition::ShowError => {
                if let Some(error) = write_error {
                    self.fail_embedded_html_prepare(&error, cx);
                }
                return;
            }
            EmbeddedOpenDisposition::Open => {}
        }
        let file_url = file_url_for_path(&html_path.to_string_lossy());
        if !self.ensure_embedded_webview(
            &request.media,
            SurfaceSource::HtmlPage { url: &file_url },
            window,
            cx,
        ) {
            Self::spawn_player_html_cleanup(html_path, cx);
            return;
        }
        if let Some(previous) = self.player_ctl.tracked_player_html_path.replace(html_path)
            && player_html::is_managed_temp_path(&previous)
        {
            Self::spawn_player_html_cleanup(previous, cx);
        }
        self.finish_embedded_open_tail(
            EmbeddedOpenTail {
                request,
                audio_seed_pending,
                speed,
            },
            window,
            cx,
        );
    }

    fn finish_embedded_open_tail(
        &mut self,
        tail: EmbeddedOpenTail,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let EmbeddedOpenTail {
            request,
            audio_seed_pending,
            speed,
        } = tail;
        let pending_resume = self.embedded_pending_resume(&request.media);
        self.player_ctl.finish_embedded_start(
            audio_seed_pending,
            request.subtitle_lang,
            speed,
            pending_resume,
        );
        if let Some(note) = &request.subtitle_error {
            tracing::warn!(
                "subtitles unavailable for “{}”: {note}",
                request.media.title
            );
            self.set_status_error(format!("Subtitles unavailable: {note}"), cx);
        }
        if !self.header_search_focused(window, cx) {
            self.focus.focus(window, cx);
        }
        self.maybe_spawn_episode_nav_flag_resolve(cx);
        self.start_player_polling(cx);
        self.start_player_ipc_task(cx);
        self.sync_player_menu(cx);
        cx.notify();
    }

    pub(super) fn fail_embedded_html_prepare(&mut self, error: &str, cx: &mut Context<Self>) {
        let message = format!("Couldn’t prepare embedded player: {error}");
        self.player_ctl.cancel_pending_serve();
        self.player_ctl.serve_generation = self.player_ctl.serve_generation.saturating_add(1);
        if let Some(handle) = self.player_ctl.served_player.take() {
            handle.close();
        }
        self.player_ctl.served_live_stats = None;
        self.player_ctl.terminate_embedded_session();
        self.player_ctl.clear_sleep_timer();
        self.player_ctl.cleanup_tracked_remux();
        self.cleanup_tracked_player_assets(cx);
        self.library_ctl.set_duplicate_hash_playback_blocked(false);
        self.player_ctl.player_completed = false;
        self.player_ctl.player_session_started_at = None;
        self.player_ctl.pending_resume_secs = None;
        self.player_ctl.ui.buffering = false;
        self.player_ctl.ui.error_note = Some(message.clone());
        self.player_ctl.ui.close_menus();
        self.sync_player_menu(cx);
        self.set_status_error(message, cx);
        cx.notify();
    }

    fn ensure_embedded_webview(
        &mut self,
        media: &MediaRef,
        source: SurfaceSource<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.player_ctl.backend.is_mounted() {
            #[cfg(feature = "vistora-tests")]
            if super::embedded_html_test_hook::webview_ok_override() {
                tracing::info!("embedded WebView test seam: fresh build accepted");
                self.player_ctl.backend.test_set_build_outcome(
                    super::super::services::diagnostics_service::WebViewBuildOutcome::BuiltOk,
                );
                self.library_ctl.set_duplicate_hash_playback_blocked(true);
                return true;
            }
        }
        match self
            .player_ctl
            .backend
            .open_surface(SurfaceOpenRequest { source }, window, cx)
        {
            SurfaceOpenOutcome::Loaded => true,
            SurfaceOpenOutcome::Built => {
                self.player_ctl.note_surface_built();
                self.library_ctl.set_duplicate_hash_playback_blocked(true);
                true
            }
            SurfaceOpenOutcome::Failed { error } => {
                let mode = self.settings_ctl.settings.playback_mode;
                if mode != PlaybackMode::AlwaysExternal {
                    if let Some(handle) = self.player_ctl.served_player.take() {
                        handle.close();
                    }
                    self.player_ctl.served_live_stats = None;
                }
                if mode == PlaybackMode::AlwaysExternal {
                    self.play_external(media, cx);
                } else {
                    self.set_status_error(format!("Embedded player unavailable ({error})"), cx);
                    self.show_reason(media, FallbackReason::DecoderInitFailed, mode, cx);
                    self.cleanup_tracked_player_assets(cx);
                }
                false
            }
        }
    }

    fn seed_embedded_player_ui(
        &mut self,
        media: &MediaRef,
        subtitle_track: Option<&SubtitleTrack>,
        subtitle_error: Option<&String>,
        cx: &mut Context<Self>,
    ) -> (bool, f32) {
        self.record_outgoing_session_facts(cx);
        self.persist_player_volume_muted(cx);
        self.dispose_superseded_served_session(media);
        self.player_ctl.terminate_embedded_session();
        self.library_ctl.set_duplicate_hash_playback_blocked(false);
        self.player_ctl.player_completed = false;
        self.player_ctl.player_session_started_at = None;
        self.player_ctl.up_next_pending = None;
        self.player_ctl.pending_resume_secs = None;
        self.player_ctl.player_subtitle_lang = None;
        self.player_ctl.player_subtitle_explicit = false;
        self.player_ctl.player_prefs_apply_stage = 0;
        self.player_ctl.player_audio_track_seed_pending = false;
        self.player_ctl.last_seek_preview = None;
        self.player_ctl.speed_hold.clear();
        self.player_ctl.player_media = Some(media.clone());
        let subtitle_available = subtitle_track.is_some();
        let capabilities = self.player_ctl.backend.capabilities();
        let seeded = seeded_player_ui(
            media,
            &self.settings_ctl.settings,
            self.episode_nav_flags_for(media),
            capabilities,
        );
        let seeded_speed = capabilities.speed_range().clamp(seeded.speed);
        self.player_ctl.ui = PlayerUiState {
            can_embed: true,
            external_allowed: self.settings_ctl.settings.playback_mode
                != PlaybackMode::IntegratedOnly,
            buffering: true,
            speed: seeded_speed,
            subtitle_available,
            subtitle_note: subtitle_error.cloned(),
            subtitle_search_available: capabilities
                .supports(super::super::player_backend::PlayerCapability::SubtitleSearch),
            media_info_available: capabilities
                .supports(super::super::player_backend::PlayerCapability::MediaInfo),
            video_adjust_available: capabilities
                .supports(super::super::player_backend::PlayerCapability::VideoAdjustments),
            transport_capabilities: capabilities.transport(),
            audio_capabilities: capabilities.audio(),
            capture_capabilities: capabilities.capture(),
            ..seeded.ui
        };
        self.sync_sleep_timer_view();
        self.refresh_sleep_timer_task(cx);
        (seeded.audio_track.is_some(), seeded_speed)
    }

    fn dispose_superseded_served_session(&mut self, media: &MediaRef) {
        let belongs_to_current_pending_serve = self.player_ctl.player_session_started_at.is_none()
            && self
                .player_ctl
                .player_media
                .as_ref()
                .is_some_and(|current| is_same_play_request(current, media));
        if belongs_to_current_pending_serve {
            return;
        }
        if let Some(handle) = self.player_ctl.served_player.take() {
            handle.close();
            self.player_ctl.served_live_stats = None;
        }
    }

    fn embedded_pending_resume(&self, media: &MediaRef) -> Option<f64> {
        self.loaded_resume_position(media)
            .filter(|secs| is_resumable_position(*secs))
            .and_then(|secs| u32::try_from(secs).ok().map(f64::from))
    }

    pub(crate) fn cleanup_tracked_player_assets(&mut self, cx: &mut Context<Self>) {
        self.cleanup_tracked_player_html(cx);
        self.cleanup_tracked_player_subtitle(cx);
    }

    pub(crate) fn cleanup_tracked_player_html(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.player_ctl.take_tracked_player_html() {
            Self::spawn_player_html_cleanup(path, cx);
        }
    }

    pub(crate) fn cleanup_tracked_player_subtitle(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.player_ctl.take_tracked_player_subtitle() {
            Self::spawn_player_subtitle_cleanup(path, cx);
        }
    }

    fn replace_tracked_player_subtitle(&mut self, next: Option<PathBuf>, cx: &mut Context<Self>) {
        self.cleanup_tracked_player_subtitle(cx);
        self.player_ctl.tracked_player_subtitle_path = next;
    }

    #[must_use]
    pub(crate) fn load_subtitle_path(&mut self, sidecar: &Path, cx: &mut Context<Self>) -> bool {
        let direct = self
            .player_ctl
            .backend
            .capabilities()
            .supports(PlayerCapability::DirectSubtitleSources);
        let loaded = if direct {
            player_subtitle::validate_direct_subtitle(sidecar).map(|path| {
                let tracked = player_subtitle::is_managed_temp_path(&path).then(|| path.clone());
                (path, tracked)
            })
        } else {
            player_subtitle::materialize_player_subtitle(sidecar)
                .map(|path| (path.clone(), Some(path)))
        };
        let (playback_path, temp_path) = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                self.player_ctl.ui.subtitle_note = Some(format!("Couldn’t load subtitle: {error}"));
                self.sync_player_menu(cx);
                cx.notify();
                return false;
            }
        };
        let url = file_url_for_path(&playback_path.to_string_lossy());
        self.replace_tracked_player_subtitle(temp_path, cx);
        self.player_ctl.ui.subtitle_available = true;
        self.player_ctl.ui.subtitles_enabled = true;
        self.player_ctl.ui.subtitle_note = None;
        self.player_ctl
            .backend
            .set_subtitle_source(Some(&url), true, cx);
        self.sync_player_menu(cx);
        cx.notify();
        true
    }

    fn spawn_player_html_cleanup(path: PathBuf, cx: &mut Context<Self>) {
        cx.background_spawn(async move { cleanup_player_html_file(&path) })
            .detach();
    }

    fn spawn_player_subtitle_cleanup(path: PathBuf, cx: &mut Context<Self>) {
        cx.background_spawn(async move { cleanup_player_subtitle_file(&path) })
            .detach();
    }
}
