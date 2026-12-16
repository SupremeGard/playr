//! Playback routing, serve/remux/embedded-session lifecycle and external
//! handoff extracted from `app.rs` (issue #126). Inherent impl placement in
//! a sibling module changes no behaviour; state ownership stays in the
//! `*_ctl` cluster states.

use std::sync::mpsc;
use std::time::Instant;

use gpui_kit::{App, AppContext as _, Context, Window};

use super::app::VistoraView;
use super::app_helpers::{
    chapter_uis, file_url_for_path, is_same_play_request, mark_unavailable_by_id,
    not_embeddable_note, player_html_path, probed_direct_external_reason, seeded_player_prefs,
    write_player_html,
};
use super::components::states::LoadState;
use super::navigation::Page;
use super::player_shell::serve_generation_is_current;
use super::services::MediaRef;
use super::services::diagnostics_service;
use super::services::history_service;
use super::services::library_service::{self, TargetKind};
use super::services::playback_decision::{Decision, FallbackReason, PlaybackMode, assess, decide};
use super::services::playback_service::{self, PlayRequest, PlaybackEvent};
use super::services::remux_service;
use super::services::settings_service;
use super::services::stream_format_service::{self, EmbedPlan};
use super::state::player_ui_state::PlayerUiState;

/// Arguments for `VistoraView::open_embedded_player_url` (issue #126):
/// the subtitle track/lang/note triple is threaded verbatim from the
/// serve outcome, so it travels as one documented bundle instead of
/// five loose parameters.
struct EmbeddedOpenArgs<'a> {
    media: &'a MediaRef,
    source_url: &'a str,
    subtitle_track: Option<stream_format_service::SubtitleTrack>,
    subtitle_lang: Option<String>,
    subtitle_error: Option<String>,
}

/// One in-flight serve's launch context (issue #126): the media and
/// the playback mode captured when the serve started, threaded into
/// the outcome handler so the mode cannot drift mid-serve.
struct ServeLaunch {
    media: MediaRef,
    mode: PlaybackMode,
}

impl VistoraView {
    /// Whether the moderation play-path gate refuses `media`
    /// (issue #83, #84: extracted so `play_media` stays in budget):
    /// only an `Allow` verdict passes (blocked and uncertain both
    /// refuse), and the safe filter can only be lifted by the admin
    /// env override — never by a user setting. For Title targets
    /// the target text is the title itself.
    fn play_path_blocked(&self, media: &MediaRef, target: &str) -> bool {
        !self.profiles_ctl.visibility.play_path_allowed(
            &media.title,
            target,
            Some(&media.source_label),
        )
    }

    /// Playback Manager entry point: route one Play request by mode
    /// (`settings.playback_mode`, Track B; the legacy
    /// `embedded_player` bool is only its mirror now) and target kind,
    /// with Track A's pure [`decide`] as the decision point for every
    /// integrated attempt. Integrated playback is always tried first
    /// in the integrated modes; the external player is launched
    /// directly only in [`PlaybackMode::AlwaysExternal`] (the user's
    /// explicit choice) or for web-page targets (below). Everything
    /// else that the integrated player cannot play becomes an
    /// explicit fallback offer — never a silent external launch.
    /// Issue #60 availability revalidation: report (and flip the row
    /// unavailable) when the local file vanished after the scan.
    /// Returns `true` when the play must be refused.
    fn refuse_missing_local_file(&mut self, media: &MediaRef, cx: &mut Context<Self>) -> bool {
        let Some(reason) = library_service::missing_local_file_reason(media) else {
            return false;
        };
        mark_unavailable_by_id(&mut self.library_ctl.library, &media.id);
        mark_unavailable_by_id(&mut self.search_ctl.results, &media.id);
        if let Some(selected) = self.details_ctl.selected.as_mut() {
            let selected = std::slice::from_mut(selected);
            mark_unavailable_by_id(selected, &media.id);
        }
        self.library_ctl.bump_pool_rev();
        self.set_status_error(reason);
        cx.notify();
        true
    }

