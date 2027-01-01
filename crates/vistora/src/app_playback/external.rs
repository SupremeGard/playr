use std::time::Instant;

use gpui_kit::Context;

use super::super::app::VistoraView;
use super::super::components::states::LoadState;
use super::super::services::MediaRef;
use super::super::services::history_service;
use super::super::services::now_unix_secs;
use super::super::services::playback_service::{self, PlayRequest, PlaybackEvent, PlaybackOutcome};
use super::super::services::settings_service::{TorrentStartIntent, VpnPolicy};

impl VistoraView {
    pub(super) fn record_session_facts(&mut self, cx: &mut Context<Self>) {
        self.record_facts_inner(cx, false);
    }

    pub(crate) fn record_outgoing_session_facts(&mut self, cx: &mut Context<Self>) {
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
        if let Some(key) = facts.torrent_resume {
            self.record_viewing_resume(
                history_service::ViewingResumeUpdate {
                    key,
                    position_secs: facts.position,
                    duration_secs: facts.facts.duration_secs,
                    completed: facts.facts.completed,
                    updated_at: now_unix_secs().unwrap_or(0),
                },
                cx,
            );
        }
    }

    pub(crate) fn play_external(&mut self, media: &MediaRef, cx: &mut Context<Self>) {
        let policy = self.torrent_vpn_policy(TorrentStartIntent::Manual);
        self.play_external_with_policy(media, cx, policy);
    }

    pub(crate) fn play_external_with_policy(
        &mut self,
        media: &MediaRef,
        cx: &mut Context<Self>,
        vpn_policy: VpnPolicy,
    ) {
        if !self.player_ctl.begin_external_launch() {
            return;
        }
        let Some(target) = media.play_target.clone() else {
            self.player_ctl.finish_external_launch();
            self.set_status_error(
                format!("No playable source confirmed for “{}” yet", media.title),
                cx,
            );
            cx.notify();
            return;
        };
        self.record_outgoing_session_facts(cx);
        let pending_fallback_position = self.player_ctl.pending_fallback_position.take();
        let start_position = pending_fallback_position.or_else(|| {
            self.loaded_resume_position(media)
                .and_then(|secs| u32::try_from(secs).ok())
                .map(f64::from)
        });
        self.teardown_player_session(cx);
        self.set_status(format!("Playing “{}” in your player…", media.title), cx);
        cx.notify();
        let (tx, rx) = gpui_kit::base::async_util::unbounded::<PlaybackEvent>();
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
        request.vpn_policy = vpn_policy;
        request.profile = Some(
            self.profile_ctx()
                .and_then(|ctx| ctx.slug())
                .unwrap_or("")
                .to_string(),
        );
        request.start_position_secs = start_position;
        #[cfg(feature = "vistora-tests")]
        if let Some(script) = super::test_serve::take_external_script() {
            super::test_serve::record_external_request(&request);
            super::test_serve::activate_external(script, request.title.clone(), tx);
        } else {
            playback_service::play(request, move |event| {
                let _ = tx.try_send(event);
            });
        }
        #[cfg(not(feature = "vistora-tests"))]
        playback_service::play(request, move |event| {
            let _ = tx.try_send(event);
        });
        let task = cx.spawn(async move |this, cx| {
            let event = rx.recv().await;
            let _ = this.update(cx, |view, cx| {
                view.player_ctl.finish_external_launch();
                if let Ok(PlaybackEvent::Finished { title, outcome }) = event {
                    match outcome {
                        PlaybackOutcome::Finished => {
                            view.set_status(format!("Finished “{title}”"), cx);
                        }
                        PlaybackOutcome::PlayerMissing(error) => {
                            view.set_status_error(
                                format!(
                                    "Stopped “{title}”: {error} Install VLC or choose mpv in Settings."
                                ),
                                cx,
                            );
                        }
                        PlaybackOutcome::Failed(error) => {
                            view.set_status_error(format!("Stopped “{title}”: {error}"), cx);
                        }
                    }
                    view.history_ctl.history_state = LoadState::Loading;
                    cx.notify();
                    view.load_history(cx);
                }
            });
        });
        task.detach();
    }
}
