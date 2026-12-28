use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use gpui_kit::{AppContext as _, Context, Window};

use super::super::app::VistoraView;
use super::super::app_remux::EmbeddedOpenArgs;
use super::super::navigation::Page;
use super::super::player_backend::IpcCommands;
use super::super::services::playback_service::{ServeCancel, ServeCloseHandle};
use super::super::services::player_html;
use super::super::services::player_subtitle;
use super::super::services::remux_service;
use super::super::services::{MediaKind, MediaRef};
use super::super::state::player_ui_state::{ChapterUi, PlayerUiState};

struct CleanupProbe {
    remux_cancel: Option<remux_service::RemuxCancel>,
    serve_cancel: Option<ServeCancel>,
    serve_task_dropped: Option<Arc<AtomicBool>>,
}

impl CleanupProbe {
    const fn new() -> Self {
        Self {
            remux_cancel: None,
            serve_cancel: None,
            serve_task_dropped: None,
        }
    }
}

fn probe() -> &'static Mutex<CleanupProbe> {
    static PROBE: OnceLock<Mutex<CleanupProbe>> = OnceLock::new();
    PROBE.get_or_init(|| Mutex::new(CleanupProbe::new()))
}

pub(super) fn write_error_override() -> Option<String> {
    std::env::var("PLAYR_TEST_EMBEDDED_HTML_WRITE_ERROR")
        .ok()
        .filter(|error| !error.is_empty())
}

pub(super) fn webview_ok_override() -> bool {
    std::env::var_os("PLAYR_TEST_EMBEDDED_WEBVIEW_OK").is_some_and(|value| !value.is_empty())
}

pub(super) fn direct_probe_override() -> Option<Result<(), String>> {
    direct_probe_override_from(
        std::env::var("PLAYR_TEST_DIRECT_REMOTE_PROBE_ERROR").ok(),
        std::env::var("PLAYR_TEST_DIRECT_REMOTE_PROBE").ok(),
    )
}

pub(super) fn local_direct_probe_override() -> Option<remux_service::CodecProbe> {
    let video = std::env::var("PLAYR_TEST_LOCAL_DIRECT_PROBE_VIDEO").ok()?;
    let audio = std::env::var("PLAYR_TEST_LOCAL_DIRECT_PROBE_AUDIO").unwrap_or_default();
    Some(remux_service::CodecProbe {
        video: (!video.trim().is_empty()).then_some(video),
        audio: audio
            .split(',')
            .map(str::trim)
            .filter(|codec| !codec.is_empty())
            .map(str::to_string)
            .collect(),
    })
}

fn direct_probe_override_from(
    error: Option<String>,
    probe: Option<String>,
) -> Option<Result<(), String>> {
    if let Some(error) = error.filter(|error| !error.is_empty()) {
        return Some(Err(error));
    }
    match probe.as_deref() {
        Some("ok") => Some(Ok(())),
        Some(value) if !value.is_empty() => Some(Err(value.to_string())),
        _ => None,
    }
}

impl VistoraView {
    /// UI-test seam: seed a simulated prior live embedded session state.
    pub fn test_seed_live_embedded_session_state(&mut self, title: &str, position_secs: f64) {
        self.player_ctl.player_media = Some(MediaRef {
            id: format!("old-live-{title}"),
            title: title.to_string(),
            kind: super::super::services::MediaKind::Movie,
            play_target: Some(title.to_string()),
            ..MediaRef::default()
        });
        self.player_ctl.ui = PlayerUiState {
            title: title.to_string(),
            can_embed: true,
            playing: true,
            buffering: false,
            position_secs,
            duration_secs: 600.0,
            transport_capabilities: self.player_ctl.backend.capabilities().transport(),
            ..PlayerUiState::default()
        };
        self.player_ctl.player_completed = true;
        self.player_ctl.player_session_started_at = Some(std::time::Instant::now());
        self.player_ctl.player_polling = true;
        let (_tx, rx) = gpui_kit::base::async_util::unbounded::<String>();
        self.player_ctl
            .backend
            .test_install_ipc_commands(IpcCommands::new(rx));
        self.player_ctl.served_player =
            Some(super::super::services::playback_service::ServeCloseHandle::none());
        self.player_ctl.served_live_stats = None;
        self.library_ctl.set_duplicate_hash_playback_blocked(true);
    }

