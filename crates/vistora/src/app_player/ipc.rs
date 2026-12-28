use std::time::Instant;

use gpui_kit::{Context, Window};

use super::super::app::VistoraView;

impl VistoraView {
    pub(crate) fn handle_ipc_message_for_session(
        &mut self,
        session: u64,
        body: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.player_ctl.embedded_session_is_current(session) {
            return false;
        }
        match self.player_ctl.backend.ipc_command(body) {
            Some(command) => {
                self.player_ctl.note_ipc_command(&command, Instant::now());
                self.handle_player_command(command, window, cx);
            }
            None => {
                tracing::debug!(body = %body.trim(), "player: unknown ipc message");
            }
        }
        true
    }

    pub(crate) fn start_player_ipc_task(&mut self, cx: &mut Context<Self>) {
        let Some(commands) = self.player_ctl.backend.take_ipc_commands() else {
            return;
        };
        let session = self.player_ctl.embedded_session_generation;
        let task = cx.spawn(async move |this, cx| {
            while let Some(body) = commands.recv().await {
                let keep_running = this
                    .update_in(cx, |view, window, cx| {
                        view.handle_ipc_message_for_session(session, &body, window, cx)
                    })
                    .unwrap_or(false);
                if !keep_running {
                    break;
                }
            }
        });
        self.player_ctl.player_ipc_task = Some(task);
    }
}
