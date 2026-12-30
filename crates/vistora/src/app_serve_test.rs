use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::{Context, Window};

use crate::app::VistoraView;
use crate::player_shell::SnapshotTracker;
use crate::player_snapshot::{MenuActionEvent, PlayerSnapshot, snapshot_fixture};
use crate::services::playback_service::{
    PlayRequest, PlaybackEvent, PlaybackOutcome, ServeCloseHandle, ServeFailure, ServeOutcome,
    ServeRoute,
};
use crate::services::remux_service::progressive::{self, ProgressiveSession, ProgressiveTimeline};
use crate::services::settings_service::{VpnPolicy, VpnProtection};
use crate::state::player_ui_state::PlayerCommand;

pub(super) enum Script {
    Pending,
    Serving(String, ServeRoute, Option<VpnProtection>),
    ExternalOnly(String),
    Failed(ServeFailure),
    Drop,
}

enum StreamRemuxScript {
    Immediate(Result<PathBuf, String>),
    Pending,
    ProgressiveOk,
    ProgressiveError(String),
}

pub(super) enum ExternalScript {
    Pending,
    Finished(PlaybackOutcome),
}

pub(crate) enum StreamRemuxOutcome {
    Immediate(Result<PathBuf, String>),
    Pending(gpui_kit::base::async_util::Receiver<Result<PathBuf, String>>),
    Progressive(Result<(), String>),
}

#[derive(Default)]
struct State {
    queue: VecDeque<Script>,
    pending: Option<gpui_kit::base::async_util::Sender<ServeOutcome>>,
    serve_policies: Vec<VpnPolicy>,
    stream_remux: VecDeque<StreamRemuxScript>,
    pending_stream_remux: Option<gpui_kit::base::async_util::Sender<Result<PathBuf, String>>>,
    external_queue: VecDeque<ExternalScript>,
    external_pending: Option<(String, gpui_kit::base::async_util::Sender<PlaybackEvent>)>,
    external_requests: Vec<PlayRequest>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
}

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    STATE.with(|state| f(&mut state.borrow_mut()))
}

fn protected_test() -> VpnProtection {
    VpnProtection::Protected {
        interface: "tun0".to_string(),
    }
}

fn parse_script(kind: &str, payload: &str) -> Script {
    let url = payload.to_string();
    match kind {
        "pending" => Script::Pending,
        "serving" => Script::Serving(url, ServeRoute::Direct, None),
        "serving_remux" => Script::Serving(url, ServeRoute::Remux, None),
        "serving_protected" => Script::Serving(url, ServeRoute::Direct, Some(protected_test())),
        "serving_protected_remux" => {
            Script::Serving(url, ServeRoute::Remux, Some(protected_test()))
        }
        "serving_unprotected" => {
            Script::Serving(url, ServeRoute::Direct, Some(VpnProtection::Unprotected))
        }
        "serving_unprotected_remux" => {
            Script::Serving(url, ServeRoute::Remux, Some(VpnProtection::Unprotected))
        }
        "external_only" => Script::ExternalOnly(url),
        "failed_no_match" => Script::Failed(ServeFailure::no_match(url)),
        "failed_vpn" => Script::Failed(ServeFailure::vpn_down(url)),
        "dropped" => Script::Drop,
        other => panic!("unknown scripted serve outcome kind {other:?}"),
    }
}

fn parse_stream_remux_result(kind: &str, payload: &str) -> Result<PathBuf, String> {
    match kind {
        "ok" => Ok(PathBuf::from(payload)),
        "error" => Err(payload.to_string()),
        other => panic!("unknown scripted stream-remux result kind {other:?}"),
    }
}

fn parse_stream_remux(kind: &str, payload: &str) -> StreamRemuxScript {
    match kind {
        "ok" | "error" => StreamRemuxScript::Immediate(parse_stream_remux_result(kind, payload)),
        "pending" => StreamRemuxScript::Pending,
        "progressive" => StreamRemuxScript::ProgressiveOk,
        "progressive-error" => StreamRemuxScript::ProgressiveError(payload.to_string()),
        other => panic!("unknown scripted stream-remux kind {other:?}"),
    }
}

const fn serving_outcome(
    url: String,
    route: ServeRoute,
    vpn_protection: Option<VpnProtection>,
) -> ServeOutcome {
    ServeOutcome::Serving {
        url,
        route,
        subtitle_path: None,
        subtitle_lang: None,
        subtitle_error: None,
        vpn_protection,
        close: ServeCloseHandle::none(),
        live_stats: None,
    }
}

pub(super) fn record_serve_policy(policy: VpnPolicy) {
    with_state(|state| state.serve_policies.push(policy));
}

#[cfg(test)]
pub(crate) fn serve_policies() -> Vec<VpnPolicy> {
    with_state(|state| state.serve_policies.clone())
}