    /// UI-test seam: seed a live series episode session with episode controls.
    pub fn test_seed_live_series_session_state(
        &mut self,
        title: &str,
        episode_label: &str,
        position_secs: f64,
    ) {
        self.test_seed_live_embedded_session_state(title, position_secs);
        self.player_ctl.ui.episode_label = Some(episode_label.to_string());
        self.player_ctl.ui.has_prev_episode = true;
        self.player_ctl.ui.has_next_episode = true;
        if let Some(media) = &mut self.player_ctl.player_media {
            media.kind = MediaKind::Episode;
            media.episode_label = Some(episode_label.to_string());
        }
    }

    /// UI-test seam: seed subtitle availability and probed chapters on
    /// the live Player so the tracks, options, and chapter panels can
    /// be driven.
    pub fn test_seed_live_player_panel_state(
        &mut self,
        subtitle_available: bool,
        chapters: &[(f64, &str)],
        cx: &mut Context<Self>,
    ) {
        self.player_ctl.ui.subtitle_available = subtitle_available;
        self.player_ctl.ui.chapters = chapters
            .iter()
            .map(|(start_secs, title)| ChapterUi {
                start_secs: *start_secs,
                title: (*title).to_string(),
            })
            .collect();
        self.sync_player_menu(cx);
    }

    /// UI-test seam: seed reported audio tracks on the live Player.
    pub fn test_seed_live_player_audio_tracks(
        &mut self,
        count: i32,
        active: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.player_ctl.ui.audio_track_count = count;
        self.player_ctl.ui.audio_active = active;
        self.sync_player_menu(cx);
    }

    /// UI-test seam: load a subtitle file through the real player path.
    pub fn test_load_player_subtitle_file(
        &mut self,
        path: &std::path::Path,
        cx: &mut Context<Self>,
    ) {
        let _ = self.load_subtitle_path(path, cx);
    }

    /// UI-test seam: last subtitle source pushed to the player backend.
    #[must_use]
    pub fn test_last_player_subtitle_source(&self) -> Option<(Option<String>, bool)> {
        self.player_ctl.backend.test_last_subtitle_source()
    }

    /// UI-test seam: tracked live subtitle temp path, if any.
    #[must_use]
    pub fn test_tracked_player_subtitle_path(&self) -> Option<&std::path::Path> {
        self.player_ctl.tracked_player_subtitle_path.as_deref()
    }

    /// UI-test seam: set whether the live Player reports active playback.
    pub const fn test_set_live_player_playing(&mut self, playing: bool) {
        self.player_ctl.ui.playing = playing;
    }

    /// UI-test seam: put live Player chrome mid-fade at `progress`.
    pub fn test_set_live_player_chrome_mid_fade(&mut self, progress: f32) {
        let now = std::time::Instant::now();
        self.player_ctl.last_pointer_activity = now
            .checked_sub(
                super::super::app_helpers::CHROME_IDLE_HIDE + std::time::Duration::from_secs(1),
            )
            .unwrap_or(now);
        self.player_ctl.chrome_phase = super::super::player_shell::ChromePhase::Animating {
            from: progress,
            to: 0.0,
            started: now,
        };
        self.player_ctl.ui.chrome_progress = progress;
    }

