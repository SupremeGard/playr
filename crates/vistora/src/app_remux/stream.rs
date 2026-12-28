use std::path::PathBuf;

use gpui_kit::{AppContext as _, Context, Window};

use super::super::app::VistoraView;
use super::super::player_shell::serve_generation_is_current;
use super::super::services::MediaRef;
use super::super::services::playback::remux_service::preflight;
use super::super::services::playback_decision::PlaybackMode;
use super::super::services::player_subtitle;
use super::super::services::range_proxy::{self, RangeProxySession};
use super::super::services::remux_service;
use super::super::services::remux_service::progressive::{
    self, ProgressiveEvent, ProgressiveOptions, ProgressivePlan, ProgressiveStartRequest,
};
use super::super::services::stream_format_service;
use super::super::state::ui_copy::preparing_for_player_label;
use super::progressive_control::{PreparedProgressive, ProgressiveReady};
use super::{EmbeddedOpenArgs, ServedRemuxOpen, StreamRemuxJob, StreamRemuxSubtitles};

pub(super) enum PreparedRemux {
    Complete(PathBuf),
    Progressive(Box<PreparedProgressive>),
}

pub(super) struct PreparedRemuxGuard {
    result: Option<Result<PreparedRemux, String>>,
}

impl PreparedRemuxGuard {
    pub(super) const fn new(result: Result<PreparedRemux, String>) -> Self {
        Self {
            result: Some(result),
        }
    }

    pub(super) const fn take(&mut self) -> Option<Result<PreparedRemux, String>> {
        self.result.take()
    }
}

impl Drop for PreparedRemuxGuard {
    fn drop(&mut self) {
        if let Some(result) = self.result.take() {
            cleanup_prepared_remux(result);
        }
    }
}

pub(super) fn cleanup_prepared_remux(result: Result<PreparedRemux, String>) {
    match result {
        Ok(PreparedRemux::Complete(path)) => remux_service::cleanup_remux_output(&path),
        Ok(PreparedRemux::Progressive(prepared)) => {
            if let Some(path) = prepared.cleanup_path.as_deref() {
                remux_service::cleanup_remux_output(path);
            }
            if let Some(path) = prepared.local_subtitle_temp.as_deref() {
                player_subtitle::cleanup_player_subtitle_file(path);
            }
        }
        Err(_) => {}
    }
}

pub(super) struct LocalPrepareOutcome {
    pub(super) result: Result<PreparedRemux, String>,
    pub(super) chapters: Vec<remux_service::Chapter>,
    pub(super) unsupported_media: bool,
}

pub(super) struct WrappedInput {
    pub(super) input: remux_service::RemuxInput,
    pub(super) source_proxy: Option<RangeProxySession>,
}

impl std::fmt::Debug for WrappedInput {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let input = match &self.input {
            remux_service::RemuxInput::Local(path) => format!("Local({})", path.display()),
            remux_service::RemuxInput::Url(_) if self.source_proxy.is_some() => {
                "Url(<proxied>)".to_string()
            }
            remux_service::RemuxInput::Url(url) => format!("Url({url})"),
        };
        formatter
            .debug_struct("WrappedInput")
            .field("input", &input)
            .field("source_proxy", &self.source_proxy)
            .finish()
    }
}

fn sanitized_proxy_detail(error: &impl std::fmt::Display, source_url: &str) -> String {
    let detail = error.to_string();
    if source_url.is_empty() {
        detail
    } else {
        detail.replace(source_url, "remote stream")
    }
}

pub(super) fn wrap_remote_input(
    input: remux_service::RemuxInput,
    limit: u64,
) -> Result<WrappedInput, String> {
    let source_url = match &input {
        remux_service::RemuxInput::Url(url) => url.clone(),
        remux_service::RemuxInput::Local(_) => {
            return Ok(WrappedInput {
                input,
                source_proxy: None,
            });
        }
    };
    if !range_proxy::should_proxy(&source_url) {
        return Ok(WrappedInput {
            input,
            source_proxy: None,
        });
    }
    let session = RangeProxySession::start(limit).map_err(|error| {
        format!(
            "could not start media proxy: {}",
            sanitized_proxy_detail(&error, &source_url)
        )
    })?;
    let proxy_url = session.register_source(&source_url).map_err(|error| {
        format!(
            "could not register media source: {}",
            sanitized_proxy_detail(&error, &source_url)
        )
    })?;
    Ok(WrappedInput {
        input: remux_service::RemuxInput::Url(proxy_url),
        source_proxy: Some(session),
    })
}

