use gpui_kit::{AppContext as _, Context};

use super::super::app::VistoraView;
use super::super::app_remux::EmbeddedOpenArgs;
use super::super::player_shell::serve_generation_is_current;
use super::super::services::MediaRef;
use super::super::services::playback_service::{LiveStatsCell, ServeCloseHandle};
use super::super::services::range_proxy::{self, RangeProxySession};
use super::super::services::remux_service::{self, preflight};
use super::super::services::stream_format_service::SubtitleTrack;
use super::embedded_html::EmbeddedOpenSeed;

pub(super) struct PendingServedSession {
    close: Option<ServeCloseHandle>,
    live_stats: Option<LiveStatsCell>,
    vpn_protection: Option<super::super::services::settings_service::VpnProtection>,
}

impl PendingServedSession {
    pub(super) const fn new(
        close: ServeCloseHandle,
        live_stats: Option<LiveStatsCell>,
        vpn_protection: Option<super::super::services::settings_service::VpnProtection>,
    ) -> Self {
        Self {
            close: Some(close),
            live_stats,
            vpn_protection,
        }
    }

    fn close_now(&mut self) {
        if let Some(close) = self.close.take() {
            close.close();
        }
        self.live_stats = None;
        self.vpn_protection = None;
    }

    fn into_installed(
        mut self,
    ) -> Option<(
        ServeCloseHandle,
        Option<LiveStatsCell>,
        Option<super::super::services::settings_service::VpnProtection>,
    )> {
        let close = self.close.take()?;
        let live_stats = self.live_stats.take();
        let vpn_protection = self.vpn_protection.take();
        Some((close, live_stats, vpn_protection))
    }
}

impl Drop for PendingServedSession {
    fn drop(&mut self) {
        self.close_now();
    }
}

struct RemoteOpenSpec {
    media: MediaRef,
    source_url: String,
    subtitle_track: Option<SubtitleTrack>,
    subtitle_lang: Option<String>,
    subtitle_error: Option<String>,
}

impl RemoteOpenSpec {
    fn from_args(args: &EmbeddedOpenArgs<'_>) -> Self {
        Self {
            media: args.media.clone(),
            source_url: args.source_url.to_string(),
            subtitle_track: args.subtitle_track.clone(),
            subtitle_lang: args.subtitle_lang.clone(),
            subtitle_error: args.subtitle_error.clone(),
        }
    }

    fn open_args<'a>(&'a self, source_url: &'a str) -> EmbeddedOpenArgs<'a> {
        EmbeddedOpenArgs {
            media: &self.media,
            source_url,
            subtitle_track: self.subtitle_track.clone(),
            subtitle_lang: self.subtitle_lang.clone(),
            subtitle_error: self.subtitle_error.clone(),
            subtitle_temp_path: None,
        }
    }
}

struct RemoteOpenCompletion {
    generation: u64,
    spec: RemoteOpenSpec,
    seed: EmbeddedOpenSeed,
    served: Option<PendingServedSession>,
    prepared: Result<(RangeProxySession, String), String>,
}

fn probe_direct_remote(source_url: &str) -> Result<(), String> {
    #[cfg(feature = "vistora-tests")]
    if let Some(outcome) = super::embedded_html_test_hook::direct_probe_override() {
        return outcome;
    }
    preflight::direct_remote_size_check(&remux_service::RemuxInput::Url(source_url.to_string()))
}

fn prepare_remote_source(
    source_url: &str,
    limit: u64,
) -> Result<(RangeProxySession, String), String> {
    probe_direct_remote(source_url)?;
    let session = RangeProxySession::start(limit)
        .map_err(|error| format!("could not start media proxy: {error}"))?;
    let proxy_url = session
        .register_source(source_url)
        .map_err(|error| format!("could not register media source: {error}"))?;
    Ok((session, proxy_url))
}

impl VistoraView {
    pub(super) fn prepare_remote_embedded_open(
        &mut self,
        args: EmbeddedOpenArgs<'_>,
        served: Option<PendingServedSession>,
        cx: &mut Context<Self>,
    ) {
        let spec = RemoteOpenSpec::from_args(&args);
        let seed = self.seed_embedded_open(&args, cx);
        let generation = self.player_ctl.serve_generation;
        let limit = range_proxy::remote_video_limit();
        let source_for_prepare = spec.source_url.clone();
        let task = cx.spawn(async move |this, cx| {
            let prepared = cx
                .background_spawn(async move { prepare_remote_source(&source_for_prepare, limit) })
                .await;
            let updated = this.update(cx, move |view, cx| {
                view.finish_remote_embedded_open(
                    RemoteOpenCompletion {
                        generation,
                        spec,
                        seed,
                        served,
                        prepared,
                    },
                    cx,
                );
            });
            if updated.is_err() {
                tracing::debug!("direct remote open completion ignored because the view closed");
            }
        });
        task.detach();
    }

    fn finish_remote_embedded_open(
        &mut self,
        completion: RemoteOpenCompletion,
        cx: &mut Context<Self>,
    ) {
        let RemoteOpenCompletion {
            generation,
            spec,
            seed,
            served,
            prepared,
        } = completion;
        if !serve_generation_is_current(generation, self.player_ctl.serve_generation) {
            if let Ok((session, _)) = prepared {
                drop(session);
            }
            if let Some(mut served) = served {
                served.close_now();
            }
            return;
        }
        match prepared {
            Ok((session, proxy_url)) => {
                self.player_ctl.install_source_proxy(session);
                if let Some(served) = served
                    && let Some((close, live_stats, vpn_protection)) = served.into_installed()
                {
                    self.player_ctl
                        .install_served_session(close, live_stats, vpn_protection);
                }
                let args = spec.open_args(&proxy_url);
                self.spawn_open_embedded_player_url_after_seed(args, seed, cx);
            }
            Err(error) => {
                if let Some(mut served) = served {
                    served.close_now();
                }
                tracing::warn!(
                    "direct remote prepare failed for “{}”: {error}",
                    spec.media.title
                );
                self.fail_embedded_html_prepare(&error, cx);
            }
        }
    }
}