pub(super) fn take() -> Option<Script> {
    with_state(|state| state.queue.pop_front())
}

pub(super) fn activate(script: Script, tx: gpui_kit::base::async_util::Sender<ServeOutcome>) {
    match script {
        Script::Pending => with_state(|state| state.pending = Some(tx)),
        Script::Serving(url, route, vpn_protection) => {
            let _ = tx.try_send(serving_outcome(url, route, vpn_protection));
        }
        Script::ExternalOnly(url) => {
            let _ = tx.try_send(ServeOutcome::ExternalOnly { url });
        }
        Script::Failed(failure) => {
            let _ = tx.try_send(ServeOutcome::Failed { failure });
        }
        Script::Drop => drop(tx),
    }
}

pub(super) fn take_external_script() -> Option<ExternalScript> {
    with_state(|state| state.external_queue.pop_front())
}

pub(super) fn record_external_request(request: &PlayRequest) {
    with_state(|state| state.external_requests.push(request.clone()));
}

pub(super) fn activate_external(
    script: ExternalScript,
    title: String,
    tx: gpui_kit::base::async_util::Sender<PlaybackEvent>,
) {
    match script {
        ExternalScript::Pending => {
            with_state(|state| state.external_pending = Some((title, tx)));
        }
        ExternalScript::Finished(outcome) => {
            let _ = tx.try_send(PlaybackEvent::Finished { title, outcome });
        }
    }
}

fn parse_external_outcome(kind: &str, payload: &str) -> PlaybackOutcome {
    match kind {
        "finished" => PlaybackOutcome::Finished,
        "player_missing" => PlaybackOutcome::PlayerMissing(payload.to_string()),
        "failed" => PlaybackOutcome::Failed(payload.to_string()),
        other => panic!("unknown scripted external playback outcome kind {other:?}"),
    }
}

fn queue_external_script(kind: &str, payload: &str) {
    let script = if kind == "pending" {
        ExternalScript::Pending
    } else {
        ExternalScript::Finished(parse_external_outcome(kind, payload))
    };
    with_state(|state| state.external_queue.push_back(script));
}

fn deliver_pending_external_script(kind: &str, payload: &str) {
    let pending = with_state(|state| state.external_pending.take());
    let Some((title, tx)) = pending else {
        return;
    };
    let outcome = parse_external_outcome(kind, payload);
    let _ = tx.try_send(PlaybackEvent::Finished { title, outcome });
}

fn reset_external_scripts() {
    with_state(|state| {
        state.external_queue.clear();
        state.external_pending = None;
        state.external_requests.clear();
    });
}

#[cfg(test)]
pub(crate) fn external_requests() -> Vec<PlayRequest> {
    with_state(|state| state.external_requests.clone())
}

pub(crate) fn take_stream_remux_outcome() -> Option<StreamRemuxOutcome> {
    let script = with_state(|state| state.stream_remux.pop_front())?;
    Some(match script {
        StreamRemuxScript::Immediate(result) => StreamRemuxOutcome::Immediate(result),
        StreamRemuxScript::Pending => {
            let (tx, rx) = gpui_kit::base::async_util::unbounded::<Result<PathBuf, String>>();
            with_state(|state| state.pending_stream_remux = Some(tx));
            StreamRemuxOutcome::Pending(rx)
        }
        StreamRemuxScript::ProgressiveOk => StreamRemuxOutcome::Progressive(Ok(())),
        StreamRemuxScript::ProgressiveError(error) => StreamRemuxOutcome::Progressive(Err(error)),
    })
}

struct DropFlag(Arc<AtomicBool>);

impl Drop for DropFlag {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

pub(crate) fn pending_task<C: gpui_kit::AppContext>(
    cx: &C,
    flag: &Arc<AtomicBool>,
) -> gpui_kit::Task<()> {
    let flag = Arc::clone(flag);
    cx.background_spawn(async move {
        let _guard = DropFlag(flag);
        std::future::pending::<()>().await;
    })
}

pub(crate) fn scripted_progressive_timeline() -> (ProgressiveSession, ProgressiveTimeline) {
    let progressive::ScriptedProgressive {
        session,
        input,
        plan,
        options,
        metadata,
    } = progressive::scripted_progressive();
    let backend = session.backend();
    let timeline = ProgressiveTimeline::new(input, plan, options, backend, metadata);
    (session, timeline)
}

const fn polled_snapshot(
    source_token: u64,
    position_secs: f64,
    duration: f64,
    buffered: f64,
) -> PlayerSnapshot {
    let mut snapshot = snapshot_fixture(Some(position_secs), 0, 1280.0, 1);
    snapshot.source_token = source_token;
    snapshot.ready_state = Some(4);
    snapshot.duration = Some(duration);
    snapshot.paused = Some(false);
    snapshot.buffered = Some(buffered);
    snapshot
}

fn apply_polled_snapshot(
    view: &mut VistoraView,
    session: u64,
    snapshot: &PlayerSnapshot,
    window: &mut Window,
    cx: &mut Context<VistoraView>,
) {
    let mut empty_polls = 0;
    let mut had_error_note = false;
    view.handle_polled_player_snapshot(
        snapshot,
        SnapshotTracker {
            session,
            empty_polls: &mut empty_polls,
            had_error_note: &mut had_error_note,
        },
        window,
        cx,
    );
}

impl VistoraView {
    /// UI-test seam: queue the outcome for the next serve start instead of
    /// running a real torrent/engine thread. Kinds: `pending`, `serving`,
    /// `serving_remux`, `external_only`, `failed_no_match`, `failed_vpn`,
    /// `dropped`.
    pub fn test_queue_serve_outcome(&mut self, kind: &str, payload: &str) {
        with_state(|state| state.queue.push_back(parse_script(kind, payload)));
    }