fn start_prepared_progressive(
    input: remux_service::RemuxInput,
    plan: ProgressivePlan,
    options: ProgressiveOptions,
    metadata: remux_service::StreamMetadata,
    cancel: remux_service::RemuxCancel,
) -> Result<PreparedProgressive, String> {
    let (events_tx, events) = gpui_kit::base::async_util::unbounded::<ProgressiveEvent>();
    let session = progressive::start_progressive_with_sink(
        ProgressiveStartRequest {
            input: input.clone(),
            plan,
            options,
            cancel,
        },
        move |event| {
            let _ = events_tx.try_send(event);
        },
    )
    .map_err(|error| error.to_string())?;
    Ok(PreparedProgressive {
        url: session.url().to_string(),
        session,
        events,
        cleanup_path: None,
        subtitle_source: None,
        local_subtitle_temp: None,
        subtitle_error: None,
        input,
        plan,
        options,
        metadata,
        source_proxy: None,
    })
}

pub(super) fn prepare_local(
    path: PathBuf,
    cancel: remux_service::RemuxCancel,
) -> LocalPrepareOutcome {
    let probe = remux_service::probe_codecs_with_cancel(&path, &cancel);
    let transcode_plan = probe
        .as_ref()
        .ok()
        .and_then(progressive::progressive_plan)
        .filter(|plan| plan.transcodes_video());
    if let Some(plan) = transcode_plan {
        let input = remux_service::RemuxInput::Local(path.clone());
        let metadata = remux_service::probe_stream_metadata(&input, Some(&cancel));
        let options = progressive::options_for_input(&input, &metadata, Some(&cancel));
        let chapters = if cancel.is_cancelled() {
            Vec::new()
        } else {
            remux_service::probe_chapters(&path)
        };
        return LocalPrepareOutcome {
            result: start_prepared_progressive(input, plan, options, metadata, cancel)
                .map(|prepared| PreparedRemux::Progressive(Box::new(prepared))),
            chapters,
            unsupported_media: false,
        };
    }
    let result = match preflight::ensure_local_complete_space(&path) {
        Ok(()) => remux_service::remux_local_file_with_cancel(&path, &cancel)
            .map(PreparedRemux::Complete)
            .map_err(|error| error.to_string()),
        Err(error) => Err(error),
    };
    let chapters = if result.is_ok() && !cancel.is_cancelled() {
        remux_service::probe_chapters(&path)
    } else {
        Vec::new()
    };
    let unsupported_media = probe
        .as_ref()
        .is_ok_and(|probe| remux_service::remux_plan(probe).is_none());
    LocalPrepareOutcome {
        result,
        chapters,
        unsupported_media,
    }
}

fn prepare_stream_subtitle(
    input: &remux_service::RemuxInput,
    source: Option<&std::path::Path>,
) -> (Option<PathBuf>, Option<PathBuf>, Option<String>) {
    let Some(source) = source else {
        return (None, None, None);
    };
    let dir = match remux_service::create_remux_dir() {
        Ok(dir) => dir,
        Err(error) => {
            return (
                None,
                None,
                Some(format!("{error}; playing without subtitles")),
            );
        }
    };
    let placeholder = remux_service::remux_output_path_for_input(input, &dir);
    match remux_service::copy_remux_subtitle(&placeholder, source) {
        Ok(path) => (Some(placeholder), Some(path), None),
        Err(error) => {
            remux_service::cleanup_remux_output(&placeholder);
            (
                None,
                None,
                Some(format!("{error}; playing without subtitles")),
            )
        }
    }
}

