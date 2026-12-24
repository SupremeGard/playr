use gpui_kit::Context;

use super::super::app::VistoraView;
use super::super::player_backend::SeekPreview;
use super::super::state::player_ui_state::{seek_controls_enabled, seek_preview_text};

const DEFAULT_PREVIEW_BOTTOM_PX: f32 = 96.0;

impl VistoraView {
    pub(crate) fn update_seek_preview(&mut self, fraction: Option<f32>, cx: &mut Context<Self>) {
        let preview = self.seek_preview_for(fraction);
        if preview == self.player_ctl.last_seek_preview {
            return;
        }
        self.player_ctl
            .backend
            .set_seek_preview(preview.clone(), cx);
        self.player_ctl.last_seek_preview = preview;
    }

    pub(crate) fn clear_seek_preview(&mut self, cx: &mut Context<Self>) {
        self.update_seek_preview(None, cx);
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
