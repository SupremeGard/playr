use std::time::Instant;

use gpui_kit::{Context, Window};

use super::TransportCommand;
use crate::app::VistoraView;
use crate::app_helpers::{apply_seek_drag, seek_step_feedback};
use crate::player_shell::HoldClick;
use crate::state::player_ui_state::{
    FrameStepDirection, ShuttleAction, WHEEL_VOLUME_STEP, current_chapter_index, display_fraction,
    format_clock, format_speed_label, next_chapter_target, prev_chapter_target,
    seek_controls_enabled, shuttle_feedback, shuttle_transition, volume_after_step,
};

impl VistoraView {
    pub(super) fn player_command_transport(
        &mut self,
        command: TransportCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            TransportCommand::TogglePlay => self.transport_toggle_play(cx),
            TransportCommand::SeekTo(secs) => self.transport_seek_to(secs, cx),
            TransportCommand::SeekBy(delta) => self.transport_seek_by(delta, cx),
            TransportCommand::SeekDrag(event) => self.transport_seek_drag(event, window, cx),
            TransportCommand::SetVolume(volume) => self.transport_set_volume(volume, cx),
            TransportCommand::ToggleMute => self.transport_toggle_mute(cx),
            TransportCommand::SetSpeed(speed) => self.transport_set_speed(speed, cx),
            TransportCommand::ToggleRepeatFile => self.transport_toggle_repeat_file(cx),
            TransportCommand::FrameStep(direction) => self.transport_frame_step(direction, cx),
            TransportCommand::Shuttle(action) => self.transport_shuttle(action, cx),
            TransportCommand::PrevChapter => self.transport_chapter(false, cx),
            TransportCommand::NextChapter => self.transport_chapter(true, cx),
            TransportCommand::GoToTime(secs) => self.player_go_to_time(secs, cx),
            TransportCommand::Wheel { delta_x, delta_y } => {
                self.transport_wheel(delta_x, delta_y, cx);
            }
        }
    }

    fn transport_toggle_play(&mut self, cx: &mut Context<Self>) {
        match self.player_ctl.speed_hold.release_click() {
            HoldClick::Restore(previous) => {
                self.restore_player_speed(previous, cx);
                return;
            }
            HoldClick::Swallow => return,
            HoldClick::Toggle => {}
        }
        if self.player_ctl.backend.progressive_at_end() {
            self.player_ctl.ui.playing = true;
            let _ = self.seek_progressive_stream(0.0, cx);
        } else {
            let to_play = self.player_ctl.ui.toggle_play();
            if to_play {
                self.player_ctl.backend.play(cx);
            } else {
                self.player_ctl.backend.pause(cx);
            }
        }
    }

    fn transport_seek_to(&mut self, secs: f64, cx: &mut Context<Self>) {
        self.player_ctl.seek_run.reset();
        let mode = self.player_ctl.ui.seek_mode();
        if !self.seek_progressive_stream(secs, cx) {
            self.player_ctl.backend.seek(secs, mode, cx);
            self.player_ctl.ui.seek_to(secs);
        }
    }

    fn transport_seek_by(&mut self, delta: f64, cx: &mut Context<Self>) {
        if self.seek_player_by(delta, cx).is_some() {
            self.show_player_feedback(seek_step_feedback(delta), cx);
        }
    }

    fn transport_seek_drag(
        &mut self,
        event: crate::state::player_ui_state::SeekDragEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_dragging = self.player_ctl.ui.seek_drag.is_some();
        if let Some(secs) = apply_seek_drag(&mut self.player_ctl.ui, event) {
            self.player_ctl.seek_run.reset();
            let mode = self.player_ctl.ui.seek_mode();
            if !self.seek_progressive_stream(secs, cx) {
                self.player_ctl.backend.seek(secs, mode, cx);
            }
        }
        if self.player_ctl.ui.seek_drag.is_some() {
            let drag = self.player_ctl.ui.seek_drag;
            let fraction = display_fraction(&self.player_ctl.ui, drag);
            self.update_seek_preview(Some(fraction), window.scale_factor(), cx);
        } else if was_dragging {
            self.clear_seek_preview(cx);
            self.player_ctl.seek_hover = None;
        }
    }

    fn transport_set_volume(&mut self, volume: f32, cx: &mut Context<Self>) {
        self.player_ctl.backend.set_volume(volume, cx);
        self.player_ctl.ui.apply_volume(volume);
    }

    fn transport_toggle_mute(&mut self, cx: &mut Context<Self>) {
        self.player_ctl.backend.toggle_mute(cx);
        self.player_ctl.ui.toggle_mute();
    }

    fn transport_set_speed(&mut self, speed: f32, cx: &mut Context<Self>) {
        let range = self.player_ctl.backend.capabilities().speed_range();
        let next = range.clamp(speed);
        self.player_ctl.speed_hold.forget();
        self.apply_player_speed(next, cx);
        self.persist_playback_speed(next, cx);
        self.show_player_feedback(format!("Playback speed {}", format_speed_label(next)), cx);
    }

    fn transport_toggle_repeat_file(&mut self, cx: &mut Context<Self>) {
        let transport = self.player_ctl.backend.capabilities().transport();
        if !self.player_ctl.ui.can_embed {
            return;
        }
        if !transport.repeat_file {
            self.show_player_feedback("Repeat file needs the native player.", cx);
            return;
        }
        let enabled = self.player_ctl.toggle_repeat_file();
        self.player_ctl.backend.set_repeat_file(enabled, cx);
        self.show_player_feedback(
            if enabled {
                "Repeat file on"
            } else {
                "Repeat file off"
            },
            cx,
        );
    }

    fn transport_frame_step(&mut self, direction: FrameStepDirection, cx: &mut Context<Self>) {
        let transport = self.player_ctl.backend.capabilities().transport();
        if !self.player_ctl.ui.can_embed {
            return;
        }
        if !transport.frame_step {
            self.show_player_feedback("Frame stepping needs the native player.", cx);
            return;
        }
        self.player_ctl.backend.frame_step(direction, cx);
        self.player_ctl.ui.playing = false;
        self.player_ctl.ui.buffering = false;
        self.show_player_feedback(
            match direction {
                FrameStepDirection::Back => "Previous frame",
                FrameStepDirection::Forward => "Next frame",
            },
            cx,
        );
    }

    fn transport_shuttle(&mut self, action: ShuttleAction, cx: &mut Context<Self>) {
        let transport = self.player_ctl.backend.capabilities().transport();
        if !self.player_ctl.ui.can_embed {
            return;
        }
        if !transport.shuttle {
            self.show_player_feedback("Shuttle needs the native player.", cx);
            return;
        }
        let transition = shuttle_transition(
            action,
            self.player_ctl.ui.playing,
            self.player_ctl.ui.speed,
            transport.speed_range,
        );
        if let Some(speed) = transition.speed {
            let next = transport.speed_range.clamp(speed);
            if (self.player_ctl.ui.speed - next).abs() > 0.001 {
                self.player_ctl.speed_hold.forget();
                self.apply_player_speed(next, cx);
                self.persist_playback_speed(next, cx);
            }
        }
        if let Some(play) = transition.play {
            self.player_ctl.ui.playing = play;
            self.player_ctl.ui.buffering = false;
            if play {
                self.player_ctl.backend.play(cx);
            } else {
                self.player_ctl.backend.pause(cx);
            }
        }
        if let Some(delta) = transition.seek_delta_secs {
            let _ = self.seek_player_by(delta, cx);
        }
        self.show_player_feedback(shuttle_feedback(action, &transition), cx);
    }

    fn transport_chapter(&mut self, next: bool, cx: &mut Context<Self>) {
        if !self.player_ctl.ui.can_embed {
            return;
        }
        let position = self.player_ctl.ui.position_secs;
        let target = if next {
            next_chapter_target(&self.player_ctl.ui.chapters, position)
        } else {
            prev_chapter_target(&self.player_ctl.ui.chapters, position)
        };
        let Some(secs) = target else {
            let message = if self.player_ctl.ui.chapters.is_empty() {
                "No chapters available."
            } else if next {
                "No next chapter."
            } else {
                "No previous chapter."
            };
            self.show_player_feedback(message, cx);
            return;
        };
        let mode = self.player_ctl.ui.seek_mode();
        if !self.seek_progressive_stream(secs, cx) {
            self.player_ctl.backend.seek(secs, mode, cx);
        }
        self.player_ctl.ui.seek_to(secs);
        let feedback = current_chapter_index(&self.player_ctl.ui.chapters, secs).map_or_else(
            || format!("Seek to {}", format_clock(secs)),
            |index| {
                let title = self.player_ctl.ui.chapters[index].title.trim();
                if title.is_empty() {
                    format!("Chapter {}", index + 1)
                } else {
                    format!("Chapter {} · {}", index + 1, title)
                }
            },
        );
        self.show_player_feedback(feedback, cx);
    }

    fn transport_wheel(&mut self, delta_x: f32, delta_y: f32, cx: &mut Context<Self>) {
        if !self.player_ctl.ui.can_embed {
            return;
        }
        let outcome = self.player_ctl.player_wheel.push(delta_x, delta_y);
        if outcome.seek_steps != 0 && seek_controls_enabled(&self.player_ctl.ui) {
            let step = self.player_ctl.ui.seek_step_secs();
            let delta = step * f64::from(outcome.seek_steps);
            if self.seek_player_by(delta, cx).is_some() {
                self.show_player_feedback(seek_step_feedback(delta), cx);
            }
        }
        if outcome.volume_steps != 0 {
            let steps = f32::from(outcome.volume_steps);
            let delta = WHEEL_VOLUME_STEP * steps;
            let target = volume_after_step(self.player_ctl.ui.volume, delta);
            self.player_ctl.backend.set_volume(target, cx);
            self.player_ctl.ui.apply_volume(target);
            self.show_player_feedback(format!("Volume {:.0}%", target * 100.0), cx);
        }
    }

    fn seek_player_by(&mut self, delta: f64, cx: &mut Context<Self>) -> Option<f64> {
        if !delta.is_finite() {
            return None;
        }
        let now = Instant::now();
        let position = self.player_ctl.ui.position_secs;
        let duration = self.player_ctl.ui.duration_secs;
        let target = self
            .player_ctl
            .seek_run
            .step(position, delta, duration, now);
        let mode = self.player_ctl.ui.seek_mode();
        if !self.seek_progressive_stream(target, cx) {
            self.player_ctl.backend.seek(target, mode, cx);
            self.player_ctl.ui.seek_to(target);
        }
        Some(target)
    }

    fn player_go_to_time(&mut self, secs: f64, cx: &mut Context<Self>) {
        if !secs.is_finite() {
            return;
        }
        let target = secs.max(0.0);
        self.player_ctl.seek_run.reset();
        if !self.seek_progressive_stream(target, cx) {
            self.player_ctl.backend.seek(
                target,
                crate::state::player_ui_state::SeekMode::Exact,
                cx,
            );
        }
        self.player_ctl.ui.seek_to(target);
        self.show_player_feedback(format!("Seek to {}", format_clock(target)), cx);
    }
}
