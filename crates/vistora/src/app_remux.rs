use gpui_kit::{AppContext as _, Context, Window};

mod progressive_control;
mod stream;
#[cfg(feature = "vistora-tests")]
mod test_seam;

use super::app::VistoraView;
use super::app_helpers::{chapter_uis, seeded_player_ui};
use super::navigation::Page;
use super::player_backend::PlayerCapability;
use super::player_shell::serve_generation_is_current;
use super::services::MediaRef;
use super::services::playback_decision::{FallbackReason, PlaybackMode};
use super::services::playback_service::{LiveStatsCell, ServeCloseHandle};
use super::services::player_subtitle::{self, SubtitleDelivery};
use super::services::remux_service;
use super::services::stream_format_service::{self, file_url_for_path};
use super::state::player_ui_state::PlayerUiState;
use super::state::ui_copy::{EXTERNAL_PLAYER_SUFFIX, preparing_for_player_label};

pub(crate) struct EmbeddedOpenArgs<'a> {
    pub(crate) media: &'a MediaRef,
    pub(crate) source_url: &'a str,
    pub(crate) subtitle_track: Option<stream_format_service::SubtitleTrack>,
    pub(crate) subtitle_lang: Option<String>,
    pub(crate) subtitle_error: Option<String>,
    pub(crate) subtitle_temp_path: Option<std::path::PathBuf>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct LocalPlaybackSubtitles {
    pub(crate) track: Option<stream_format_service::SubtitleTrack>,
    pub(crate) lang: Option<String>,
    pub(crate) error: Option<String>,
    pub(crate) temp_path: Option<std::path::PathBuf>,
    pub(crate) playback_path: Option<std::path::PathBuf>,
}

#[derive(Default, Clone)]
pub(crate) struct StreamRemuxSubtitles {
    pub(crate) path: Option<std::path::PathBuf>,
    pub(crate) lang: Option<String>,
    pub(crate) error: Option<String>,
}

pub(crate) struct StreamRemuxJob {
    pub(crate) media: MediaRef,
    pub(crate) input: remux_service::RemuxInput,
    pub(crate) mode: PlaybackMode,
    pub(crate) subtitles: StreamRemuxSubtitles,
}

pub(crate) struct ServedRemuxOpen {
    pub(crate) url: String,
    pub(crate) subtitle_path: Option<std::path::PathBuf>,
    pub(crate) subtitle_lang: Option<String>,
    pub(crate) subtitle_error: Option<String>,
    pub(crate) vpn_protection: Option<super::services::settings_service::VpnProtection>,
    pub(crate) close: ServeCloseHandle,
    pub(crate) live_stats: Option<LiveStatsCell>,
}

struct StreamRemuxCompleted {
    media: MediaRef,
    result: Result<std::path::PathBuf, String>,
    mode: PlaybackMode,
    subtitles: StreamRemuxSubtitles,
}

fn remux_subtitle_track(
    source: Option<std::path::PathBuf>,
    lang: Option<&str>,
    size_percent: u32,
) -> Option<stream_format_service::SubtitleTrack> {
    source.map(|path| {
        stream_format_service::SubtitleTrack::from_path(
            &path,
            lang.map(str::to_string),
            size_percent,
        )
    })
}

fn remux_failure_note(title: &str, error: &str, offer_external: bool) -> String {
    let detail = error.trim();
    match (detail.is_empty(), offer_external) {
        (true, true) => {
            format!("Couldn’t prepare “{title}” for the built-in player. {EXTERNAL_PLAYER_SUFFIX}")
        }
        (true, false) => format!("Couldn’t prepare “{title}” for the built-in player."),
        (false, true) => format!(
            "Couldn’t prepare “{title}” for the built-in player: {detail}. {EXTERNAL_PLAYER_SUFFIX}"
        ),
        (false, false) => format!("Couldn’t prepare “{title}” for the built-in player: {detail}."),
    }
}

fn take_current_prepared_remux(
    view: &VistoraView,
    generation: u64,
    prepared_result: &mut stream::PreparedRemuxGuard,
) -> Option<Result<stream::PreparedRemux, String>> {
    let result = prepared_result.take()?;
    if !serve_generation_is_current(generation, view.player_ctl.serve_generation) {
        stream::cleanup_prepared_remux(result);
        return None;
    }
    Some(result)
}