    /// UI-test seam: queue the outcome for the next external playback launch.
    /// Kinds: `pending`, `finished`, `player_missing`, `failed` (payload = error text).
    pub fn test_queue_external_playback_outcome(&mut self, kind: &str, payload: &str) {
        queue_external_script(kind, payload);
    }

    /// UI-test seam: deliver an outcome to the currently pending external
    /// playback launch (`finished`, `player_missing`, or `failed`).
    pub fn test_deliver_pending_external_playback_outcome(&mut self, kind: &str, payload: &str) {
        deliver_pending_external_script(kind, payload);
    }

    /// UI-test seam: clear queued and pending scripted external playback state.
    pub fn test_reset_external_playback_outcomes(&mut self) {
        reset_external_scripts();
    }

    /// UI-test seam: deliver an outcome to the currently pending scripted
    /// serve (the same kinds as [`Self::test_queue_serve_outcome`]).
    pub fn test_deliver_pending_serve_outcome(&mut self, kind: &str, payload: &str) {
        let pending = with_state(|state| state.pending.take());
        let Some(tx) = pending else {
            return;
        };
        activate(parse_script(kind, payload), tx);
    }

    /// UI-test seam: clear queued and pending scripted serve state.
    pub fn test_reset_serve_outcomes(&mut self) {
        with_state(|state| {
            state.queue.clear();
            state.pending = None;
            state.serve_policies.clear();
            state.stream_remux.clear();
            state.pending_stream_remux = None;
        });
    }

    /// UI-test seam: queue the next background stream-remux result
    /// instead of running ffmpeg. Kinds: `ok` (payload = output MP4
    /// path), `error` (payload = error text), `pending`, `progressive`,
    /// `progressive-error` (payload = error text).
    pub fn test_queue_stream_remux_result(&mut self, kind: &str, payload: &str) {
        with_state(|state| {
            state
                .stream_remux
                .push_back(parse_stream_remux(kind, payload));
        });
    }

    /// UI-test seam: resolve a queued `pending` stream-remux worker with
    /// an `ok` (payload = output MP4 path) or `error` (payload = error
    /// text) result.
    pub fn test_deliver_pending_stream_remux_outcome(&mut self, kind: &str, payload: &str) {
        let result = parse_stream_remux_result(kind, payload);
        let pending = with_state(|state| state.pending_stream_remux.take());
        if let Some(tx) = pending {
            let _ = tx.try_send(result);
        }
    }

    /// UI-test seam: whether a live torrent serve close handle is held.
    #[must_use]
    pub const fn test_served_session_live(&self) -> bool {
        self.player_ctl.served_player.is_some()
    }

    /// UI-test seam: whether a live progressive loopback stream session is
    /// installed for the active player job (cleared by Back/close/supersede).
    #[must_use]
    pub fn test_progressive_stream_live(&self) -> bool {
        self.player_ctl.backend.test_progressive_stream_live()
    }

    /// UI-test seam: whether a progressive monitor task handle is stored.
    #[must_use]
    pub const fn test_progressive_monitor_present(&self) -> bool {
        self.player_ctl.progressive_monitor_task.is_some()
    }

    /// UI-test seam: monotonic progressive seek generation (bumped on every
    /// restart-at-target seek).
    #[must_use]
    pub fn test_progressive_seek_generation(&self) -> u64 {
        self.player_ctl
            .backend
            .progressive_seek_generation()
            .unwrap_or(0)
    }

    /// UI-test seam: feed one segment-relative progressive snapshot tagged
    /// with the current source token and readyState 4.
    pub fn test_apply_live_progressive_segment_snapshot_for_session(
        &mut self,
        session: u64,
        segment_position_secs: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source_token = self
            .player_ctl
            .backend
            .progressive_seek_generation()
            .unwrap_or(0);
        let snapshot = polled_snapshot(source_token, segment_position_secs, 0.0, 0.0);
        apply_polled_snapshot(self, session, &snapshot, window, cx);
    }