    pub(crate) fn play_media(
        &mut self,
        media: &MediaRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profiles_ctl.pin_locked() {
            cx.notify();
            return; // issue #58: nothing plays from a locked profile
        }
        let Some(target) = media.play_target.clone() else {
            self.set_status_error(format!(
                "No playable source confirmed for “{}” yet",
                media.title
            ));
            cx.notify();
            return;
        };
        // Defense-in-depth playback gate, before any routing at all
        // (issue #83: the gate now lives in
        // `visibility_service::VisibilityPolicy::play_path_allowed`):
        // only an :Allow verdict passes (blocked and uncertain both
        // refuse), and the safe filter can only be lifted by the admin
        // env override — never by a user setting. For Title targets
        // the target text is the title itself.
        if self.play_path_blocked(media, &target) {
            self.set_status_error(format!("Blocked by adult-content filter: {}", media.title));
            cx.notify();
            return;
        }
        // Issue #60 availability revalidation: a local file deleted
        // (or moved) after the scan refuses here, at press time, with
        // the reason on the status line — before any routing can hand
        // the stale path to a player. The row is also flipped to
        // unavailable so it stops presenting as playable. One stat;
        // the same probe class other handlers already run here.
        if self.refuse_missing_local_file(media, cx) {
            return;
        }
        // Re-click guard: the Player page already showing this exact
        // media must not relaunch a serve/external session. (Serve
        // paths are generation-guarded and `play_external` has its
        // own launch guard; this covers the page already open here.)
        if self.page == Page::Player
            && self
                .player_ctl
                .player_media
                .as_ref()
                .is_some_and(|current| is_same_play_request(current, media))
        {
            return;
        }
        // A new play cancels any armed Up-Next countdown (issue
        // #67): the expiry/play-now paths pre-take their pending, so
        // reaching here with one armed means a superseding play.
        self.clear_up_next();
        // Remember where Back should land (#38): the page playback
        // starts from. Superseding plays from the Player page itself
        // (autoplay-next, Next/Prev) keep the original origin.
        self.player_ctl.capture_return_page(self.page);
        let mode = self.settings_ctl.settings.playback_mode;
        // Unprobed at dispatch: an embeddable container reads
        // `Unchecked` here, never verified-`Embeddable` (see
        // `playback_decision::assess`). Local files get their codec
        // pre-flight later, in `open_embedded_player`.
        let assessment = assess(&target, None);
        tracing::debug!(
            "play target={target:?} mode={mode:?} embedded_player={} kind={:?} compat={:?} container={:?} plan={:?}",
            self.settings_ctl.settings.embedded_player,
            library_service::classify(&target),
            assessment.compat,
            assessment.container,
            assessment.plan,
        );
        // Compat mode: the user's explicit choice to always use the
        // external player, whatever the format.
        if mode == PlaybackMode::AlwaysExternal {
            self.play_external(media, cx);
            return;
        }
        let kind = library_service::classify(&target);
        if crate::media::is_magnet(&target) {
            self.start_serve_play(media, cx);
            return;
        }
        if kind == TargetKind::Title {
            self.start_serve_title_play(media, cx);
            return;
        }
        if kind == TargetKind::WebPage {
            // A web page (watch page, article URL) has no integrated
            // path at all: it must be resolved by the external
            // yt-dlp pipeline, so this is not a fallback launch for
            // integrated-capable media — it is the only path that can
            // play the target. `play_external` announces it on the
            // status line ("Playing … in your player…").
            self.play_external(media, cx);
            return;
        }
        // LocalFile / DirectMedia (including extensionless direct
        // streams, whose plan is Unknown): let `decide` pick, on the
        // assessment's lexical plan — identical to the former direct
        // `embed_plan` call, so every decision here is preserved.
        match decide(mode, assessment.plan, None, None) {
            Decision::PlayIntegrated => {
                self.open_embedded_player(media, &target, window, cx);
            }
            Decision::RemuxThenIntegrate => {
                if kind == TargetKind::LocalFile {
                    // Local MKV/TS file: try a fast copy-remux to MP4
                    // in the background instead of silently handing
                    // the file to an external player.
                    self.start_local_remux(media, &target, cx);
                } else {
                    // A remote remux candidate cannot be remuxed off
                    // disk here; present it as unsupported instead of
                    // launching externally.
                    self.show_reason(
                        media,
                        FallbackReason::UnsupportedContainer("this container".to_string()),
                        mode,
                        cx,
                    );
                }
            }
            decision @ (Decision::OfferFallback { .. } | Decision::IntegratedFailed { .. }) => {
                self.apply_decision(media, decision, cx);
            }
            // Unreachable for the integrated modes with no probe or
            // runtime error (`decide` handled AlwaysExternal above),
            // but stay total: ExternalNow keeps the mode's explicit
            // meaning, TemporaryFailure asks the user to retry.
            Decision::ExternalNow => self.play_external(media, cx),
            Decision::TemporaryFailure => {
                self.set_status_error(format!(
                    "Couldn’t play “{}” right now — please try again",
                    media.title
                ));
                cx.notify();
            }
        }
    }

    /// Serve a magnet via the embedded torrent engine and play the
    /// served URL in-app when it arrives (or show the
    /// not-embeddable Player page when the served file cannot embed).
    fn start_serve_play(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        let Some(target) = media.play_target.clone() else {
            self.set_status_error(format!(
                "No playable source confirmed for “{}” yet",
                media.title
            ));
            cx.notify();
            return;
        };
        let title = media.title.clone();
        let vpn_iface = self.settings_ctl.settings.vpn_iface.clone();
        let subtitle_lang = self.settings_ctl.settings.subtitle_lang.clone();
        self.begin_serve(
            media,
            cx,
            format!("Starting “{}” over the torrent engine…", media.title),
            move |tx| {
                let mut request = playback_service::ServeRequest::new(target, title);
                request.vpn_iface = vpn_iface;
                request.include_subtitles = true;
                request.subtitle_lang = subtitle_lang;
                playback_service::serve_magnet(request, move |outcome| {
                    let _ = tx.send(outcome);
                });
            },
        );
    }

    /// Resolve a bare title over the catalog, then serve the first
    /// embeddable workable match in-app (later hits are preferred
    /// over an external-only first hit; if none embed, the
    /// not-embeddable Player page is shown).
    fn start_serve_title_play(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        let Some(target) = media.play_target.clone() else {
            self.set_status_error(format!(
                "No playable source confirmed for “{}” yet",
                media.title
            ));
            cx.notify();
            return;
        };
        let title = media.title.clone();
        let quality_cap = self.settings_ctl.settings.quality_cap;
        let vpn_iface = self.settings_ctl.settings.vpn_iface.clone();
        let subtitle_lang = self.settings_ctl.settings.subtitle_lang.clone();
        // The safe filter is no longer user-disableable: only the
        // admin env override lifts it (settings are ignored here).
        let allow_adult = self.profiles_ctl.visibility.allow_adult();
        self.begin_serve(
            media,
            cx,
            format!("Resolving “{}” over the torrent engine…", media.title),
            move |tx| {
                let mut request = playback_service::ServeTitleRequest::new(target, title);
                request.quality_cap = quality_cap;
                request.vpn_iface = vpn_iface;
                request.allow_adult = allow_adult;
                request.include_subtitles = true;
                request.subtitle_lang = subtitle_lang;
                playback_service::serve_title(request, move |outcome| {
                    let _ = tx.send(outcome);
                });
            },
        );
    }