impl VistoraView {
    fn begin_remux_session(&mut self, media: &MediaRef, cx: &mut Context<Self>) -> u64 {
        self.record_outgoing_session_facts(cx);
        let (served, generation) = self.player_ctl.supersede_previous();
        if let Some(handle) = served {
            handle.close();
        }
        self.player_ctl.cleanup_tracked_remux();
        self.present_remux_pending(media, cx);
        generation
    }

    fn close_served_player(&mut self) {
        if let Some(handle) = self.player_ctl.take_served_session() {
            handle.close();
        }
    }

    fn install_remuxed_player_path(&mut self, mp4_path: &std::path::Path) -> String {
        self.player_ctl.cleanup_tracked_remux();
        self.player_ctl.remuxed_player_path = Some(mp4_path.to_path_buf());
        file_url_for_path(&mp4_path.to_string_lossy())
    }

    fn apply_local_remux_chapters(
        &mut self,
        chapters: Vec<remux_service::Chapter>,
        cx: &mut Context<Self>,
    ) {
        if self.player_ctl.ui.can_embed {
            self.player_ctl.ui.chapters = chapter_uis(chapters);
            self.sync_player_menu(cx);
        }
    }

    fn playback_sidecars(media: &MediaRef) -> Vec<std::path::PathBuf> {
        let mut sidecars = media.subtitle_sidecars.clone();
        if let Some(target) = media.play_target.as_deref() {
            for path in player_subtitle::discover_local_sidecars(std::path::Path::new(target)) {
                if !sidecars.contains(&path) {
                    sidecars.push(path);
                }
            }
        }
        sidecars
    }

    pub(crate) fn local_playback_subtitles(&self, media: &MediaRef) -> LocalPlaybackSubtitles {
        let sidecars = Self::playback_sidecars(media);
        let delivery = if self
            .player_ctl
            .backend
            .capabilities()
            .supports(PlayerCapability::DirectSubtitleSources)
        {
            SubtitleDelivery::Direct
        } else {
            SubtitleDelivery::WebVtt
        };
        match player_subtitle::prepare_local_sidecar(
            &sidecars,
            self.settings_ctl.settings.subtitle_lang.as_deref(),
            delivery,
        ) {
            player_subtitle::LocalSidecarOutcome::None => LocalPlaybackSubtitles::default(),
            player_subtitle::LocalSidecarOutcome::Ready {
                playback_path,
                temp_path,
                lang,
            } => {
                let track = stream_format_service::SubtitleTrack::from_path(
                    &playback_path,
                    lang.clone(),
                    self.settings_ctl.settings.subtitle_size,
                );
                LocalPlaybackSubtitles {
                    track: Some(track),
                    lang,
                    error: None,
                    temp_path,
                    playback_path: Some(playback_path),
                }
            }
            player_subtitle::LocalSidecarOutcome::Failed {
                source_path,
                lang,
                error,
            } => {
                tracing::warn!(
                    "local subtitle unavailable for “{}” ({}): {error}",
                    media.title,
                    source_path.display()
                );
                LocalPlaybackSubtitles {
                    track: None,
                    lang,
                    error: Some(format!("{error}; playing without subtitles")),
                    temp_path: None,
                    playback_path: None,
                }
            }
        }
    }

    fn apply_remux_success(
        &mut self,
        media: &MediaRef,
        mp4_path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        tracing::debug!(
            "remuxed local file to {} for “{}”",
            mp4_path.display(),
            media.title
        );
        let source_url = self.install_remuxed_player_path(mp4_path);
        let local_subtitles = self.local_playback_subtitles(media);
        self.spawn_open_embedded_player_url(
            EmbeddedOpenArgs {
                media,
                source_url: &source_url,
                subtitle_track: local_subtitles.track,
                subtitle_lang: local_subtitles.lang,
                subtitle_error: local_subtitles.error,
                subtitle_temp_path: local_subtitles.temp_path,
            },
            window,
            cx,
        );
    }

