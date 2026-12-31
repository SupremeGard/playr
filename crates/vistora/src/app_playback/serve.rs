use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::app_helpers::seeded_player_ui;
use super::super::app_remux::{EmbeddedOpenArgs, ServedRemuxOpen};
use super::super::navigation::Page;
use super::super::player_shell::{serve_generation_is_current, should_js_retry_live_webview};
use super::super::services::MediaRef;
use super::super::services::playback_decision::{PlaybackMode, SourceAssessment, assess};
use super::super::services::playback_service::{self, ServeFailureKind};
use super::super::services::range_proxy;
use super::super::services::remux_service;
use super::super::services::settings_service::{self, VpnPolicy, VpnProtection};
use super::super::services::stream_format_service::{self, EmbedPlan};
use super::super::state::player_ui_state::{PlayerErrorAction, PlayerUiState};
use super::super::state::ui_copy::STOPPED_TORRENT_PLAYBACK_WITHOUT_VPN;
use super::embedded_remote::PendingServedSession;
use super::routing::{serve_failure_message, too_large_serve_message, unplayed_reason};
#[cfg(feature = "vistora-tests")]
use super::test_serve;

struct ServeLaunch {
    media: MediaRef,
    mode: PlaybackMode,
}

struct ServeStart {
    status: String,
    vpn_policy: VpnPolicy,
}

struct ServingParts {
    url: String,
    route: playback_service::ServeRoute,
    subtitle_path: Option<std::path::PathBuf>,
    subtitle_lang: Option<String>,
    subtitle_error: Option<String>,
    vpn_protection: Option<VpnProtection>,
    close: playback_service::ServeCloseHandle,
    live_stats: Option<playback_service::LiveStatsCell>,
}

const fn serve_plan(
    route: playback_service::ServeRoute,
    assessment: &SourceAssessment,
) -> EmbedPlan {
    match route {
        playback_service::ServeRoute::Remux => EmbedPlan::RemuxCandidate,
        playback_service::ServeRoute::Direct => assessment.plan,
    }
}

pub(super) fn forward_serve_outcome(
    cancel: &playback_service::ServeCancel,
    tx: &gpui_kit::base::async_util::Sender<playback_service::ServeOutcome>,
    outcome: playback_service::ServeOutcome,
) {
    if cancel.is_cancelled() {
        if let playback_service::ServeOutcome::Serving { close, .. } = outcome {
            close.close();
        }
        return;
    }
    let _ = tx.try_send(outcome);
}

impl VistoraView {
    fn start_serve_title_play_with_status(
        &mut self,
        media: &MediaRef,
        cx: &mut Context<Self>,
        status: String,
        vpn_policy: VpnPolicy,
    ) {
        if media.play_target.is_none() {
            self.set_status_error(
                format!("No playable source confirmed for “{}” yet", media.title),
                cx,
            );
            cx.notify();
            return;
        }
        let mut request = playback_service::serve_title_request_for_media(media);
        request.quality_cap = self.settings_ctl.settings.quality_cap;
        request
            .vpn_iface
            .clone_from(&self.settings_ctl.settings.vpn_iface);
        request.vpn_policy = vpn_policy;
        request.allow_adult = self.profiles_ctl.visibility.allow_adult();
        request.include_subtitles = true;
        request
            .subtitle_lang
            .clone_from(&self.settings_ctl.settings.subtitle_lang);
        request.discovery = settings_service::effective_torrent_discovery_config(
            self.profile_ctx(),
            self.settings_ctl.settings.torrent_discovery,
        );
        #[cfg(feature = "vistora-tests")]
        test_serve::record_serve_policy(vpn_policy);
        let setup = ServeStart { status, vpn_policy };
        self.begin_serve(media, cx, setup, move |cancel, tx| {
            let callback_cancel = cancel.clone();
            playback_service::serve_title(request, cancel, move |outcome| {
                forward_serve_outcome(&callback_cancel, &tx, outcome);
            });
        });
    }