    /// Show the Player page in its not-embeddable state:
    /// `can_embed = false` with an explanation. When
    /// `offer_external` is set, `fallback_reason` carries the same
    /// text so the page renders the explicit "Open in external
    /// player" offer (which works via `player_media` →
    /// [`Self::play_external`] on click — never triggered
    /// automatically here); otherwise `fallback_reason` stays `None`
    /// and no external offer is presented. `player_media` is always
    /// set so the explicit offer keeps working. Any embedded
    /// surface/polling is dropped so no stale native surface
    /// overlays the page.
    fn show_not_embeddable(
        &mut self,
        media: &MediaRef,
        note: String,
        offer_external: bool,
        cx: &mut Context<Self>,
    ) {
        // Seed persisted playback prefs + verified episode-nav flags
        // like every other session start (issue #36/#55). These are
        // pure reads of settings/media, so computing them before the
        // state sequence below changes nothing observable.
        let (volume, muted, speed, _audio_track, subtitle_size, subtitle_delay) =
            seeded_player_prefs(&self.settings_ctl.settings);
        let (has_next_episode, has_prev_episode) = self.details_ctl.episode_nav_flags(media);
        self.player_ctl.present_not_embeddable(media, speed);
        self.library_ctl.set_duplicate_hash_playback_blocked(false);
        self.player_ctl.cleanup_tracked_remux();
        self.player_ctl.ui = PlayerUiState {
            title: media.title.clone(),
            can_embed: false,
            embed_note: Some(note.clone()),
            fallback_reason: offer_external.then_some(note),
            external_allowed: offer_external,
            buffering: false,
            subtitle_offset_secs: subtitle_delay,
            subtitle_size_percent: subtitle_size,
            volume,
            muted,
            speed,
            has_next_episode,
            has_prev_episode,
            ..PlayerUiState::default()
        };
        self.page = Page::Player;
        cx.notify();
    }

    /// Show the not-embeddable page for a [`FallbackReason`] under
    /// `mode`: the reason's `Display` text becomes the note, with the
    /// external-player offer appended only where the mode allows one
    /// ([`PlaybackMode::IntegratedFallback`]).
    fn show_reason(
        &mut self,
        media: &MediaRef,
        reason: FallbackReason,
        mode: PlaybackMode,
        cx: &mut Context<Self>,
    ) {
        let offer = mode.allows_fallback_offer();
        let note = if offer {
            format!("{reason}. Open it in your external player instead.")
        } else {
            format!("{reason}.")
        };
        self.show_not_embeddable(media, note, offer, cx);
    }

    /// Present a [`Decision`] that needs no further integrated
    /// attempt: `OfferFallback`/`IntegratedFailed` show the
    /// not-embeddable page (with/without the external offer) and
    /// `TemporaryFailure` sets a retry status. Returns `false` for
    /// decisions the caller must still act on itself
    /// (`PlayIntegrated`, `RemuxThenIntegrate`, `ExternalNow`).
    fn apply_decision(
        &mut self,
        media: &MediaRef,
        decision: Decision,
        cx: &mut Context<Self>,
    ) -> bool {
        match decision {
            Decision::OfferFallback { reason } => {
                self.show_reason(media, reason, PlaybackMode::IntegratedFallback, cx);
                true
            }
            Decision::IntegratedFailed { reason } => {
                self.show_reason(media, reason, PlaybackMode::IntegratedOnly, cx);
                true
            }
            Decision::TemporaryFailure => {
                self.set_status_error(format!(
                    "Couldn’t play “{}” right now — please try again",
                    media.title
                ));
                cx.notify();
                true
            }
            Decision::PlayIntegrated | Decision::RemuxThenIntegrate | Decision::ExternalNow => {
                false
            }
        }
    }

    /// Try a fast copy-remux (`ffmpeg -c copy`) of a local
    /// remux-candidate file to a temp `MP4` on a background thread.
    /// Success opens the embedded player on the remuxed file. On
    /// failure the codecs are probed in the same background pass and
    /// re-assessed via `assess(target, Some(probe))` and re-decided
    /// via `decide(mode, assessment.plan, Some(probe), _)`,
    /// so an ineligible file shows the precise codec reason as a
    /// fallback offer / integrated-failure page — never a silent
    /// external launch. When no probe is available (or the probe was
    /// eligible but `ffmpeg` itself failed) the detailed remux error
    /// is shown instead. Bumping the serve generation makes a stale
    /// completion (player closed / another play started meanwhile) a
    /// no-op.
    fn apply_remux_success(
        &mut self,
        media: &MediaRef,
        mp4_path: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        tracing::debug!(
            "remuxed local file to {} for “{}”",
            mp4_path.display(),
            media.title
        );
        // Track the output so `close_player` (and superseding plays)
        // delete it when this session ends instead of leaking it.
        self.player_ctl.cleanup_tracked_remux();
        self.player_ctl.remuxed_player_path = Some(mp4_path.to_path_buf());
        let source_url = file_url_for_path(&mp4_path.to_string_lossy());
        self.open_embedded_player_url(
            EmbeddedOpenArgs {
                media,
                source_url: &source_url,
                subtitle_track: None,
                subtitle_lang: None,
                subtitle_error: None,
            },
            window,
            cx,
        );
    }

