use gpui_kit::{Context, Window};

use super::super::app::VistoraView;
use super::super::app_helpers::{is_same_play_request, mark_unavailable_by_id, seeded_player_ui};
use super::super::navigation::Page;
use super::super::services::MediaRef;
use super::super::services::library_service::{self, TargetKind};
use super::super::services::metadata_resolution;
use super::super::services::playback_decision::{
    Decision, FallbackReason, PlaybackMode, SourceAssessment, assess, decide,
};
use super::super::services::playback_service::{self, ServeFailure, ServeFailureKind};
use super::super::services::settings_service::{TorrentStartIntent, VpnPolicy};
use super::super::state::player_ui_state::PlayerUiState;
use super::super::state::ui_copy::EXTERNAL_PLAYER_SUFFIX;

enum MetadataPlayResolution {
    Confirmed,
    Resolved(Box<MediaRef>),
    Unplayable,
}

#[must_use]
pub(super) fn unplayed_reason(assessment: &SourceAssessment) -> FallbackReason {
    assessment
        .precise_fallback_reason()
        .unwrap_or_else(|| FallbackReason::UnsupportedContainer("unknown format".to_string()))
}

#[must_use]
pub(super) fn too_large_serve_message(title: &str) -> String {
    format!(
        "No source under the {} 4-hour streaming limit for “{title}”. \
         Try a lower quality or smaller source.",
        playback_service::max_remote_video_limit_label()
    )
}

fn safe_vpn_detail(detail: &str) -> Option<&str> {
    let detail = detail.trim().trim_end_matches('.');
    if detail.is_empty()
        || detail.contains(['\n', '\r'])
        || detail.contains("--vpn-iface")
        || detail.contains("--allow-no-vpn")
        || detail.chars().any(char::is_control)
    {
        return None;
    }
    Some(detail)
}

#[must_use]
pub(super) fn serve_failure_message(title: &str, failure: &ServeFailure) -> String {
    match failure.kind {
        ServeFailureKind::VpnDown => {
            let detail =
                safe_vpn_detail(&failure.error).map_or_default(|detail| format!(" ({detail})"));
            format!(
                "VPN is not connected (or is not your default route), so “{title}” can’t be streamed securely{detail}. \
                 Connect your VPN and make it the default route (Settings → VPN interface), then try again."
            )
        }
        ServeFailureKind::NoMatch => format!(
            "No playable source found for “{title}”. \
             Try a different title or paste a direct link."
        ),
        ServeFailureKind::Other => format!("Couldn’t start “{title}”: {}", failure.error),
    }
}

