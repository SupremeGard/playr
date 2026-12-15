//! Palette shell state (issue #84 slices 11/24/31: extracted
//! from `VistoraView`; focus/open/close/dispatch stays in
//! app.rs).

use gpui_kit::component::input::InputState;
use gpui_kit::{Entity, FocusHandle};

use super::services::command_palette::{self as palette_service, PaletteCommand, PaletteState};
use super::services::history_service::HistoryItem;

/// Palette-shell state (issue #84 slice 11: extracted verbatim
/// from VistoraView; GPUI-spawning palette focus/open/close and
/// command-execution methods stay on the shell for now).
#[derive(Debug)]
pub(crate) struct PaletteShellState {
    /// Command-palette filter field (issue #54); retained like
    /// `search_ctl.input`, focused only while the palette is open.
    pub(crate) palette_input: Entity<InputState>,
    /// Palette open/close/query/selection reducer (pure state in
    /// `services::command_palette`); the shell owns focus around it.
    pub(crate) palette: PaletteState,
    /// Command list built from current shell state at palette open
    /// (recent plays snapshot the history loaded by then).
    pub(crate) palette_commands: Vec<PaletteCommand>,
    /// Recently run command ids, most recent first (bounded in
    /// `palette_service`); loaded once at construction like recents.
    pub(crate) recent_commands: Vec<String>,
    /// Focus handle captured when the palette opened, restored on close
    /// (Esc) or on commands that stay on the current page.
    pub(crate) palette_prior_focus: Option<FocusHandle>,
}

impl PaletteShellState {
    /// Visible palette command ids for `query` against the built list and
    /// the recent-commands order (pure scoring lives in the service).
    pub(crate) fn visible_ids(&self, query: &str) -> Vec<String> {
        palette_service::filter_commands(&self.palette_commands, query, &self.recent_commands)
            .iter()
            .map(|command| command.id.clone())
            .collect()
    }

    /// Rebuild the command list from the shell's current history.
    pub(crate) fn rebuild_commands(&mut self, history: &[HistoryItem]) {
        self.palette_commands = palette_service::build_commands(history);
    }

    /// Record a run command id in the bounded recents; returns whether
    /// the list changed (an id already at the front changes nothing).
    pub(crate) fn record_recent(&mut self, id: &str) -> bool {
        palette_service::record_recent(&mut self.recent_commands, id)
    }

    /// Replace the recent command ids (issue #84): the shell installs
    /// the persisted list on PIN unlock.
    pub(crate) fn set_recent_commands(&mut self, commands: Vec<String>) {
        self.recent_commands = commands;
    }

    /// Take the command `id` for running: when the palette is open and
    /// the id is known, close the palette and hand back the command
    /// with the captured prior focus. An unknown id (or a closed
    /// palette) returns `None` and leaves both the palette and the
    /// prior focus untouched (issue #84).
    pub(crate) fn take_command_for_run(
        &mut self,
        id: &str,
    ) -> Option<(PaletteCommand, Option<FocusHandle>)> {
        if !self.palette.is_open() {
            return None;
        }
        let command = self
            .palette_commands
            .iter()
            .find(|candidate| candidate.id == id)?
            .clone();
        let prior = self.palette_prior_focus.take();
        self.palette.close();
        Some((command, prior))
    }
}
