use std::sync::Arc;
use std::time::Instant;

use gpui_kit::{Context, RenderImage};
use image::{Frame, RgbaImage};

use super::super::app::VistoraView;
use super::super::pages::player::PlayerSeekPreviewCard;
use super::super::player_backend::{PlayerCapability, SeekPreview};
#[cfg(feature = "native-player")]
use super::super::player_backend::{PreviewDecodeRequest, PreviewWorker, PreviewWorkerOutput};
use super::super::player_shell::SeekPreviewImage;
#[cfg(feature = "native-player")]
use super::super::services::player_preview::PreviewDecodeOutcome;
use super::super::services::player_preview::{
    PreviewEligibility, PreviewFrame, PreviewHoverTarget, PreviewTransition,
    validate_local_preview_source,
};
use super::super::state::player_ui_state::{
    preview_caption, seek_controls_enabled, seek_preview_chapter, seek_preview_text,
};

const DEFAULT_PREVIEW_BOTTOM_PX: f32 = 96.0;

impl VistoraView {
    pub(crate) fn update_seek_preview(
        &mut self,
        fraction: Option<f32>,
        scale_factor: f32,
        cx: &mut Context<Self>,
    ) {
        let preview = self.seek_preview_for(fraction);
        if preview != self.player_ctl.last_seek_preview {
            self.player_ctl
                .backend
                .set_seek_preview(preview.clone(), cx);
            self.player_ctl.last_seek_preview.clone_from(&preview);
        }
        self.sync_frame_preview(preview.as_ref(), scale_factor, cx);
    }

    pub(crate) fn clear_seek_preview(&mut self, cx: &mut Context<Self>) {
        if self.player_ctl.last_seek_preview.is_some() {
            self.player_ctl.backend.set_seek_preview(None, cx);
            self.player_ctl.last_seek_preview = None;
        }
        self.clear_frame_preview(cx);
    }

    pub(crate) fn set_preview_source(&mut self, source_url: &str, cx: &mut Context<Self>) {
        self.clear_frame_preview(cx);
        self.player_ctl.preview_source = validate_local_preview_source(source_url).ok();
    }

    pub(crate) fn clear_preview_source(&mut self, cx: &mut Context<Self>) {
        self.player_ctl.preview_source = None;
        self.clear_frame_preview(cx);
    }

    pub(crate) fn preview_card(&self) -> Option<PlayerSeekPreviewCard> {
        let card = self.player_ctl.preview.card()?;
        let image = self.player_ctl.preview_image.as_ref()?;
        Some(PlayerSeekPreviewCard {
            label: preview_caption(card.time_secs, card.chapter.as_deref()),
            image: Arc::clone(&image.image),
        })
    }

    fn sync_frame_preview(
        &mut self,
        preview: Option<&SeekPreview>,
        scale_factor: f32,
        cx: &mut Context<Self>,
    ) {
        self.player_ctl.preview_scale_factor = scale_factor;
        let Some(preview) = preview else {
            self.clear_frame_preview(cx);
            return;
        };
        let capabilities = self.player_ctl.backend.capabilities();
        let eligible = capabilities.supports(PlayerCapability::TimelinePreview)
            && self.player_ctl.preview_source.is_some();
        let eligibility = if eligible {
            PreviewEligibility::Frame
        } else {
            PreviewEligibility::TextOnly
        };
        let target = PreviewHoverTarget {
            fraction: preview.fraction,
            time_secs: preview.time_secs,
            chapter: seek_preview_chapter(&self.player_ctl.ui, preview.time_secs),
        };
        let transition = self
            .player_ctl
            .preview
            .hover(target, eligibility, Instant::now());
        self.apply_preview_transition(transition, cx);
    }

    fn clear_frame_preview(&mut self, cx: &mut Context<Self>) {
        let transition = self.player_ctl.preview.cancel();
        self.apply_preview_transition(transition, cx);
    }

    fn apply_preview_transition(&mut self, transition: PreviewTransition, cx: &mut Context<Self>) {
        if transition.cancel_debounce {
            self.player_ctl.preview_debounce_task.take();
        }
        if transition.dispose_worker {
            #[cfg(feature = "native-player")]
            self.dispose_preview_worker();
        }
        if transition.changed {
            self.sync_preview_image_from_state();
            cx.notify();
        }
        if let Some(debounce) = transition.schedule_debounce {
            let generation = debounce.generation;
            let delay = debounce.delay;
            let task = cx.spawn(async move |this, cx| {
                cx.background_executor().timer(delay).await;
                let _ = this.update(cx, |view, cx| {
                    view.handle_preview_debounce(generation, cx);
                });
            });
            self.player_ctl.preview_debounce_task = Some(task);
        }
        if let Some(request) = transition.dispatch {
            self.dispatch_preview_request(request.generation, request.time_secs, cx);
        }
    }

    fn handle_preview_debounce(&mut self, generation: u64, cx: &mut Context<Self>) {
        let transition = self
            .player_ctl
            .preview
            .debounce_elapsed(generation, Instant::now());
        self.apply_preview_transition(transition, cx);
    }

