use gpui_kit::Context;

use super::BookmarkCommand;
use crate::app::VistoraView;
use crate::state::player_ui_state::{
    BookmarkAddOutcome, BookmarkSourceKey, PlayerMenu, bookmark_source_key, current_chapter_index,
    format_clock,
};

impl VistoraView {
    fn current_bookmark_key(&self) -> Option<BookmarkSourceKey> {
        bookmark_source_key(
            self.player_ctl
                .player_media
                .as_ref()
                .and_then(|media| media.play_target.as_deref()),
        )
    }

    fn sync_ui_bookmarks(&mut self) {
        let key = self.current_bookmark_key();
        let bookmarks = key.as_ref().map_or_else(Vec::new, |key| {
            self.settings_ctl
                .settings
                .bookmarks
                .for_source(key)
                .to_vec()
        });
        self.player_ctl.ui.bookmark_source_available = key.is_some();
        self.player_ctl.ui.bookmarks = bookmarks;
    }

    pub(super) fn player_command_bookmarks(
        &mut self,
        command: BookmarkCommand,
        cx: &mut Context<Self>,
    ) {
        if !self.player_ctl.ui.bookmarks_available || !self.player_ctl.ui.can_embed {
            return;
        }
        match command {
            BookmarkCommand::ToggleMenu => {
                self.reset_player_subtitle_search();
                self.player_ctl.ui.toggle_menu(PlayerMenu::Bookmarks);
                if self.player_ctl.ui.is_menu_open(PlayerMenu::Bookmarks) {
                    self.player_ctl.ui.bookmark_note = None;
                    self.sync_ui_bookmarks();
                }
            }
            BookmarkCommand::Add => self.add_player_bookmark(cx),
            BookmarkCommand::Jump(index) => self.jump_player_bookmark(index, cx),
            BookmarkCommand::Remove(index) => self.remove_player_bookmark(index, cx),
        }
        self.sync_player_menu(cx);
        cx.notify();
    }

    fn add_player_bookmark(&mut self, cx: &mut Context<Self>) {
        let Some(key) = self.current_bookmark_key() else {
            let note = "No playing source to bookmark.".to_string();
            self.player_ctl.ui.bookmark_source_available = false;
            self.player_ctl.ui.bookmarks.clear();
            self.player_ctl.ui.bookmark_note = Some(note.clone());
            self.show_player_feedback(note, cx);
            return;
        };
        let position = self.player_ctl.ui.position_secs;
        let chapter = current_chapter_index(&self.player_ctl.ui.chapters, position)
            .and_then(|index| self.player_ctl.ui.chapters.get(index))
            .map(|chapter| chapter.title.clone());
        let created_at_unix_secs = crate::services::now_unix_secs().unwrap_or(0);
        let outcome = self.settings_ctl.settings.bookmarks.add(
            &key,
            position,
            chapter.as_deref(),
            created_at_unix_secs,
        );
        let message = bookmark_add_note(&outcome);
        if matches!(outcome, BookmarkAddOutcome::Added { .. }) {
            self.persist_bookmarks(cx);
        }
        self.sync_ui_bookmarks();
        self.player_ctl.ui.bookmark_note = Some(message.clone());
        self.show_player_feedback(message, cx);
    }

    fn jump_player_bookmark(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(bookmark) = self.player_ctl.ui.bookmarks.get(index).cloned() else {
            return;
        };
        if !bookmark.position_secs.is_finite() || bookmark.position_secs < 0.0 {
            return;
        }
        let mut target = bookmark.position_secs;
        if self.player_ctl.ui.duration_secs.is_finite() && self.player_ctl.ui.duration_secs > 0.0 {
            target = target.min(self.player_ctl.ui.duration_secs);
        }
        self.player_ctl.seek_run.reset();
        let mode = self.player_ctl.ui.seek_mode();
        if !self.seek_progressive_stream(target, cx) {
            self.player_ctl.backend.seek(target, mode, cx);
        }
        self.player_ctl.ui.seek_to(target);
        let message = format!(
            "Jumped to bookmark · {} · {}",
            format_clock(target),
            bookmark.label
        );
        self.player_ctl.ui.bookmark_note = Some(message.clone());
        self.show_player_feedback(message, cx);
    }

    fn remove_player_bookmark(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(key) = self.current_bookmark_key() else {
            return;
        };
        let Some(removed) = self.settings_ctl.settings.bookmarks.remove(&key, index) else {
            return;
        };
        self.persist_bookmarks(cx);
        self.sync_ui_bookmarks();
        let message = format!(
            "Bookmark removed · {} · {}",
            format_clock(removed.position_secs),
            removed.label
        );
        self.player_ctl.ui.bookmark_note = Some(message.clone());
        self.show_player_feedback(message, cx);
    }
}

fn bookmark_add_note(outcome: &BookmarkAddOutcome) -> String {
    match outcome {
        BookmarkAddOutcome::Added { bookmark, .. } => format!(
            "Bookmark saved · {} · {}",
            format_clock(bookmark.position_secs),
            bookmark.label
        ),
        BookmarkAddOutcome::Duplicate { bookmark, .. } => format!(
            "Bookmark already saved · {} · {}",
            format_clock(bookmark.position_secs),
            bookmark.label
        ),
        BookmarkAddOutcome::LimitReached { limit } => {
            format!("Bookmark limit reached ({limit}).")
        }
        BookmarkAddOutcome::InvalidPosition => {
            "Couldn’t save bookmark: invalid playback position.".to_string()
        }
    }
}
