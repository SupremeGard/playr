//! Player command dispatch, IPC/polling tasks, snapshot handling, Up-Next
//! countdown and verified episode navigation extracted from `app.rs`
//! (issue #126). Inherent impl placement in a sibling module changes no
//! behaviour; state ownership stays in the `*_ctl` cluster states.

use std::sync::mpsc;
use std::time::Instant;

use gpui_kit::{AppContext as _, Context, Window};

use super::app::VistoraView;
use super::app_helpers::{
    apply_seek_drag, external_handoff_should_close_player, player_command_for_ipc,
    resolve_player_return_page,
};
use super::navigation::Page;
use super::player_shell::{
    AudioSeed, AutoplayAttempt, SnapshotTracker, UpNextArm, autoplay_episode_coords,
    autoplay_episode_media_ref, autoplay_generation_consumed, loaded_series_for,
    serve_generation_is_current, should_autoplay_next_episode,
};
use super::player_snapshot::{PlayerSnapshot, parse_player_snapshot};
use super::services::MediaRef;
use super::services::episode_service;
use super::state::details_state::LoadedNeighbour;
use super::state::player_ui_state::{PlayerCommand, ab_loop_js};

impl VistoraView {
    /// Resolve verified episode-nav flags in the background when the
    /// loaded list could not seed them (issue #36): one TVMaze fetch
    /// via [`episode_service::episode_neighbors`], guarded by the
    /// serve generation and the session's media/coords so a stale
    /// completion never flags buttons for a newer play. Failures and
    /// `Ok` nones simply leave the buttons hidden.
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
        // `ctx` is `None` only while boot-blocked, where playback is
        // unreachable; skip the resolve defensively (flags stay hidden).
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
                // No page gate (issue #34): the generation + media
                // identity guards in `apply_episode_nav_flags`
                // already scope this to the live session, and the
                // mini-player's episode buttons need the flags
                // while browsing too.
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
        self.tasks.push(task);
    }

    /// Play the verified next (`next == true`) or previous episode
    /// (issue #36), mirroring [`Self::maybe_autoplay_next_episode`]'s
    /// verified-only resolution: the loaded list when it matches the
    /// series, else [`episode_service::episode_neighbors`] in the
    /// background. The neighbour ref is built by
    /// [`autoplay_episode_media_ref`] (clean title + `SxxExx` label +
    /// `sxxexx` play target, as in details' episode rows). No verified
    /// neighbour (final/first episode, unknown show, fetch error)
    /// keeps the current play and notes it in the status line.
    fn navigate_episode(&mut self, next: bool, window: &mut Window, cx: &mut Context<Self>) {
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
        match self.details_ctl.loaded_neighbour(&media, next) {
            LoadedNeighbour::Neighbour(neighbour) => {
                self.play_media(&neighbour, window, cx);
                return;
            }
            LoadedNeighbour::NoNeighbour => {
                self.set_status(format!(
                    "No {direction} episode listed for “{}”",
                    media.title
                ));
                cx.notify();
                return;
            }
            LoadedNeighbour::NotLoaded => {}
        }
        let generation = self.player_ctl.serve_generation;
        let title = media.title.clone();
        let (season, episode) = coords;
        // `ctx` is `None` only while boot-blocked, where playback is
        // unreachable; skip the navigation defensively.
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
                    return; // stale; a newer session owns the player
                };
                let target = match resolved {
                    Ok((next_episode, _prev_episode)) if next => next_episode,
                    Ok((_next_episode, prev_episode)) => prev_episode,
                    Err(_) => None,
                };
                if let Some((target_season, target_episode)) = target {
                    let neighbour =
                        autoplay_episode_media_ref(&current, target_season, target_episode);
                    view.play_media(&neighbour, window, cx);
                } else {
                    view.set_status(format!("No {direction} episode listed for “{title}”"));
                    cx.notify();
                }
            });
        });
        self.tasks.push(task);
    }

    /// Apply a player-page command to the WebView and optimistic UI state.
    pub(crate) fn handle_player_command(
        &mut self,
        command: PlayerCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        tracing::debug!("player command {command:?}");
        // Host-level debounce (see `PlayerShellState::admit_command`):
        // collapse duplicate deliveries of one physical press (IPC +
        // polling fallback, either order); related commands share a
        // slot, so an Esc that exits fullscreen cannot be immediately
        // followed by a duplicate-delivery Back closing the player.
        if !self.player_ctl.admit_command(&command, Instant::now()) {
            tracing::debug!("debounced duplicate {command:?}");
            return;
        }
        if matches!(
            command,
            PlayerCommand::TogglePlay
                | PlayerCommand::SeekTo(_)
                | PlayerCommand::SeekDrag(_)
                | PlayerCommand::SetVolume(_)
                | PlayerCommand::ToggleMute
                | PlayerCommand::ToggleSubtitles
                | PlayerCommand::AdjustSubtitleOffset(_)
                | PlayerCommand::CycleSubtitleSize
        ) {
            self.player_command_transport(command, cx);
        } else if matches!(
            command,
            PlayerCommand::CycleSpeed
                | PlayerCommand::CycleAudioTrack
                | PlayerCommand::ToggleChapterList
                | PlayerCommand::SetLoopA
                | PlayerCommand::SetLoopB
                | PlayerCommand::ClearLoop
        ) {
            self.player_command_prefs(command, cx);
        } else if matches!(
            command,
            PlayerCommand::CancelUpNext
                | PlayerCommand::PlayUpNextNow
                | PlayerCommand::NextEpisode
                | PlayerCommand::PrevEpisode
        ) {
            self.player_command_episode_nav(command, window, cx);
        } else {
            match command {
                PlayerCommand::Fullscreen => {
                    // OS fullscreen is a full-Player-page layout (the
                    // sync in `sync_fullscreen_layout` exits it off-page),
                    // so a fullscreen gesture aimed at the mini surface
                    // (page double-click/`F` via IPC or polling) expands
                    // to the full player instead of flashing fullscreen.
                    if !matches!(self.page, Page::Player)
                        && self.player_ctl.player_webview.is_some()
                    {
                        self.page = Page::Player;
                    } else {
                        self.set_player_fullscreen(window, !self.player_ctl.player_fullscreen);
                    }
                }
                PlayerCommand::Expand => {
                    // Mini expand (issue #34): back to the full Player
                    // page with the same WebView session untouched — no
                    // reload, same position. No-op without a live session.
                    if self.player_ctl.player_webview.is_some() {
                        self.page = Page::Player;
                    }
                }
                PlayerCommand::Close => {
                    // Mini close (issue #34): end the session (history
                    // rules unchanged in `close_player`) but STAY on the
                    // current page. The #38 return-page navigation is
                    // exclusive to the full player's Back/OpenExternal.
                    self.close_player(cx);
                }
                PlayerCommand::Back => {
                    if self.player_ctl.player_fullscreen {
                        // First Back leaves fullscreen and stays on
                        // the player; a second one leaves the player.
                        self.set_player_fullscreen(window, false);
                    } else {
                        let return_page =
                            resolve_player_return_page(self.player_ctl.take_return_page());
                        self.close_player(cx);
                        self.page = return_page;
                    }
                }
                PlayerCommand::Escape => {
                    // Escape dismisses the Up-Next card first (issue
                    // #67), then only exits fullscreen; it never leaves
                    // the player (that is the Back button's job). Outside
                    // fullscreen/card this is a deliberate no-op.
                    if self.player_ctl.up_next_pending.is_some()
                        || self.player_ctl.ui.up_next.is_some()
                    {
                        self.clear_up_next();
                    } else if self.player_ctl.player_fullscreen {
                        self.set_player_fullscreen(window, false);
                    }
                }
                PlayerCommand::Retry => {
                    // Temporary failure only: clear the note, show the
                    // spinner again, and re-issue play. The stall counter
                    // lives in the polling closure, which detects this
                    // cleared note and resets itself — resetting it here
                    // is not possible (and not needed once media flows,
                    // since any non-empty snapshot resets it too).
                    self.player_ctl.ui.clear_error_for_retry();
                    self.eval_player_js(cx, "window.__vistora?.play()");
                }
                PlayerCommand::OpenExternal => self.player_command_open_external(cx),
                _ => unreachable!("grouped dispatch above handles the remaining variants"),
            }
        }
        cx.notify();
    }

    fn player_command_transport(&mut self, command: PlayerCommand, cx: &mut Context<Self>) {
        match command {
            PlayerCommand::TogglePlay => {
                let to_play = self.player_ctl.ui.toggle_play();
                self.eval_player_js(
                    cx,
                    if to_play {
                        "window.__vistora?.play()"
                    } else {
                        "window.__vistora?.pause()"
                    },
                );
            }
            PlayerCommand::SeekTo(secs) => {
                self.eval_player_js(cx, &format!("window.__vistora?.seek({secs:.3})"));
                self.player_ctl.ui.seek_to(secs);
            }
            PlayerCommand::SeekDrag(event) => {
                if let Some(secs) = apply_seek_drag(&mut self.player_ctl.ui, event) {
                    self.eval_player_js(cx, &format!("window.__vistora?.seek({secs:.3})"));
                }
            }
            PlayerCommand::SetVolume(volume) => {
                self.eval_player_js(cx, &format!("window.__vistora?.setVolume({volume:.3})"));
                self.player_ctl.ui.apply_volume(volume);
            }
            PlayerCommand::ToggleMute => {
                self.eval_player_js(cx, "window.__vistora?.toggleMute()");
                self.player_ctl.ui.toggle_mute();
            }
            PlayerCommand::ToggleSubtitles => {
                let enabled = self.player_ctl.toggle_subtitles();
                self.eval_player_js(cx, &format!("window.__vistora?.setSubtitles({enabled})"));
            }
            PlayerCommand::AdjustSubtitleOffset(delta) => {
                let next = self.player_ctl.adjust_subtitle_offset(delta);
                self.eval_player_js(cx, &format!("window.__vistora?.setSubOffset({next:.3})"));
                // Persist the delay default immediately (issue #55).
                self.persist_subtitle_delay(next, cx);
            }
            PlayerCommand::CycleSubtitleSize => {
                let next = self.player_ctl.cycle_subtitle_size();
                self.eval_player_js(cx, &format!("window.__vistora?.setSubSize({next})"));
                // Persist the size default immediately (issue #55).
                self.persist_subtitle_size(next, cx);
            }
            _ => unreachable!("grouped dispatch guarantees only this helper's variants reach here"),
        }
    }

    fn player_command_prefs(&mut self, command: PlayerCommand, cx: &mut Context<Self>) {
        match command {
            PlayerCommand::CycleSpeed => {
                let next = self.player_ctl.cycle_speed();
                self.eval_player_js(cx, &format!("window.__vistora?.setSpeed({next:.3})"));
                // Speed persists immediately on cycle (issue #36).
                self.persist_playback_speed(next, cx);
            }
            PlayerCommand::CycleAudioTrack => {
                if let Some(index) = self.player_ctl.cycle_audio_track() {
                    self.eval_player_js(
                        cx,
                        &format!("window.__vistora?.selectAudioTrack({index})"),
                    );
                    // Persist the audio preference immediately
                    // (issue #55); a manual cycle also supersedes
                    // any pending seed for this session.
                    self.persist_audio_track(index, cx);
                }
            }
            PlayerCommand::ToggleChapterList => {
                // Issue #67: flips only when probed chapters exist;
                // the button itself renders only then, so this is
                // belt-and-braces for stale command deliveries.
                self.player_ctl.ui.toggle_chapter_list();
            }
            PlayerCommand::SetLoopA | PlayerCommand::SetLoopB => {
                // Issue #67: markers validate against the current
                // position/duration in the pure setter (B <= A and
                // A >= B rejected unchanged), then mirror to the
                // bridge, which repeats the range on `timeupdate`.
                // A rejected set re-evals the unchanged markers —
                // harmless and keeps bridge/host from drifting.
                let is_b = matches!(command, PlayerCommand::SetLoopB);
                let (a, b) = self.player_ctl.ui.set_loop_marker(is_b);
                let js = ab_loop_js(a, b);
                self.eval_player_js(cx, &js);
            }
            PlayerCommand::ClearLoop => {
                self.player_ctl.ui.clear_loop();
                let js = ab_loop_js(None, None);
                self.eval_player_js(cx, &js);
            }
            _ => unreachable!("grouped dispatch guarantees only this helper's variants reach here"),
        }
    }

    fn player_command_episode_nav(
        &mut self,
        command: PlayerCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            PlayerCommand::CancelUpNext => self.clear_up_next(),
            PlayerCommand::PlayUpNextNow => self.fire_up_next(window, cx),
            PlayerCommand::NextEpisode => {
                // Issue #67 key gate: episode shortcuts (and the
                // buttons, which only render when verified) fire
                // only when the shell verified that neighbour —
                // never a guessed ±1. Resolution itself stays
                // verified-list-only inside `navigate_episode`.
                if self.player_ctl.ui.has_next_episode {
                    self.navigate_episode(true, window, cx);
                } else if let Some(media) = &self.player_ctl.player_media {
                    self.set_status(format!("No next episode listed for “{}”", media.title));
                }
            }
            PlayerCommand::PrevEpisode => {
                if self.player_ctl.ui.has_prev_episode {
                    self.navigate_episode(false, window, cx);
                } else if let Some(media) = &self.player_ctl.player_media {
                    self.set_status(format!("No previous episode listed for “{}”", media.title));
                }
            }
            _ => unreachable!("grouped dispatch guarantees only this helper's variants reach here"),
        }
    }

    fn player_command_open_external(&mut self, cx: &mut Context<Self>) {
        // Capture before `close_player` clears `player_media`
        // and resets `player_state`: stash the position for
        // `play_external` to resume from (only when there is a
        // media to launch, so the one-shot value cannot leak
        // into a later fresh play).
        let media = self.player_ctl.player_media.clone();
        self.player_ctl
            .stash_fallback_position(media.is_some(), self.player_ctl.ui.position_secs);
        // Tear the integrated session down for *every*
        // session kind (served, local/direct, remuxed, and a
        // latched runtime failure over a live WebView), not
        // just served ones: otherwise the WebView keeps
        // playing (and polling) alongside the external
        // player and the page stays on Player. The position
        // was captured above, before `close_player` resets
        // it, and `play_external` still owns the
        // duplicate-launch guard (set before spawn, cleared
        // on every completion path).
        let has_target = media
            .as_ref()
            .is_some_and(|media| media.play_target.is_some());
        if external_handoff_should_close_player(
            media.is_some(),
            has_target,
            self.player_ctl.external_launch_in_progress,
        ) {
            let return_page = resolve_player_return_page(self.player_ctl.take_return_page());
            self.close_player(cx);
            self.page = return_page;
        }
        if let Some(media) = media {
            self.play_external(&media, cx);
        }
    }

    /// Drain page-side IPC messages from the embedded player's
    /// `wry` handler and dispatch them through
    /// [`Self::handle_player_command`] (mirrors the polling task's
    /// `mpsc` + `background_spawn(recv)` pattern). Started once per
    /// WebView creation: the starter `take()`s `player_ipc_rx`, so
    /// on the WebView-reuse path (or any second call) it sees `None`
    /// and spawns nothing. The task ends when the channel closes —
    /// dropping `player_webview` in `close_player` drops the sole
    /// sender in the `wry` handler, `recv` errors, and the loop
    /// breaks. Unknown bodies are debug-logged only (see
    /// [`player_command_for_ipc`]).
    pub(crate) fn start_player_ipc_task(&mut self, cx: &mut Context<Self>) {
        let Some(rx) = self.player_ctl.player_ipc_rx.take() else {
            return;
        };
        let task = cx.spawn(async move |this, cx| {
            loop {
                let rx2 = rx.clone();
                let received = cx
                    .background_spawn(async move {
                        rx2.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .recv()
                    })
                    .await;
                let Ok(body) = received else {
                    break; // channel closed: WebView gone, end task
                };
                let _ =
                    this.update_in(cx, |view, window, cx| match player_command_for_ipc(&body) {
                        Some(command) => {
                            view.player_ctl.note_ipc_command(&command, Instant::now());
                            view.handle_player_command(command, window, cx);
                        }
                        None => {
                            tracing::debug!(body = %body.trim(), "player: unknown ipc message");
                        }
                    });
            }
        });
        self.tasks.push(task);
    }

    /// Poll the embedded player's `state()` snapshot ~every 700ms while
    /// it exists, keeping position/duration/playing UI state truthful.
    ///
    /// Error state machine, driven by the bridge's `error` /
    /// `errorMessage` fields (see `stream_format_service`):
    ///
    /// * Unsupported/decoder codes latch `can_embed = false` with
    ///   `fallback_reason`/`embed_note` set (the external-player
    ///   offer). Once latched, snapshots only update position/
    ///   duration — re-applying them would churn the latched notes
    ///   every tick, and `Retry` is not offered in that state.
    /// * Temporary/unknown codes set `error_note` (Retry panel) and
    ///   stop the spinner; polling continues so a later recovery (or
    ///   the user pressing Retry) is picked up.
    /// * No error but no media at all (`snapshot_is_empty`) for
    ///   [`STALL_POLL_THRESHOLD`] consecutive polls is also a
    ///   temporary failure ("still loading"), never a fallback offer;
    ///   any non-empty snapshot resets the counter and clears the note.
    pub(crate) fn start_player_polling(&mut self, cx: &mut Context<Self>) {
        if self.player_ctl.player_polling {
            return;
        }
        self.player_ctl.player_polling = true;
        let (tx, rx) = mpsc::channel::<String>();
        let rx = std::sync::Arc::new(std::sync::Mutex::new(rx));
        let task = cx.spawn(async move |this, cx| {
            let mut started = false;
            let mut empty_polls: u32 = 0;
            let mut had_error_note = false;
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(700))
                    .await;
                let webview = this
                    .update(cx, |view, cx| {
                        let Some(webview) = view.player_ctl.player_webview.clone() else {
                            view.player_ctl.player_polling = false;
                            return None;
                        };
                        if !started {
                            view.eval_player_js(cx, "window.__vistora?.play()");
                        }
                        Some(webview)
                    })
                    .unwrap_or_default();
                let Some(webview) = webview else {
                    break;
                };
                started = true;
                let txc = tx.clone();
                webview.update(cx, |view, _| {
                    let _ = view.raw().evaluate_script_with_callback(
                        "JSON.stringify(window.__vistora ? window.__vistora.state() : {})",
                        move |json| {
                            let _ = txc.send(json);
                        },
                    );
                });
                let rx2 = rx.clone();
                let received = cx
                    .background_spawn(async move {
                        rx2.lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner)
                            .recv()
                    })
                    .await;
                let Ok(json) = received else {
                    continue;
                };
                let Ok(outer) = serde_json::from_str::<serde_json::Value>(&json) else {
                    continue;
                };
                // `evaluate_script_with_callback` JSON-encodes its result,
                // so a `JSON.stringify(...)` payload arrives double-encoded
                // (a JSON string containing JSON): unwrap one layer.
                let state = match &outer {
                    serde_json::Value::String(inner) => {
                        serde_json::from_str::<serde_json::Value>(inner)
                            .unwrap_or(serde_json::Value::Null)
                    }
                    other => other.clone(),
                };
                let snapshot = parse_player_snapshot(&state);
                let _ = this.update_in(cx, |view, window, cx| {
                    view.handle_polled_player_snapshot(
                        &snapshot,
                        SnapshotTracker {
                            empty_polls: &mut empty_polls,
                            had_error_note: &mut had_error_note,
                        },
                        window,
                        cx,
                    );
                });
            }
        });
        self.tasks.push(task);
    }

    /// Apply one polled bridge snapshot inside the polling loop:
    /// reconcile it, execute gesture-fallback commands, run the
    /// autoplay-next completion transition (issue #25), then apply a
    /// pending history resume. Split out of `start_player_polling`
    /// (which has no `Window`) so this `Window`-needing tail lives in
    /// a named method.
    fn handle_polled_player_snapshot(
        &mut self,
        snapshot: &PlayerSnapshot,
        tracker: SnapshotTracker<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let generation_before = self.player_ctl.serve_generation;
        let was_completed = self.player_ctl.player_completed;
        // Apply seeded prefs to a fresh page once (issue #36, stage
        // 1 → 2): this snapshot was captured before the apply, so its
        // volume/muted/rate/audio must not reconcile this tick; the
        // next snapshot (stage 2) reflects the applied values and
        // reconciles normally, clearing the stage.
        let prefs_just_applied = self.player_ctl.prefs_apply_pending();
        if prefs_just_applied {
            for js in self.player_ctl.prefs_apply_js() {
                self.eval_player_js(cx, &js);
            }
            self.player_ctl.mark_prefs_applied();
        }
        // `apply_player_snapshot` has no `Window`, so it
        // returns counter-fallback commands for the
        // caller (which has one) to execute.
        let pending = self.player_ctl.apply_player_snapshot(
            snapshot,
            tracker,
            !prefs_just_applied,
            self.settings_ctl
                .settings
                .playback_mode
                .allows_fallback_offer(),
        );
        self.player_ctl
            .clear_prefs_stage_after_snapshot(prefs_just_applied);
        // Stored audio-track seed (issue #55): apply on the first
        // poll reporting a positive track count, then clear the
        // pending flag whether it applied or the index is out of
        // range for this session. Unknown counts (-1) keep it
        // pending and apply nothing — no UI pretends otherwise.
        if let AudioSeed::Applied(index) = self
            .player_ctl
            .consume_audio_seed(snapshot.audio_count, self.settings_ctl.settings.audio_track)
        {
            self.eval_player_js(cx, &format!("window.__vistora?.selectAudioTrack({index})"));
            self.player_ctl.ui.audio_active = Some(index);
        }
        for command in pending {
            self.handle_player_command(command, window, cx);
        }
        // Autoplay-next (issue #25): only the false→true
        // completion transition in this snapshot can
        // start an attempt (the consumed-marker inside
        // makes it one-shot per session; see
        // `maybe_autoplay_next_episode`). Runs after the
        // gesture commands above, so an Escape/Back that
        // closed the player wins. The marker clears
        // whenever the latch is false (replay / fresh
        // session), re-arming a later completion.
        self.player_ctl.clear_autoplay_marker_if_not_completed();
        self.maybe_autoplay_next_episode(
            !was_completed && self.player_ctl.player_completed,
            window,
            cx,
        );
        // Up-Next countdown tick (issue #67): after autoplay above
        // (its consumed-marker suppresses re-arming while armed), so
        // an expiry fire bumps the generation and the resume guard
        // below (`generation_before`) correctly skips this snapshot.
        self.tick_up_next(window, cx);
        // Apply a pending history resume once the bridge
        // reports a positive duration (on the first poll
        // the `started` play above may already have fired —
        // that is fine, the seek lands within a poll or
        // two). Near the end (`pos >= d - 5`) the resume is
        // dropped deliberately and playback continues from
        // the beginning. Duration still unknown: keep the
        // pending position for the next poll.
        // Skipped when autoplay just started the next
        // episode (generation changed: this snapshot's
        // duration belongs to the previous episode) and
        // while ended (no resume seek on a finished
        // session; the next session's first poll applies
        // its own resume).
        // Live-session gate instead of a page gate (issue #34): the
        // resume seek is a bridge call on the same single session, so
        // it applies identically from the mini-player strip.
        if self.player_ctl.player_webview.is_some()
            && self.player_ctl.ui.can_embed
            && !self.player_ctl.player_completed
            && serve_generation_is_current(generation_before, self.player_ctl.serve_generation)
            && let Some(pos) = self.player_ctl.take_resume_seek(snapshot.duration)
        {
            self.eval_player_js(cx, &format!("window.__vistora?.seek({pos:.3})"));
            self.eval_player_js(cx, "window.__vistora?.play()");
        }
        cx.notify();
    }

    /// Drop any armed Up-Next countdown and its card (issue #67).
    /// Idempotent; called on cancel/Esc, every new play, and close.
    pub(crate) fn clear_up_next(&mut self) {
        self.player_ctl.clear_up_next();
    }

    /// Start (or count down to) a verified next episode (issue #67).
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
            UpNextArm::None => {}
            UpNextArm::PlayNow => self.play_media(&next_media, window, cx),
            UpNextArm::Countdown => cx.notify(),
        }
    }

    /// Fire the armed Up-Next play now (expiry or Play-now): takes
    /// the pending play, clears its card, and routes it through the
    /// normal `play_media` path (moderation/PIN gates included).
    /// Stale-generation pendings are dropped, never played.
    fn fire_up_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(media) = self.player_ctl.fire_up_next() {
            self.play_media(&media, window, cx);
        }
    }

    /// Poll-tick the Up-Next countdown (issue #67): update the
    /// card's remaining seconds, cancel stale/replayed pendings, or
    /// fire at the deadline. Runs after
    /// [`Self::maybe_autoplay_next_episode`] in the poll handler,
    /// whose consumed-marker keeps it from re-arming while a
    /// countdown is pending for this generation.
    fn tick_up_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(media) = self.player_ctl.tick_up_next(Instant::now()) {
            self.play_media(&media, window, cx);
        }
    }

    /// Autoplay the next episode after integrated playback ends (issue #25),
    /// called on the `player_completed` false→true latch transition.
    ///
    /// Integrated only (external plays never latch completion, so never reach
    /// here) and verified-list only: the next episode comes from
    /// `episode_service` over the verified episode list (already-loaded list
    /// or a background TVMaze resolution, season rollover included). No
    /// episode number is ever guessed from history — no verified next simply
    /// stops with the completed state intact and no error. A resolved next
    /// goes through `start_up_next` (instant at a `0s` countdown, else the
    /// cancelable Up-Next card); the Player-page gate is unchanged, so
    /// mini-player completion never arms a countdown. Loop safety: the
    /// attempt is consumed for the current `serve_generation` before
    /// resolving and the latch is cleared before the next play, so re-polled
    /// `ended=true` snapshots cannot re-trigger.
    fn maybe_autoplay_next_episode(
        &mut self,
        completed_transition: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Gate + one-attempt consume live on the controller (#84):
        // exactly one attempt per completion/session, committed
        // before any resolution or play, so neither re-polled
        // `ended=true` snapshots nor a stale background completion
        // can start a second one.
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

        // Fast path: the verified list for this series is already
        // loaded (details page state) — resolve purely, no network.
        match self.details_ctl.loaded_neighbour(media, true) {
            LoadedNeighbour::Neighbour(next_media) => {
                self.start_up_next(*next_media, generation, window, cx);
                return;
            }
            LoadedNeighbour::NoNeighbour => return,
            LoadedNeighbour::NotLoaded => {}
        }

        // Slow path: resolve the verified next episode in the
        // background over the TVMaze list (cached on disk by
        // `tvmaze::episodes`). Never guess S/E+1 from history.
        // `ctx` is `None` only while boot-blocked, where playback is
        // unreachable; skip the resolve defensively (the attempt is
        // already consumed, so autoplay simply stops).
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
                // Stale attempt: a newer session owns the player, or
                // this completion was already consumed/replayed
                // (the polling caller clears the marker when the
                // latch goes false), or playback is no longer ended.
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
                // Any resolution failure (unknown show, transport)
                // and `Ok(None)` (final listed episode) stop here:
                // completed state stays, no error is shown.
                if let Some(next) = resolved.ok().flatten()
                    && should_autoplay_next_episode(
                        view.settings_ctl.settings.autoplay_next_episode,
                        true,
                        true,
                        current.play_target.is_some(),
                    )
                {
                    let next_media = autoplay_episode_media_ref(&current, next.0, next.1);
                    view.start_up_next(next_media, generation, window, cx);
                }
            });
        });
        self.tasks.push(task);
    }
}