    pub(super) fn present_remux_pending(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        self.player_ctl.player_media = Some(media.clone());
        self.player_ctl.player_completed = false;
        self.player_ctl.player_session_started_at = None;
        let capabilities = self.player_ctl.backend.capabilities();
        let seeded = seeded_player_ui(
            media,
            &self.settings_ctl.settings,
            self.episode_nav_flags_for(media),
            capabilities,
        );
        self.player_ctl.player_rate = seeded.speed;
        self.player_ctl.ui = PlayerUiState {
            buffering: true,
            subtitle_search_available: capabilities
                .supports(super::player_backend::PlayerCapability::SubtitleSearch),
            media_info_available: capabilities
                .supports(super::player_backend::PlayerCapability::MediaInfo),
            video_adjust_available: capabilities
                .supports(super::player_backend::PlayerCapability::VideoAdjustments),
            audio_capabilities: capabilities.audio(),
            capture_capabilities: capabilities.capture(),
            ..seeded.ui
        };
        self.sync_sleep_timer_view();
        self.refresh_sleep_timer_task(cx);
        self.page = Page::Player;
        self.set_status(preparing_for_player_label(&media.title), cx);
        cx.notify();
    }

    pub(super) fn show_remux_failure(
        &mut self,
        media: &MediaRef,
        error: &str,
        mode: PlaybackMode,
        cx: &mut Context<Self>,
    ) {
        let offer = mode.allows_fallback_offer();
        let note = remux_failure_note(&media.title, error, offer);
        self.show_not_embeddable(media, note, offer, cx);
    }

    pub(crate) fn start_local_remux(
        &mut self,
        media: &MediaRef,
        target: &str,
        cx: &mut Context<Self>,
    ) {
        let generation = self.begin_remux_session(media, cx);
        let cancel = remux_service::RemuxCancel::new();
        self.player_ctl.remux_cancel = Some(cancel.clone());
        let media = media.clone();
        let target = target.to_string();
        let path = std::path::PathBuf::from(&target);
        let mode = self.settings_ctl.settings.playback_mode;
        let task = cx.spawn(async move |this, cx| {
            let outcome = cx
                .background_spawn(async move { stream::prepare_local(path, cancel) })
                .await;
            let stream::LocalPrepareOutcome {
                result,
                chapters,
                unsupported_media,
            } = outcome;
            let mut prepared_result = stream::PreparedRemuxGuard::new(result);
            let updated = this.update_in(cx, move |view, window, cx| {
                let Some(result) =
                    take_current_prepared_remux(view, generation, &mut prepared_result)
                else {
                    return;
                };
                match result {
                    Ok(stream::PreparedRemux::Complete(mp4_path)) => {
                        view.apply_remux_success(&media, &mp4_path, window, cx);
                        view.apply_local_remux_chapters(chapters, cx);
                    }
                    Ok(stream::PreparedRemux::Progressive(mut prepared)) => {
                        let local_subtitles = view.local_playback_subtitles(&media);
                        let subtitles = progressive_control::apply_local_progressive_subtitles(
                            &mut prepared,
                            local_subtitles,
                        );
                        view.finish_progressive_stream(
                            progressive_control::ProgressiveReady {
                                prepared: *prepared,
                                media,
                                mode,
                                subtitles,
                            },
                            window,
                            cx,
                        );
                        view.apply_local_remux_chapters(chapters, cx);
                    }
                    Err(error) => {
                        view.player_ctl.remux_cancel = None;
                        tracing::warn!(
                            "local remux failed for “{}” ({target}): {error}",
                            media.title
                        );
                        if unsupported_media {
                            view.show_reason(&media, FallbackReason::UnsupportedMedia, mode, cx);
                        } else {
                            view.show_remux_failure(&media, &error, mode, cx);
                        }
                    }
                }
            });
            if updated.is_err() {
                tracing::debug!("local remux completion ignored: view closed");
            }
        });
        task.detach();
    }
}

#[cfg(all(test, feature = "vistora-tests"))]
mod tests {
    use std::path::Path;

    use gpui_kit::{AppContext as _, TestAppContext};

    use super::super::app_profiles::test_support::open_shell;
    use super::super::services::playback_decision::PlaybackMode;
    use super::super::services::{MediaKind, MediaRef, player_subtitle, remux_service};
    use super::StreamRemuxSubtitles;
    use super::progressive_control::{
        apply_local_progressive_subtitles, scripted_progressive_ready,
    };