    /// UI-test seam: hide live Player chrome completely.
    pub fn test_set_live_player_chrome_hidden(&mut self) {
        let now = std::time::Instant::now();
        self.player_ctl.last_pointer_activity = now
            .checked_sub(
                super::super::app_helpers::CHROME_IDLE_HIDE + std::time::Duration::from_secs(1),
            )
            .unwrap_or(now);
        self.player_ctl.chrome_phase = super::super::player_shell::ChromePhase::Hidden;
        self.player_ctl.ui.chrome_progress = 0.0;
    }

    /// UI-test seam: show live Player chrome completely.
    pub fn test_set_live_player_chrome_visible(&mut self) {
        self.player_ctl.last_pointer_activity = std::time::Instant::now();
        self.player_ctl.chrome_phase = super::super::player_shell::ChromePhase::Visible;
        self.player_ctl.ui.chrome_progress = 1.0;
    }

    /// UI-test seam: set live Player duration, buffering, and error note.
    pub fn test_set_live_player_state(
        &mut self,
        duration_secs: f64,
        buffering: bool,
        error_note: Option<&str>,
    ) {
        self.player_ctl.ui.duration_secs = duration_secs;
        self.player_ctl.ui.buffering = buffering;
        self.player_ctl.ui.error_note = error_note.map(str::to_string);
    }

    /// UI-test seam: seed live progressive, remux, served, pending-serve,
    /// and tracked player HTML/subtitle resources for failed embedded-open cleanup assertions.
    pub fn test_seed_embedded_open_failure_resources(
        &mut self,
        cx: &mut Context<Self>,
    ) -> (PathBuf, PathBuf, PathBuf) {
        seed_failure_resources(self, cx)
    }

    /// UI-test seam: start the real async embedded-open HTML path for `source_url`.
    pub fn test_spawn_embedded_open(
        &mut self,
        title: &str,
        source_url: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let media = MediaRef {
            id: format!("embedded-open-{title}"),
            title: title.to_string(),
            kind: MediaKind::Movie,
            play_target: Some(source_url.to_string()),
            ..MediaRef::default()
        };
        self.spawn_open_embedded_player_url(
            EmbeddedOpenArgs {
                media: &media,
                source_url,
                subtitle_track: None,
                subtitle_lang: None,
                subtitle_error: None,
                subtitle_temp_path: None,
            },
            window,
            cx,
        );
    }

    /// UI-test seam: whether the embedded session start is stamped.
    #[must_use]
    pub const fn test_embedded_session_started(&self) -> bool {
        self.player_ctl.player_session_started_at.is_some()
    }

    /// UI-test seam: whether the embedded completion latch is set.
    #[must_use]
    pub const fn test_embedded_completed(&self) -> bool {
        self.player_ctl.player_completed
    }

    /// UI-test seam: whether the embedded poller is marked active.
    #[must_use]
    pub const fn test_embedded_polling(&self) -> bool {
        self.player_ctl.player_polling
    }

    /// UI-test seam: whether an embedded IPC receiver is still retained.
    #[must_use]
    pub fn test_embedded_ipc_rx_present(&self) -> bool {
        self.player_ctl.backend.test_ipc_commands_present()
    }

    /// UI-test seam: put the shell on `page` while an async embedded open is
    /// still pending, simulating a completed navigation while a live
    /// mini-player session keeps updates alive.
    pub const fn test_set_page_for_async_open(&mut self, page: Page) {
        self.page = page;
    }

    /// UI-test seam: whether a direct-remote source proxy owns the active session.
    #[must_use]
    pub const fn test_source_proxy_present(&self) -> bool {
        self.player_ctl.source_proxy.is_some()
    }

    /// UI-test seam: whether a progressive timeline is installed.
    #[must_use]
    pub fn test_progressive_timeline_present(&self) -> bool {
        self.player_ctl.backend.test_progressive_timeline_present()
    }

    /// UI-test seam: whether served live stats are retained.
    #[must_use]
    pub const fn test_served_live_stats_present(&self) -> bool {
        self.player_ctl.served_live_stats.is_some()
    }