    pub(super) fn start_serve_play(
        &mut self,
        media: &MediaRef,
        cx: &mut Context<Self>,
        vpn_policy: VpnPolicy,
    ) {
        self.start_serve_title_play_with_status(
            media,
            cx,
            format!("Starting “{}” over the torrent engine…", media.title),
            vpn_policy,
        );
    }

    pub(super) fn start_serve_title_play(
        &mut self,
        media: &MediaRef,
        cx: &mut Context<Self>,
        vpn_policy: VpnPolicy,
    ) {
        self.start_serve_title_play_with_status(
            media,
            cx,
            format!("Looking for a playable source for “{}”…", media.title),
            vpn_policy,
        );
    }

    fn present_serve_pending(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        self.player_ctl.terminate_embedded_session();
        self.player_ctl.served_vpn_protection = None;
        self.player_ctl.player_media = Some(media.clone());
        self.player_ctl.player_completed = false;
        self.player_ctl.player_session_started_at = None;
        let capabilities = self.player_ctl.backend.capabilities();
        let seeded = seeded_player_ui(
            media,
            &self.settings_ctl.settings,
            self.episode_nav_flags_for(media),
            capabilities,
        );
        self.player_ctl.player_rate = seeded.speed;
        self.player_ctl.ui = PlayerUiState {
            can_embed: true,
            external_allowed: self.settings_ctl.settings.playback_mode
                != PlaybackMode::IntegratedOnly,
            buffering: true,
            subtitle_search_available: capabilities
                .supports(super::super::player_backend::PlayerCapability::SubtitleSearch),
            media_info_available: capabilities
                .supports(super::super::player_backend::PlayerCapability::MediaInfo),
            video_adjust_available: capabilities
                .supports(super::super::player_backend::PlayerCapability::VideoAdjustments),
            audio_capabilities: capabilities.audio(),
            capture_capabilities: capabilities.capture(),
            ..seeded.ui
        };
        self.sync_sleep_timer_view();
        self.refresh_sleep_timer_task(cx);
        self.page = Page::Player;
    }

    fn present_serve_failure(
        &mut self,
        media: &MediaRef,
        message: String,
        error_action: Option<PlayerErrorAction>,
        cx: &mut Context<Self>,
    ) {
        self.player_ctl.terminate_embedded_session();
        self.player_ctl.served_vpn_protection = None;
        self.player_ctl.clear_sleep_timer();
        self.player_ctl.player_media = Some(media.clone());
        self.player_ctl.player_completed = false;
        self.player_ctl.player_session_started_at = None;
        self.player_ctl.ui.title.clone_from(&media.title);
        self.player_ctl.ui.can_embed = true;
        self.player_ctl.ui.embed_note = None;
        self.player_ctl.ui.fallback_reason = None;
        self.player_ctl.ui.error_note = Some(message.clone());
        self.player_ctl.ui.error_action = error_action;
        self.player_ctl.ui.buffering = false;
        self.player_ctl.ui.external_allowed =
            self.settings_ctl.settings.playback_mode != PlaybackMode::IntegratedOnly;
        self.player_ctl.ui.chrome_progress = 1.0;
        self.player_ctl.ui.up_next = None;
        self.page = Page::Player;
        self.set_status_error(message, cx);
        cx.notify();
    }

