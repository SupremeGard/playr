use std::rc::Rc;
use std::time::Instant;

use gpui_kit::component::WindowExt as _;
use gpui_kit::{AppContext as _, Context, ParentElement as _, Styled as _, Window, div, relative};

use super::super::app::VistoraView;
use super::super::pages::player_episodes::{
    EpisodeCloseHandler, EpisodePlayHandler, PlayerEpisodesInit, PlayerEpisodesSheet,
};
use super::super::player_shell::{
    AutoplayAttempt, UpNextArm, autoplay_episode_coords, autoplay_generation_consumed,
    loaded_series_for, serve_generation_is_current, should_autoplay_next_episode,
};
use super::super::services::settings_service::TorrentStartIntent;
use super::super::services::{MediaRef, episode_service, library_service};
use super::super::state::details_state::LoadedNeighbour;

impl VistoraView {
    pub(crate) fn open_player_episodes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(media) = self.player_ctl.player_media.clone() else {
            return;
        };
        let Some(current) = episode_service::autoplay_episode_coords(&media) else {
            return;
        };
        let preloaded = self.details_ctl.loaded_series_for_media(&media).cloned();
        let local_episodes =
            library_service::local_series_episode_map(&self.library_ctl.library, &media);
        let profile_ctx = self.profile_ctx().cloned();
        let view = cx.entity().downgrade();
        let play: EpisodePlayHandler = Rc::new(move |target, window, cx| {
            let _ = view.update(cx, |view, cx| view.play_media(&target, window, cx));
        });
        let close_view = cx.entity().downgrade();
        let close: EpisodeCloseHandler = Rc::new(move |window, cx| {
            if window.has_active_sheet(cx) {
                window.close_sheet(cx);
            }
            let _ = close_view.update(cx, |view, cx| {
                view.player_ctl.last_back_at = None;
                view.claim_player_root_focus(window, cx);
                cx.notify();
            });
        });
        let init = PlayerEpisodesInit {
            media,
            current,
            preloaded,
            local_episodes,
            profile_ctx,
            play,
            close: close.clone(),
        };
        let sheet = cx.new(|cx| PlayerEpisodesSheet::new(init, cx));
        window.open_sheet(cx, move |sheet_builder, _window, _cx| {
            let on_close = close.clone();
            sheet_builder
                .title(div())
                .size(relative(1.0))
                .resizable(false)
                .p_0()
                .child(sheet.clone())
                .on_close(move |_event, window, cx| on_close(window, cx))
        });
        cx.notify();
    }

    pub(crate) fn episode_nav_flags_for(&self, media: &MediaRef) -> (bool, bool) {
        if let Some(neighbors) =
            library_service::local_episode_neighbors(&self.library_ctl.library, media)
        {
            return (neighbors.next.is_some(), neighbors.prev.is_some());
        }
        self.details_ctl.episode_nav_flags(media)
    }

    pub(crate) fn maybe_spawn_episode_nav_flag_resolve(&mut self, cx: &mut Context<Self>) {
        let Some(media) = self.player_ctl.player_media.clone() else {
            return;
        };
        if media.play_target.is_none() {
            return;
        }
        let Some(coords) = autoplay_episode_coords(&media) else {
            return;
        };
        let local_flags =
            library_service::local_episode_neighbors(&self.library_ctl.library, &media)
                .map(|neighbors| (neighbors.next.is_some(), neighbors.prev.is_some()));
        if let Some(flags) = local_flags {
            let generation = self.player_ctl.serve_generation;
            let title = media.title.clone();
            if self
                .player_ctl
                .apply_episode_nav_flags(generation, &title, coords, flags)
            {
                cx.notify();
            }
            return;
        }
        if loaded_series_for(
            &self.details_ctl.episodes_state,
            self.details_ctl.selected.as_ref(),
            &media,
        )
        .is_some()
        {
            return;
        }
        let generation = self.player_ctl.serve_generation;
        let title = media.title.clone();
        let (season, episode) = coords;
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        let task = cx.spawn(async move |this, cx| {
            let bg_title = title.clone();
            let resolved = cx
                .background_spawn(async move {
                    episode_service::episode_neighbors(&ctx, &bg_title, season, episode)
                })
                .await;
            let _ = this.update(cx, move |view, cx| {
                if let Ok((next, prev)) = resolved
                    && view.player_ctl.apply_episode_nav_flags(
                        generation,
                        &title,
                        (season, episode),
                        (next.is_some(), prev.is_some()),
                    )
                {
                    cx.notify();
                }
            });
        });
        task.detach();
    }

    pub(super) fn navigate_episode(
        &mut self,
        next: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(media) = self.player_ctl.player_media.clone() else {
            return;
        };
        let Some(coords) = autoplay_episode_coords(&media) else {
            return;
        };
        if media.play_target.is_none() {
            return;
        }
        let direction = if next { "next" } else { "previous" };
        let intent = if next {
            TorrentStartIntent::Automatic
        } else {
            TorrentStartIntent::Manual
        };
        if let Some(neighbors) =
            library_service::local_episode_neighbors(&self.library_ctl.library, &media)
        {
            let target = if next { neighbors.next } else { neighbors.prev };
            if let Some(neighbour) = target {
                self.play_media_with_torrent_intent(&neighbour, window, cx, intent);
            } else {
                self.set_status(
                    format!("No {direction} episode listed for “{}”", media.title),
                    cx,
                );
                cx.notify();
            }
            return;
        }
        match self.details_ctl.loaded_neighbour(&media, next) {
            LoadedNeighbour::Neighbour(neighbour) => {
                self.play_media_with_torrent_intent(&neighbour, window, cx, intent);
                return;
            }
            LoadedNeighbour::NoNeighbour => {
                self.set_status(
                    format!("No {direction} episode listed for “{}”", media.title),
                    cx,
                );
                cx.notify();
                return;
            }
            LoadedNeighbour::NotLoaded => {}
        }
        let generation = self.player_ctl.serve_generation;
        let title = media.title.clone();
        let (season, episode) = coords;
        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        let task = cx.spawn(async move |this, cx| {
            let bg_title = title.clone();
            let resolved = cx
                .background_spawn(async move {
                    episode_service::episode_neighbors(&ctx, &bg_title, season, episode)
                })
                .await;
            let _ = this.update_in(cx, move |view, window, cx| {
                let Some(current) =
                    view.player_ctl
                        .nav_completion_media(generation, &title, (season, episode))
                else {
                    return;
                };
                let target = match resolved {
                    Ok((next_episode, _prev_episode)) if next => next_episode,
                    Ok((_next_episode, prev_episode)) => prev_episode,
                    Err(_) => None,
                };
                if let Some((target_season, target_episode)) = target {
                    let neighbour =
                        episode_service::episode_media_ref(&current, target_season, target_episode);
                    view.play_media_with_torrent_intent(&neighbour, window, cx, intent);
                } else {
                    view.set_status(format!("No {direction} episode listed for “{title}”"), cx);
                    cx.notify();
                }
            });
        });
        task.detach();
    }

    pub(crate) fn clear_up_next(&mut self) {
        self.player_ctl.clear_up_next();
    }

    fn start_up_next(
        &mut self,
        next_media: MediaRef,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match self.player_ctl.arm_up_next(
            &next_media,
            generation,
            self.settings_ctl.settings.autoplay_next_episode,
            self.settings_ctl.settings.autoplay_countdown_secs,
        ) {
            UpNextArm::None => {
                self.trigger_sleep_timer_at_stop(cx);
            }
            UpNextArm::PlayNow => {
                self.player_ctl.sleep_timer_continue_for_autoplay = true;
                self.play_media_with_torrent_intent(
                    &next_media,
                    window,
                    cx,
                    TorrentStartIntent::Automatic,
                );
            }
            UpNextArm::Countdown => cx.notify(),
        }
    }

    pub(super) fn fire_up_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(media) = self.player_ctl.fire_up_next() {
            self.player_ctl.sleep_timer_continue_for_autoplay = true;
            self.play_media_with_torrent_intent(&media, window, cx, TorrentStartIntent::Automatic);
        }
    }

    pub(crate) fn tick_up_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(media) = self.player_ctl.tick_up_next(Instant::now()) {
            self.player_ctl.sleep_timer_continue_for_autoplay = true;
            self.play_media_with_torrent_intent(&media, window, cx, TorrentStartIntent::Automatic);
        }
    }

    pub(super) fn maybe_autoplay_next_episode(
        &mut self,
        completed_transition: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(attempt): Option<AutoplayAttempt> = self.player_ctl.begin_autoplay_attempt(
            self.settings_ctl.settings.autoplay_next_episode,
            completed_transition,
            self.page,
        ) else {
            return;
        };
        let generation = attempt.generation;
        let media = &attempt.media;
        let coords = attempt.coords;

        let local_neighbors =
            library_service::local_episode_neighbors(&self.library_ctl.library, media);
        if let Some(neighbors) = local_neighbors {
            if let Some(next_media) = neighbors.next {
                self.start_up_next(next_media, generation, window, cx);
            } else {
                self.trigger_sleep_timer_at_stop(cx);
            }
            return;
        }
        match self.details_ctl.loaded_neighbour(media, true) {
            LoadedNeighbour::Neighbour(next_media) => {
                self.start_up_next(*next_media, generation, window, cx);
                return;
            }
            LoadedNeighbour::NoNeighbour => {
                self.trigger_sleep_timer_at_stop(cx);
                return;
            }
            LoadedNeighbour::NotLoaded => {}
        }

        let Some(ctx) = self.profile_ctx().cloned() else {
            return;
        };
        let title = media.title.clone();
        let (season, episode) = coords;
        let task = cx.spawn(async move |this, cx| {
            let bg_title = title.clone();
            let resolved = cx
                .background_spawn(async move {
                    episode_service::next_episode(&ctx, &bg_title, season, episode)
                })
                .await;
            let _ = this.update_in(cx, move |view, window, cx| {
                if !serve_generation_is_current(generation, view.player_ctl.serve_generation)
                    || !autoplay_generation_consumed(
                        view.player_ctl.autoplay_consumed_generation,
                        generation,
                    )
                    || !view.player_ctl.player_completed
                {
                    return;
                }
                let Some(current) = view.player_ctl.player_media.clone() else {
                    return;
                };
                if current.title != title
                    || autoplay_episode_coords(&current) != Some((season, episode))
                {
                    return;
                }
                if let Some(next) = resolved.ok().flatten()
                    && should_autoplay_next_episode(
                        view.settings_ctl.settings.autoplay_next_episode,
                        true,
                        true,
                        current.play_target.is_some(),
                    )
                {
                    let next_media = episode_service::episode_media_ref(&current, next.0, next.1);
                    view.start_up_next(next_media, generation, window, cx);
                } else {
                    view.trigger_sleep_timer_at_stop(cx);
                }
            });
        });
        task.detach();
    }
}
