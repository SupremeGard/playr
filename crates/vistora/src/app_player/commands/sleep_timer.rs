use std::time::{Duration, Instant};

use gpui_kit::Context;

use super::SleepTimerCommand;
use crate::app::VistoraView;
use crate::navigation::Page;
use crate::state::player_ui_state::{
    ActiveSleepTimer, PlayerMenu, SleepTimerAction, SleepTimerBoundaryOutcome,
    SleepTimerBoundaryState, SleepTimerEffect, SleepTimerTick, SleepTimerUi,
    sleep_timer_at_boundary, sleep_timer_effect, sleep_timer_tick, sleep_timer_wake_delay,
};

impl VistoraView {
    pub(crate) fn sync_sleep_timer_view(&mut self) {
        let view = self.player_ctl.sleep_timer_active.as_ref().map(|active| {
            (
                SleepTimerUi::from_active(active, Instant::now()),
                active.action,
            )
        });
        match view {
            Some((timer, action)) => {
                self.player_ctl.ui.sleep_timer = Some(timer);
                self.player_ctl.ui.sleep_timer_action = action;
            }
            None => self.player_ctl.ui.sleep_timer = None,
        }
    }

    pub(crate) fn sleep_timer_countdown_visible(&self) -> bool {
        self.page == Page::Player
            && self.player_ctl.ui.is_menu_open(PlayerMenu::Options)
            && self.player_ctl.ui.can_embed
            && self.player_ctl.ui.sleep_timer_available
    }

    pub(super) fn refresh_sleep_timer_countdown_if_changed(
        &mut self,
        was_visible: bool,
        cx: &mut Context<Self>,
    ) {
        if self.sleep_timer_countdown_visible() != was_visible {
            self.refresh_sleep_timer_task(cx);
        }
    }

    pub(crate) fn refresh_sleep_timer_task(&mut self, cx: &mut Context<Self>) {
        let Some(active) = self.player_ctl.sleep_timer_active.clone() else {
            self.cancel_sleep_timer_task();
            return;
        };
        if self.sleep_timer_countdown_visible() {
            self.player_ctl.ui.sleep_timer =
                Some(SleepTimerUi::from_active(&active, Instant::now()));
            self.player_ctl.ui.sleep_timer_action = active.action;
        }
        self.schedule_sleep_timer(cx);
    }

    fn cancel_sleep_timer_task(&mut self) {
        self.player_ctl.sleep_timer_task = None;
        self.player_ctl.sleep_timer_generation =
            self.player_ctl.sleep_timer_generation.wrapping_add(1);
    }

    fn schedule_sleep_timer(&mut self, cx: &mut Context<Self>) {
        self.cancel_sleep_timer_task();
        let Some(active) = self.player_ctl.sleep_timer_active.clone() else {
            return;
        };
        let countdown_visible = self.sleep_timer_countdown_visible();
        let Some(delay) = sleep_timer_wake_delay(&active, Instant::now(), countdown_visible) else {
            return;
        };
        let generation = self.player_ctl.sleep_timer_generation;
        let task = cx.spawn(async move |this, cx| {
            let mut wake = delay;
            loop {
                cx.background_executor().timer(wake).await;
                let next = this
                    .update(cx, |view, cx| view.tick_sleep_timer(generation, cx))
                    .ok()
                    .flatten();
                let Some(next) = next else {
                    break;
                };
                wake = next;
            }
        });
        self.player_ctl.sleep_timer_task = Some(task);
    }

    pub(crate) fn tick_sleep_timer(
        &mut self,
        generation: u64,
        cx: &mut Context<Self>,
    ) -> Option<Duration> {
        if self.player_ctl.sleep_timer_generation != generation {
            return None;
        }
        let now = Instant::now();
        match sleep_timer_tick(self.player_ctl.sleep_timer_active.as_ref(), now) {
            SleepTimerTick::Idle | SleepTimerTick::EventOnly => None,
            SleepTimerTick::Due => {
                self.expire_sleep_timer(cx);
                None
            }
            SleepTimerTick::Remaining(secs) => {
                let countdown_visible = self.sleep_timer_countdown_visible();
                let next = {
                    let active = self.player_ctl.sleep_timer_active.as_ref()?;
                    sleep_timer_wake_delay(active, now, countdown_visible)?
                };
                if countdown_visible {
                    if let Some(timer) = self.player_ctl.ui.sleep_timer.as_mut() {
                        timer.remaining_secs = Some(secs);
                    }
                    cx.notify();
                }
                Some(next)
            }
        }
    }

