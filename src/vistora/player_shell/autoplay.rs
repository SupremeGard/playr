//! Up-Next autoplay for the player shell (issue #99).
//!
//! Split move-only from `player_shell_state.rs`: the verified-next-episode
//! countdown arm/tick/fire cycle and the episode-coordinate helpers the
//! details page also reads.

use std::time::Instant;

use super::super::app::{
    UpNextDecision, UpNextPending, UpNextTick, up_next_arm_action, up_next_should_play_now,
    up_next_tick,
};
use super::super::navigation::Page;
use super::super::services::episode_service::{self, SeriesEpisodes};
use super::super::services::settings_service;
use super::super::services::{MediaKind, MediaRef};
use super::super::state::details_state::EpisodesState;
use super::super::state::player_ui_state::UpNextCard;
use super::{PlayerShellState, serve_generation_is_current};

/// A consumed autoplay-next attempt (#84): the session
/// `generation` the attempt was consumed for, the live series
/// `media`, and its `(season, episode)` `coords`. The shell
/// resolves the verified next episode against these and routes
/// the result through `start_up_next` (generation-guarded).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AutoplayAttempt {
    pub(crate) generation: u64,
    pub(crate) media: MediaRef,
    pub(crate) coords: (u32, u32),
}

/// Outcome of [`PlayerShellState::arm_up_next`] (issue #84).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpNextArm {
    None,
    PlayNow,
    Countdown,
}

impl PlayerShellState {
    /// Clear the autoplay consumed-generation marker whenever the
    /// completion latch is false (replay / fresh session), re-arming
    /// a later completion (issue #84: moved from the shell).
    pub(crate) const fn clear_autoplay_marker_if_not_completed(&mut self) {
        if !self.player_completed {
            self.autoplay_consumed_generation = None;
        }
    }

    /// Consume this session's one autoplay attempt for `generation`
    /// (#84 slice 39): `false` when already consumed, otherwise set
    /// the marker and return `true`.
    pub(crate) const fn consume_autoplay_attempt(&mut self, generation: u64) -> bool {
        if autoplay_generation_consumed(self.autoplay_consumed_generation, generation) {
            return false;
        }
        self.autoplay_consumed_generation = Some(generation);
        true
    }

    /// Begin this session's one autoplay-next attempt (#84: the
    /// gate + consume preamble moved from the shell's
    /// `maybe_autoplay_next_episode`). `None` — without consuming
    /// the attempt — when autoplay is disabled, this poll is not
    /// the completion transition, the shell is not on the Player
    /// page, the generation was already consumed, there is no live
    /// media/episode coords, or the series has no playable source.
    /// On success the attempt is consumed *before* any resolution
    /// or play, exactly as the shell did inline.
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
        // Same playable-source gate as the details Next-up row: the
        // series ref must carry a confirmed `play_target`.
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

    /// Current media for an episode-navigation completion (#84
    /// slice 42): `Some` clone only when `generation` is still
    /// current and the live media still matches `title`/`coords`;
    /// stale, mismatched, or media-less completions are `None`.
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

    /// Apply resolved `(has_next, has_prev)` flags to `self.ui` (#84
    /// slice 42): only when [`Self::nav_completion_media`] matches
    /// the live session, so a stale completion never flags buttons
    /// for a newer play. Returns whether the flags applied, for the
    /// shell's notify decision.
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

    /// Drop any armed Up-Next countdown and its card (issue #67).
    /// Idempotent; called on cancel/Esc, every new play, and close.
    pub(crate) fn clear_up_next(&mut self) {
        self.up_next_pending = None;
        self.ui.up_next = None;
    }

    /// Start (or count down to) a verified next episode (issue #84:
    /// moved from the shell, which passes the autoplay setting and
    /// raw countdown in and acts on the returned [`UpNextArm`] —
    /// playing now via `play_media`, or notifying for the card).
    ///
    /// Callers have already passed the legacy autoplay gates via
    /// [`should_autoplay_next_episode`] and consumed this
    /// generation's one attempt. With a `0s` countdown setting this
    /// is the exact legacy behaviour (consume the latch, play now);
    /// otherwise the play is armed generation-guarded and the poll
    /// tick ([`Self::tick_up_next`]) fires it at the deadline. The
    /// completion latch stays set while counting, so re-polled
    /// `ended=true` snapshots cannot re-arm, and a replay
    /// (`ended=false`) cancels via the tick.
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

