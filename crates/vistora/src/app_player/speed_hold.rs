use std::time::Instant;

use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::navigation::Page;
use super::super::player_shell::{
    HOLD_DELAY, HOLD_SPEED, HoldInput, HoldRelease, SPEED_HOLD_EPSILON,
};
use super::super::state::player_ui_state::PlayerCommand;

impl VistoraView {
    pub(crate) fn speed_hold_allowed(&self) -> bool {
        self.page == Page::Player
            && self.player_ctl.ui.can_embed
            && self.player_ctl.ui.playing
            && self.player_ctl.ui.speed < HOLD_SPEED - SPEED_HOLD_EPSILON
    }

    pub(crate) fn apply_player_speed(&mut self, speed: f32, cx: &mut Context<Self>) {
        let range = self.player_ctl.backend.capabilities().speed_range();
        let clamped = range.clamp(speed);
        self.player_ctl.ui.speed = clamped;
        self.player_ctl.player_rate = clamped;
        self.player_ctl.backend.set_speed(clamped, cx);
    }

    pub(crate) fn press_player_speed_hold(
        &mut self,
        input: HoldInput,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.speed_hold_allowed() {
            return false;
        }
        let Some(generation) = self.player_ctl.speed_hold.press(input) else {
            return false;
        };
        self.wake_player_controls(Instant::now(), cx);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOLD_DELAY).await;
            let _ = this.update(cx, |view, cx| {
                view.engage_player_speed_hold(generation, cx);
            });
        })
        .detach();
        cx.notify();
        true
    }

    pub(crate) fn engage_player_speed_hold(&mut self, generation: u64, cx: &mut Context<Self>) {
        if self.page != Page::Player || !self.speed_hold_allowed() {
            self.player_ctl.speed_hold.cancel_pending(generation);
            return;
        }
        let previous = self.player_ctl.ui.speed;
        if !self.player_ctl.speed_hold.engage(generation, previous) {
            return;
        }
        self.apply_player_speed(HOLD_SPEED, cx);
        self.player_ctl.last_pointer_activity = Instant::now();
        cx.notify();
    }

    pub(crate) fn restore_player_speed(&mut self, speed: f32, cx: &mut Context<Self>) {
        self.apply_player_speed(speed, cx);
        cx.notify();
    }

    pub(crate) fn finish_player_speed_hold_release(
        &mut self,
        release: HoldRelease,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match release {
            HoldRelease::Nothing => {}
            HoldRelease::Tap => self.handle_player_command(PlayerCommand::TogglePlay, window, cx),
            HoldRelease::Restore(previous) => self.restore_player_speed(previous, cx),
        }
    }

    pub(crate) fn interrupt_player_speed_hold(&mut self, cx: &mut Context<Self>) {
        if let HoldRelease::Restore(previous) = self.player_ctl.speed_hold.interrupt() {
            self.restore_player_speed(previous, cx);
        }
    }
}
