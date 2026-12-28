use super::super::MediaRef;
use super::super::collections_service::Collection;
use super::super::history_service::HistoryItem;
use super::super::metadata_service::TmdbTitle;
use super::super::ratings_service::RatingItem;
use super::super::watchlist_service::WatchlistItem;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Visibility {
    #[default]
    Enforce,
    Allow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct VisibilityPolicy {
    mode: Visibility,
}

impl VisibilityPolicy {
    pub const fn new(mode: Visibility) -> Self {
        Self { mode }
    }

    pub fn from_env() -> Self {
        Self::new(if playr::backend::moderation::admin_override() {
            Visibility::Allow
        } else {
            Visibility::Enforce
        })
    }

    const fn allows_override(self) -> bool {
        matches!(self.mode, Visibility::Allow)
    }

    pub const fn allow_adult(self) -> bool {
        self.allows_override()
    }

    pub const fn safe_filter(self) -> bool {
        !self.allows_override()
    }

    pub fn media_ref_is_visible(self, media: &MediaRef) -> bool {
        media_ref_is_visible(media, self)
    }

    pub fn play_path_allowed(self, title: &str, target: &str, source: Option<&str>) -> bool {
        self.allows_override()
            || playr::backend::moderation::check(title, &[moderation_target_text(target)], source)
                == playr::backend::moderation::Verdict::Allow
    }
}

fn moderation_target_text(target: &str) -> &str {
    if target.contains("://") || target.starts_with("magnet:") {
        return target;
    }
    target
        .rsplit(['/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or(target)
}

pub(crate) fn media_ref_is_visible(media: &MediaRef, visibility: VisibilityPolicy) -> bool {
    let genres = media.genres.join(" ");
    let poster = media
        .poster_path
        .as_ref()
        .map(|path| path.to_string_lossy().into_owned());
    let mut extras: Vec<&str> = vec![media.overview.as_str()];
    if !genres.is_empty() {
        extras.push(genres.as_str());
    }
    if let Some(play_target) = media.play_target.as_deref() {
        extras.push(moderation_target_text(play_target));
    }
    if let Some(poster) = poster.as_deref() {
        extras.push(moderation_target_text(poster));
    }
    extras.extend(media.cast.iter().map(String::as_str));
    playr::backend::moderation::is_visible_with_override(
        &media.title,
        &extras,
        Some(&media.source_label),
        visibility.allows_override(),
    )
}

pub(crate) fn retain_visible_media_refs(items: &mut Vec<MediaRef>, visibility: VisibilityPolicy) {
    items.retain(|item| media_ref_is_visible(item, visibility));
}

pub(crate) fn tmdb_title_is_visible(title: &TmdbTitle, visibility: VisibilityPolicy) -> bool {
    let mut extras: Vec<&str> = vec![title.overview.as_str()];
    extras.extend(title.cast.iter().map(String::as_str));
    if let Some(poster) = title.poster_url.as_deref() {
        extras.push(poster);
    }
    playr::backend::moderation::is_visible_with_override(
        &title.title,
        &extras,
        Some("TMDB"),
        visibility.allows_override(),
    )
}

pub(crate) fn history_item_is_visible(item: &HistoryItem, visibility: VisibilityPolicy) -> bool {
    let extras: &[&str] = match item.episode_label.as_deref() {
        Some(label) => &[label],
        None => &[],
    };
    playr::backend::moderation::is_visible_with_override(
        &item.title,
        extras,
        None,
        visibility.allows_override(),
    )
}

pub(crate) fn retain_visible_history_items(
    items: &mut Vec<HistoryItem>,
    visibility: VisibilityPolicy,
) {
    items.retain(|item| history_item_is_visible(item, visibility));
}

pub(crate) fn watchlist_item_is_visible(
    item: &WatchlistItem,
    visibility: VisibilityPolicy,
) -> bool {
    let extras: Vec<&str> = item
        .play_target
        .iter()
        .map(|target| moderation_target_text(target.as_str()))
        .collect();
    playr::backend::moderation::is_visible_with_override(
        &item.title,
        &extras,
        None,
        visibility.allows_override(),
    )
}

pub(crate) fn retain_visible_watchlist_items(
    items: &mut Vec<WatchlistItem>,
    visibility: VisibilityPolicy,
) {
    items.retain(|item| watchlist_item_is_visible(item, visibility));
}

pub(crate) fn visible_watchlist_items(
    mut items: Vec<WatchlistItem>,
    visibility: VisibilityPolicy,
) -> Vec<WatchlistItem> {
    retain_visible_watchlist_items(&mut items, visibility);
    items
}

pub(crate) fn rating_item_is_visible(item: &RatingItem, visibility: VisibilityPolicy) -> bool {
    let extras: Vec<&str> = item
        .play_target
        .iter()
        .map(|target| moderation_target_text(target.as_str()))
        .collect();
    playr::backend::moderation::is_visible_with_override(
        &item.title,
        &extras,
        None,
        visibility.allows_override(),
    )
}

pub(crate) fn retain_visible_rating_items(
    items: &mut Vec<RatingItem>,
    visibility: VisibilityPolicy,
) {
    items.retain(|item| rating_item_is_visible(item, visibility));
}

pub(crate) fn visible_rating_items(
    mut items: Vec<RatingItem>,
    visibility: VisibilityPolicy,
) -> Vec<RatingItem> {
    retain_visible_rating_items(&mut items, visibility);
    items
}

pub(crate) fn collection_is_visible(collection: &Collection, visibility: VisibilityPolicy) -> bool {
    playr::backend::moderation::is_visible_with_override(
        &collection.name,
        &[],
        None,
        visibility.allows_override(),
    )
}

pub(crate) fn visible_collections(
    mut collections: Vec<Collection>,
    visibility: VisibilityPolicy,
) -> Vec<Collection> {
    collections.retain(|collection| collection_is_visible(collection, visibility));
    collections
}

#[cfg(test)]
mod tests;
