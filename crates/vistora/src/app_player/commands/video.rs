use gpui_kit::{Context, Window};

use super::VideoCommand;
use crate::app::VistoraView;
use crate::state::player_ui_state::{
    PlayerMenu, VideoAdjustments, adjust_video_control, next_video_aspect, next_video_crop,
    next_video_deinterlace, next_video_flip, next_video_rotation, next_video_zoom,
    sanitize_custom_video_filters, validate_filter_chain,
};

impl VistoraView {
    pub(super) fn player_command_video(
        &mut self,
        command: VideoCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            VideoCommand::ToggleMenu => self.open_video_menu(window, cx),
            VideoCommand::CycleAspect => {
                self.apply_video_adjustments(cx, |video| {
                    video.aspect = next_video_aspect(video.aspect);
                });
            }
            VideoCommand::CycleCrop => {
                self.apply_video_adjustments(cx, |video| {
                    video.crop = next_video_crop(video.crop);
                });
            }
            VideoCommand::CycleZoom => {
                self.apply_video_adjustments(cx, |video| {
                    video.zoom = next_video_zoom(video.zoom);
                });
            }
            VideoCommand::CycleRotation => {
                self.apply_video_adjustments(cx, |video| {
                    video.rotation = next_video_rotation(video.rotation);
                });
            }
            VideoCommand::CycleFlip => {
                self.apply_video_adjustments(cx, |video| {
                    video.flip = next_video_flip(video.flip);
                });
            }
            VideoCommand::CycleDeinterlace => {
                self.apply_video_adjustments(cx, |video| {
                    video.deinterlace = next_video_deinterlace(video.deinterlace);
                });
            }
            VideoCommand::ToggleHighQualityScaling => {
                self.apply_video_adjustments(cx, |video| {
                    video.high_quality_scaling = !video.high_quality_scaling;
                });
            }
            VideoCommand::Adjust(control, delta) => {
                self.apply_video_adjustments(cx, |video| {
                    adjust_video_control(video, control, delta);
                });
            }
            VideoCommand::ApplyCustomFilters => self.apply_custom_video_filters(window, cx),
            VideoCommand::Reset => {
                let adjustments = self.player_ctl.reset_video_adjustments();
                self.sync_player_video_filter_input(window, cx, String::new());
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
            }
        }
    }

    fn apply_video_adjustments(
        &mut self,
        cx: &mut Context<Self>,
        mutate: impl FnOnce(&mut VideoAdjustments),
    ) {
        let adjustments = self.player_ctl.mutate_video_adjustments(mutate);
        self.player_ctl
            .backend
            .set_video_adjustments(&adjustments, cx);
    }

    fn open_video_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_player_subtitle_search();
        self.player_ctl.ui.toggle_menu(PlayerMenu::Video);
        if self.player_ctl.ui.is_menu_open(PlayerMenu::Video) {
            let filters = self
                .player_ctl
                .ui
                .effective_video_adjustments()
                .custom_filters;
            self.player_ctl.ui.video_filter_draft.clone_from(&filters);
            self.sync_player_video_filter_input(window, cx, filters);
        }
    }

    fn apply_custom_video_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sanitized = sanitize_custom_video_filters(&self.player_ctl.ui.video_filter_draft);
        match validate_filter_chain(&sanitized) {
            Ok(()) => {
                let adjustments = self.player_ctl.set_video_custom_filters(sanitized.clone());
                self.sync_player_video_filter_input(window, cx, sanitized);
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
            }
            Err(error) => {
                self.player_ctl.ui.video_note =
                    Some(format!("Custom filters were not applied: {error}."));
            }
        }
    }

    fn sync_player_video_filter_input(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
        value: String,
    ) {
        let Some(input) = self.player_ctl.video_filter_input.clone() else {
            return;
        };
        input.update(cx, |state, cx| state.set_value(value, window, cx));
    }
}
