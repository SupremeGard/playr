use gpui_kit::{App, AppContext as _, Context, Window};

use super::super::app::VistoraView;
use super::super::app_helpers::{chapter_uis, probed_direct_external_reason};
use super::super::app_remux::{EmbeddedOpenArgs, LocalPlaybackSubtitles};
use super::super::navigation::Page;
use super::super::player_shell::{serve_generation_is_current, viewport_fill_height};
use super::super::services::MediaRef;
use super::super::services::library_service::{self, TargetKind};
use super::super::services::playback_decision::assess;
use super::super::services::range_proxy;
use super::super::services::remux_service;
use super::super::services::stream_format_service::{EmbedPlan, file_url_for_path};
use super::routing::unplayed_reason;

impl VistoraView {
    pub(super) fn open_embedded_player(
        &mut self,
        media: &MediaRef,
        target: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.player_ctl.cleanup_tracked_remux();
        self.player_ctl.cancel_pending_serve();
        self.player_ctl.serve_generation = self.player_ctl.serve_generation.saturating_add(1);
        let mut local_direct_generation: Option<u64> = None;
        let mut local_subtitles = LocalPlaybackSubtitles::default();
        if library_service::classify(target) == TargetKind::LocalFile {
            let assessment = assess(target, None);
            match assessment.plan {
                EmbedPlan::RemuxCandidate => {
                    self.start_local_remux(media, target, cx);
                    return;
                }
                EmbedPlan::ExternalOnly | EmbedPlan::Unknown => {
                    let mode = self.settings_ctl.settings.playback_mode;
                    self.show_reason(media, unplayed_reason(&assessment), mode, cx);
                    return;
                }
                EmbedPlan::Direct => {
                    local_direct_generation = Some(self.player_ctl.serve_generation);
                    local_subtitles = self.local_playback_subtitles(media);
                }
            }
        }
        let source_url = if library_service::classify(target) == TargetKind::LocalFile {
            file_url_for_path(target)
        } else {
            target.to_string()
        };
        let args = EmbeddedOpenArgs {
            media,
            source_url: &source_url,
            subtitle_track: local_subtitles.track,
            subtitle_lang: local_subtitles.lang,
            subtitle_error: local_subtitles.error,
            subtitle_temp_path: local_subtitles.temp_path,
        };
        if range_proxy::should_proxy(&source_url) {
            self.prepare_remote_embedded_open(args, None, cx);
        } else {
            self.spawn_open_embedded_player_url(args, window, cx);
        }
        if let Some(generation) = local_direct_generation {
            self.start_local_direct_probe(media, target, generation, cx);
        }
    }

    fn start_local_direct_probe(
        &mut self,
        media: &MediaRef,
        target: &str,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        let media = media.clone();
        let target = target.to_string();
        let path = std::path::PathBuf::from(&target);
        let mode = self.settings_ctl.settings.playback_mode;
        let task = cx.spawn(async move |this, cx| {
            let (probe, chapters) = cx
                .background_spawn(async move {
                    let probe = remux_service::probe_codecs(&path);
                    let chapters = remux_service::probe_chapters(&path);
                    (probe, chapters)
                })
                .await;
            let _ = this.update(cx, move |view, cx| {
                if !serve_generation_is_current(generation, view.player_ctl.serve_generation) {
                    return;
                }
                if let Some(reason) = probed_direct_external_reason(&target, probe.ok().as_ref())
                {
                    tracing::debug!(
                        "probed local file “{}” is not browser-decodable ({target}); showing the fallback offer",
                        media.title
                    );
                    view.show_reason(&media, reason, mode, cx);
                } else if view.player_ctl.ui.can_embed {
                    view.player_ctl.ui.chapters = chapter_uis(chapters);
                    cx.notify();
                }
            });
        });
        task.detach();
    }

    pub(super) fn loaded_resume_position(&self, media: &MediaRef) -> Option<u64> {
        self.profile_ctx()?;
        self.history_ctl
            .resume_position(&media.title, media.episode_label.as_deref())
    }

    pub(crate) fn player_viewport_fill(&self, window: &Window) -> u32 {
        let active = matches!(self.page, Page::Player);
        if !active {
            return viewport_fill_height(false, 0.0);
        }
        let viewport = window.viewport_size();
        let height = if self.player_ctl.player_fullscreen {
            viewport.height.as_f32()
        } else {
            let mut chrome = super::super::theme::HEADER_HEIGHT_REMS;
            if super::super::theme::is_narrow(viewport.width.as_f32()) {
                chrome += super::super::theme::BOTTOM_NAV_HEIGHT_REMS;
            }
            viewport.height.as_f32() - gpui_kit::rems(chrome).to_pixels(window.rem_size()).as_f32()
        };
        viewport_fill_height(active, height)
    }

    pub(crate) fn sync_player_viewport_fill(&mut self, window: &Window, cx: &mut App) {
        let fill = self.player_viewport_fill(window);
        self.player_ctl.backend.set_viewport_fill(fill, cx);
    }

    pub(crate) fn close_player(&mut self, cx: &mut Context<Self>) {
        self.persist_player_volume_muted(cx);
        self.record_session_facts(cx);
        self.teardown_player_session(cx);
    }

    pub(crate) fn teardown_player_session(&mut self, cx: &mut Context<Self>) {
        let served = self
            .player_ctl
            .reset_session(self.settings_ctl.settings.playback_speed);
        if let Some(handle) = served {
            handle.close();
        }
        self.library_ctl.set_duplicate_hash_playback_blocked(false);
        self.player_ctl.cleanup_tracked_remux();
        self.cleanup_tracked_player_assets(cx);
    }
}