    /// UI-test seam: generation of the mounted embedded-session handle
    /// space. Captured before a superseding serve, then passed to the
    /// stale-snapshot/IPC seams below to prove the old session is rejected.
    pub const fn test_embedded_session_generation(&self) -> u64 {
        self.player_ctl.embedded_session_generation
    }

    /// UI-test seam: feed one poll bridge snapshot into the real polled
    /// snapshot handler under `session`'s session identity.
    pub fn test_apply_polled_snapshot_for_session(
        &mut self,
        session: u64,
        position_secs: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let snapshot = polled_snapshot(0, position_secs, 120.0, 120.0);
        apply_polled_snapshot(self, session, &snapshot, window, cx);
    }

    /// UI-test seam: deliver one page-queued menu action through the real
    /// polled snapshot fallback under `session`'s session identity.
    pub fn test_deliver_polled_menu_action_for_session(
        &mut self,
        session: u64,
        action: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.player_ctl.last_menu_event_id.saturating_add(1);
        let mut snapshot = snapshot_fixture(None, 0, 0.0, -1);
        snapshot.menu_events = vec![MenuActionEvent {
            id,
            action: action.to_string(),
        }];
        apply_polled_snapshot(self, session, &snapshot, window, cx);
    }

    /// UI-test seam: play a local media path through the real play routing.
    pub fn test_play_local_media_path(
        &mut self,
        title: &str,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::services::{MediaKind, MediaRef};
        let media = MediaRef {
            id: path.to_string(),
            title: title.to_string(),
            kind: MediaKind::Movie,
            play_target: Some(path.to_string()),
            ..MediaRef::default()
        };
        self.play_media(&media, window, cx);
    }

    /// UI-test seam: seed a live embedded session for a direct remote media URL.
    pub fn test_seed_direct_remote_embedded_session(&mut self, title: &str, target: &str) {
        use crate::services::{MediaKind, MediaRef};
        use crate::state::player_ui_state::PlayerUiState;
        self.player_ctl.player_media = Some(MediaRef {
            id: target.to_string(),
            title: title.to_string(),
            kind: MediaKind::Movie,
            play_target: Some(target.to_string()),
            ..MediaRef::default()
        });
        self.player_ctl.ui = PlayerUiState {
            title: title.to_string(),
            can_embed: true,
            playing: true,
            ..PlayerUiState::default()
        };
    }

    /// UI-test seam: feed one media-error poll snapshot under `session`.
    pub fn test_apply_polled_error_for_session(
        &mut self,
        session: u64,
        error_code: i64,
        error_message: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut snapshot = snapshot_fixture(None, error_code, 0.0, -1);
        snapshot.error_message = error_message.to_string();
        apply_polled_snapshot(self, session, &snapshot, window, cx);
    }

    /// UI-test seam: feed one page-side IPC body through the real IPC
    /// dispatch path under `session`'s session identity.
    pub fn test_apply_ipc_message_for_session(
        &mut self,
        session: u64,
        body: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = self.handle_ipc_message_for_session(session, body, window, cx);
    }

    /// UI-test seam: dispatch the direct fullscreen command path (IPC /
    /// polling / keyboard action route) instead of the page callback.
    pub fn test_dispatch_player_fullscreen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.handle_player_command(PlayerCommand::Fullscreen, window, cx);
    }

    /// UI-test seam: dispatch the direct mini-expand command path.
    pub fn test_dispatch_player_expand(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.handle_player_command(PlayerCommand::Expand, window, cx);
    }

    /// UI-test seam: the shell root key context for the current frame.
    pub fn test_root_key_context(&self, window: &Window, cx: &gpui_kit::App) -> &'static str {
        let focused = gpui_kit::Focusable::focus_handle(self.search_ctl.input.read(cx), cx)
            .is_focused(window);
        crate::app_events::root_key_context_for(
            self.palette_ctl.palette.is_open(),
            matches!(self.page, crate::navigation::Page::Player),
            focused,
        )
    }

    /// UI-test seam: whether the shell root currently owns GPUI focus.
    pub fn test_root_focused(&self, window: &Window, _cx: &gpui_kit::App) -> bool {
        self.focus.is_focused(window)
    }

    /// UI-test seam: focus the avatar trigger in the header.
    pub fn test_focus_avatar_trigger(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.avatar_focus.focus(window, cx);
    }

    /// UI-test seam: simulate a stale focus handle left on the unmounted
    /// Details Back control after the Player page replaced Details.
    pub fn test_focus_stale_details_back(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.details_back_focus.focus(window, cx);
    }
}