    fn begin_serve(
        &mut self,
        media: &MediaRef,
        cx: &mut Context<Self>,
        setup: ServeStart,
        start: impl FnOnce(
            playback_service::ServeCancel,
            gpui_kit::base::async_util::Sender<playback_service::ServeOutcome>,
        ) + Send
        + 'static,
    ) {
        self.record_outgoing_session_facts(cx);
        let (served, generation) = self.player_ctl.supersede_previous();
        if let Some(handle) = served {
            handle.close();
        }
        self.player_ctl.cleanup_tracked_remux();
        self.present_serve_pending(media, cx);
        self.set_status(setup.status, cx);
        cx.notify();
        let cancel = playback_service::ServeCancel::new();
        self.player_ctl.serve_cancel = Some(cancel.clone());
        self.player_ctl.pending_serve_policy = Some(setup.vpn_policy);
        let (tx, rx) = gpui_kit::base::async_util::unbounded::<playback_service::ServeOutcome>();
        #[cfg(feature = "vistora-tests")]
        {
            if let Some(script) = test_serve::take() {
                test_serve::activate(script, tx);
            } else {
                start(cancel, tx);
            }
        }
        #[cfg(not(feature = "vistora-tests"))]
        start(cancel, tx);
        let launch = ServeLaunch {
            media: media.clone(),
            mode: self.settings_ctl.settings.playback_mode,
        };
        let task = cx.spawn(async move |this, cx| {
            let outcome = rx.recv().await.map_err(|_| ());
            let _ = this.update_in(cx, move |view, window, cx| {
                if !serve_generation_is_current(generation, view.player_ctl.serve_generation) {
                    return;
                }
                view.player_ctl.finish_pending_serve();
                view.apply_serve_outcome(outcome, &launch, window, cx);
            });
        });
        self.player_ctl.serve_pending_task = Some(task);
    }

    fn present_too_large_serve_failure(
        &mut self,
        media: &MediaRef,
        error: String,
        cx: &mut Context<Self>,
    ) {
        tracing::warn!("serve stopped by size limit for “{}”: {error}", media.title);
        let message = too_large_serve_message(&media.title);
        self.present_serve_failure(media, message, None, cx);
    }

    fn present_failed_serve(
        &mut self,
        launch: &ServeLaunch,
        failure: playback_service::ServeFailure,
        cx: &mut Context<Self>,
    ) {
        tracing::warn!(
            "serve failed for “{}”: {}",
            launch.media.title,
            failure.error
        );
        let action = matches!(failure.kind, ServeFailureKind::VpnDown)
            .then_some(PlayerErrorAction::PlayWithoutVpn);
        let message = serve_failure_message(&launch.media.title, &failure);
        self.present_serve_failure(&launch.media, message, action, cx);
    }

    fn start_served_direct_crop_probe(&mut self, url: &str, cx: &mut Context<Self>) {
        if !super::embedded::is_loopback_http_url(url) {
            return;
        }
        let generation = self.player_ctl.serve_generation;
        Self::start_direct_crop_probe(
            remux_service::RemuxInput::Url(url.to_string()),
            generation,
            cx,
        );
    }

    fn apply_serve_outcome(
        &mut self,
        outcome: Result<playback_service::ServeOutcome, ()>,
        launch: &ServeLaunch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match outcome {
            Ok(playback_service::ServeOutcome::Serving {
                url,
                route,
                close,
                subtitle_path,
                subtitle_lang,
                subtitle_error,
                vpn_protection,
                live_stats,
            }) => self.apply_serving_outcome(
                ServingParts {
                    url,
                    route,
                    subtitle_path,
                    subtitle_lang,
                    subtitle_error,
                    vpn_protection,
                    close,
                    live_stats,
                },
                launch,
                window,
                cx,
            ),
            Ok(playback_service::ServeOutcome::ExternalOnly { url }) => {
                tracing::debug!("serve external-only for “{}”", launch.media.title);
                let assessment = assess(&url, None);
                self.show_reason(&launch.media, unplayed_reason(&assessment), launch.mode, cx);
            }
            Ok(playback_service::ServeOutcome::TooLarge { error }) => {
                self.present_too_large_serve_failure(&launch.media, error, cx);
            }
            Ok(playback_service::ServeOutcome::Failed { failure }) => {
                self.present_failed_serve(launch, failure, cx);
            }
            Err(()) => {
                let message = format!(
                    "Torrent engine stopped before “{}” was ready",
                    launch.media.title
                );
                self.present_serve_failure(&launch.media, message, None, cx);
            }
        }
    }

