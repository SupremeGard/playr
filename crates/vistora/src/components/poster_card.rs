mod artwork;
mod buttons;
mod card;
mod labels;

pub(crate) use artwork::{
    BadgeCorner, artwork_badge_shell, artwork_hover_layer, artwork_layer, artwork_scrim,
    caption_zone, hover_play_overlay, render_progress,
};
pub(crate) use buttons::{card_focus_handle, cream_button, quick_play_button, watchlist_button};
pub(crate) use card::{
    ARTWORK_SCRIM_ALPHA, HOVER_BRIGHTEN_ALPHA, OVERLAY_BACKDROP_ALPHA, POSTER_HEIGHT_FACTOR,
    POSTER_WIDTH_COMPACT_REMS, POSTER_WIDTH_REMS, PosterCard, poster_card,
};
pub(crate) use labels::{
    OpenHandler, PlayHandler, WatchlistHandler, card_subline, episode_resume_label,
    format_runtime_secs, play_button_label,
};

pub(crate) use crate::services::display_title::media_from_title;

#[cfg(test)]
mod tests;