    #[gpui_kit::test]
    fn complete_local_remux_applies_selected_sidecar_and_teardown_cleans_temp(
        cx: &mut TestAppContext,
    ) {
        let harness = open_shell(cx);
        let media_dir = tempfile::tempdir().expect("media tempdir");
        let english = media_dir.path().join("remux.en.srt");
        let french = media_dir.path().join("remux.fr.srt");
        std::fs::write(&english, "1\n00:00:01,000 --> 00:00:02,000\nHello\n")
            .expect("write English sidecar");
        std::fs::write(&french, "1\n00:00:03,000 --> 00:00:04,000\nBonjour\n")
            .expect("write French sidecar");
        let media = MediaRef {
            id: "local-remux-subtitles".to_string(),
            title: "Local Remux Subtitles".to_string(),
            kind: MediaKind::Movie,
            subtitle_sidecars: vec![english, french],
            ..MediaRef::default()
        };
        let remux_dir = remux_service::create_remux_dir().expect("create remux dir");
        let mp4_path =
            remux_service::remux_output_path(Path::new("/films/local-remux.mkv"), &remux_dir);
        std::fs::write(&mp4_path, b"remuxed").expect("write remux output");
        cx.update(|cx| {
            harness.view.update(cx, |view, _| {
                view.settings_ctl.settings.subtitle_lang = Some("fr".to_string());
                view.settings_ctl.settings.subtitle_size = 150;
            });
        });
        let temp_path = cx
            .update_window(harness.handle.into(), |_, window, cx| {
                harness.view.update(cx, |view, cx| {
                    view.apply_remux_success(&media, &mp4_path, window, cx);
                    assert!(
                        view.player_ctl.ui.subtitle_available,
                        "complete remux open seeds subtitle availability"
                    );
                    assert_eq!(
                        view.player_ctl.ui.subtitle_size_percent, 150,
                        "complete remux open seeds subtitle size"
                    );
                    assert_eq!(
                        view.player_ctl.remuxed_player_path.as_deref(),
                        Some(mp4_path.as_path()),
                        "complete remux output remains tracked"
                    );
                    let temp_path = view
                        .player_ctl
                        .tracked_player_subtitle_path
                        .as_ref()
                        .expect("selected remux sidecar temp is tracked")
                        .clone();
                    assert!(
                        player_subtitle::is_managed_temp_path(&temp_path),
                        "remux subtitle temp is managed: {}",
                        temp_path.display()
                    );
                    assert_eq!(
                        std::fs::read_to_string(&temp_path).expect("read remux subtitle temp"),
                        "WEBVTT\n\n00:00:03.000 --> 00:00:04.000\nBonjour\n"
                    );
                    temp_path
                })
            })
            .expect("complete remux open update failed");
        cx.update(|cx| {
            harness
                .view
                .update(cx, crate::app::VistoraView::teardown_player_session);
        });
        cx.run_until_parked();
        assert!(
            !temp_path.exists(),
            "teardown removes the tracked complete-remux subtitle temp"
        );
        assert!(
            !mp4_path.exists() && !remux_dir.exists(),
            "teardown removes the tracked complete-remux output"
        );
    }