    fn sync_preview_image_from_state(&mut self) {
        let Some(generation) = self.player_ctl.preview.card().map(|card| card.generation) else {
            self.player_ctl.preview_image = None;
            return;
        };
        if self
            .player_ctl
            .preview_image
            .as_ref()
            .is_some_and(|image| image.generation == generation)
        {
            return;
        }
        let result = self
            .player_ctl
            .preview
            .card()
            .map(|card| render_image_from_preview_frame(&card.frame));
        match result {
            Some(Ok(image)) => {
                self.player_ctl.preview_image = Some(SeekPreviewImage { generation, image });
            }
            Some(Err(error)) => {
                tracing::warn!(%error, "timeline preview frame could not be converted for display");
                self.player_ctl.preview_image = None;
                self.player_ctl.preview.record_failure(generation);
            }
            None => {
                self.player_ctl.preview_image = None;
            }
        }
    }

    #[cfg(feature = "native-player")]
    fn dispose_preview_worker(&mut self) {
        self.player_ctl.preview_results_task.take();
        if let Some(mut worker) = self.player_ctl.preview_worker.take() {
            worker.shutdown();
        }
    }

    fn dispatch_preview_request(
        &mut self,
        generation: u64,
        time_secs: f64,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "native-player")]
        {
            if self.player_ctl.preview_worker.is_none() {
                let Some(path) = self.player_ctl.preview_source.clone() else {
                    let transition = self.player_ctl.preview.record_failure(generation);
                    self.apply_preview_transition(transition, cx);
                    return;
                };
                match PreviewWorker::spawn(path) {
                    Ok((worker, receiver)) => {
                        self.player_ctl.preview_worker = Some(worker);
                        let task = cx.spawn(async move |this, cx| {
                            while let Ok(output) = receiver.recv().await {
                                if this
                                    .update(cx, |view, cx| {
                                        view.apply_preview_worker_output(output, cx);
                                    })
                                    .is_err()
                                {
                                    return;
                                }
                            }
                            let _ = this.update(cx, |view, cx| {
                                view.handle_preview_worker_closed(cx);
                            });
                        });
                        self.player_ctl.preview_results_task = Some(task);
                    }
                    Err(error) => {
                        tracing::warn!(%error, "timeline preview worker unavailable");
                        let transition = self.player_ctl.preview.record_failure(generation);
                        self.apply_preview_transition(transition, cx);
                        return;
                    }
                }
            }
            let scale_factor = self.player_ctl.preview_scale_factor;
            let sent = self
                .player_ctl
                .preview_worker
                .as_ref()
                .is_some_and(|worker| {
                    worker.request(PreviewDecodeRequest {
                        generation,
                        time_secs,
                        scale_factor,
                    })
                });
            if !sent {
                tracing::warn!("timeline preview request could not be delivered");
                self.dispose_preview_worker();
                let transition = self.player_ctl.preview.record_failure(generation);
                self.apply_preview_transition(transition, cx);
            }
        }
        #[cfg(not(feature = "native-player"))]
        {
            tracing::debug!(
                generation,
                time_secs,
                scale_factor = self.player_ctl.preview_scale_factor,
                "timeline preview frame worker unavailable without native-player"
            );
            let transition = self.player_ctl.preview.record_failure(generation);
            self.apply_preview_transition(transition, cx);
        }
    }

    #[cfg(feature = "native-player")]
    fn handle_preview_worker_closed(&mut self, cx: &mut Context<Self>) {
        if let Some(mut worker) = self.player_ctl.preview_worker.take() {
            worker.shutdown();
        }
        let transition = self.player_ctl.preview.worker_failed();
        self.apply_preview_transition(transition, cx);
    }

    #[cfg(feature = "native-player")]
    fn apply_preview_worker_output(&mut self, output: PreviewWorkerOutput, cx: &mut Context<Self>) {
        match output {
            PreviewWorkerOutput::Frame(decoded) => {
                let (outcome, transition) = self.player_ctl.preview.accept_decoded(decoded);
                if outcome == PreviewDecodeOutcome::Accepted {
                    self.apply_preview_transition(transition, cx);
                }
            }
            PreviewWorkerOutput::Failed { generation, error } => {
                tracing::warn!(%error, generation, "timeline preview decode failed");
                let transition = self.player_ctl.preview.record_failure(generation);
                self.apply_preview_transition(transition, cx);
            }
        }
    }

    fn seek_preview_for(&self, fraction: Option<f32>) -> Option<SeekPreview> {
        let fraction = fraction.filter(|value| value.is_finite())?.clamp(0.0, 1.0);
        let state = &self.player_ctl.ui;
        if !seek_controls_enabled(state) {
            return None;
        }
        let time_secs = f64::from(fraction) * state.duration_secs;
        if !time_secs.is_finite() {
            return None;
        }
        let bottom_px = self
            .player_chrome_bounds
            .get()
            .map_or(DEFAULT_PREVIEW_BOTTOM_PX, |bounds| {
                f32::from(bounds.size.height).max(0.0)
            });
        Some(SeekPreview {
            time_secs,
            fraction,
            bottom_px,
            label: seek_preview_text(state, time_secs, true),
        })
    }
}