impl VistoraView {
    fn play_path_blocked(&self, media: &MediaRef, target: &str) -> bool {
        !self.profiles_ctl.visibility.play_path_allowed(
            &media.title,
            target,
            Some(&media.source_label),
        )
    }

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
        self.set_status_error(reason, cx);
        cx.notify();
        true
    }

    fn resolve_metadata_media_for_play(&self, media: &MediaRef) -> Option<MediaRef> {
        if !metadata_resolution::metadata_title_resolvable(media) {
            return None;
        }
        let loaded_series = self.details_ctl.loaded_series_for_media(media);
        metadata_resolution::resolve_metadata_media(media, loaded_series)
    }

    fn resolve_metadata_pack_for_play(&self, media: &MediaRef) -> Option<MediaRef> {
        let loaded_series = self.details_ctl.loaded_series_for_media(media);
        metadata_resolution::resolve_metadata_pack(media, loaded_series)
    }

    fn metadata_play_resolution(
        &mut self,
        media: &MediaRef,
        cx: &mut Context<Self>,
    ) -> MetadataPlayResolution {
        if let Some(resolved) = self.resolve_metadata_pack_for_play(media) {
            return MetadataPlayResolution::Resolved(Box::new(resolved));
        }
        if media.play_target.is_some() {
            return MetadataPlayResolution::Confirmed;
        }
        let Some(resolved) = self.resolve_metadata_media_for_play(media) else {
            self.set_status_error(
                format!("No playable source confirmed for “{}” yet", media.title),
                cx,
            );
            cx.notify();
            return MetadataPlayResolution::Unplayable;
        };
        MetadataPlayResolution::Resolved(Box::new(resolved))
    }

    pub(crate) fn play_media(
        &mut self,
        media: &MediaRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.play_media_with_torrent_intent(media, window, cx, TorrentStartIntent::Manual);
    }

    pub(crate) fn play_media_with_torrent_intent(
        &mut self,
        media: &MediaRef,
        window: &mut Window,
        cx: &mut Context<Self>,
        intent: TorrentStartIntent,
    ) {
        if self.profiles_ctl.pin_locked() {
            cx.notify();
            return;
        }
        let resolved_metadata = match self.metadata_play_resolution(media, cx) {
            MetadataPlayResolution::Confirmed => None,
            MetadataPlayResolution::Resolved(resolved) => Some(*resolved),
            MetadataPlayResolution::Unplayable => return,
        };
        let media = resolved_metadata.as_ref().unwrap_or(media);
        let Some(target) = media.play_target.clone() else {
            return;
        };
        if self.play_path_blocked(media, &target) {
            self.set_status_error(
                format!("Blocked by adult-content filter: {}", media.title),
                cx,
            );
            cx.notify();
            return;
        }
        if self.refuse_missing_local_file(media, cx) {
            return;
        }
        if self.page == Page::Player
            && self
                .player_ctl
                .player_media
                .as_ref()
                .is_some_and(|current| is_same_play_request(current, media))
        {
            return;
        }
        let continue_sleep_timer =
            std::mem::take(&mut self.player_ctl.sleep_timer_continue_for_autoplay);
        if !continue_sleep_timer {
            self.player_ctl.clear_sleep_timer();
        }
        self.clear_up_next();
        self.player_ctl.capture_return_page(self.page);
        let vpn_policy = self.torrent_vpn_policy(intent);
        self.play_resolved_target(media, window, cx, vpn_policy);
    }

    fn play_resolved_target(
        &mut self,
        media: &MediaRef,
        window: &mut Window,
        cx: &mut Context<Self>,
        vpn_policy: VpnPolicy,
    ) {
        let Some(target) = media.play_target.as_deref() else {
            return;
        };
        let mode = self.settings_ctl.settings.playback_mode;
        let assessment = assess(target, None);
        tracing::debug!(
            "play target={target:?} mode={mode:?} embedded_player={} kind={:?} compat={:?} container={:?} plan={:?}",
            self.settings_ctl.settings.embedded_player,
            library_service::classify(target),
            assessment.compat,
            assessment.container,
            assessment.plan,
        );
        if mode == PlaybackMode::AlwaysExternal {
            self.play_external_with_policy(media, cx, vpn_policy);
            return;
        }
        let kind = library_service::classify(target);
        if kind != TargetKind::WebPage && !self.header_search_focused(window, cx) {
            self.focus.focus(window, cx);
        }
        if kind == TargetKind::Magnet {
            self.start_serve_play(media, cx, vpn_policy);
            return;
        }
        if kind == TargetKind::Title {
            self.start_serve_title_play(media, cx, vpn_policy);
            return;
        }
        if kind == TargetKind::WebPage {
            self.play_external_with_policy(media, cx, vpn_policy);
            return;
        }
        let decision = assessment.refine_decision_reason(decide(mode, assessment.plan, None, None));
        match decision {
            Decision::PlayIntegrated => {
                self.open_embedded_player(media, target, window, cx);
            }
            Decision::RemuxThenIntegrate => {
                if kind == TargetKind::LocalFile {
                    self.start_local_remux(media, target, cx);
                } else {
                    self.start_remote_remux(media, target, cx);
                }
            }
            decision @ (Decision::OfferFallback { .. } | Decision::IntegratedFailed { .. }) => {
                self.apply_decision(media, decision, cx);
            }
            Decision::ExternalNow => self.play_external_with_policy(media, cx, vpn_policy),
            Decision::TemporaryFailure => {
                self.set_status_error(
                    format!(
                        "Couldn’t play “{}” right now — please try again",
                        media.title
                    ),
                    cx,
                );
                cx.notify();
            }
        }
    }

    pub(crate) fn show_not_embeddable(
        &mut self,
        media: &MediaRef,
        note: String,
        offer_external: bool,
        cx: &mut Context<Self>,
    ) {
        self.record_outgoing_session_facts(cx);
        let capabilities = self.player_ctl.backend.capabilities();
        let seeded = seeded_player_ui(
            media,
            &self.settings_ctl.settings,
            self.episode_nav_flags_for(media),
            capabilities,
        );
        self.player_ctl.present_not_embeddable(media, seeded.speed);
        self.library_ctl.set_duplicate_hash_playback_blocked(false);
        self.cleanup_tracked_player_assets(cx);
        self.player_ctl.ui = PlayerUiState {
            can_embed: false,
            embed_note: Some(note.clone()),
            fallback_reason: offer_external.then_some(note),
            external_allowed: offer_external,
            buffering: false,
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
        self.page = Page::Player;
        cx.notify();
    }

    pub(crate) fn show_reason(
        &mut self,
        media: &MediaRef,
        reason: FallbackReason,
        mode: PlaybackMode,
        cx: &mut Context<Self>,
    ) {
        let offer = mode.allows_fallback_offer();
        let note = if offer {
            format!("{reason}. {EXTERNAL_PLAYER_SUFFIX}")
        } else {
            format!("{reason}.")
        };
        self.show_not_embeddable(media, note, offer, cx);
    }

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
                self.set_status_error(
                    format!(
                        "Couldn’t play “{}” right now — please try again",
                        media.title
                    ),
                    cx,
                );
                cx.notify();
                true
            }
            Decision::PlayIntegrated | Decision::RemuxThenIntegrate | Decision::ExternalNow => {
                false
            }
        }
    }
}
