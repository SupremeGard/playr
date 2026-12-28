use std::time::Duration;

use gpui_kit::Context;

use super::next_auto_slide;

const ROTATION_INTERVAL_SECS: u64 = 8;

pub(super) struct HeroState {
    index: usize,
    slide_count: usize,
    paused: bool,
    auto_rotate: bool,
    timer_started: bool,
}

impl HeroState {
    pub(super) const fn new() -> Self {
        Self {
            index: 0,
            slide_count: 0,
            paused: false,
            auto_rotate: true,
            timer_started: false,
        }
    }

    pub(super) fn sync(
        &mut self,
        slide_count: usize,
        auto_rotate: bool,
        cx: &mut Context<Self>,
    ) -> usize {
        self.slide_count = slide_count;
        self.auto_rotate = auto_rotate;
        if slide_count == 0 {
            self.index = 0;
        } else if self.index >= slide_count {
            self.index = slide_count - 1;
        }
        if auto_rotate && slide_count > 1 && !self.timer_started {
            self.start_timer(cx);
        }
        self.index
    }

    fn start_timer(&mut self, cx: &mut Context<Self>) {
        self.timer_started = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(ROTATION_INTERVAL_SECS))
                    .await;
                let keep = this.update(cx, HeroState::advance_on_tick).unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach();
    }

    fn advance_on_tick(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.auto_rotate {
            self.timer_started = false;
            return false;
        }
        if let Some(next) =
            next_auto_slide(self.index, self.slide_count, self.paused, self.auto_rotate)
        {
            self.index = next;
            cx.notify();
        }
        true
    }

    pub(super) fn select(&mut self, index: usize, cx: &mut Context<Self>) {
        if index < self.slide_count && self.index != index {
            self.index = index;
            cx.notify();
        }
    }

    pub(super) const fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }
}