    /// Fire the armed Up-Next play now (expiry or Play-now): takes
    /// the pending play, clears its card, and returns it for the
    /// shell to route through the normal `play_media` path
    /// (moderation/PIN gates included). Stale-generation pendings
    /// are dropped, never played. Moved from the shell (issue #84);
    /// shared by the tick's Fire path and the Play-now command.
    pub(crate) fn fire_up_next(&mut self) -> Option<MediaRef> {
        let pending = self.up_next_pending.take()?;
        self.ui.up_next = None;
        if !up_next_should_play_now(&pending, self.serve_generation) {
            return None;
        }
        self.player_completed = false;
        Some(pending.media)
    }

    /// Poll-tick the Up-Next countdown (issue #84: moved from the
    /// shell): update the card's remaining seconds, cancel
    /// stale/replayed pendings, or fire at the deadline. The shell
    /// routes a `Some(media)` return through `play_media`; stale
    /// pendings are dropped silently, as the shell's `fire_up_next`
    /// did.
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

/// Whether integrated playback completion may autoplay the next
/// episode (issue #25): only when the user opted in
/// (`autoplay_next_episode`, default off), this snapshot is the
/// false→true completion transition (not a re-polled latched
/// `ended`), a verified next episode exists in the TVMaze list, and
/// the series has a playable source (the same `play_target` gate as
/// the details Next-up row).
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

/// Whether autoplay was already consumed for player session
/// `generation`: the one-shot guard against `ended` re-fire loops
/// (re-polled `ended=true` snapshots, or a stale snapshot landing
/// after the latch was consumed). A new session bumps
/// `serve_generation`, so its completion may autoplay again; a
/// replay (`ended=false`) clears the consumed marker in the polling
/// caller, so re-ending after a replay may autoplay again too.
#[must_use]
pub(crate) const fn autoplay_generation_consumed(consumed: Option<u64>, generation: u64) -> bool {
    match consumed {
        Some(consumed_generation) => consumed_generation == generation,
        None => false,
    }
}

/// Current-episode `(season, episode)` for autoplay, from the played
/// series ref's `episode_label` (`S01E02`, as details episode refs
/// carry). `None` for movies, label-less plays (e.g. local files,
/// whose refs carry no clean series label) and season-only labels —
/// no verifiable current episode, so no autoplay guess is made.
#[must_use]
pub(crate) fn autoplay_episode_coords(media: &MediaRef) -> Option<(u32, u32)> {
    if !matches!(
        media.kind,
        MediaKind::Series | MediaKind::Season | MediaKind::Episode
    ) {
        return None;
    }
    let info = crate::release::parse(media.episode_label.as_deref()?);
    Some((info.season?, info.episode?))
}

/// The playable ref for the autoplay-next episode. Mirrors
/// `episode_media_ref` in `pages/details.rs` (read-only there): the
/// clean series title stays (history/resume key on it), the episode's
/// own `SxxExx` label replaces any stale one, and only `play_target`
/// carries the `sxxexx` token the backend uses to pick the file.
#[must_use]
pub(crate) fn autoplay_episode_media_ref(media: &MediaRef, season: u32, episode: u32) -> MediaRef {
    let mut next = media.clone();
    next.episode_label = Some(format!("S{season:02}E{episode:02}"));
    next.play_target = Some(format!("{} s{season:02}e{episode:02}", media.title));
    next
}

/// `(has_next, has_prev)` for `(season, episode)` against an
/// already-loaded verified episode list (issue #36). Pure:
/// verified-list only, never a guessed `±1`.
pub(crate) fn episode_nav_flags_from_list(
    series: &SeriesEpisodes,
    season: u32,
    episode: u32,
) -> (bool, bool) {
    (
        episode_service::next_after_episode(series, season, episode).is_some(),
        episode_service::prev_before_episode(series, season, episode).is_some(),
    )
}

/// The already-loaded verified episode list for `media`, when the
/// details-page list (`episodes_state`) is for this series (issue
/// #25/#36 fast path). Mirrors the matching rule in
/// [`crate::vistora::app::VistoraView::maybe_autoplay_next_episode`].
pub(crate) fn loaded_series_for<'a>(
    episodes_state: &'a EpisodesState,
    selected: Option<&MediaRef>,
    media: &MediaRef,
) -> Option<&'a SeriesEpisodes> {
    let EpisodesState::Ready(series) = episodes_state else {
        return None;
    };
    let loaded_for_series = series
        .show_name
        .trim()
        .eq_ignore_ascii_case(media.title.trim())
        || selected.is_some_and(|selected| selected.title == media.title);
    loaded_for_series.then_some(series)
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use crate::vistora::state::player_ui_state::PlayerUiState;

    use super::super::player_shell_state_fixture;
    use super::*;
    fn player_ui_with_up_next_card(episode_label: &str) -> PlayerUiState {
        PlayerUiState {
            up_next: Some(UpNextCard {
                title: "Dark".to_string(),
                episode_label: Some(episode_label.to_string()),
                remaining_secs: 5,
            }),
            ..Default::default()
        }
    }

    fn autoplay_series_ref(episode_label: Option<&str>) -> MediaRef {
        MediaRef {
            id: "tmdb-tv-1".to_string(),
            title: "Dark".to_string(),
            kind: MediaKind::Series,
            episode_label: episode_label.map(str::to_string),
            play_target: Some("Dark".to_string()),
            ..MediaRef::default()
        }
    }

    #[test]
    fn player_shell_state_clear_autoplay_marker_only_when_not_completed() {
        let mut state = player_shell_state_fixture();
        state.autoplay_consumed_generation = Some(7);
        state.clear_autoplay_marker_if_not_completed();
        assert_eq!(state.autoplay_consumed_generation, None);

        let mut state = player_shell_state_fixture();
        state.player_completed = true;
        state.autoplay_consumed_generation = Some(7);
        state.clear_autoplay_marker_if_not_completed();
        assert_eq!(
            state.autoplay_consumed_generation,
            Some(7),
            "completed latch keeps the consumed marker"
        );
    }

    #[test]
    fn player_shell_state_arm_up_next_play_now_clears_completed_pending_and_card() {
        use super::UpNextArm;
        let mut state = player_shell_state_fixture();
        state.player_completed = true;
        state.up_next_pending = Some(super::UpNextPending::new(
            autoplay_series_ref(Some("S01E02")),
            0,
            Instant::now(),
            5,
        ));
        state.ui = player_ui_with_up_next_card("S01E02");
        let media = autoplay_series_ref(Some("S01E03"));
        assert!(
            media.play_target.is_some(),
            "fixture media carries a playable source"
        );
        // Raw countdown 0 (sanitize keeps 0) is the legacy play-now.
        let outcome = state.arm_up_next(&media, 0, true, 0);
        assert_eq!(outcome, UpNextArm::PlayNow);
        assert!(!state.player_completed, "play-now consumes the latch");
        assert!(state.up_next_pending.is_none(), "pending cleared");
        assert!(state.ui.up_next.is_none(), "card cleared");
    }

    #[test]
    fn player_shell_state_arm_up_next_countdown_arms_pending_and_card() {
        use super::UpNextArm;
        let mut state = player_shell_state_fixture();
        state.player_completed = true;
        state.ui = PlayerUiState::default();
        let media = autoplay_series_ref(Some("S01E03"));
        // `sanitize_autoplay_countdown_secs` clamps to `0..=30`, so
        // raw 5 stays 5.
        let outcome = state.arm_up_next(&media, 7, true, 5);
        assert_eq!(outcome, UpNextArm::Countdown);
        assert!(
            state.player_completed,
            "latch stays set while counting down"
        );
        let pending = state
            .up_next_pending
            .as_ref()
            .expect("countdown arms a pending play");
        assert_eq!(pending.generation, 7, "pending keeps the armed generation");
        assert_eq!(pending.media, media, "pending keeps the armed media");
        let card = state.ui.up_next.as_ref().expect("countdown shows the card");
        assert_eq!(card.title, "Dark");
        assert_eq!(card.episode_label.as_deref(), Some("S01E03"));
        assert_eq!(card.remaining_secs, 5);
    }

    #[test]
    fn player_shell_state_arm_up_next_none_leaves_state_untouched() {
        use super::UpNextArm;
        let mut state = player_shell_state_fixture();
        state.player_completed = true;
        state.up_next_pending = Some(super::UpNextPending::new(
            autoplay_series_ref(Some("S01E02")),
            3,
            Instant::now(),
            5,
        ));
        state.ui = player_ui_with_up_next_card("S01E02");
        let card_before = state.ui.up_next.clone();
        let media = autoplay_series_ref(Some("S01E03"));
        let outcome = state.arm_up_next(&media, 3, false, 5);
        assert_eq!(outcome, UpNextArm::None);
        assert!(
            state.player_completed,
            "autoplay-off arm must not consume the latch"
        );
        let pending = state
            .up_next_pending
            .as_ref()
            .expect("autoplay-off arm keeps the existing pending");
        assert_eq!(pending.generation, 3);
        assert_eq!(pending.media.episode_label.as_deref(), Some("S01E02"));
        assert_eq!(
            state.ui.up_next, card_before,
            "autoplay-off arm keeps the card"
        );
    }

    #[test]
    fn player_shell_state_tick_up_next_remaining_updates_card_and_keeps_pending() {
        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        state.player_completed = true;
        // Fixture `serve_generation` is 0; armed for 5s, ticked 1s in.
        state.up_next_pending = Some(super::UpNextPending::new(
            autoplay_series_ref(Some("S01E03")),
            0,
            now,
            5,
        ));
        state.ui = player_ui_with_up_next_card("S01E03");
        assert_eq!(state.tick_up_next(now + Duration::from_secs(1)), None);
        assert!(
            state.up_next_pending.is_some(),
            "still counting, pending kept"
        );
        assert_eq!(
            state
                .ui
                .up_next
                .as_ref()
                .expect("card kept while counting")
                .remaining_secs,
            4,
            "1s elapsed of 5s (ceiling-rounded)"
        );
        assert!(
            state.player_completed,
            "latch stays set while counting down"
        );
    }

    #[test]
    fn player_shell_state_tick_up_next_cancel_clears_stale_pending_and_card() {
        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        state.player_completed = true;
        state.up_next_pending = Some(super::UpNextPending::new(
            autoplay_series_ref(Some("S01E03")),
            0,
            now,
            5,
        ));
        state.ui = player_ui_with_up_next_card("S01E03");
        // A newer session superseded the armed generation.
        state.serve_generation = 1;
        assert_eq!(state.tick_up_next(now), None);
        assert!(state.up_next_pending.is_none(), "stale pending dropped");
        assert!(state.ui.up_next.is_none(), "stale card dropped");
    }

    #[test]
    fn player_shell_state_tick_up_next_fire_returns_media_and_clears() {
        let now = Instant::now();
        let mut state = player_shell_state_fixture();
        state.player_completed = true;
        // Armed for 5s, ticked 10s in: the deadline has passed.
        state.up_next_pending = Some(super::UpNextPending::new(
            autoplay_series_ref(Some("S01E03")),
            0,
            now,
            5,
        ));
        state.ui = player_ui_with_up_next_card("S01E03");
        let fired = state
            .tick_up_next(now + Duration::from_secs(10))
            .expect("deadline passed, armed play fires");
        assert_eq!(fired, autoplay_series_ref(Some("S01E03")));
        assert!(state.up_next_pending.is_none(), "fired pending taken");
        assert!(state.ui.up_next.is_none(), "fired card cleared");
        assert!(!state.player_completed, "fire consumes the latch");
    }

    #[test]
    fn player_shell_state_fire_up_next_stale_generation_drops_without_playing() {
        let mut state = player_shell_state_fixture();
        state.player_completed = true;
        // Pending armed for generation 8; fixture session is 0.
        state.up_next_pending = Some(super::UpNextPending::new(
            autoplay_series_ref(Some("S01E03")),
            8,
            Instant::now(),
            5,
        ));
        state.ui = player_ui_with_up_next_card("S01E03");
        assert_eq!(state.fire_up_next(), None);
        assert!(state.up_next_pending.is_none(), "stale pending taken");
        assert!(state.ui.up_next.is_none(), "stale card cleared");
        assert!(
            state.player_completed,
            "stale fire leaves the completion latch unchanged"
        );
    }

    #[test]
    fn begin_autoplay_attempt_gates_without_consuming_and_consumes_once() {
        use crate::vistora::navigation::Page;
        let mut state = player_shell_state_fixture();
        state.serve_generation = 3;
        state.player_media = Some(autoplay_series_ref(Some("S01E02")));

        // Disabled setting, non-transition poll, wrong page: no
        // attempt, and nothing consumed.
        assert!(
            state
                .begin_autoplay_attempt(false, true, Page::Player)
                .is_none(),
            "autoplay setting off never begins"
        );
        assert!(
            state
                .begin_autoplay_attempt(true, false, Page::Player)
                .is_none(),
            "a re-polled latched ended is not a transition"
        );
        assert!(
            state
                .begin_autoplay_attempt(true, true, Page::Home)
                .is_none(),
            "mini-player completion never begins an attempt"
        );
        assert_eq!(
            state.autoplay_consumed_generation, None,
            "refused gates consume nothing"
        );

        // Unplayable series (no play_target): no attempt, no consume.
        state.player_media = Some(MediaRef {
            play_target: None,
            ..autoplay_series_ref(Some("S01E02"))
        });
        assert!(
            state
                .begin_autoplay_attempt(true, true, Page::Player)
                .is_none(),
            "no playable source never begins"
        );
        assert_eq!(
            state.autoplay_consumed_generation, None,
            "unplayable refusal consumes nothing"
        );

        // Success: consumed for the live generation, media + coords
        // captured; a second begin for the same generation refuses.
        state.player_media = Some(autoplay_series_ref(Some("S01E02")));
        let attempt = state
            .begin_autoplay_attempt(true, true, Page::Player)
            .expect("all gates pass begins the attempt");
        assert_eq!(attempt.generation, 3, "attempt carries the live generation");
        assert_eq!(attempt.coords, (1, 2), "attempt carries the episode coords");
        assert_eq!(
            attempt.media.title, "Dark",
            "attempt carries the live media"
        );
        assert_eq!(
            state.autoplay_consumed_generation,
            Some(3),
            "begin consumes the generation before resolution"
        );
        assert!(
            state
                .begin_autoplay_attempt(true, true, Page::Player)
                .is_none(),
            "one attempt per session generation"
        );
    }

    #[test]
    fn should_autoplay_requires_setting_transition_verified_next_and_source() {
        // Only the all-true row plays the next episode.
        assert!(should_autoplay_next_episode(true, true, true, true));
        for (setting, transition, verified, source) in [
            (false, true, true, true),
            (true, false, true, true),
            (true, true, false, true),
            (true, true, true, false),
            (false, false, false, false),
        ] {
            assert!(
                !should_autoplay_next_episode(setting, transition, verified, source),
                "setting={setting} transition={transition} verified={verified} source={source}"
            );
        }
    }

    #[test]
    fn autoplay_generation_consumed_only_for_the_same_generation() {
        assert!(!autoplay_generation_consumed(None, 3));
        assert!(autoplay_generation_consumed(Some(3), 3));
        assert!(!autoplay_generation_consumed(Some(3), 4));
    }

    #[test]
    fn consume_autoplay_attempt_is_one_shot_per_generation() {
        let mut state = player_shell_state_fixture();
        assert!(
            state.consume_autoplay_attempt(3),
            "first attempt consumes generation 3"
        );
        assert_eq!(state.autoplay_consumed_generation, Some(3));
        assert!(
            !state.consume_autoplay_attempt(3),
            "same generation cannot consume twice"
        );
        assert_eq!(state.autoplay_consumed_generation, Some(3));
        assert!(
            state.consume_autoplay_attempt(4),
            "a new generation may consume again"
        );
        assert_eq!(state.autoplay_consumed_generation, Some(4));
    }

    #[test]
    fn player_ctl_nav_completion_media_guards_generation_title_and_coords() {
        let mut ctl = player_shell_state_fixture();
        ctl.serve_generation = 7;
        let media = autoplay_series_ref(Some("S01E02"));
        ctl.player_media = Some(media.clone());
        assert_eq!(
            ctl.nav_completion_media(7, "Dark", (1, 2)),
            Some(media),
            "current generation with matching title and coords returns the current media"
        );
        assert_eq!(
            ctl.nav_completion_media(8, "Dark", (1, 2)),
            None,
            "stale generation never resolves to the current media"
        );
        assert_eq!(
            ctl.nav_completion_media(7, "Other", (1, 2)),
            None,
            "title mismatch never resolves to the current media"
        );
        assert_eq!(
            ctl.nav_completion_media(7, "Dark", (1, 3)),
            None,
            "coords mismatch never resolves to the current media"
        );
        assert_eq!(
            ctl.nav_completion_media(7, "Dark", (2, 2)),
            None,
            "a different season also mismatches the coords"
        );
        ctl.player_media = None;
        assert_eq!(
            ctl.nav_completion_media(7, "Dark", (1, 2)),
            None,
            "no current media resolves to nothing"
        );
    }

    #[test]
    fn player_ctl_apply_episode_nav_flags_only_on_match() {
        let mut ctl = player_shell_state_fixture();
        ctl.serve_generation = 7;
        ctl.player_media = Some(autoplay_series_ref(Some("S01E02")));
        ctl.ui = PlayerUiState {
            has_next_episode: false,
            has_prev_episode: true,
            ..PlayerUiState::default()
        };
        for (generation, title, coords, why) in [
            (8_u64, "Dark", (1_u32, 2_u32), "stale generation"),
            (7, "Other", (1, 2), "title mismatch"),
            (7, "Dark", (1, 3), "coords mismatch"),
        ] {
            assert!(
                !ctl.apply_episode_nav_flags(generation, title, coords, (true, false)),
                "{why} does not apply"
            );
            assert_eq!(
                (ctl.ui.has_next_episode, ctl.ui.has_prev_episode),
                (false, true),
                "{why} leaves the ui flags unchanged"
            );
        }
        // No current media at all also never applies.
        ctl.player_media = None;
        assert!(
            !ctl.apply_episode_nav_flags(7, "Dark", (1, 2), (true, false)),
            "no current media does not apply"
        );
        assert_eq!(
            (ctl.ui.has_next_episode, ctl.ui.has_prev_episode),
            (false, true),
            "no current media leaves the ui flags unchanged"
        );
        ctl.player_media = Some(autoplay_series_ref(Some("S01E02")));
        assert!(
            ctl.apply_episode_nav_flags(7, "Dark", (1, 2), (true, false)),
            "matching generation, title and coords applies"
        );
        assert_eq!(
            (ctl.ui.has_next_episode, ctl.ui.has_prev_episode),
            (true, false),
            "flags are written verbatim on a match"
        );
        assert!(
            ctl.apply_episode_nav_flags(7, "Dark", (1, 2), (false, true)),
            "a second match applies again"
        );
        assert_eq!(
            (ctl.ui.has_next_episode, ctl.ui.has_prev_episode),
            (false, true),
            "flags are replaced, not OR-ed, on each apply"
        );
    }

    #[test]
    fn autoplay_episode_coords_need_a_series_episode_label() {
        assert_eq!(
            autoplay_episode_coords(&autoplay_series_ref(Some("S01E02"))),
            Some((1, 2))
        );
        assert_eq!(
            autoplay_episode_coords(&autoplay_series_ref(Some("S02E10"))),
            Some((2, 10))
        );
        // No label / season-only label: no verifiable current episode.
        assert_eq!(autoplay_episode_coords(&autoplay_series_ref(None)), None);
        assert_eq!(
            autoplay_episode_coords(&autoplay_series_ref(Some("S01"))),
            None
        );
        // Movies never autoplay into a next episode.
        let mut movie = autoplay_series_ref(Some("S01E02"));
        movie.kind = MediaKind::Movie;
        assert_eq!(autoplay_episode_coords(&movie), None);
    }

    #[test]
    fn autoplay_episode_media_ref_mirrors_details_next_up_construction() {
        let base = autoplay_series_ref(Some("S01E02"));
        let next = autoplay_episode_media_ref(&base, 2, 1);
        assert_eq!(next.title, "Dark", "clean series title is kept");
        assert_eq!(next.episode_label.as_deref(), Some("S02E01"));
        assert_eq!(next.play_target.as_deref(), Some("Dark s02e01"));
        assert_eq!(next.id, base.id, "same series identity as details rows");
    }

    #[test]
    fn episode_nav_flags_from_loaded_list_only() {
        use crate::vistora::services::episode_service::{
            EpisodeView, SeasonEpisodes, SeriesEpisodes,
        };
        let view = |season: u32, episode: u32| EpisodeView {
            season,
            episode,
            title: None,
            watched: false,
            image: None,
            runtime: None,
        };
        let series = SeriesEpisodes {
            show_name: "Dark".to_string(),
            show_id: 1,
            poster_url: None,
            seasons: vec![
                SeasonEpisodes {
                    season: 1,
                    episodes: vec![view(1, 1), view(1, 2)],
                },
                SeasonEpisodes {
                    season: 2,
                    episodes: vec![view(2, 1)],
                },
            ],
        };
        assert_eq!(episode_nav_flags_from_list(&series, 1, 1), (true, false));
        assert_eq!(episode_nav_flags_from_list(&series, 1, 2), (true, true));
        assert_eq!(episode_nav_flags_from_list(&series, 2, 1), (false, true));
        let empty = SeriesEpisodes {
            seasons: vec![],
            ..series.clone()
        };
        assert_eq!(episode_nav_flags_from_list(&empty, 1, 1), (false, false));
    }
}