    /// UI-test seam: last controls inset pushed to the player backend.
    #[must_use]
    pub fn test_last_player_controls_inset(&self) -> Option<f32> {
        self.player_ctl.backend.test_last_controls_inset()
    }

    /// UI-test seam: last `setMenu` bridge script sent (or cached) by the player backend.
    #[must_use]
    pub fn test_last_player_menu_script(&self) -> Option<String> {
        self.player_ctl.backend.test_last_menu_script()
    }

    /// UI-test seam: current transient player status feedback text.
    #[must_use]
    pub fn test_player_feedback(&self) -> Option<&str> {
        self.player_ctl
            .ui
            .feedback
            .as_ref()
            .map(|feedback| feedback.text.as_str())
    }

    /// UI-test seam: go-to-time dialog error text, if any.
    #[must_use]
    pub fn test_goto_time_error(&self) -> Option<&str> {
        self.player_ctl.ui.goto_time_error.as_deref()
    }

    /// UI-test seam: last seek preview forwarded to the player backend.
    #[must_use]
    pub fn test_last_seek_preview(&self) -> Option<(f64, f32, f32, String)> {
        self.player_ctl
            .backend
            .test_last_seek_preview()
            .map(|preview| {
                (
                    preview.time_secs,
                    preview.fraction,
                    preview.bottom_px,
                    preview.label,
                )
            })
    }

    /// UI-test seam: whether a tracked player HTML path is retained.
    #[must_use]
    pub const fn test_tracked_player_html_present(&self) -> bool {
        self.player_ctl.tracked_player_html_path.is_some()
    }

    /// UI-test seam: whether a tracked player subtitle temp path is retained.
    #[must_use]
    pub const fn test_tracked_player_subtitle_present(&self) -> bool {
        self.player_ctl.tracked_player_subtitle_path.is_some()
    }

    /// UI-test seam: whether remux cancel/path fields are still tracked.
    #[must_use]
    pub const fn test_remux_state_tracked(&self) -> bool {
        self.player_ctl.remux_cancel.is_some() || self.player_ctl.remuxed_player_path.is_some()
    }

    /// UI-test seam: current serve generation counter.
    #[must_use]
    pub const fn test_serve_generation(&self) -> u64 {
        self.player_ctl.serve_generation
    }

    /// UI-test seam: whether the seeded pending-serve state is live.
    #[must_use]
    pub const fn test_pending_serve_live(&self) -> bool {
        self.player_ctl.serve_cancel.is_some() && self.player_ctl.serve_pending_task.is_some()
    }

    /// UI-test seam: whether seeded remux state is cleared and its token was cancelled.
    #[must_use]
    pub fn test_remux_cleaned(&self) -> bool {
        self.player_ctl.remux_cancel.is_none()
            && self.player_ctl.remuxed_player_path.is_none()
            && seeded_remux_cancelled()
    }

    /// UI-test seam: whether pending-serve state is cleared, cancelled, and dropped.
    #[must_use]
    pub fn test_pending_serve_cleaned(&self) -> bool {
        self.player_ctl.serve_cancel.is_none()
            && self.player_ctl.serve_pending_task.is_none()
            && seeded_serve_cancelled()
            && seeded_serve_task_dropped()
    }
}