pub(crate) fn render_image_from_preview_frame(
    frame: &PreviewFrame,
) -> Result<Arc<RenderImage>, String> {
    let image = RgbaImage::from_raw(frame.width, frame.height, frame.pixels_bgra.clone())
        .ok_or_else(|| "preview frame pixels do not match its dimensions".to_string())?;
    Ok(Arc::new(RenderImage::new(vec![Frame::new(image)])))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::player_preview::PreviewFrame;

    #[test]
    fn preview_frame_conversion_preserves_bgra_and_rejects_bad_lengths() {
        let frame = PreviewFrame {
            width: 2,
            height: 1,
            pixels_bgra: vec![10, 20, 30, 255, 40, 50, 60, 255],
        };
        let image = render_image_from_preview_frame(&frame).expect("valid preview image");
        assert_eq!(image.size(0).width.0, 2);
        assert_eq!(image.size(0).height.0, 1);
        assert_eq!(
            image.as_bytes(0),
            Some(frame.pixels_bgra.as_slice()),
            "BGRA bytes stay unchanged for GPUI's image shader"
        );

        let invalid = PreviewFrame {
            width: 2,
            height: 2,
            pixels_bgra: frame.pixels_bgra,
        };
        assert!(
            render_image_from_preview_frame(&invalid).is_err(),
            "mismatched pixel buffer is rejected"
        );
    }

    #[cfg(all(feature = "native-player", feature = "vistora-tests"))]
    #[test]
    fn clear_seek_preview_disposes_worker_and_cancels_preview_state() {
        use crate::player_backend::{BackendCapabilities, PreviewWorker};
        use crate::services::player_preview::PreviewStatus;

        let mut cx = gpui_kit::TestAppContext::single();
        let harness = crate::app_profiles::test_support::open_shell(&mut cx);
        let dir = tempfile::tempdir().expect("tempdir");
        let clip = dir.path().join("preview.mkv");
        let clip_two = dir.path().join("preview-two.mkv");
        std::fs::write(&clip, b"fixture").expect("write clip");
        std::fs::write(&clip_two, b"fixture two").expect("write second clip");
        let clip_path = clip.to_string_lossy().into_owned();
        let clip_two_path = clip_two.to_string_lossy().into_owned();
        let clip_url = crate::services::stream_format_service::file_url_for_path(&clip_path);
        let clip_two_url =
            crate::services::stream_format_service::file_url_for_path(&clip_two_path);
        cx.update(|cx| {
            harness.view.update(cx, |view, cx| {
                view.player_ctl
                    .backend
                    .test_set_capabilities(BackendCapabilities::native());
                view.player_ctl.ui.can_embed = true;
                view.player_ctl.ui.duration_secs = 600.0;
                view.set_preview_source(&clip_url, cx);
                assert_eq!(
                    view.player_ctl.preview_source.as_deref(),
                    Some(clip_path.as_str())
                );

                let (worker, _receiver) =
                    PreviewWorker::spawn(clip_path.clone()).expect("spawn preview worker");
                assert!(worker.is_running());
                view.player_ctl.preview_worker = Some(worker);
                view.update_seek_preview(Some(0.25), 1.0, cx);
                assert!(
                    view.player_ctl.preview_debounce_task.is_some(),
                    "eligible hover arms the debounce timer"
                );
                assert_eq!(view.player_ctl.preview.status(), PreviewStatus::Pending);
                assert!(view.player_ctl.preview_worker.is_some());

                view.set_preview_source(&clip_two_url, cx);
                assert!(
                    view.player_ctl.preview_worker.is_none(),
                    "replacing the preview source joins and disposes the old worker"
                );
                assert!(view.player_ctl.preview_debounce_task.is_none());
                assert_eq!(view.player_ctl.preview.status(), PreviewStatus::Idle);
                assert_eq!(
                    view.player_ctl.preview_source.as_deref(),
                    Some(clip_two_path.as_str())
                );

                view.set_preview_source(&clip_url, cx);
                let (worker, _receiver) =
                    PreviewWorker::spawn(clip_path).expect("spawn second preview worker");
                view.player_ctl.preview_worker = Some(worker);
                view.update_seek_preview(Some(0.25), 1.0, cx);
                assert!(view.player_ctl.preview_worker.is_some());
                view.update_seek_preview(None, 1.0, cx);
                assert!(
                    view.player_ctl.preview_worker.is_none(),
                    "leaving the seek bar joins and disposes the worker"
                );
                assert!(view.player_ctl.preview_debounce_task.is_none());
                assert!(view.player_ctl.preview_image.is_none());
                assert_eq!(view.player_ctl.preview.status(), PreviewStatus::Idle);
            });
        });
    }
}