    #[gpui_kit::test]
    fn local_progressive_remux_applies_selected_sidecar_and_teardown_cleans_temp(
        cx: &mut TestAppContext,
    ) {
        let harness = open_shell(cx);
        let media_dir = tempfile::tempdir().expect("media tempdir");
        let english = media_dir.path().join("progressive.en.srt");
        let french = media_dir.path().join("progressive.fr.srt");
        std::fs::write(&english, "1\n00:00:01,000 --> 00:00:02,000\nHello\n")
            .expect("write English sidecar");
        std::fs::write(&french, "1\n00:00:03,000 --> 00:00:04,000\nBonjour\n")
            .expect("write French sidecar");
        let media = MediaRef {
            id: "local-progressive-subtitles".to_string(),
            title: "Local Progressive Subtitles".to_string(),
            kind: MediaKind::Movie,
            subtitle_sidecars: vec![english, french],
            ..MediaRef::default()
        };
        let mut ready = scripted_progressive_ready(
            media.clone(),
            PlaybackMode::IntegratedFallback,
            StreamRemuxSubtitles::default(),
        );
        assert!(
            ready.prepared.local_subtitle_temp.is_none(),
            "scripted progressive ready starts without a local subtitle temp"
        );
        cx.update(|cx| {
            harness.view.update(cx, |view, _| {
                view.settings_ctl.settings.subtitle_lang = Some("fr".to_string());
                view.settings_ctl.settings.subtitle_size = 150;
                let local = view.local_playback_subtitles(&media);
                assert!(
                    local.track.is_some(),
                    "local sidecar helper builds the track"
                );
                let subtitles = apply_local_progressive_subtitles(&mut ready.prepared, local);
                assert_eq!(
                    ready.prepared.subtitle_source, ready.prepared.local_subtitle_temp,
                    "local progressive ready stores the temp in subtitle_source and local_subtitle_temp"
                );
                assert_eq!(subtitles.lang.as_deref(), Some("fr"));
                assert!(subtitles.error.is_none());
                assert!(subtitles.path.is_none());
                ready.subtitles = subtitles;
            });
        });
        let temp_path = ready
            .prepared
            .local_subtitle_temp
            .clone()
            .expect("local progressive ready stores a managed subtitle temp");
        assert!(
            player_subtitle::is_managed_temp_path(&temp_path),
            "local progressive subtitle temp is managed: {}",
            temp_path.display()
        );
        assert_eq!(
            std::fs::read_to_string(&temp_path).expect("read progressive subtitle temp"),
            "WEBVTT\n\n00:00:03.000 --> 00:00:04.000\nBonjour\n"
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            harness.view.update(cx, |view, cx| {
                view.finish_progressive_stream(ready, window, cx);
                assert!(
                    view.player_ctl.ui.subtitle_available,
                    "progressive open seeds subtitle availability"
                );
                assert_eq!(
                    view.player_ctl.ui.subtitle_size_percent, 150,
                    "progressive open seeds subtitle size"
                );
                assert_eq!(
                    view.player_ctl.tracked_player_subtitle_path.as_deref(),
                    Some(temp_path.as_path()),
                    "progressive open hands the local temp to shell tracking"
                );
            });
        })
        .expect("local progressive finish update failed");
        cx.update(|cx| {
            harness
                .view
                .update(cx, crate::app::VistoraView::teardown_player_session);
        });
        cx.run_until_parked();
        assert!(
            !temp_path.exists(),
            "teardown removes the tracked progressive subtitle temp"
        );
    }

    #[gpui_kit::test]
    fn local_progressive_remux_failure_keeps_language_and_error_without_track(
        cx: &mut TestAppContext,
    ) {
        let harness = open_shell(cx);
        let media_dir = tempfile::tempdir().expect("media tempdir");
        let missing = media_dir.path().join("progressive.en.srt");
        let media = MediaRef {
            id: "local-progressive-missing-subtitle".to_string(),
            title: "Local Progressive Missing Subtitle".to_string(),
            kind: MediaKind::Movie,
            subtitle_sidecars: vec![missing],
            ..MediaRef::default()
        };
        let mut ready = scripted_progressive_ready(
            media.clone(),
            PlaybackMode::IntegratedFallback,
            StreamRemuxSubtitles::default(),
        );
        cx.update(|cx| {
            harness.view.update(cx, |view, _| {
                view.settings_ctl.settings.subtitle_lang = Some("en".to_string());
                let local = view.local_playback_subtitles(&media);
                assert!(local.track.is_none());
                assert!(local.temp_path.is_none());
                let subtitles = apply_local_progressive_subtitles(&mut ready.prepared, local);
                assert!(ready.prepared.subtitle_source.is_none());
                assert!(ready.prepared.local_subtitle_temp.is_none());
                assert_eq!(subtitles.lang.as_deref(), Some("en"));
                let error = subtitles.error.as_deref().expect("subtitle error carried");
                assert!(error.contains("could not read subtitle"), "{error}");
                assert!(error.ends_with("; playing without subtitles"), "{error}");
                ready.subtitles = subtitles;
            });
        });
        cx.update_window(harness.handle.into(), |_, window, cx| {
            harness.view.update(cx, |view, cx| {
                view.finish_progressive_stream(ready, window, cx);
                assert!(
                    !view.player_ctl.ui.subtitle_available,
                    "failed local progressive sidecar leaves no subtitle track"
                );
                assert!(
                    view.player_ctl.tracked_player_subtitle_path.is_none(),
                    "failed local progressive sidecar tracks no temp"
                );
                let note = view
                    .player_ctl
                    .ui
                    .subtitle_note
                    .as_deref()
                    .expect("failed progressive open records subtitle note");
                assert!(note.ends_with("; playing without subtitles"), "{note}");
            });
        })
        .expect("failed local progressive finish update failed");
        cx.update(|cx| {
            harness
                .view
                .update(cx, crate::app::VistoraView::teardown_player_session);
        });
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn stream_progressive_remux_keeps_local_subtitle_temp_none_and_remux_cleanup(
        cx: &mut TestAppContext,
    ) {
        let harness = open_shell(cx);
        let mut ready = scripted_progressive_ready(
            MediaRef::default(),
            PlaybackMode::IntegratedFallback,
            StreamRemuxSubtitles {
                path: None,
                lang: Some("en".to_string()),
                error: None,
            },
        );
        let remux_dir = remux_service::create_remux_dir().expect("create remux dir");
        let placeholder =
            remux_service::remux_output_path(Path::new("/films/stream-remux.mkv"), &remux_dir);
        std::fs::write(&placeholder, b"placeholder").expect("write placeholder");
        let source_dir = tempfile::tempdir().expect("subtitle source dir");
        let source = source_dir.path().join("stream.en.srt");
        std::fs::write(&source, b"1\n00:00:01,000 --> 00:00:02,000\nHi\n")
            .expect("write subtitle source");
        let copied =
            remux_service::copy_remux_subtitle(&placeholder, &source).expect("copy remux subtitle");
        ready.prepared.cleanup_path = Some(placeholder.clone());
        ready.prepared.subtitle_source = Some(copied.clone());
        assert!(
            ready.prepared.local_subtitle_temp.is_none(),
            "served or remote progressive preparation owns no local subtitle temp"
        );
        cx.update_window(harness.handle.into(), |_, window, cx| {
            harness.view.update(cx, |view, cx| {
                view.finish_progressive_stream(ready, window, cx);
                assert!(
                    view.player_ctl.ui.subtitle_available,
                    "stream progressive keeps its copied subtitle track"
                );
                assert!(
                    view.player_ctl.tracked_player_subtitle_path.is_none(),
                    "stream progressive subtitle stays owned by remux cleanup"
                );
                assert_eq!(
                    view.player_ctl.remuxed_player_path.as_deref(),
                    Some(placeholder.as_path()),
                    "stream progressive remux path remains tracked"
                );
                view.teardown_player_session(cx);
                assert!(
                    !copied.exists() && !placeholder.exists() && !remux_dir.exists(),
                    "stream progressive teardown removes the copied subtitle with the remux output"
                );
            });
        })
        .expect("stream progressive finish update failed");
        cx.run_until_parked();
    }
}