fn seed_failure_resources(
    view: &mut VistoraView,
    cx: &mut Context<VistoraView>,
) -> (PathBuf, PathBuf, PathBuf) {
    let (session, timeline) = super::test_serve::scripted_progressive_timeline();
    view.player_ctl
        .backend
        .test_install_progressive_stream(session);
    view.player_ctl
        .backend
        .test_install_progressive_timeline(timeline);
    view.player_ctl.progressive_monitor_task =
        Some(cx.background_spawn(async { std::future::pending::<()>().await }));
    let remux_cancel = remux_service::RemuxCancel::new();
    view.player_ctl.remux_cancel = Some(remux_cancel.clone());
    let remux_dir = remux_service::create_remux_dir().expect("create remux dir fixture");
    let input = remux_service::RemuxInput::Local(PathBuf::from("/films/failed-open.mkv"));
    let remux_path = remux_service::remux_output_path_for_input(&input, &remux_dir);
    std::fs::write(&remux_path, b"remuxed").expect("write remux fixture");
    view.player_ctl.remuxed_player_path = Some(remux_path.clone());
    view.player_ctl.served_player = Some(ServeCloseHandle::none());
    view.player_ctl.served_live_stats = Some(Arc::new(Mutex::new(None)));
    view.player_ctl.source_proxy = Some(
        super::super::services::range_proxy::RangeProxySession::start(64)
            .expect("start source proxy fixture"),
    );
    view.player_ctl.player_polling = true;
    let (_ipc_tx, ipc_rx) = gpui_kit::base::async_util::unbounded::<String>();
    view.player_ctl
        .backend
        .test_install_ipc_commands(IpcCommands::new(ipc_rx));
    let serve_cancel = ServeCancel::new();
    view.player_ctl.serve_cancel = Some(serve_cancel.clone());
    let task_dropped = Arc::new(AtomicBool::new(false));
    view.player_ctl.serve_pending_task = Some(super::test_serve::pending_task(cx, &task_dropped));
    let html_path = player_html::player_html_path();
    std::fs::write(&html_path, b"<html></html>").expect("write tracked HTML fixture");
    view.player_ctl.tracked_player_html_path = Some(html_path.clone());
    let subtitle_path = player_subtitle::player_subtitle_path();
    player_subtitle::write_player_subtitle(&subtitle_path, "WEBVTT\n")
        .expect("write tracked subtitle fixture");
    view.player_ctl.tracked_player_subtitle_path = Some(subtitle_path.clone());
    view.library_ctl.set_duplicate_hash_playback_blocked(true);
    {
        let mut probe = probe()
            .lock()
            .expect("embedded-open cleanup probe lock poisoned");
        probe.remux_cancel = Some(remux_cancel);
        probe.serve_cancel = Some(serve_cancel);
        probe.serve_task_dropped = Some(task_dropped);
    }
    (remux_path, html_path, subtitle_path)
}

fn seeded_remux_cancelled() -> bool {
    let probe = probe()
        .lock()
        .expect("embedded-open cleanup probe lock poisoned");
    probe
        .remux_cancel
        .as_ref()
        .is_some_and(remux_service::RemuxCancel::is_cancelled)
}

fn seeded_serve_cancelled() -> bool {
    let probe = probe()
        .lock()
        .expect("embedded-open cleanup probe lock poisoned");
    probe
        .serve_cancel
        .as_ref()
        .is_some_and(ServeCancel::is_cancelled)
}

fn seeded_serve_task_dropped() -> bool {
    let probe = probe()
        .lock()
        .expect("embedded-open cleanup probe lock poisoned");
    probe
        .serve_task_dropped
        .as_ref()
        .is_some_and(|flag| flag.load(Ordering::SeqCst))
}

#[cfg(test)]
mod tests {
    use super::direct_probe_override_from;

    #[test]
    fn direct_probe_override_requires_explicit_ok_or_error() {
        assert_eq!(direct_probe_override_from(None, None), None);
        assert_eq!(direct_probe_override_from(None, Some(String::new())), None);
        assert_eq!(
            direct_probe_override_from(None, Some("ok".to_string())),
            Some(Ok(()))
        );
        assert_eq!(
            direct_probe_override_from(None, Some("probe broke".to_string())),
            Some(Err("probe broke".to_string()))
        );
        assert_eq!(
            direct_probe_override_from(Some("forced".to_string()), Some("ok".to_string())),
            Some(Err("forced".to_string()))
        );
        assert_eq!(
            direct_probe_override_from(Some(String::new()), Some("ok".to_string())),
            Some(Ok(()))
        );
    }
}
