use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::services::MediaRef;
use super::super::services::playback_decision::PlaybackMode;
use super::super::services::remux_service;
use super::StreamRemuxSubtitles;
use super::progressive_control;
use crate::app_playback::test_serve::StreamRemuxOutcome;
use crate::player_shell::serve_generation_is_current;

pub(super) struct ScriptedJob {
    pub(super) generation: u64,
    pub(super) media: MediaRef,
    pub(super) mode: PlaybackMode,
    pub(super) subtitles: StreamRemuxSubtitles,
    pub(super) cancel: remux_service::RemuxCancel,
}

pub(super) fn spawn_stream_remux(
    outcome: StreamRemuxOutcome,
    job: ScriptedJob,
    cx: &mut Context<VistoraView>,
) {
    match outcome {
        StreamRemuxOutcome::Immediate(result) => spawn_complete(job, result, cx),
        StreamRemuxOutcome::Pending(rx) => spawn_pending(job, rx, cx),
        StreamRemuxOutcome::Progressive(Ok(())) => spawn_progressive_ready(job, cx),
        StreamRemuxOutcome::Progressive(Err(error)) => spawn_progressive_failure(job, error, cx),
    }
}

fn spawn_view_update<F, Fut>(cx: &mut Context<VistoraView>, closed_log: &'static str, update: Fut)
where
    F: FnOnce(&mut VistoraView, &mut Window, &mut Context<VistoraView>) + 'static,
    Fut: Future<Output = F> + 'static,
{
    let task = cx.spawn(async move |this, cx| {
        let update = update.await;
        let updated = this.update_in(cx, move |view, window, cx| update(view, window, cx));
        if updated.is_err() {
            tracing::debug!("{closed_log}");
        }
    });
    task.detach();
}

fn finish_completed_job(
    job: ScriptedJob,
    result: Result<std::path::PathBuf, String>,
    view: &mut VistoraView,
    window: &mut Window,
    cx: &mut Context<VistoraView>,
) {
    let ScriptedJob {
        generation,
        media,
        mode,
        subtitles,
        ..
    } = job;
    if !serve_generation_is_current(generation, view.player_ctl.serve_generation) {
        if let Ok(path) = &result {
            remux_service::cleanup_remux_output(path);
        }
        return;
    }
    view.finish_stream_remux(
        super::StreamRemuxCompleted {
            media,
            result,
            mode,
            subtitles,
        },
        window,
        cx,
    );
}

fn spawn_complete(
    job: ScriptedJob,
    result: Result<std::path::PathBuf, String>,
    cx: &mut Context<VistoraView>,
) {
    spawn_view_update(
        cx,
        "scripted stream remux completion ignored: view closed",
        std::future::ready(
            move |view: &mut VistoraView,
                  window: &mut Window,
                  cx: &mut Context<'_, VistoraView>| {
                finish_completed_job(job, result, view, window, cx);
            },
        ),
    );
}

fn spawn_pending(
    job: ScriptedJob,
    rx: gpui_kit::base::async_util::Receiver<Result<std::path::PathBuf, String>>,
    cx: &mut Context<VistoraView>,
) {
    let cancel = job.cancel.clone();
    spawn_view_update(
        cx,
        "scripted pending remux completion ignored: view closed",
        async move {
            let result = if cancel.is_cancelled() {
                Err("remux cancelled".to_string())
            } else {
                rx.recv()
                    .await
                    .unwrap_or_else(|_| Err("pending stream remux dropped".to_string()))
            };
            move |view: &mut VistoraView, window: &mut Window, cx: &mut Context<'_, VistoraView>| {
                finish_completed_job(job, result, view, window, cx);
            }
        },
    );
}

fn spawn_progressive_ready(job: ScriptedJob, cx: &mut Context<VistoraView>) {
    let ScriptedJob {
        generation,
        media,
        mode,
        subtitles,
        ..
    } = job;
    let ready = progressive_control::scripted_progressive_ready(media, mode, subtitles);
    spawn_view_update(
        cx,
        "scripted progressive open ignored: view closed",
        std::future::ready(
            move |view: &mut VistoraView,
                  window: &mut Window,
                  cx: &mut Context<'_, VistoraView>| {
                if serve_generation_is_current(generation, view.player_ctl.serve_generation) {
                    view.finish_progressive_stream(ready, window, cx);
                }
            },
        ),
    );
}

fn spawn_progressive_failure(job: ScriptedJob, error: String, cx: &mut Context<VistoraView>) {
    let ScriptedJob {
        generation,
        media,
        mode,
        ..
    } = job;
    spawn_view_update(
        cx,
        "scripted progressive failure ignored: view closed",
        std::future::ready(
            move |view: &mut VistoraView,
                  _window: &mut Window,
                  cx: &mut Context<'_, VistoraView>| {
                if serve_generation_is_current(generation, view.player_ctl.serve_generation) {
                    view.fail_progressive_stream(&media, &error, mode, cx);
                }
            },
        ),
    );
}
