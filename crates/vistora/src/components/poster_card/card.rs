use std::rc::Rc;

use gpui_kit::base::v_flex;
use gpui_kit::component::{ActiveTheme as _, ThemeStyled as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div, rems,
};

use super::artwork::{
    artwork_hover_layer, artwork_layer, artwork_scrim, artwork_title, caption_zone,
    hover_play_overlay, new_badge, rating_or_quality_pill, render_progress,
};
use super::buttons::{card_focus_handle, quick_play_button, watchlist_button};
use super::labels::{
    OpenHandler, PlayHandler, WatchlistHandler, card_subline, card_title_with_episode,
};
use crate::services::MediaRef;
use crate::state::ui_copy::open_aria_label;
use crate::theme::RADIUS_CARD_REMS;

pub(super) const POSTER_CARD_GROUP: &str = "poster-card";

pub(crate) const POSTER_WIDTH_REMS: f32 = 11.875;
pub(crate) const POSTER_WIDTH_COMPACT_REMS: f32 = 8.75;
pub(crate) const POSTER_HEIGHT_FACTOR: f32 = 1.5;
pub(crate) const ARTWORK_SCRIM_ALPHA: f32 = 0.82;
pub(crate) const HOVER_BRIGHTEN_ALPHA: f32 = 0.08;
pub(crate) const OVERLAY_BACKDROP_ALPHA: f32 = 0.66;

#[derive(IntoElement)]
pub(crate) struct PosterCard {
    media: MediaRef,
    in_watchlist: bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
    on_play: Option<PlayHandler>,
    watched: bool,
    new_badge: bool,
    width_rems: f32,
    focus_key: Option<String>,
}

impl PosterCard {
    #[must_use]
    pub fn new(
        media: MediaRef,
        in_watchlist: bool,
        on_open: OpenHandler,
        on_toggle_watchlist: WatchlistHandler,
    ) -> Self {
        Self {
            media,
            in_watchlist,
            on_open,
            on_toggle_watchlist,
            on_play: None,
            watched: false,
            new_badge: false,
            width_rems: POSTER_WIDTH_REMS,
            focus_key: None,
        }
    }

    #[must_use]
    pub fn with_focus_key(mut self, key: impl Into<String>) -> Self {
        self.focus_key = Some(key.into());
        self
    }

    #[must_use]
    pub const fn with_watched(mut self, watched: bool) -> Self {
        self.watched = watched;
        self
    }

    #[must_use]
    pub fn with_play(mut self, on_play: PlayHandler) -> Self {
        self.on_play = Some(on_play);
        self
    }

    #[must_use]
    pub const fn with_new(mut self, new_badge: bool) -> Self {
        self.new_badge = new_badge;
        self
    }

    #[must_use]
    pub const fn compact(mut self) -> Self {
        self.width_rems = POSTER_WIDTH_COMPACT_REMS;
        self
    }

    #[must_use]
    pub const fn with_width_rems(mut self, width_rems: f32) -> Self {
        self.width_rems = width_rems;
        self
    }

    const fn artwork_height_rems(&self) -> f32 {
        self.width_rems * POSTER_HEIGHT_FACTOR
    }

    fn artwork(&self, cx: &mut App) -> AnyElement {
        let media = self.media.clone();
        let hover_border = cx.theme().primary;
        let play_overlay_size = (self.width_rems * 0.27).clamp(2.25, 3.25);
        let mut artwork = div()
            .relative()
            .w_full()
            .h(rems(self.artwork_height_rems()))
            .rounded(rems(RADIUS_CARD_REMS))
            .border_1()
            .border_color(cx.theme().border)
            .group_hover(POSTER_CARD_GROUP, |style| style.border_color(hover_border))
            .overflow_hidden()
            .bg(cx.theme().secondary)
            .child(artwork_layer(media.poster_path.as_ref(), cx))
            .child(artwork_hover_layer(POSTER_CARD_GROUP, cx))
            .child(artwork_scrim(0.55, cx))
            .child(artwork_title(&media, self.width_rems, cx))
            .when_some(rating_or_quality_pill(&media, cx), |this, pill| {
                this.child(pill)
            })
            .when(self.new_badge, |this| this.child(new_badge(&media.id, cx)))
            .child(hover_play_overlay(POSTER_CARD_GROUP, play_overlay_size, cx))
            .child(watchlist_button(
                format!("poster-watchlist-{}", media.id),
                self.in_watchlist,
                Rc::clone(&self.on_toggle_watchlist),
                &media,
                cx,
            ));
        if self.media.play_target.is_some()
            && let Some(play) = self.on_play.as_ref()
        {
            artwork = artwork.child(quick_play_button(
                &media,
                format!("poster-play-{}", media.id),
                Rc::clone(play),
                cx,
            ));
        }
        if let Some(progress) = render_progress(&media, cx) {
            artwork = artwork.child(progress);
        }
        artwork.into_any_element()
    }
}

impl RenderOnce for PosterCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open_media = self.media.clone();
        let open = Rc::clone(&self.on_open);
        let mut subline = card_subline(&self.media);
        if self.watched {
            if subline.is_empty() {
                subline = "Watched".to_string();
            } else {
                subline.push_str(" · Watched");
            }
        }
        let caption = caption_zone(&self.media.title, &subline, cx);
        let artwork = self.artwork(cx);
        let focus_key = self.focus_key.as_deref().unwrap_or(self.media.id.as_str());
        let focus_handle = card_focus_handle(window, cx, &format!("poster-card-{focus_key}"));
        let focus_visible = focus_handle.is_focused(window) && window.last_input_was_keyboard();
        div()
            .id(format!("poster-card-{}", self.media.id))
            .test_support()
            .group(POSTER_CARD_GROUP)
            .track_focus(&focus_handle)
            .tab_index(0)
            .role(Role::Button)
            .aria_label(open_aria_label(&card_title_with_episode(&self.media)))
            .when(focus_visible, |this| this.focus_ring_style(window, cx))
            .w(rems(self.width_rems))
            .flex_shrink_0()
            .rounded(rems(RADIUS_CARD_REMS))
            .cursor_pointer()
            .on_click(move |_, window, cx| open(open_media.clone(), window, cx))
            .child(v_flex().gap(rems(0.5)).child(artwork).child(caption))
    }
}

#[must_use]
pub(crate) fn poster_card(
    media: MediaRef,
    in_watchlist: bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
) -> PosterCard {
    PosterCard::new(media, in_watchlist, on_open, on_toggle_watchlist)
}