    fn start_local_remux(&mut self, media: &MediaRef, target: &str, cx: &mut Context<Self>) {
        let (served, generation) = self.player_ctl.supersede_previous();
        if let Some(handle) = served {
            handle.close();
        }
        // Superseding the previous session: its remux output is done.
        self.player_ctl.cleanup_tracked_remux();
        self.record_outgoing_session_facts(cx);
        self.player_ctl.player_media = Some(media.clone());
        self.player_ctl.player_completed = false;
        self.player_ctl.player_session_started_at = None;
        let (volume, muted, speed, _audio_track, subtitle_size, subtitle_delay) =
            seeded_player_prefs(&self.settings_ctl.settings);
        let (has_next_episode, has_prev_episode) = self.details_ctl.episode_nav_flags(media);
        self.player_ctl.player_rate = speed;
        self.player_ctl.ui = PlayerUiState {
            title: media.title.clone(),
            buffering: true,
            subtitle_offset_secs: subtitle_delay,
            subtitle_size_percent: subtitle_size,
            volume,
            muted,
            speed,
            has_next_episode,
            has_prev_episode,
            ..PlayerUiState::default()
        };
        self.page = Page::Player;
        self.set_status(format!(
            "Preparing “{}” for the built-in player…",
            media.title
        ));
        cx.notify();
        let media = media.clone();
        let target = target.to_string();
        let path = std::path::PathBuf::from(&target);
        let mode = self.settings_ctl.settings.playback_mode;
        let task = cx.spawn(async move |this, cx| {
            // Probe alongside the remux attempt (the remux re-probes
            // internally before running `ffmpeg`) so a failure can be
            // re-decided with the precise codec reason below.
            let (probe, result, chapters) = cx
                .background_spawn(async move {
                    let probe = remux_service::probe_codecs(&path);
                    let result = remux_service::remux_local_file(&path);
                    // Chapters of the ORIGINAL file (issue #67):
                    // the copy-remux preserves timing, so these
                    // starts/titles apply verbatim to the remuxed
                    // MP4 session that opens below.
                    let chapters = remux_service::probe_chapters(&path);
                    (probe, result, chapters)
                })
                .await;
            let _ = this.update_in(cx, move |view, window, cx| {
                if !serve_generation_is_current(generation, view.player_ctl.serve_generation) {
                    // Stale completion (player closed / superseded
                    // while `ffmpeg` ran): nobody will play this
                    // output, so delete it instead of leaking a
                    // full copy in its per-remux temp directory.
                    if let Ok(mp4_path) = result {
                        remux_service::cleanup_remux_output(&mp4_path);
                    }
                    return;
                }
                match result {
                    Ok(mp4_path) => {
                        view.apply_remux_success(&media, &mp4_path, window, cx);
                        // Attach the original file's chapters
                        // (issue #67) when the session actually
                        // opened; a failed build already presented
                        // the failure page with a reset state.
                        if view.player_ctl.ui.can_embed {
                            view.player_ctl.ui.chapters = chapter_uis(chapters);
                        }
                    }
                    Err(error) => {
                        tracing::warn!(
                            "local remux failed for “{}” ({target}): {error}",
                            media.title
                        );
                        // Probe-ineligible files are re-decided with
                        // the probed codecs (precise reason text);
                        // anything else (no probe, or eligible codecs
                        // but `ffmpeg` failed) keeps the detailed
                        // remux error. Either way: offer/failure
                        // page only, never an automatic external
                        // launch.
                        let handled = probe.as_ref().is_ok_and(|probe| {
                            // assessment.plan is RemuxCandidate for
                            // this target, as hardcoded before; its
                            // compat/reason carry the same probed
                            // verdict `decide` re-derives below.
                            let assessment = assess(&target, Some(probe));
                            view.apply_decision(
                                &media,
                                decide(mode, assessment.plan, Some(probe), None),
                                cx,
                            )
                        });
                        if !handled {
                            let detail = error.to_string();
                            let note = not_embeddable_note(&target, Some(&detail));
                            let offer = mode.allows_fallback_offer();
                            view.show_not_embeddable(&media, note, offer, cx);
                        }
                    }
                }
            });
        });
        self.tasks.push(task);
    }

    /// Common serve machinery: close any live session, bump the
    /// generation, run `start` to produce an outcome on the channel,
    /// then play/fail from it when it arrives.
    fn begin_serve(
        &mut self,
        media: &MediaRef,
        cx: &mut Context<Self>,
        status: String,
        start: impl FnOnce(mpsc::Sender<playback_service::ServeOutcome>) + Send + 'static,
    ) {
        self.record_outgoing_session_facts(cx);
        let (served, generation) = self.player_ctl.supersede_previous();
        if let Some(handle) = served {
            handle.close();
        }
        // Superseding the previous session: its remux output is done.
        self.player_ctl.cleanup_tracked_remux();
        self.set_status(status);
        cx.notify();
        let (tx, rx) = mpsc::channel::<playback_service::ServeOutcome>();
        start(tx);
        let launch = ServeLaunch {
            media: media.clone(),
            mode: self.settings_ctl.settings.playback_mode,
        };
        let task = cx.spawn(async move |this, cx| {
            let outcome = cx.background_spawn(async move { rx.recv() }).await;
            let _ = this.update_in(cx, move |view, window, cx| {
                if !serve_generation_is_current(generation, view.player_ctl.serve_generation) {
                    return; // stale; dropping `outcome` closes any session
                }
                view.apply_serve_outcome(outcome, &launch, window, cx);
            });
        });
        self.tasks.push(task);
    }

