pub(crate) const MAX_RECENT_COMMANDS: usize = 10;

pub(crate) const MAX_RECENT_PLAYS: usize = 5;

const FILE_NAME: &str = "vistora-command-recents.json";

#[cfg(test)]
use std::path::{Path, PathBuf};

use super::super::ProfileContext;
use super::super::error::Result;
use super::super::string_recents::{self, DedupPolicy, RecentsPolicy};

const POLICY: RecentsPolicy = RecentsPolicy {
    max: MAX_RECENT_COMMANDS,
    dedup: DedupPolicy::Exact,
};

mod commands;

#[cfg(test)]
pub(crate) use commands::PaletteCategory;
pub(crate) use commands::{
    PaletteAction, PaletteCommand, PaletteDestination, build_commands, filter_commands,
};

#[must_use]
#[cfg(test)]
pub(crate) fn recents_path_for_profile(
    state_home: Option<&Path>,
    profile: Option<&str>,
) -> PathBuf {
    string_recents::path_for_profile(state_home, FILE_NAME, profile)
}

#[must_use]
pub(crate) fn list(ctx: &ProfileContext) -> Vec<String> {
    string_recents::list(ctx, FILE_NAME, POLICY)
}

pub(crate) fn record_recent(recents: &mut Vec<String>, id: &str) -> bool {
    string_recents::record(recents, id, POLICY)
}

#[cfg(test)]
fn list_from(path: &Path) -> Vec<String> {
    string_recents::list_from(path, POLICY)
}

pub(crate) fn save(ctx: &ProfileContext, recents: &[String]) -> Result<()> {
    string_recents::save(ctx, FILE_NAME, recents, POLICY)
}

#[cfg(test)]
fn save_to(path: &Path, recents: &[String]) -> Result<()> {
    string_recents::save_to(path, recents, POLICY)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PaletteKey {
    Up,
    Down,
    Escape,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PaletteEffect {
    None,
    Close,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct PaletteState {
    open: bool,
    query: String,
    selected: usize,
    visible_ids: Vec<String>,
}

impl PaletteState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.open
    }

    #[must_use]
    #[cfg(test)]
    pub fn query(&self) -> &str {
        &self.query
    }

    #[must_use]
    pub const fn selected_index(&self) -> usize {
        self.selected
    }

    #[must_use]
    pub fn visible_ids(&self) -> &[String] {
        &self.visible_ids
    }

    #[must_use]
    pub fn selected_id(&self) -> Option<&str> {
        self.visible_ids.get(self.selected).map(String::as_str)
    }

    pub fn open(&mut self, visible_ids: Vec<String>) {
        self.open = true;
        self.query.clear();
        self.selected = 0;
        self.visible_ids = visible_ids;
        self.clamp_selection();
    }

    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.selected = 0;
        self.visible_ids.clear();
    }

    pub fn set_query(&mut self, query: &str, visible_ids: Vec<String>) {
        self.query = query.to_string();
        self.selected = 0;
        self.visible_ids = visible_ids;
        self.clamp_selection();
    }

    const fn clamp_selection(&mut self) {
        if self.visible_ids.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.visible_ids.len() {
            self.selected = self.visible_ids.len() - 1;
        }
    }

    pub const fn move_next(&mut self) {
        if !self.visible_ids.is_empty() {
            self.selected = (self.selected + 1) % self.visible_ids.len();
        }
    }

    pub const fn move_prev(&mut self) {
        if !self.visible_ids.is_empty() {
            self.selected = (self.selected + self.visible_ids.len() - 1) % self.visible_ids.len();
        }
    }

    pub fn handle_key(&mut self, key: PaletteKey) -> PaletteEffect {
        if !self.open {
            return PaletteEffect::None;
        }
        match key {
            PaletteKey::Up => {
                self.move_prev();
                PaletteEffect::None
            }
            PaletteKey::Down => {
                self.move_next();
                PaletteEffect::None
            }
            PaletteKey::Escape => {
                self.close();
                PaletteEffect::Close
            }
        }
    }
}

#[cfg(test)]
mod tests;