#[cfg(test)]
mod remux_helper_tests {
    use std::path::PathBuf;

    use super::{remux_failure_note, remux_subtitle_track};
    use crate::services::stream_format_service::SubtitleTrack;

    #[test]
    fn remux_failure_note_trims_detail_and_appends_offer_suffix() {
        assert_eq!(
            remux_failure_note("Arrival", "  \n", true),
            "Couldn’t prepare “Arrival” for the built-in player. Open it in your external player instead."
        );
        assert_eq!(
            remux_failure_note("Arrival", "", false),
            "Couldn’t prepare “Arrival” for the built-in player."
        );
        assert_eq!(
            remux_failure_note("Arrival", " ffmpeg failed ", true),
            "Couldn’t prepare “Arrival” for the built-in player: ffmpeg failed. Open it in your external player instead."
        );
        assert_eq!(
            remux_failure_note("Arrival", "ffmpeg failed", false),
            "Couldn’t prepare “Arrival” for the built-in player: ffmpeg failed."
        );
    }

    #[test]
    fn remux_subtitle_track_builds_track_only_for_a_source_path() {
        assert!(remux_subtitle_track(None, Some("en"), 150).is_none());
        let track =
            remux_subtitle_track(Some(PathBuf::from("/films/remux.en.srt")), Some("fr"), 150)
                .expect("subtitle source builds a track");
        assert_eq!(
            track,
            SubtitleTrack {
                src: "file:///films/remux.en.srt".to_string(),
                lang: Some("fr".to_string()),
                label: Some("fr".to_string()),
                size_percent: 150,
            }
        );
        let untagged = remux_subtitle_track(Some(PathBuf::from("/films/remux.srt")), None, 110)
            .expect("untagged subtitle source builds a track");
        assert_eq!(untagged.lang, None);
        assert_eq!(untagged.label, None);
        assert_eq!(untagged.size_percent, 110);
    }
}
