use std::time::Instant;

use super::super::app::{
    UpNextDecision, UpNextPending, UpNextTick, up_next_arm_action, up_next_should_play_now,
    up_next_tick,
};
use super::super::navigation::Page;
use super::super::services::MediaRef;
use super::super::services::settings_service;
use super::super::state::player_ui_state::UpNextCard;
use super::{PlayerShellState, serve_generation_is_current};

pub(crate) use super::super::services::episode_service::autoplay_episode_coords;
#[cfg(test)]
pub(crate) use super::super::services::episode_service::episode_nav_flags_from_list;
#[cfg(test)]
use super::super::services::{MediaKind, episode_service};
pub(crate) use super::super::state::details_state::loaded_series_for;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AutoplayAttempt {
    pub(crate) generation: u64,
    pub(crate) media: MediaRef,
    pub(crate) coords: (u32, u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpNextArm {
    None,
    PlayNow,
    Countdown,
}

impl PlayerShellState {
    pub(crate) const fn clear_autoplay_marker_if_not_completed(&mut self) {
        if !self.player_completed {
            self.autoplay_consumed_generation = None;
        }
    }

    pub(crate) const fn consume_autoplay_attempt(&mut self, generation: u64) -> bool {
        if autoplay_generation_consumed(self.autoplay_consumed_generation, generation) {
            return false;
        }
        self.autoplay_consumed_generation = Some(generation);
        true
    }

    pub(crate) fn begin_autoplay_attempt(
        &mut self,
        autoplay_enabled: bool,
        completed_transition: bool,
        current_page: Page,
    ) -> Option<AutoplayAttempt> {
        if !autoplay_enabled || !completed_transition {
            return None;
        }
        if current_page != Page::Player
            || autoplay_generation_consumed(
                self.autoplay_consumed_generation,
                self.serve_generation,
            )
        {
            return None;
        }
        let media = self.player_media.clone()?;
        let coords = autoplay_episode_coords(&media)?;
        media.play_target.as_ref()?;
        let generation = self.serve_generation;
        if !self.consume_autoplay_attempt(generation) {
            return None;
        }
        Some(AutoplayAttempt {
            generation,
            media,
            coords,
        })
    }

    pub(crate) fn nav_completion_media(
        &self,
        generation: u64,
        title: &str,
        coords: (u32, u32),
    ) -> Option<MediaRef> {
        if !serve_generation_is_current(generation, self.serve_generation) {
            return None;
        }
        let current = self.player_media.as_ref()?;
        if current.title != title || autoplay_episode_coords(current) != Some(coords) {
            return None;
        }
        Some(current.clone())
    }

    pub(crate) fn apply_episode_nav_flags(
        &mut self,
        generation: u64,
        title: &str,
        coords: (u32, u32),
        flags: (bool, bool),
    ) -> bool {
        if self
            .nav_completion_media(generation, title, coords)
            .is_none()
        {
            return false;
        }
        self.ui.has_next_episode = flags.0;
        self.ui.has_prev_episode = flags.1;
        true
    }

    pub(crate) fn clear_up_next(&mut self) {
        self.up_next_pending = None;
        self.ui.up_next = None;
    }

    pub(crate) fn arm_up_next(
        &mut self,
        next_media: &MediaRef,
        generation: u64,
        autoplay_enabled: bool,
        countdown_raw: u32,
    ) -> UpNextArm {
        let countdown_secs = settings_service::sanitize_autoplay_countdown_secs(countdown_raw);
        match up_next_arm_action(
            should_autoplay_next_episode(
                autoplay_enabled,
                true,
                true,
                next_media.play_target.is_some(),
            ),
            countdown_secs,
        ) {
            UpNextDecision::None => UpNextArm::None,
            UpNextDecision::PlayNow => {
                self.player_completed = false;
                self.clear_up_next();
                UpNextArm::PlayNow
            }
            UpNextDecision::Countdown => {
                self.up_next_pending = Some(UpNextPending::new(
                    next_media.clone(),
                    generation,
                    Instant::now(),
                    countdown_secs,
                ));
                self.ui.up_next = Some(UpNextCard {
                    title: next_media.title.clone(),
                    episode_label: next_media.episode_label.clone(),
                    remaining_secs: countdown_secs,
                });
                UpNextArm::Countdown
            }
        }
    }

    pub(crate) fn fire_up_next(&mut self) -> Option<MediaRef> {
        let pending = self.up_next_pending.take()?;
        self.ui.up_next = None;
        if !up_next_should_play_now(&pending, self.serve_generation) {
            return None;
        }
        self.player_completed = false;
        Some(pending.media)
    }

    pub(crate) fn tick_up_next(&mut self, now: Instant) -> Option<MediaRef> {
        match up_next_tick(
            self.up_next_pending.as_ref(),
            self.serve_generation,
            self.player_completed,
            now,
        ) {
            UpNextTick::None => None,
            UpNextTick::Cancel => {
                self.clear_up_next();
                None
            }
            UpNextTick::Remaining(secs) => {
                if let Some(card) = &mut self.ui.up_next {
                    card.remaining_secs = secs;
                }
                None
            }
            UpNextTick::Fire => self.fire_up_next(),
        }
    }
}

#[must_use]
#[expect(
    clippy::fn_params_excessive_bools,
    reason = "the four independent autoplay gates as a decision table"
)]
pub(crate) const fn should_autoplay_next_episode(
    autoplay_enabled: bool,
    completed_transition: bool,
    has_verified_next: bool,
    has_playable_source: bool,
) -> bool {
    autoplay_enabled && completed_transition && has_verified_next && has_playable_source
}

#[must_use]
pub(crate) const fn autoplay_generation_consumed(consumed: Option<u64>, generation: u64) -> bool {
    match consumed {
        Some(consumed_generation) => consumed_generation == generation,
        None => false,
    }
}

#[cfg(test)]
mod tests;
