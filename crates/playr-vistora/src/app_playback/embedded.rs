use gpui_kit::{AppContext as _, Context, Window};

use super::super::app::VistoraView;
use super::super::app_helpers::{ProbedDirectAction, chapter_uis, probed_direct_action};
use super::super::app_remux::{EmbeddedOpenArgs, LocalPlaybackSubtitles};
use super::super::player_shell::serve_generation_is_current;
use super::super::services::MediaRef;
use super::super::services::library_service::{self, TargetKind};
use super::super::services::playback_decision::assess;
use super::super::services::range_proxy;
use super::super::services::remux_service;
use super::super::services::remux_service::progressive::VideoCropInsets;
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
            let target_for_probe = target.clone();
            let (probe, chapters, crop) = cx
                .background_spawn(async move {
                    #[cfg(feature = "vistora-tests")]
                    let probe =
                        super::embedded_html_test_hook::local_direct_probe_override().map_or_else(
                            || remux_service::probe_codecs(&path),
                            Ok,
                        );
                    #[cfg(not(feature = "vistora-tests"))]
                    let probe = remux_service::probe_codecs(&path);
                    let chapters = remux_service::probe_chapters(&path);
                    let crop = if matches!(
                        probed_direct_action(&target_for_probe, probe.as_ref().ok()),
                        ProbedDirectAction::Play
                    ) {
                        let input = remux_service::RemuxInput::Local(path);
                        detect_direct_crop_insets(&input, None)
                    } else {
                        None
                    };
                    (probe, chapters, crop)
                })
                .await;
            let _ = this.update(cx, move |view, cx| {
                if !serve_generation_is_current(generation, view.player_ctl.serve_generation) {
                    return;
                }
                match probed_direct_action(&target, probe.as_ref().ok()) {
                    ProbedDirectAction::Play => {
                        if view.player_ctl.ui.can_embed {
                            view.player_ctl.ui.chapters = chapter_uis(chapters);
                            view.player_ctl.backend.set_video_crop(crop, cx);
                            view.sync_player_menu(cx);
                            cx.notify();
                        }
                    }
                    ProbedDirectAction::Remux => {
                        tracing::debug!(
                            "probed local file “{}” needs remux/progressive transcode ({target})",
                            media.title
                        );
                        view.start_local_remux(&media, &target, cx);
                    }
                    ProbedDirectAction::External(reason) => {
                        tracing::debug!(
                            "probed local file “{}” cannot be remuxed ({target}); showing the fallback offer",
                            media.title
                        );
                        view.show_reason(&media, reason, mode, cx);
                    }
                }
            });
        });
        task.detach();
    }

    pub(super) fn start_direct_crop_probe(
        input: remux_service::RemuxInput,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        let task = cx.spawn(async move |this, cx| {
            let crop = cx
                .background_spawn(async move { detect_direct_crop_insets(&input, None) })
                .await;
            let _ = this.update(cx, move |view, cx| {
                if serve_generation_is_current(generation, view.player_ctl.serve_generation) {
                    view.player_ctl.backend.set_video_crop(crop, cx);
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
        self.sync_player_menu(cx);
    }
}

fn detect_direct_crop_insets(
    input: &remux_service::RemuxInput,
    cancel: Option<&remux_service::RemuxCancel>,
) -> Option<VideoCropInsets> {
    let metadata = remux_service::probe_stream_metadata(input, cancel);
    let crop = remux_service::progressive::detect_baked_crop(input, &metadata, cancel)?;
    VideoCropInsets::from_crop(crop, metadata.width?, metadata.height?)
}

pub(super) fn is_loopback_http_url(source_url: &str) -> bool {
    let Some(rest) = source_url
        .strip_prefix("http://")
        .or_else(|| source_url.strip_prefix("https://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.strip_prefix('[').map_or_else(
        || {
            authority
                .rsplit_once(':')
                .filter(|(_, port)| {
                    !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit())
                })
                .map_or(authority, |(host, _)| host)
        },
        |bracketed| bracketed.split(']').next().unwrap_or_default(),
    );
    matches!(
        host.to_ascii_lowercase().as_str(),
        "127.0.0.1" | "localhost" | "::1"
    )
}