    fn apply_serve_outcome(
        &mut self,
        outcome: Result<playback_service::ServeOutcome, mpsc::RecvError>,
        launch: &ServeLaunch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            Ok(playback_service::ServeOutcome::Serving {
                url,
                close,
                subtitle_path,
                subtitle_lang,
                subtitle_error,
                live_stats,
                ..
            }) => {
                // Served URLs are unprobed: a `.mp4` here is
                // `Unchecked`, not verified `Embeddable`, but
                // still takes the integrated path below
                // exactly as a lexical `Direct` plan did.
                let assessment = assess(&url, None);
                let plan = assessment.plan;
                tracing::debug!(
                    "serving compat={:?} container={:?} plan={plan:?} for “{}”",
                    assessment.compat,
                    assessment.container,
                    launch.media.title
                );
                match plan {
                    EmbedPlan::Direct => {
                        self.player_ctl.install_served_session(close, live_stats);
                        let subtitle_track = subtitle_path.as_ref().map(|path| {
                            stream_format_service::SubtitleTrack {
                                src: file_url_for_path(&path.to_string_lossy()),
                                lang: subtitle_lang.clone(),
                                label: subtitle_lang.clone(),
                                // Seeded subtitle size (issue #55).
                                size_percent: settings_service::sanitize_subtitle_size(
                                    self.settings_ctl.settings.subtitle_size,
                                ),
                            }
                        });
                        self.open_embedded_player_url(
                            EmbeddedOpenArgs {
                                media: &launch.media,
                                source_url: &url,
                                subtitle_track,
                                subtitle_lang,
                                subtitle_error,
                            },
                            window,
                            cx,
                        );
                    }
                    // Served files are not remuxed (they may
                    // only be partly streamed); `decide`
                    // turns the plan into a fallback offer /
                    // integrated-failure page — never a
                    // silent external launch. A
                    // RemuxCandidate decision cannot be
                    // acted on for a served stream, so it is
                    // presented as an unsupported container.
                    // The session is closed first.
                    EmbedPlan::RemuxCandidate | EmbedPlan::ExternalOnly | EmbedPlan::Unknown => {
                        drop(close);
                        let decision = decide(launch.mode, plan, None, None);
                        if !self.apply_decision(&launch.media, decision, cx) {
                            self.show_reason(
                                &launch.media,
                                FallbackReason::UnsupportedContainer("this container".to_string()),
                                launch.mode,
                                cx,
                            );
                        }
                    }
                }
            }
            Ok(playback_service::ServeOutcome::ExternalOnly { url, .. }) => {
                tracing::debug!("serve external-only for “{}”", launch.media.title);
                // Every workable hit was external-only (the
                // backend already closed the session, so the
                // URL is not live): `decide` the served plan
                // into an offer/failure page — never a
                // silent external launch, and never
                // PlayIntegrated for a dead URL.
                let plan = assess(&url, None).plan;
                let decision = decide(launch.mode, plan, None, None);
                if !self.apply_decision(&launch.media, decision, cx) {
                    self.show_reason(
                        &launch.media,
                        FallbackReason::UnsupportedContainer("this container".to_string()),
                        launch.mode,
                        cx,
                    );
                }
            }
            Ok(playback_service::ServeOutcome::Failed { error, .. }) => {
                tracing::warn!("serve failed for “{}”: {error}", launch.media.title);
                self.set_status_error(format!("Couldn’t start “{}”: {error}", launch.media.title));
                cx.notify();
            }
            Err(_) => {
                self.set_status_error(format!(
                    "Torrent engine stopped before “{}” was ready",
                    launch.media.title
                ));
                cx.notify();
            }
        }
    }

    /// Open the in-app WebView player for an embeddable target.
    /// A local remux-candidate file takes the background-remux path
    /// and any other non-direct local target the not-embeddable
    /// page, so this entry point never builds player `HTML` for a
    /// container a browser cannot decode. A local `Direct` file
    /// opens optimistically (like an unprobed remote source) and its
    /// codec probe runs in the background — see
    /// [`Self::start_local_direct_probe`].
    fn open_embedded_player(
        &mut self,
        media: &MediaRef,
        target: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Superseding the previous session: its remux output is done
        // (the remux-success path calls `open_embedded_player_url`
        // directly and tracks its own output instead).
        self.player_ctl.cleanup_tracked_remux();
        // This entry funnel covers every direct integrated play
        // (local and remote alike), so bump the shared serve
        // generation here: any background completion still in flight
        // for the previous session (serve, remux, or a local Direct
        // probe) becomes a stale no-op. Served/remuxed plays bump in
        // their own starters (`begin_serve`/`start_local_remux`),
        // and every player-page presentation or close bumps too, so
        // no session-start path leaves the generation untouched.
        self.player_ctl.serve_generation = self.player_ctl.serve_generation.saturating_add(1);
        let mut local_direct_generation: Option<u64> = None;
        if library_service::classify(target) == TargetKind::LocalFile {
            // Lexical plan first (unprobed): only a `Direct` plan
            // earns the background codec probe below, as before.
            let assessment = assess(target, None);
            match assessment.plan {
                EmbedPlan::RemuxCandidate => {
                    self.start_local_remux(media, target, cx);
                    return;
                }
                EmbedPlan::ExternalOnly | EmbedPlan::Unknown => {
                    let mode = self.settings_ctl.settings.playback_mode;
                    let decision = decide(mode, assessment.plan, None, None);
                    if !self.apply_decision(media, decision, cx) {
                        self.show_reason(
                            media,
                            FallbackReason::UnsupportedContainer("this container".to_string()),
                            mode,
                            cx,
                        );
                    }
                    return;
                }
                EmbedPlan::Direct => {
                    // The container is embeddable, but its codecs may
                    // not be (e.g. an `.mp4` carrying HEVC): integrated
                    // playback then degrades to audio-only/black
                    // instead of a media error. The probe that routes
                    // browser-undecodable codecs to the offer/failure
                    // page now runs in the background after the player
                    // opens (never on the UI thread); a failed probe
                    // (no ffprobe) still proceeds as before.
                    local_direct_generation = Some(self.player_ctl.serve_generation);
                }
            }
        }
        let source_url = if library_service::classify(target) == TargetKind::LocalFile {
            file_url_for_path(target)
        } else {
            target.to_string()
        };
        self.open_embedded_player_url(
            EmbeddedOpenArgs {
                media,
                source_url: &source_url,
                subtitle_track: None,
                subtitle_lang: None,
                subtitle_error: None,
            },
            window,
            cx,
        );
        if let Some(generation) = local_direct_generation {
            self.start_local_direct_probe(media, target, generation, cx);
        }
    }

    /// Probe a local `Direct` file's codecs off the UI thread and
    /// reconcile with the optimistically opened player.
    ///
    /// Mirrors [`Self::start_local_remux`]'s background pattern,
    /// minus the remux: `probe_codecs` (the `ffprobe`/`ffmpeg`
    /// subprocesses) runs via `cx.background_spawn`, and the landing
    /// completion is discarded unless the shared serve generation is
    /// still the one captured when this session opened (the player
    /// was closed, or another play/presentation superseded it
    /// meanwhile). When the generation still matches and
    /// `assess(target, Some(probe))` is `ExternalOnly` with a reason,
    /// the player transitions to the exact not-embeddable/offer page
    /// the former synchronous probe produced (`show_reason` with the
    /// assess reason). Eligible codecs and probe failure leave the
    /// already-open player untouched — the former sync fall-through
    /// outcomes, with runtime media-error detection as backstop.
    /// Resume is unaffected: `pending_resume_secs` was already set by
    /// `open_embedded_player_url` and still applies via polling.
    fn start_local_direct_probe(
        &mut self,
        media: &MediaRef,
        target: &str,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        let media = media.clone();
        let target = target.to_string();
        let path = std::path::PathBuf::from(&target);
        let mode = self.settings_ctl.settings.playback_mode;
        let task = cx.spawn(async move |this, cx| {
            // Codecs (existing reconciliation) plus chapters
            // (issue #67) in the same background pass: one extra
            // `ffprobe -show_chapters` spawn, best-effort empty.
            let (probe, chapters) = cx
                .background_spawn(async move {
                    let probe = remux_service::probe_codecs(&path);
                    let chapters = remux_service::probe_chapters(&path);
                    (probe, chapters)
                })
                .await;
            let _ = this.update(cx, move |view, cx| {
                if !serve_generation_is_current(generation, view.player_ctl.serve_generation) {
                    return; // stale; a newer session owns the player page
                }
                if let Some(reason) = probed_direct_external_reason(&target, probe.ok().as_ref())
                {
                    tracing::debug!(
                        "probed local file “{}” is not browser-decodable ({target}); showing the fallback offer",
                        media.title
                    );
                    view.show_reason(&media, reason, mode, cx);
                } else {
                    // Eligible codecs or a failed probe: the optimistic
                    // player is already playing it; leave it alone —
                    // except for attaching any probed chapters
                    // (issue #67; empty = no chapter UI, unchanged).
                    if view.player_ctl.ui.can_embed {
                        view.player_ctl.ui.chapters = chapter_uis(chapters);
                        cx.notify();
                    }
                }
            });
        });
        self.tasks.push(task);
    }

    /// Open the in-app WebView player for a ready-to-load source URL,
    /// optionally with a subtitle track (torrent-serve plays) and/or
    /// a non-fatal subtitle failure note (shown in the control bar
    /// and status while playback continues without subtitles).
    fn open_embedded_player_url(
        &mut self,
        args: EmbeddedOpenArgs<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(file_url) = self.write_embedded_html(&args, cx) else {
            return;
        };
        if !self.ensure_embedded_webview(args.media, &file_url, window, cx) {
            return;
        }
        let (audio_seed_pending, speed) = self.seed_embedded_player_ui(
            args.media,
            args.subtitle_track.as_ref(),
            args.subtitle_error.as_ref(),
            cx,
        );
        let pending_resume = self.embedded_pending_resume(args.media);
        self.player_ctl.finish_embedded_start(
            audio_seed_pending,
            args.subtitle_lang,
            speed,
            pending_resume,
        );
        if let Some(note) = &args.subtitle_error {
            tracing::warn!("subtitles unavailable for “{}”: {note}", args.media.title);
            self.set_status_error(format!("Subtitles unavailable: {note}"));
        }
        self.page = Page::Player;
        // Root track_focus handle must hold GPUI focus for
        // PLAYER_CONTEXT keys (space/arrows/f/m/escape) to dispatch;
        // otherwise they only work after chrome takes focus.
        self.focus.focus(window, cx);
        // Verified-list flags are seeded above from the loaded list
        // when available; otherwise resolve them in the background
        // (issue #36) — unknown stays hidden until verified.
        self.maybe_spawn_episode_nav_flag_resolve(cx);
        self.start_player_polling(cx);
        self.start_player_ipc_task(cx);
        cx.notify();
    }

    fn write_embedded_html(
        &mut self,
        args: &EmbeddedOpenArgs<'_>,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let html = stream_format_service::build_embed_html_with_subtitles(
            &args.media.title,
            args.source_url,
            stream_format_service::mime_for(args.source_url),
            args.subtitle_track.as_ref(),
        );
        // Unique per play (pid+nanos+counter, issue #17) so concurrent
        // instances — and a symlink pre-planted at a predicted pid-only
        // name — can never be followed/truncated; written `create_new`.
        // The previous play's HTML is deleted once this write lands
        // (tracked like `remuxed_player_path`), so unique names do not
        // leak one file per play.
        let html_path = player_html_path();
        if let Err(error) = write_player_html(&html_path, &html) {
            self.set_status_error(format!("Couldn’t prepare embedded player: {error}"));
            cx.notify();
            return None;
        }
        if let Some(previous) = self
            .player_ctl
            .tracked_player_html_path
            .replace(html_path.clone())
        {
            let _ = std::fs::remove_file(previous);
        }
        let file_url = file_url_for_path(&html_path.to_string_lossy());
        Some(file_url)
    }

    fn ensure_embedded_webview(
        &mut self,
        media: &MediaRef,
        file_url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if let Some(existing) = &self.player_ctl.player_webview {
            existing.update(cx, |view, _| {
                view.load_url(file_url);
            });
        } else {
            // Fresh WebView: fresh IPC channel. The handler owns the
            // sender for the WebView's lifetime; dropping the
            // WebView (close_player) drops the sender, which ends
            // the drain task below. The reuse branch above keeps
            // the original handler/channel untouched.
            let (ipc_tx, ipc_rx) = mpsc::channel::<String>();
            let builder = wry::WebViewBuilder::new()
                .with_autoplay(true)
                .with_url(file_url)
                .with_ipc_handler(move |request| {
                    tracing::info!("ipc message={:?}", request.body());
                    let _ = ipc_tx.send(request.body().clone());
                });
            match gpui_webview::WebView::build(builder, window, cx) {
                Ok(webview) => {
                    tracing::error!("embedded WebView ready");
                    self.player_ctl.install_webview(
                        cx.new(|_| webview),
                        Some(std::sync::Arc::new(std::sync::Mutex::new(ipc_rx))),
                        diagnostics_service::WebViewBuildOutcome::BuiltOk,
                    );
                    self.library_ctl.set_duplicate_hash_playback_blocked(true);
                }
                Err(error) => {
                    tracing::error!("embedded WebView build failed: {error}");
                    if let Some(handle) = self.player_ctl.served_player.take() {
                        handle.close();
                    }
                    self.player_ctl.served_live_stats = None;
                    self.player_ctl.webview_build_outcome =
                        diagnostics_service::WebViewBuildOutcome::Failed(error.to_string());
                    // Decoder-init failure: the integrated player
                    // could not even start. Present the
                    // fallback-offer page (the explicit external
                    // button) in IntegratedFallback mode, or the
                    // buttonless integrated-failure page in
                    // IntegratedOnly mode — never a silent external
                    // launch. AlwaysExternal never reaches the
                    // embedded path; keep its explicit meaning.
                    let mode = self.settings_ctl.settings.playback_mode;
                    if mode == PlaybackMode::AlwaysExternal {
                        self.play_external(media, cx);
                    } else {
                        self.set_status_error(format!("Embedded player unavailable ({error})"));
                        self.show_reason(media, FallbackReason::DecoderInitFailed, mode, cx);
                    }
                    return false;
                }
            }
        }
        true
    }

    fn seed_embedded_player_ui(
        &mut self,
        media: &MediaRef,
        subtitle_track: Option<&stream_format_service::SubtitleTrack>,
        subtitle_error: Option<&String>,
        cx: &mut Context<Self>,
    ) -> (bool, f32) {
        // A superseding play (autoplay-next, Next/Prev, a fresh play
        // started over a live session) ends the previous session:
        // record its playback facts and persist its volume/mute
        // choices before reseeding, exactly as `close_player` does
        // (issues #53/#73; the completion latch is still set here —
        // it clears in the tail below). No-ops without a previous
        // session.
        self.record_outgoing_session_facts(cx);
        self.persist_player_volume_muted(cx);
        self.player_ctl.player_media = Some(media.clone());
        let subtitle_available = subtitle_track.is_some();
        let (volume, muted, speed, audio_track, subtitle_size, subtitle_delay) =
            seeded_player_prefs(&self.settings_ctl.settings);
        let (has_next_episode, has_prev_episode) = self.details_ctl.episode_nav_flags(media);
        self.player_ctl.ui = PlayerUiState {
            title: media.title.clone(),
            can_embed: true,
            external_allowed: self.settings_ctl.settings.playback_mode
                != PlaybackMode::IntegratedOnly,
            buffering: true,
            subtitle_available,
            subtitle_note: subtitle_error.cloned(),
            subtitle_offset_secs: subtitle_delay,
            subtitle_size_percent: subtitle_size,
            volume,
            muted,
            speed,
            has_next_episode,
            has_prev_episode,
            ..PlayerUiState::default()
        };
        (audio_track.is_some(), speed)
    }

    fn embedded_pending_resume(&self, media: &MediaRef) -> Option<f64> {
        // Saved resume position for this title/episode, applied by the
        // polling loop once a positive duration arrives (see
        // `pending_resume_secs`). The lookup is a synchronous read +
        // parse of the small history JSON (a few KB), acceptable on
        // the UI thread here like the settings load; positions of 3s
        // or less already come back as `None`, and the filter repeats
        // the guard in case that ever changes. Positions beyond
        // `u32::MAX` seconds are ignored rather than wrapping.
        // A missing ctx (boot-blocked) yields no resume; plays are
        // gated on boot, so that is unreachable in practice.
        self.profile_ctx()
            .and_then(|ctx| {
                history_service::resume_position_secs(
                    ctx,
                    &media.title,
                    media.episode_label.as_deref(),
                )
            })
            .filter(|secs| *secs > 3)
            .and_then(|secs| u32::try_from(secs).ok().map(f64::from))
    }

    /// Evaluate JavaScript in the embedded player (no-op without one).
    pub(crate) fn eval_player_js(&self, cx: &mut App, js: &str) {
        if let Some(webview) = &self.player_ctl.player_webview {
            let js = js.to_string();
            webview.update(cx, |view, _| {
                let _ = view.raw().evaluate_script(&js);
            });
        }
    }

    /// Drop the embedded player entirely, ending the session (history
    /// recorded per [`close_player_should_record_history`]).
    ///
    /// This is the *only* place the `WebView` entity is dropped while
    /// a session exists. Navigation away from the Player page no
    /// longer calls it when a session is live (issue #34): the mini-
    /// player keeps the same entity mounted every frame (full-size
    /// on the Player page, mini box in the root strip elsewhere —
    /// see [`mini_player_should_show`]), because a `WebView` element
    /// simply omitted from the tree never gets gpui-webview's
    /// prepaint and would leave its last native child surface on
    /// screen over the new page (Windows). Dropping the entity here
    /// hides that surface via `WebView::drop`.
    pub(crate) fn close_player(&mut self, cx: &mut Context<Self>) {
        // Persist this session's volume/muted before any reset
        // (issue #36; speed is persisted on cycle instead — see
        // `persist_playback_speed` — because the speed button is the
        // only speed changer and can save immediately, while volume
        // also changes page-side and is only final here).
        self.persist_player_volume_muted(cx);
        self.record_session_facts(cx);
        let served = self
            .player_ctl
            .reset_session(self.settings_ctl.settings.playback_speed);
        if let Some(handle) = served {
            handle.close();
        }
        self.library_ctl.set_duplicate_hash_playback_blocked(false);
        self.player_ctl.cleanup_tracked_remux();
        self.player_ctl.cleanup_tracked_player_html();
    }

    /// Record this embedded session's history row + playback facts
    /// (#53) — the shared tail of `close_player` and of every
    /// superseding play (#73), so the two paths cannot drift. The
    /// played `MediaRef` is authoritative for title + episode label
    /// (every path that sets `player_state.title` copies it from
    /// `media.title`), so episode plays record under the clean series
    /// title with their own season/episode coordinates.
    fn record_session_facts(&mut self, cx: &mut Context<Self>) {
        self.record_facts_inner(cx, false);
    }

    /// Record the outgoing session's facts before a superseding play
    /// overwrites media/state. No-op unless an embedded session
    /// actually began (see `should_record_outgoing_facts`).
    fn record_outgoing_session_facts(&mut self, cx: &mut Context<Self>) {
        self.record_facts_inner(cx, true);
    }

    fn record_facts_inner(&mut self, cx: &mut Context<Self>, superseding: bool) {
        if self.profiles_ctl.boot_blocked() {
            return;
        }
        if !self.player_ctl.is_recordable(superseding) {
            return;
        }
        let Some(facts) = self.player_ctl.session_facts(Instant::now()) else {
            return;
        };
        let entry = history_service::play_entry_with_facts(&history_service::PlayMetadata {
            title: &facts.title,
            episode_label: facts.episode_label.as_deref(),
            position_secs: facts.position,
            tmdb_id: facts.tmdb_id.as_deref(),
            genres: &facts.genres,
            subtitle_pref: facts.subtitle_pref,
            facts: facts.facts,
        });
        self.record_history_play(entry, cx);
    }

    pub(crate) fn play_external(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        self.record_outgoing_session_facts(cx);
        // Consume the one-shot fallback position first so a blocked or
        // target-less launch cannot leak it into a later fresh play.
        let pending_fallback_position = self.player_ctl.pending_fallback_position.take();
        // Start-position precedence: a mid-playback `OpenExternal`
        // handoff (`pending_fallback_position`, the live embedded
        // position captured before `close_player`) always wins.
        // Fresh plays — AlwaysExternal mode, web-page targets resolved
        // by yt-dlp, and direct files/URLs/magnets, where `run()`
        // passes no start position of its own (`play`/`magnet` get
        // `None`) — resume from history instead, mirroring the
        // embedded player's conversion; `resume_position_secs` already
        // filters positions `<= 3s`, and no history entry yields `None`
        // (beginning). Direct files: `media.title` is the file stem,
        // the same stem-ish title CLI/GUI plays of that file record,
        // so the normalized history match finds it when present.
        //
        // Title targets are the one path where `run()` also resumes
        // internally (`find_with_episode` looks up `hit.title` in
        // history, `> 0` only) — harmless duplication: that arg is
        // emitted by `build_full` before `player_args`, and ours
        // travels as `player_args`, so ours lands later and wins
        // (and carries the `> 3s`/episode-aware filtering). The GUI
        // never passes `--continue`; no near-end guard is possible
        // here (no duration is known), so a near-end resume simply
        // plays the tail in VLC/mpv.
        let start_position = pending_fallback_position.or_else(|| {
            // A missing ctx (boot-blocked) yields no resume; plays
            // are gated on boot, so that is unreachable in practice.
            self.profile_ctx()
                .and_then(|ctx| {
                    history_service::resume_position_secs(
                        ctx,
                        &media.title,
                        media.episode_label.as_deref(),
                    )
                })
                .and_then(|secs| u32::try_from(secs).ok())
                .map(f64::from)
        });
        // Duplicate-launch guard: a launch is already in flight (e.g.
        // an `OpenExternal` double-click). Status stays untouched.
        if !self.player_ctl.begin_external_launch() {
            return;
        }
        let Some(target) = media.play_target.clone() else {
            self.player_ctl.finish_external_launch();
            self.set_status_error(format!(
                "No playable source confirmed for “{}” yet",
                media.title
            ));
            cx.notify();
            return;
        };
        self.set_status(format!("Playing “{}” in your player…", media.title));
        cx.notify();
        let (tx, rx) = mpsc::channel::<PlaybackEvent>();
        let title = media.title.clone();
        let mut request = PlayRequest::new(target, title);
        request.quality_cap = self.settings_ctl.settings.quality_cap;
        request.player = Some(self.settings_ctl.settings.player.clone());
        request
            .subtitle_lang
            .clone_from(&self.settings_ctl.settings.subtitle_lang);
        request
            .ytdlp_bin
            .clone_from(&self.settings_ctl.settings.ytdlp_bin);
        request
            .vpn_iface
            .clone_from(&self.settings_ctl.settings.vpn_iface);
        request.profile = Some(
            self.profile_ctx()
                .and_then(|ctx| ctx.slug())
                .unwrap_or("")
                .to_string(),
        );
        // `start_position` above already encodes the precedence
        // (pending fallback > history resume > beginning);
        // `start_args` re-checks finiteness/`> 1.0` downstream.
        request.start_position_secs = start_position;
        playback_service::play(request, move |event| {
            let _ = tx.send(event);
        });
        let task = cx.spawn(async move |this, cx| {
            let event = cx.background_spawn(async move { rx.recv() }).await;
            let _ = this.update(cx, |view, cx| {
                // Cleared on every completion path — success, playback
                // error, and even a dead channel — so the guard can
                // never stick.
                view.player_ctl.finish_external_launch();
                if let Ok(PlaybackEvent::Finished { title, outcome }) = event {
                    if outcome == "Finished" {
                        view.set_status(format!("Finished “{title}”"));
                    } else if outcome.contains("player not found") {
                        view.set_status_error(format!(
                            "Stopped “{title}”: {outcome} Install VLC or choose mpv in Settings."
                        ));
                    } else {
                        view.set_status_error(format!("Stopped “{title}”: {outcome}"));
                    }
                    // The backend recorded history; refresh our snapshot.
                    view.history_ctl.history_state = LoadState::Loading;
                    cx.notify();
                    view.load_history(cx);
                }
            });
        });
        self.tasks.push(task);
    }
}
