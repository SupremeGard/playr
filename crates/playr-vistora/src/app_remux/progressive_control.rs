use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::player_backend::ProgressiveSourceLoad;
use super::super::player_shell::serve_generation_is_current;
use super::super::services::MediaRef;
use super::super::services::playback_decision::PlaybackMode;
use super::super::services::range_proxy::RangeProxySession;
use super::super::services::remux_service;
use super::super::services::remux_service::progressive::{
    self, ProgressiveEvent, ProgressiveOptions, ProgressivePlan, ProgressiveSeekPlan,
    ProgressiveSession, ProgressiveTimeline,
};
use super::super::services::stream_format_service;
use super::{EmbeddedOpenArgs, LocalPlaybackSubtitles, StreamRemuxSubtitles};

pub(super) struct PreparedProgressive {
    pub(super) session: ProgressiveSession,
    pub(super) events: gpui_kit::base::async_util::Receiver<ProgressiveEvent>,
    pub(super) url: String,
    pub(super) cleanup_path: Option<std::path::PathBuf>,
    pub(super) subtitle_source: Option<std::path::PathBuf>,
    pub(super) local_subtitle_temp: Option<std::path::PathBuf>,
    pub(super) subtitle_error: Option<String>,
    pub(super) input: remux_service::RemuxInput,
    pub(super) plan: ProgressivePlan,
    pub(super) options: ProgressiveOptions,
    pub(super) metadata: remux_service::StreamMetadata,
    pub(super) source_proxy: Option<RangeProxySession>,
}

pub(super) fn apply_local_progressive_subtitles(
    prepared: &mut PreparedProgressive,
    local: LocalPlaybackSubtitles,
) -> StreamRemuxSubtitles {
    if let Some(playback_path) = local.playback_path {
        prepared.subtitle_source = Some(playback_path);
    }
    if let Some(temp_path) = local.temp_path {
        prepared.local_subtitle_temp = Some(temp_path);
    }
    StreamRemuxSubtitles {
        path: None,
        lang: local.lang,
        error: local.error,
    }
}

pub(super) struct ProgressiveReady {
    pub(super) prepared: PreparedProgressive,
    pub(super) media: MediaRef,
    pub(super) mode: PlaybackMode,
    pub(super) subtitles: StreamRemuxSubtitles,
}

#[cfg(feature = "vistora-tests")]
pub(super) fn scripted_progressive_ready(
    media: MediaRef,
    mode: PlaybackMode,
    subtitles: StreamRemuxSubtitles,
) -> ProgressiveReady {
    let progressive::ScriptedProgressive {
        session,
        input,
        plan,
        options,
        metadata,
    } = progressive::scripted_progressive();
    let (events_tx, events) = gpui_kit::base::async_util::unbounded::<ProgressiveEvent>();
    drop(events_tx);
    let url = session.url().to_string();
    ProgressiveReady {
        prepared: PreparedProgressive {
            session,
            events,
            url,
            cleanup_path: None,
            subtitle_source: None,
            local_subtitle_temp: None,
            subtitle_error: None,
            input,
            plan,
            options,
            metadata,
            source_proxy: None,
        },
        media,
        mode,
        subtitles,
    }
}

struct ProgressiveMonitor {
    events: gpui_kit::base::async_util::Receiver<ProgressiveEvent>,
    serve_generation: u64,
    seek_generation: u64,
    media: MediaRef,
    mode: PlaybackMode,
}