fn prepare_stream(
    input: remux_service::RemuxInput,
    cancel: remux_service::RemuxCancel,
    subtitle_path: Option<PathBuf>,
    proxy_limit: u64,
) -> Result<PreparedRemux, String> {
    let remote_size = preflight::remote_size_preflight(&input)?;
    let WrappedInput {
        input,
        source_proxy,
    } = wrap_remote_input(input, proxy_limit)?;
    let probe = remux_service::probe_codecs_input(&input, Some(&cancel))
        .map_err(|error| error.to_string())?;
    let Some(plan) = progressive::progressive_plan(&probe) else {
        match preflight::ensure_complete_remux_space(&input, remote_size)? {
            preflight::CompleteRemuxSpace::Verified
            | preflight::CompleteRemuxSpace::SkippedUnknownSourceSize => {}
        }
        let path = remux_service::remux_input_with_cancel(&input, &cancel)
            .map_err(|error| error.to_string())?;
        drop(source_proxy);
        return Ok(PreparedRemux::Complete(path));
    };
    let metadata = remux_service::probe_stream_metadata(&input, Some(&cancel));
    let options = if plan.transcodes_video() {
        progressive::options_for_input(&input, &metadata, Some(&cancel))
    } else {
        progressive::options_for_metadata(&metadata, None)
    };
    let (cleanup_path, subtitle_source, subtitle_error) =
        prepare_stream_subtitle(&input, subtitle_path.as_deref());
    let mut prepared = match start_prepared_progressive(input, plan, options, metadata, cancel) {
        Ok(prepared) => prepared,
        Err(error) => {
            if let Some(path) = cleanup_path.as_deref() {
                remux_service::cleanup_remux_output(path);
            }
            return Err(error);
        }
    };
    prepared.cleanup_path = cleanup_path;
    prepared.subtitle_source = subtitle_source;
    prepared.subtitle_error = subtitle_error;
    prepared.source_proxy = source_proxy;
    Ok(PreparedRemux::Progressive(Box::new(prepared)))
}

impl VistoraView {
    pub(crate) fn start_remote_remux(
        &mut self,
        media: &MediaRef,
        target: &str,
        cx: &mut Context<Self>,
    ) {
        self.record_outgoing_session_facts(cx);
        let (served, _generation) = self.player_ctl.supersede_previous();
        if let Some(handle) = served {
            handle.close();
        }
        self.player_ctl.cleanup_tracked_remux();
        self.present_remux_pending(media, cx);
        let mode = self.settings_ctl.settings.playback_mode;
        let job = StreamRemuxJob {
            media: media.clone(),
            input: remux_service::RemuxInput::Url(target.to_string()),
            mode,
            subtitles: StreamRemuxSubtitles::default(),
        };
        self.start_stream_remux_job(job, cx);
    }

    pub(crate) fn start_served_remux(
        &mut self,
        media: MediaRef,
        mode: PlaybackMode,
        open: ServedRemuxOpen,
        cx: &mut Context<Self>,
    ) {
        self.player_ctl
            .install_served_session(open.close, open.live_stats);
        self.set_status(preparing_for_player_label(&media.title), cx);
        cx.notify();
        let job = StreamRemuxJob {
            media,
            input: remux_service::RemuxInput::Url(open.url),
            mode,
            subtitles: StreamRemuxSubtitles {
                path: open.subtitle_path,
                lang: open.subtitle_lang,
                error: open.subtitle_error,
            },
        };
        self.start_stream_remux_job(job, cx);
    }

    fn start_stream_remux_job(&mut self, job: StreamRemuxJob, cx: &mut Context<Self>) {
        let generation = self.player_ctl.serve_generation;
        let StreamRemuxJob {
            media,
            input,
            mode,
            subtitles,
        } = job;
        let proxy_limit = range_proxy::remote_video_limit();
        let cancel = remux_service::RemuxCancel::new();
        self.player_ctl.remux_cancel = Some(cancel.clone());
        #[cfg(feature = "vistora-tests")]
        if let Some(outcome) = super::super::app_playback::test_serve::take_stream_remux_outcome() {
            super::test_seam::spawn_stream_remux(
                outcome,
                super::test_seam::ScriptedJob {
                    generation,
                    media,
                    mode,
                    subtitles,
                    cancel,
                },
                cx,
            );
            return;
        }
        let task = cx.spawn(async move |this, cx| {
            let cancel_bg = cancel.clone();
            let subtitle_path = subtitles.path.clone();
            let result = cx
                .background_spawn(async move {
                    prepare_stream(input, cancel_bg, subtitle_path, proxy_limit)
                })
                .await;
            let mut prepared_result = PreparedRemuxGuard::new(result);
            let updated = this.update_in(cx, move |view, window, cx| {
                let Some(result) = prepared_result.take() else {
                    return;
                };
                if !serve_generation_is_current(generation, view.player_ctl.serve_generation) {
                    cleanup_prepared_remux(result);
                    return;
                }
                match result {
                    Ok(PreparedRemux::Complete(path)) => view.finish_stream_remux(
                        super::StreamRemuxCompleted {
                            media,
                            result: Ok(path),
                            mode,
                            subtitles,
                        },
                        window,
                        cx,
                    ),
                    Ok(PreparedRemux::Progressive(prepared)) => {
                        view.finish_progressive_stream(
                            ProgressiveReady {
                                prepared: *prepared,
                                media,
                                mode,
                                subtitles,
                            },
                            window,
                            cx,
                        );
                    }
                    Err(error) => view.finish_stream_remux(
                        super::StreamRemuxCompleted {
                            media,
                            result: Err(error),
                            mode,
                            subtitles,
                        },
                        window,
                        cx,
                    ),
                }
            });
            if updated.is_err() {
                tracing::debug!("stream prepare completion ignored: view closed");
            }
        });
        task.detach();
    }