    pub(crate) fn expire_sleep_timer(&mut self, cx: &mut Context<Self>) {
        self.cancel_sleep_timer_task();
        let Some(active) = self.player_ctl.sleep_timer_active.take() else {
            self.player_ctl.ui.sleep_timer = None;
            return;
        };
        self.player_ctl.ui.sleep_timer = None;
        self.apply_sleep_timer_action(active.action, cx);
    }

    fn apply_sleep_timer_action(&mut self, action: SleepTimerAction, cx: &mut Context<Self>) {
        match sleep_timer_effect(action, self.player_ctl.ui.playing) {
            SleepTimerEffect::Pause { was_playing } => {
                if was_playing {
                    self.player_ctl.backend.pause(cx);
                }
                self.player_ctl.ui.playing = false;
                self.player_ctl.ui.buffering = false;
                self.show_player_feedback(
                    if was_playing {
                        "Sleep timer · playback paused"
                    } else {
                        "Sleep timer · already paused"
                    },
                    cx,
                );
            }
            SleepTimerEffect::Quit => self.quit_vistora(cx),
        }
        self.sync_player_menu(cx);
        cx.notify();
    }

    pub(crate) fn trigger_sleep_timer_boundary(&mut self, cx: &mut Context<Self>) -> bool {
        let boundary = SleepTimerBoundaryState {
            has_next_episode: self.player_ctl.ui.has_next_episode,
            autoplay_enabled: self.page == Page::Player
                && self.settings_ctl.settings.autoplay_next_episode,
            up_next_pending: self.player_ctl.up_next_pending.is_some()
                || self.player_ctl.ui.up_next.is_some(),
        };
        self.trigger_sleep_timer_at_boundary_state(boundary, cx)
    }

    pub(crate) fn trigger_sleep_timer_at_stop(&mut self, cx: &mut Context<Self>) -> bool {
        self.trigger_sleep_timer_at_boundary_state(SleepTimerBoundaryState::default(), cx)
    }

    fn trigger_sleep_timer_at_boundary_state(
        &mut self,
        boundary: SleepTimerBoundaryState,
        cx: &mut Context<Self>,
    ) -> bool {
        match sleep_timer_at_boundary(self.player_ctl.sleep_timer_active.as_ref(), boundary) {
            SleepTimerBoundaryOutcome::Idle | SleepTimerBoundaryOutcome::Keep => false,
            SleepTimerBoundaryOutcome::Fire { action } => {
                let _ = self.player_ctl.sleep_timer_active.take();
                self.cancel_sleep_timer_task();
                self.player_ctl.ui.sleep_timer = None;
                self.apply_sleep_timer_action(action, cx);
                true
            }
        }
    }

    pub(super) fn player_command_sleep_timer(
        &mut self,
        command: SleepTimerCommand,
        cx: &mut Context<Self>,
    ) {
        if !self.player_ctl.ui.sleep_timer_available || !self.player_ctl.ui.can_embed {
            return;
        }
        match command {
            SleepTimerCommand::Set(choice) => {
                let now = Instant::now();
                let action = self.player_ctl.ui.sleep_timer_action;
                let Some(active) = ActiveSleepTimer::start(choice, action, now) else {
                    return;
                };
                let choice = active.choice;
                self.player_ctl.sleep_timer_active = Some(active.clone());
                self.player_ctl.ui.sleep_timer = Some(SleepTimerUi::from_active(&active, now));
                self.schedule_sleep_timer(cx);
                self.show_player_feedback(format!("Sleep timer · {}", choice.display_label()), cx);
            }
            SleepTimerCommand::Clear => {
                if self.player_ctl.sleep_timer_active.is_none() {
                    return;
                }
                self.player_ctl.clear_sleep_timer();
                self.show_player_feedback("Sleep timer cleared", cx);
            }
            SleepTimerCommand::CycleAction => {
                let next = self.player_ctl.ui.sleep_timer_action.next();
                self.player_ctl.ui.sleep_timer_action = next;
                if let Some(active) = self.player_ctl.sleep_timer_active.as_mut() {
                    active.action = next;
                }
                if let Some(timer) = self.player_ctl.ui.sleep_timer.as_mut() {
                    timer.action = next;
                }
                self.persist_sleep_timer_action(next, cx);
                self.show_player_feedback(format!("Sleep timer action · {}", next.label()), cx);
            }
        }
        self.sync_player_menu(cx);
        cx.notify();
    }
}