impl VistoraView {
    pub(super) fn finish_progressive_stream(
        &mut self,
        ready: ProgressiveReady,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ProgressiveReady {
            prepared,
            media,
            mode,
            subtitles,
        } = ready;
        let PreparedProgressive {
            session,
            events,
            url,
            cleanup_path,
            subtitle_source,
            local_subtitle_temp,
            subtitle_error,
            input,
            plan,
            options,
            metadata,
            source_proxy,
        } = prepared;
        let duration = metadata.known_duration_secs().unwrap_or(0.0);
        let backend = session.backend();
        let timeline = ProgressiveTimeline::new(input, plan, options, backend, metadata);
        tracing::debug!(
            "progressive timeline duration={} fps={:?} size={:?}x{:?} hdr={}",
            timeline.duration_secs,
            timeline.metadata.source_fps(),
            timeline.metadata.width,
            timeline.metadata.height,
            timeline.options.hdr
        );
        let subtitle_error = subtitle_error.or(subtitles.error);
        let subtitle_track = subtitle_source.map(|path| {
            stream_format_service::SubtitleTrack::from_path(
                &path,
                subtitles.lang.clone(),
                self.settings_ctl.settings.subtitle_size,
            )
        });
        self.player_ctl.remuxed_player_path = cleanup_path;
        self.player_ctl.backend.install_progressive_stream(session);
        self.player_ctl.source_proxy = source_proxy;
        self.spawn_open_embedded_player_url(
            EmbeddedOpenArgs {
                media: &media,
                source_url: &url,
                subtitle_track,
                subtitle_lang: subtitles.lang,
                subtitle_error,
                subtitle_temp_path: local_subtitle_temp,
            },
            window,
            cx,
        );
        self.player_ctl
            .backend
            .install_progressive_timeline(timeline);
        if duration > 0.0 && self.player_ctl.ui.can_embed {
            self.player_ctl.ui.duration_secs = duration;
        }
        let serve_generation = self.player_ctl.serve_generation;
        let monitor = spawn_progressive_monitor(
            ProgressiveMonitor {
                events,
                serve_generation,
                seek_generation: 0,
                media,
                mode,
            },
            cx,
        );
        self.player_ctl.progressive_monitor_task = Some(monitor);
    }

    pub(super) fn fail_progressive_stream(
        &mut self,
        media: &MediaRef,
        error: &str,
        mode: PlaybackMode,
        cx: &mut Context<Self>,
    ) {
        if let Some(handle) = self.player_ctl.served_player.take() {
            handle.close();
        }
        self.player_ctl.served_live_stats = None;
        self.player_ctl.cleanup_tracked_remux();
        tracing::warn!("progressive stream failed for “{}”: {error}", media.title);
        self.show_remux_failure(media, error, mode, cx);
    }

    pub(crate) fn seek_progressive_stream(
        &mut self,
        target_secs: f64,
        cx: &mut Context<Self>,
    ) -> bool {
        let was_playing = self.player_ctl.ui.playing;
        let Some(seek_plan) = self.player_ctl.backend.plan_progressive_seek(target_secs) else {
            return false;
        };
        let (target, duration, options, input, plan, backend, seek_generation) = match seek_plan {
            ProgressiveSeekPlan::Ignore => return true,
            ProgressiveSeekPlan::End { duration_secs } => {
                self.finish_progressive_at_end(duration_secs, cx);
                return true;
            }
            ProgressiveSeekPlan::Restart {
                target_secs,
                duration_secs,
                options,
                input,
                plan,
                backend,
                seek_generation,
            } => (
                target_secs,
                duration_secs,
                options,
                input,
                plan,
                backend,
                seek_generation,
            ),
        };
        self.player_ctl.backend.shutdown_progressive_stream();
        self.player_ctl.progressive_monitor_task = None;
        let cancel = remux_service::RemuxCancel::new();
        let (events_tx, events) = gpui_kit::base::async_util::unbounded::<ProgressiveEvent>();
        let session = match progressive::start_progressive_with_backend_sink(
            progressive::ProgressiveStartRequest {
                input,
                plan,
                options,
                cancel: cancel.clone(),
            },
            backend,
            move |event| {
                let _ = events_tx.try_send(event);
            },
        ) {
            Ok(session) => session,
            Err(error) => {
                self.player_ctl.cleanup_tracked_remux();
                let media = self.player_ctl.player_media.clone().unwrap_or_default();
                let mode = self.settings_ctl.settings.playback_mode;
                self.fail_progressive_stream(&media, &error.to_string(), mode, cx);
                return true;
            }
        };
        let url = session.url().to_string();
        self.player_ctl.remux_cancel = Some(cancel);
        self.player_ctl.backend.install_progressive_stream(session);
        self.player_ctl.ui.seek_to(target);
        if duration > 0.0 {
            self.player_ctl.ui.duration_secs = duration;
        }
        self.player_ctl.ui.buffering = true;
        self.player_ctl.ui.playing = was_playing;
        self.player_ctl.ui.error_note = None;
        self.player_ctl.ui.recording.reset();
        self.player_ctl.ui.clear_capture_note();
        self.clear_preview_source(cx);
        self.player_ctl.backend.load_progressive_source(
            ProgressiveSourceLoad {
                url: &url,
                autoplay: was_playing,
                source_token: seek_generation,
            },
            cx,
        );
        let media = self.player_ctl.player_media.clone().unwrap_or_default();
        let mode = self.settings_ctl.settings.playback_mode;
        let serve_generation = self.player_ctl.serve_generation;
        let monitor = spawn_progressive_monitor(
            ProgressiveMonitor {
                events,
                serve_generation,
                seek_generation,
                media,
                mode,
            },
            cx,
        );
        self.player_ctl.progressive_monitor_task = Some(monitor);
        true
    }