    pub(super) fn finish_stream_remux(
        &mut self,
        done: super::StreamRemuxCompleted,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let super::StreamRemuxCompleted {
            media,
            result,
            mode,
            subtitles,
        } = done;
        match result {
            Ok(mp4_path) => {
                let mut subtitle_error = subtitles.error;
                let mut subtitle_source = None;
                if let Some(source) = subtitles.path.as_deref() {
                    match remux_service::copy_remux_subtitle(&mp4_path, source) {
                        Ok(path) => subtitle_source = Some(path),
                        Err(error) => {
                            tracing::warn!("subtitle copy failed for “{}”: {error}", media.title);
                            subtitle_error = Some(format!("{error}; playing without subtitles"));
                        }
                    }
                }
                if let Some(handle) = self.player_ctl.served_player.take() {
                    handle.close();
                }
                self.player_ctl.served_live_stats = None;
                let subtitle_track = subtitle_source.map(|path| {
                    stream_format_service::SubtitleTrack::from_path(
                        &path,
                        subtitles.lang.clone(),
                        self.settings_ctl.settings.subtitle_size,
                    )
                });
                self.player_ctl.cleanup_tracked_remux();
                self.player_ctl.remuxed_player_path = Some(mp4_path.clone());
                let source_url =
                    stream_format_service::file_url_for_path(&mp4_path.to_string_lossy());
                self.spawn_open_embedded_player_url(
                    EmbeddedOpenArgs {
                        media: &media,
                        source_url: &source_url,
                        subtitle_track,
                        subtitle_lang: subtitles.lang,
                        subtitle_error,
                        subtitle_temp_path: None,
                    },
                    window,
                    cx,
                );
            }
            Err(error) => {
                self.player_ctl.remux_cancel = None;
                if let Some(handle) = self.player_ctl.served_player.take() {
                    handle.close();
                }
                self.player_ctl.served_live_stats = None;
                tracing::warn!("stream remux failed for “{}”: {error}", media.title);
                self.show_remux_failure(&media, &error, mode, cx);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::{SocketAddr, TcpStream};
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use super::*;

    fn proxy_port(proxy_url: &str) -> u16 {
        proxy_url
            .strip_prefix("http://127.0.0.1:")
            .and_then(|rest| rest.split('/').next())
            .and_then(|port| port.parse().ok())
            .expect("proxy URL has loopback port")
    }

    fn connect_port(port: u16) -> std::io::Result<TcpStream> {
        TcpStream::connect_timeout(
            &SocketAddr::from(([127, 0, 0, 1], port)),
            Duration::from_secs(1),
        )
    }

    fn wrapped_proxy_url(wrapped: &WrappedInput) -> String {
        match &wrapped.input {
            remux_service::RemuxInput::Url(url) => url.clone(),
            other @ remux_service::RemuxInput::Local(_) => {
                panic!("expected wrapped URL input, got {other:?}")
            }
        }
    }

    #[test]
    fn prepared_remux_guard_cleans_complete_output_on_drop() {
        let dir = remux_service::create_remux_dir().expect("create remux dir");
        let output = remux_service::remux_output_path_for_input(
            &remux_service::RemuxInput::Local(PathBuf::from("/films/guard.mkv")),
            &dir,
        );
        std::fs::write(&output, b"remuxed").expect("write remux output");
        let mut guard = PreparedRemuxGuard::new(Ok(PreparedRemux::Complete(output.clone())));
        assert!(guard.take().is_some(), "guard exposes prepared result");
        drop(guard);
        assert!(
            output.exists(),
            "taking the result disarms the drop cleanup"
        );
        remux_service::cleanup_remux_output(&output);
        assert!(!output.exists() && !dir.exists());

        let dir = remux_service::create_remux_dir().expect("create remux dir");
        let output = remux_service::remux_output_path_for_input(
            &remux_service::RemuxInput::Local(PathBuf::from("/films/closed.mkv")),
            &dir,
        );
        std::fs::write(&output, b"remuxed").expect("write remux output");
        drop(PreparedRemuxGuard::new(Ok(PreparedRemux::Complete(
            output.clone(),
        ))));
        assert!(
            !output.exists() && !dir.exists(),
            "dropping the guard removes a completed remux output"
        );
    }

    #[cfg(feature = "vistora-tests")]
    #[test]
    fn prepared_remux_guard_cleans_progressive_placeholders_on_drop() {
        let ready = crate::app_remux::progressive_control::scripted_progressive_ready(
            MediaRef::default(),
            PlaybackMode::IntegratedFallback,
            StreamRemuxSubtitles::default(),
        );
        let ProgressiveReady { mut prepared, .. } = ready;
        let dir = remux_service::create_remux_dir().expect("create remux dir");
        let placeholder = remux_service::remux_output_path_for_input(&prepared.input, &dir);
        std::fs::write(&placeholder, b"placeholder").expect("write placeholder");
        let source_dir = tempfile::tempdir().expect("subtitle source dir");
        let source = source_dir.path().join("subtitle.srt");
        std::fs::write(&source, b"1\n00:00:00,000 --> 00:00:01,000\nHi\n")
            .expect("write subtitle source");
        let copied = remux_service::copy_remux_subtitle(&placeholder, &source)
            .expect("copy subtitle placeholder");
        prepared.cleanup_path = Some(placeholder.clone());
        prepared.subtitle_source = Some(copied.clone());
        assert!(
            prepared.local_subtitle_temp.is_none(),
            "served or remote progressive preparation keeps no local subtitle temp"
        );
        drop(PreparedRemuxGuard::new(Ok(PreparedRemux::Progressive(
            Box::new(prepared),
        ))));
        assert!(
            !copied.exists(),
            "dropping the guard removes the progressive subtitle placeholder"
        );
        assert!(!placeholder.exists());
        assert!(!dir.exists(), "dropping the guard removes the remux dir");
    }

    #[cfg(feature = "vistora-tests")]
    #[test]
    fn progressive_local_subtitle_temp_cleanup_runs_on_stale_and_drop() {
        let ready = crate::app_remux::progressive_control::scripted_progressive_ready(
            MediaRef::default(),
            PlaybackMode::IntegratedFallback,
            StreamRemuxSubtitles::default(),
        );
        let ProgressiveReady { mut prepared, .. } = ready;
        let stale_temp = crate::services::player_subtitle::player_subtitle_path();
        crate::services::player_subtitle::write_player_subtitle(&stale_temp, "WEBVTT\n")
            .expect("write stale local subtitle temp");
        prepared.subtitle_source = Some(stale_temp.clone());
        prepared.local_subtitle_temp = Some(stale_temp.clone());
        cleanup_prepared_remux(Ok(PreparedRemux::Progressive(Box::new(prepared))));
        assert!(
            !stale_temp.exists(),
            "stale progressive cleanup removes the managed local subtitle temp"
        );

        let ready = crate::app_remux::progressive_control::scripted_progressive_ready(
            MediaRef::default(),
            PlaybackMode::IntegratedFallback,
            StreamRemuxSubtitles::default(),
        );
        let ProgressiveReady { mut prepared, .. } = ready;
        let dropped_temp = crate::services::player_subtitle::player_subtitle_path();
        crate::services::player_subtitle::write_player_subtitle(&dropped_temp, "WEBVTT\n")
            .expect("write dropped local subtitle temp");
        prepared.subtitle_source = Some(dropped_temp.clone());
        prepared.local_subtitle_temp = Some(dropped_temp.clone());
        drop(PreparedRemuxGuard::new(Ok(PreparedRemux::Progressive(
            Box::new(prepared),
        ))));
        assert!(
            !dropped_temp.exists(),
            "dropped progressive guard removes the managed local subtitle temp"
        );
    }

    #[test]
    fn wrap_remote_input_proxies_remote_url_and_preserves_output_stem() {
        let wrapped = wrap_remote_input(
            remux_service::RemuxInput::Url(
                "https://cdn.example.com/library/Film.2026.mkv?token=secret".to_string(),
            ),
            1024,
        )
        .expect("wrap remote input");
        assert!(wrapped.source_proxy.is_some(), "remote source gets a proxy");
        let proxy_url = wrapped_proxy_url(&wrapped);
        assert!(
            proxy_url.starts_with("http://127.0.0.1:"),
            "proxy URL is loopback: {proxy_url}"
        );
        assert!(
            proxy_url.ends_with("/Film.2026.mkv"),
            "proxy URL preserves filename extension: {proxy_url}"
        );
        assert!(
            !proxy_url.contains("secret")
                && !proxy_url.contains("cdn.example.com")
                && !proxy_url.contains("token="),
            "proxy URL hides upstream details: {proxy_url}"
        );
        let output =
            remux_service::remux_output_path_for_input(&wrapped.input, Path::new("/tmp/ignored"));
        assert_eq!(
            output.file_name().and_then(|name| name.to_str()),
            Some("Film.2026.mp4"),
            "proxy URL preserves output stem"
        );
    }

    #[test]
    fn wrap_remote_input_leaves_local_and_loopback_inputs_unchanged() {
        let local = remux_service::RemuxInput::Local(PathBuf::from("/films/local.mkv"));
        let wrapped = wrap_remote_input(local.clone(), 1024).expect("wrap local input");
        assert!(wrapped.source_proxy.is_none(), "local input has no proxy");
        assert_eq!(wrapped.input, local);

        for url in [
            "http://127.0.0.1:9/film.mkv",
            "http://localhost:9/film.mkv",
            "http://[::1]:9/film.mkv",
        ] {
            let input = remux_service::RemuxInput::Url(url.to_string());
            let wrapped = wrap_remote_input(input.clone(), 1024).expect("wrap loopback input");
            assert!(
                wrapped.source_proxy.is_none(),
                "loopback has no proxy: {url}"
            );
            assert_eq!(wrapped.input, input, "loopback input unchanged: {url}");
        }
    }

    #[test]
    fn dropping_wrapped_proxy_closes_session_listener() {
        let wrapped = wrap_remote_input(
            remux_service::RemuxInput::Url("https://cdn.example.com/dir/film.mkv".to_string()),
            1024,
        )
        .expect("wrap remote input");
        let proxy_url = wrapped_proxy_url(&wrapped);
        let port = proxy_port(&proxy_url);
        let live = connect_port(port).expect("proxy listener accepts before guard drop");
        drop(live);
        drop(wrapped);
        assert!(
            connect_port(port).is_err(),
            "dropping wrapped input closes the proxy session"
        );
    }

    #[test]
    fn wrapped_proxy_debug_and_errors_redact_token_and_upstream() {
        let source_url = "https://cdn.example.com/dir/movie.mkv?token=secret";
        let wrapped =
            wrap_remote_input(remux_service::RemuxInput::Url(source_url.to_string()), 1024)
                .expect("wrap remote input");
        let proxy_url = wrapped_proxy_url(&wrapped);
        let token = proxy_url
            .split('/')
            .nth(4)
            .expect("proxy URL capability token segment");
        let debug = format!("{wrapped:?}");
        for leaked in [token, "cdn.example.com", "token=secret"] {
            assert!(
                !debug.contains(leaked),
                "wrapped debug leaked {leaked}: {debug}"
            );
        }
        let proxy_debug = format!(
            "{:?}",
            wrapped.source_proxy.as_ref().expect("wrapped source proxy")
        );
        for leaked in [token, "cdn.example.com", "token=secret"] {
            assert!(
                !proxy_debug.contains(leaked),
                "proxy debug leaked {leaked}: {proxy_debug}"
            );
        }
        let detail = sanitized_proxy_detail(&format!("request to {source_url} failed"), source_url);
        for leaked in [source_url, "cdn.example.com", "token=secret"] {
            assert!(
                !detail.contains(leaked),
                "sanitized error leaked {leaked}: {detail}"
            );
        }
    }
}
