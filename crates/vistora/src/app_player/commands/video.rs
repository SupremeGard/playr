use gpui_kit::{Context, Window};

use super::VideoCommand;
use crate::app::VistoraView;
use crate::state::player_ui_state::{
    PlayerMenu, adjust_video_control, next_video_aspect, next_video_crop, next_video_deinterlace,
    next_video_flip, next_video_rotation, next_video_zoom, sanitize_custom_video_filters,
    validate_filter_chain,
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
                let adjustments = self.player_ctl.mutate_video_adjustments(|video| {
                    video.aspect = next_video_aspect(video.aspect);
                });
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
            }
            VideoCommand::CycleCrop => {
                let adjustments = self.player_ctl.mutate_video_adjustments(|video| {
                    video.crop = next_video_crop(video.crop);
                });
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
            }
            VideoCommand::CycleZoom => {
                let adjustments = self.player_ctl.mutate_video_adjustments(|video| {
                    video.zoom = next_video_zoom(video.zoom);
                });
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
            }
            VideoCommand::CycleRotation => {
                let adjustments = self.player_ctl.mutate_video_adjustments(|video| {
                    video.rotation = next_video_rotation(video.rotation);
                });
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
            }
            VideoCommand::CycleFlip => {
                let adjustments = self.player_ctl.mutate_video_adjustments(|video| {
                    video.flip = next_video_flip(video.flip);
                });
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
            }
            VideoCommand::CycleDeinterlace => {
                let adjustments = self.player_ctl.mutate_video_adjustments(|video| {
                    video.deinterlace = next_video_deinterlace(video.deinterlace);
                });
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
            }
            VideoCommand::ToggleHighQualityScaling => {
                let adjustments = self.player_ctl.mutate_video_adjustments(|video| {
                    video.high_quality_scaling = !video.high_quality_scaling;
                });
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
            }
            VideoCommand::Adjust(control, delta) => {
                let adjustments = self.player_ctl.mutate_video_adjustments(|video| {
                    adjust_video_control(video, control, delta);
                });
                self.player_ctl
                    .backend
                    .set_video_adjustments(&adjustments, cx);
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