    fn finish_progressive_at_end(&mut self, duration: f64, cx: &mut Context<Self>) {
        self.player_ctl.progressive_monitor_task = None;
        self.player_ctl.backend.finish_progressive_at_end();
        self.player_ctl.ui.duration_secs = duration;
        self.player_ctl.ui.position_secs = duration;
        self.player_ctl.ui.playing = false;
        self.player_ctl.ui.buffering = false;
        self.player_ctl.ui.error_note = None;
        self.player_ctl.backend.pause(cx);
    }
}

fn progressive_monitor_is_current(
    view: &VistoraView,
    serve_generation: u64,
    seek_generation: u64,
) -> bool {
    serve_generation_is_current(serve_generation, view.player_ctl.serve_generation)
        && view
            .player_ctl
            .backend
            .progressive_seek_is_current(seek_generation)
}

fn spawn_progressive_monitor(
    monitor: ProgressiveMonitor,
    cx: &mut Context<VistoraView>,
) -> gpui_kit::Task<()> {
    let ProgressiveMonitor {
        events,
        serve_generation,
        seek_generation,
        media,
        mode,
    } = monitor;
    cx.spawn(async move |this, cx| {
        if let Ok(ProgressiveEvent::Failed(message)) = events.recv().await {
            let updated = this.update_in(cx, move |view, _window, cx| {
                if progressive_monitor_is_current(view, serve_generation, seek_generation) {
                    view.fail_progressive_stream(&media, &message, mode, cx);
                }
            });
            if updated.is_err() {
                tracing::debug!("progressive stream failure ignored: view closed");
            }
        }
    })
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "vistora-tests")]
    use gpui_kit::AppContext as _;

    #[cfg(feature = "vistora-tests")]
    use gpui_kit::TestAppContext;

    #[cfg(feature = "vistora-tests")]
    use super::*;

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn progressive_monitor_ignores_stale_failure_and_surfaces_current_failure(
        cx: &mut TestAppContext,
    ) {
        let harness = crate::app_profiles::test_support::open_shell(cx);
        let (session, timeline) = crate::app_playback::test_serve::scripted_progressive_timeline();
        let media = MediaRef {
            title: "Progressive Monitor".to_string(),
            ..MediaRef::default()
        };
        let (stale_tx, stale_rx) = gpui_kit::base::async_util::unbounded::<ProgressiveEvent>();
        let (current_tx, current_rx) = gpui_kit::base::async_util::unbounded::<ProgressiveEvent>();
        cx.update(|cx| {
            harness.view.update(cx, |view, cx| {
                view.player_ctl.serve_generation = 7;
                view.player_ctl
                    .backend
                    .test_install_progressive_stream(session);
                view.player_ctl
                    .backend
                    .test_install_progressive_timeline(timeline);
                let stale_task = spawn_progressive_monitor(
                    ProgressiveMonitor {
                        events: stale_rx,
                        serve_generation: 7,
                        seek_generation: 0,
                        media: media.clone(),
                        mode: PlaybackMode::IntegratedFallback,
                    },
                    cx,
                );
                view.player_ctl.progressive_monitor_task = Some(stale_task);
                view.player_ctl
                    .backend
                    .test_set_progressive_seek_generation(1);
            });
        });
        stale_tx
            .try_send(ProgressiveEvent::Failed("stale failure".to_string()))
            .expect("deliver stale progressive failure");
        cx.run_until_parked();
        cx.update(|cx| {
            let view = harness.view.read(cx);
            assert!(
                view.player_ctl.ui.embed_note.is_none(),
                "stale seek-generation failure must not change the UI"
            );
            assert!(
                view.player_ctl.backend.test_progressive_stream_live(),
                "stale seek-generation failure must not tear down the stream"
            );
            assert!(
                view.player_ctl.backend.test_progressive_timeline_present(),
                "stale seek-generation failure must not clear the timeline"
            );
        });
        cx.update(|cx| {
            harness.view.update(cx, |view, cx| {
                let current_task = spawn_progressive_monitor(
                    ProgressiveMonitor {
                        events: current_rx,
                        serve_generation: 7,
                        seek_generation: 1,
                        media: media.clone(),
                        mode: PlaybackMode::IntegratedFallback,
                    },
                    cx,
                );
                view.player_ctl.progressive_monitor_task = Some(current_task);
            });
        });
        current_tx
            .try_send(ProgressiveEvent::Failed("current failure".to_string()))
            .expect("deliver current progressive failure");
        cx.run_until_parked();
        cx.update(|cx| {
            let view = harness.view.read(cx);
            assert!(
                !view.player_ctl.ui.can_embed,
                "current failure shows the fallback page"
            );
            let note = view.player_ctl.ui.embed_note.as_deref().unwrap_or_default();
            assert!(
                note.contains("current failure"),
                "current failure detail reaches the UI: {note:?}"
            );
            assert!(
                !view.player_ctl.backend.test_progressive_stream_live(),
                "current failure cleans up the progressive stream"
            );
            assert!(
                !view.player_ctl.backend.test_progressive_timeline_present(),
                "current failure clears the progressive timeline"
            );
            assert!(
                view.player_ctl.progressive_monitor_task.is_none(),
                "current failure clears the monitor task handle"
            );
        });
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn progressive_stream_source_proxy_survives_seek_and_drops_on_close(cx: &mut TestAppContext) {
        let harness = crate::app_profiles::test_support::open_shell(cx);
        let source_proxy = RangeProxySession::start(1024).expect("start source proxy fixture");
        let proxy_url = source_proxy
            .register_source("https://cdn.example.com/progressive-seek.mkv")
            .expect("register remote progressive source");
        let proxy_port = proxy_url
            .strip_prefix("http://127.0.0.1:")
            .and_then(|rest| rest.split('/').next())
            .and_then(|port| port.parse::<u16>().ok())
            .expect("proxy URL loopback port");
        let token = proxy_url
            .split('/')
            .nth(4)
            .expect("proxy capability token segment")
            .to_string();
        let media = MediaRef {
            title: "Progressive Proxy".to_string(),
            ..MediaRef::default()
        };
        let mut ready = scripted_progressive_ready(
            media,
            PlaybackMode::IntegratedFallback,
            StreamRemuxSubtitles::default(),
        );
        ready.prepared.input = remux_service::RemuxInput::Url(proxy_url.clone());
        ready.prepared.source_proxy = Some(source_proxy);
        drop(progressive::take_last_start_input());
        cx.update_window(harness.handle.into(), |_, window, cx| {
            harness.view.update(cx, |view, cx| {
                view.finish_progressive_stream(ready, window, cx);
                assert!(
                    view.test_source_proxy_present(),
                    "progressive finish installs the source proxy"
                );
                let kept = view
                    .player_ctl
                    .source_proxy
                    .as_ref()
                    .expect("source proxy stored on shell");
                assert_eq!(
                    kept.port(),
                    proxy_port,
                    "shell owns the finished progressive proxy session"
                );
                assert_eq!(
                    view.player_ctl.backend.test_progressive_input(),
                    Some(remux_service::RemuxInput::Url(proxy_url.clone())),
                    "timeline input keeps the proxy URL"
                );
                assert!(
                    view.seek_progressive_stream(10.0, cx),
                    "progressive restart seek accepted"
                );
                assert_eq!(view.test_progressive_seek_generation(), 1);
                let kept_after = view
                    .player_ctl
                    .source_proxy
                    .as_ref()
                    .expect("source proxy survives seek restart");
                assert_eq!(
                    kept_after.port(),
                    proxy_port,
                    "seek restart reuses the same live proxy session"
                );
                assert_eq!(
                    progressive::take_last_start_input()
                        .expect("seek recorded the restart request"),
                    remux_service::RemuxInput::Url(proxy_url.clone()),
                    "seek restart passes the proxy URL to ffmpeg"
                );
                let shell_debug = format!("{:?}", view.player_ctl.source_proxy);
                assert!(
                    !shell_debug.contains(&token),
                    "shell proxy debug redacts the capability token: {shell_debug}"
                );
                view.close_player(cx);
                assert!(
                    !view.test_source_proxy_present(),
                    "closing the player drops the progressive source proxy"
                );
                assert!(
                    view.player_ctl.source_proxy.is_none(),
                    "source proxy slot is cleared on close"
                );
                assert!(
                    !view.player_ctl.backend.test_progressive_stream_live(),
                    "closing the player shuts down the progressive stream"
                );
            });
        })
        .expect("progressive proxy lifecycle update failed");
    }

    #[cfg(feature = "vistora-tests")]
    #[gpui_kit::test]
    fn progressive_stream_without_source_proxy_keeps_none(cx: &mut TestAppContext) {
        let harness = crate::app_profiles::test_support::open_shell(cx);
        let media = MediaRef {
            title: "Local Progressive".to_string(),
            ..MediaRef::default()
        };
        let ready = scripted_progressive_ready(
            media,
            PlaybackMode::IntegratedFallback,
            StreamRemuxSubtitles::default(),
        );
        assert!(
            ready.prepared.source_proxy.is_none(),
            "local progressive preparation owns no source proxy"
        );
        drop(progressive::take_last_start_input());
        cx.update_window(harness.handle.into(), |_, window, cx| {
            harness.view.update(cx, |view, cx| {
                view.finish_progressive_stream(ready, window, cx);
                assert!(
                    !view.test_source_proxy_present(),
                    "progressive stream without a remote source leaves source_proxy empty"
                );
                assert!(
                    view.seek_progressive_stream(10.0, cx),
                    "progressive restart seek accepted without a source proxy"
                );
                assert_eq!(view.test_progressive_seek_generation(), 1);
                assert!(
                    !view.test_source_proxy_present(),
                    "seek does not invent a source proxy for local progressive playback"
                );
                assert_eq!(
                    progressive::take_last_start_input()
                        .expect("seek recorded the local restart request"),
                    remux_service::RemuxInput::Url("http://127.0.0.1:1/never.mkv".to_string()),
                    "seek restart uses the scripted local timeline input"
                );
                view.close_player(cx);
                assert!(
                    !view.test_source_proxy_present(),
                    "closing a local progressive stream keeps source_proxy empty"
                );
            });
        })
        .expect("local progressive lifecycle update failed");
    }
}
