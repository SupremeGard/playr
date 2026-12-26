use serde::Serialize;

use super::{
    ChapterUi, PlayerCommand, PlayerMenu, PlayerUiState, SUBTITLE_OFFSET_MAX_SECS,
    SUBTITLE_OFFSET_STEP_SECS, current_chapter_index, format_audio_track_label_with_tracks,
    format_clock, format_subtitle_offset, format_subtitle_size_percent,
};

pub(crate) fn parse_menu_action(action: &str) -> Option<PlayerCommand> {
    if let Some(seconds) = action.strip_prefix("chapter:") {
        let secs = seconds.parse::<f64>().ok()?;
        return (secs.is_finite() && secs >= 0.0).then_some(PlayerCommand::SeekTo(secs));
    }
    Some(match action {
        "close" => PlayerCommand::CloseMenu,
        "toggle_subtitles" => PlayerCommand::ToggleSubtitles,
        "sub_offset_earlier" => PlayerCommand::AdjustSubtitleOffset(-SUBTITLE_OFFSET_STEP_SECS),
        "sub_offset_later" => PlayerCommand::AdjustSubtitleOffset(SUBTITLE_OFFSET_STEP_SECS),
        "cycle_subtitle_size" => PlayerCommand::CycleSubtitleSize,
        "load_subtitle" => PlayerCommand::PickSubtitleFile,
        "cycle_audio_track" => PlayerCommand::CycleAudioTrack,
        "loop_set_a" => PlayerCommand::SetLoopA,
        "loop_set_b" => PlayerCommand::SetLoopB,
        "loop_clear" => PlayerCommand::ClearLoop,
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PlayerMenuKind {
    Tracks,
    Options,
    Chapters,
}

impl From<PlayerMenu> for PlayerMenuKind {
    fn from(menu: PlayerMenu) -> Self {
        match menu {
            PlayerMenu::Tracks => Self::Tracks,
            PlayerMenu::Options => Self::Options,
            PlayerMenu::Chapters => Self::Chapters,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub(crate) struct PlayerMenuChapter {
    pub(crate) start_secs: f64,
    pub(crate) title: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent menu state flags (embed, subtitle availability/enabled, two offset limits) sent as a flat view model"
)]
pub(crate) struct PlayerMenuModel {
    pub(crate) kind: PlayerMenuKind,
    pub(crate) can_embed: bool,
    pub(crate) audio_track_count: i32,
    pub(crate) audio_active: Option<usize>,
    pub(crate) audio_label: Option<String>,
    pub(crate) subtitle_available: bool,
    pub(crate) subtitles_enabled: bool,
    pub(crate) subtitle_offset_secs: f64,
    pub(crate) subtitle_offset_label: String,
    pub(crate) subtitle_offset_earlier_disabled: bool,
    pub(crate) subtitle_offset_later_disabled: bool,
    pub(crate) subtitle_size_percent: u32,
    pub(crate) subtitle_size_label: String,
    pub(crate) subtitle_note: Option<String>,
    pub(crate) loop_a: Option<f64>,
    pub(crate) loop_b: Option<f64>,
    pub(crate) loop_a_label: Option<String>,
    pub(crate) loop_b_label: Option<String>,
    pub(crate) loop_status: Option<String>,
    pub(crate) chapters: Vec<PlayerMenuChapter>,
    pub(crate) current_chapter: Option<usize>,
}

impl PlayerMenuModel {
    pub(crate) fn from_state(state: &PlayerUiState, menu: PlayerMenu) -> Self {
        let offset = if state.subtitle_offset_secs.is_finite() {
            state.subtitle_offset_secs
        } else {
            0.0
        };
        let subtitles_active = state.can_embed && state.subtitles_enabled;
        let loop_a = usable_marker(state.loop_a);
        let loop_b = usable_marker(state.loop_b);
        let is_chapters = matches!(menu, PlayerMenu::Chapters);
        let chapters = if is_chapters {
            state
                .chapters
                .iter()
                .filter(|chapter| chapter.start_secs.is_finite() && chapter.start_secs >= 0.0)
                .map(menu_chapter)
                .collect()
        } else {
            Vec::new()
        };
        let current_chapter = if is_chapters {
            current_chapter_index(&state.chapters, state.position_secs)
        } else {
            None
        };
        Self {
            kind: PlayerMenuKind::from(menu),
            can_embed: state.can_embed,
            audio_track_count: state.audio_track_count,
            audio_active: state.audio_active,
            audio_label: format_audio_track_label_with_tracks(
                &state.tracks,
                state.audio_track_count,
                state.audio_active,
            ),
            subtitle_available: state.subtitle_available,
            subtitles_enabled: state.subtitles_enabled,
            subtitle_offset_secs: offset,
            subtitle_offset_label: format_subtitle_offset(state.subtitle_offset_secs),
            subtitle_offset_earlier_disabled: !subtitles_active
                || offset <= -SUBTITLE_OFFSET_MAX_SECS,
            subtitle_offset_later_disabled: !subtitles_active || offset >= SUBTITLE_OFFSET_MAX_SECS,
            subtitle_size_percent: state.subtitle_size_percent,
            subtitle_size_label: format_subtitle_size_percent(state.subtitle_size_percent),
            subtitle_note: state.subtitle_note.clone(),
            loop_a,
            loop_b,
            loop_a_label: loop_a.map(format_clock),
            loop_b_label: loop_b.map(format_clock),
            loop_status: format_loop_status(loop_a, loop_b),
            chapters,
            current_chapter,
        }
    }
}

fn menu_chapter(chapter: &ChapterUi) -> PlayerMenuChapter {
    PlayerMenuChapter {
        start_secs: chapter.start_secs,
        title: chapter.title.clone(),
    }
}

fn usable_marker(marker: Option<f64>) -> Option<f64> {
    marker.filter(|value| value.is_finite() && *value >= 0.0)
}

pub(crate) fn format_loop_status(a: Option<f64>, b: Option<f64>) -> Option<String> {
    match (usable_marker(a), usable_marker(b)) {
        (Some(a), Some(b)) => Some(format!("Loop A–B {}–{}", format_clock(a), format_clock(b))),
        (Some(a), None) => Some(format!("A {} · B unset", format_clock(a))),
        (None, Some(b)) => Some(format!("A unset · B {}", format_clock(b))),
        (None, None) => None,
    }
}

impl PlayerUiState {
    pub(crate) fn active_menu_model(&self) -> Option<PlayerMenuModel> {
        let menu = self.active_menu?;
        self.can_embed
            .then(|| PlayerMenuModel::from_state(self, menu))
    }

    pub(crate) fn active_menu_payload(&self) -> Option<String> {
        self.active_menu_model()
            .and_then(|model| serde_json::to_string(&model).ok())
    }
}
