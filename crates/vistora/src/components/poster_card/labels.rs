use std::rc::Rc;

use gpui_kit::{App, Window};

use crate::services::MediaRef;
use crate::services::episode_label::compact_episode_label;
use crate::services::history_service::is_resumable_position;
use crate::state::ui_copy::resume_at_label;

pub(crate) type OpenHandler = Rc<dyn Fn(MediaRef, &mut Window, &mut App)>;
pub(crate) type WatchlistHandler = Rc<dyn Fn(MediaRef, &mut Window, &mut App)>;
pub(crate) type PlayHandler = Rc<dyn Fn(MediaRef, &mut Window, &mut App)>;

pub(crate) fn episode_resume_label(position: Option<u64>) -> String {
    if !position.is_some_and(is_resumable_position) {
        return String::new();
    }
    resume_at_label(position)
}

pub(crate) fn play_button_label(position: Option<u64>) -> String {
    let label = episode_resume_label(position);
    if label.is_empty() {
        "Play".to_string()
    } else {
        label
    }
}

pub(crate) fn card_title_with_episode(media: &MediaRef) -> String {
    media
        .episode_label
        .as_deref()
        .map(compact_episode_label)
        .filter(|label| !label.is_empty())
        .map_or_else(
            || media.title.clone(),
            |episode| format!("{} · {episode}", media.title),
        )
}

pub(crate) fn card_subline(media: &MediaRef) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some(episode) = media
        .episode_label
        .as_deref()
        .map(compact_episode_label)
        .filter(|label| !label.is_empty())
    {
        parts.push(episode);
    }
    let resume = episode_resume_label(media.resume_position_secs);
    if !resume.is_empty() {
        parts.push(resume);
    }
    if parts.is_empty() {
        if let Some(year) = media.year {
            parts.push(year.to_string());
        }
        if let Some(genre) = media.genres.first() {
            parts.push(genre.clone());
        }
    }
    let line = parts.join(" · ");
    if media.available {
        line
    } else if line.is_empty() {
        "Unavailable".to_string()
    } else {
        format!("{line} · Unavailable")
    }
}

pub(crate) fn format_runtime_secs(runtime_secs: u64) -> String {
    let minutes = runtime_secs / 60;
    if minutes >= 60 {
        format!("{}h {}m", minutes / 60, minutes % 60)
    } else {
        format!("{minutes} min")
    }
}