    fn apply_serving_outcome(
        &mut self,
        serving: ServingParts,
        launch: &ServeLaunch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if settings_service::must_stop_unprotected(
            serving.vpn_protection.as_ref(),
            self.settings_ctl.settings.allow_torrents_without_vpn,
        ) {
            serving.close.close();
            self.present_serve_failure(
                &launch.media,
                STOPPED_TORRENT_PLAYBACK_WITHOUT_VPN.to_string(),
                None,
                cx,
            );
            return;
        }
        let ServingParts {
            url,
            route,
            subtitle_path,
            subtitle_lang,
            subtitle_error,
            vpn_protection,
            close,
            live_stats,
        } = serving;
        let assessment = assess(&url, None);
        let plan = serve_plan(route, &assessment);
        tracing::debug!(
            "serving compat={:?} container={:?} plan={plan:?} route={route:?} for “{}”",
            assessment.compat,
            assessment.container,
            launch.media.title
        );
        match plan {
            EmbedPlan::Direct => {
                let subtitle_track = subtitle_path.as_ref().map(|path| {
                    stream_format_service::SubtitleTrack::from_path(
                        path,
                        subtitle_lang.clone(),
                        self.settings_ctl.settings.subtitle_size,
                    )
                });
                let args = EmbeddedOpenArgs {
                    media: &launch.media,
                    source_url: &url,
                    subtitle_track,
                    subtitle_lang,
                    subtitle_error,
                    subtitle_temp_path: None,
                };
                if range_proxy::should_proxy(&url) {
                    self.prepare_remote_embedded_open(
                        args,
                        Some(PendingServedSession::new(close, live_stats, vpn_protection)),
                        cx,
                    );
                } else {
                    self.player_ctl
                        .install_served_session(close, live_stats, vpn_protection);
                    self.spawn_open_embedded_player_url(args, window, cx);
                }
                self.start_served_direct_crop_probe(&url, cx);
            }
            EmbedPlan::RemuxCandidate => {
                self.start_served_remux(
                    launch.media.clone(),
                    launch.mode,
                    ServedRemuxOpen {
                        url,
                        subtitle_path,
                        subtitle_lang,
                        subtitle_error,
                        vpn_protection,
                        close,
                        live_stats,
                    },
                    cx,
                );
            }
            EmbedPlan::ExternalOnly | EmbedPlan::Unknown => {
                drop(close);
                self.show_reason(&launch.media, unplayed_reason(&assessment), launch.mode, cx);
            }
        }
    }

    pub(crate) fn retry_player_playback(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if should_js_retry_live_webview(
            self.player_ctl.backend.is_mounted(),
            self.player_ctl.player_session_started_at.is_some(),
        ) {
            return false;
        }
        let Some(media) = self.player_ctl.player_media.clone() else {
            return false;
        };
        self.close_player(cx);
        self.play_media(&media, window, cx);
        true
    }

    pub(crate) fn stop_unprotected_playback_if_needed(&mut self, cx: &mut Context<Self>) {
        let allow = self.settings_ctl.settings.allow_torrents_without_vpn;
        if allow {
            return;
        }
        let message = STOPPED_TORRENT_PLAYBACK_WITHOUT_VPN.to_string();
        if settings_service::must_stop_unprotected(
            self.player_ctl.served_vpn_protection.as_ref(),
            allow,
        ) {
            let media = self.player_ctl.player_media.clone();
            self.close_player(cx);
            if let Some(media) = media {
                self.present_serve_failure(&media, message, None, cx);
            } else {
                self.set_status_error(message, cx);
                cx.notify();
            }
            return;
        }
        if matches!(
            self.player_ctl.pending_serve_policy,
            Some(VpnPolicy::AllowNoVpn)
        ) && self.player_ctl.serve_cancel.is_some()
        {
            let media = self.player_ctl.player_media.clone();
            self.player_ctl.cancel_pending_serve();
            self.player_ctl.serve_generation = self.player_ctl.serve_generation.saturating_add(1);
            if let Some(media) = media {
                self.present_serve_failure(&media, message, None, cx);
            } else {
                self.set_status_error(message, cx);
                cx.notify();
            }
        }
    }
}
