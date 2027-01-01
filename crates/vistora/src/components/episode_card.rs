use std::rc::Rc;

use gpui_kit::base::StyledExt as _;
use gpui_kit::base::v_flex;
use gpui_kit::component::{ActiveTheme as _, ThemeStyled as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, InteractiveElement as _, IntoElement, ParentElement as _, RenderOnce, Role,
    StatefulInteractiveElement as _, Styled as _, TestSupportExt as _, Window, div, relative, rems,
};

use super::poster_card::{
    OpenHandler, PlayHandler, WatchlistHandler, artwork_hover_layer, artwork_layer, artwork_scrim,
    caption_zone, card_focus_handle, card_subline, hover_play_overlay, quick_play_button,
    render_progress, watchlist_button,
};
use crate::services::MediaRef;
use crate::services::episode_label::format_episode_line;
use crate::state::ui_copy::open_aria_label;
use crate::theme::{FONT_DISPLAY, RADIUS_CARD_REMS};

pub(crate) const EPISODE_WIDTH_REMS: f32 = 16.875;
pub(crate) const EPISODE_WIDTH_NARROW_REMS: f32 = 13.5;
pub(crate) const EPISODE_HEIGHT_FACTOR: f32 = 9.0 / 16.0;
const EPISODE_CARD_GROUP: &str = "episode-card";

pub(crate) fn episode_subline(media: &MediaRef) -> String {
    media
        .episode_label
        .as_deref()
        .map(format_episode_line)
        .filter(|line| !line.is_empty())
        .map_or_else(
            || card_subline(media),
            |mut line| {
                if !media.available {
                    line.push_str(" · Unavailable");
                }
                line
            },
        )
}

#[derive(IntoElement)]
pub(crate) struct EpisodeCard {
    media: MediaRef,
    in_watchlist: bool,
    on_open: OpenHandler,
    on_toggle_watchlist: WatchlistHandler,
    on_play: Option<PlayHandler>,
    width_rems: f32,
    focus_key: Option<String>,
}

impl EpisodeCard {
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
            width_rems: EPISODE_WIDTH_REMS,
            focus_key: None,
        }
    }

    #[must_use]
    pub fn with_focus_key(mut self, key: impl Into<String>) -> Self {
        self.focus_key = Some(key.into());
        self
    }

    #[must_use]
    pub fn with_play(mut self, on_play: PlayHandler) -> Self {
        self.on_play = Some(on_play);
        self
    }

    #[must_use]
    pub const fn with_width_rems(mut self, width_rems: f32) -> Self {
        self.width_rems = width_rems;
        self
    }

    const fn artwork_height_rems(&self) -> f32 {
        self.width_rems * EPISODE_HEIGHT_FACTOR
    }

    fn artwork(&self, cx: &mut App) -> AnyElement {
        let hover_border = cx.theme().primary;
        let mut artwork = div()
            .relative()
            .w_full()
            .h(rems(self.artwork_height_rems()))
            .rounded(rems(RADIUS_CARD_REMS))
            .border_1()
            .border_color(cx.theme().border)
            .group_hover(EPISODE_CARD_GROUP, |style| style.border_color(hover_border))
            .overflow_hidden()
            .bg(cx.theme().secondary)
            .child(artwork_layer(
                self.media
                    .poster_path
                    .as_ref()
                    .or(self.media.backdrop_path.as_ref()),
                cx,
            ))
            .child(artwork_hover_layer(EPISODE_CARD_GROUP, cx))
            .child(artwork_scrim(0.7, cx))
            .child(artwork_title(&self.media, cx))
            .child(hover_play_overlay(EPISODE_CARD_GROUP, 3.0, cx))
            .child(watchlist_button(
                format!("episode-watchlist-{}", self.media.id),
                self.in_watchlist,
                Rc::clone(&self.on_toggle_watchlist),
                &self.media,
                cx,
            ));
        if self.media.play_target.is_some()
            && let Some(play) = self.on_play.as_ref()
        {
            artwork = artwork.child(quick_play_button(
                &self.media,
                format!("episode-play-{}", self.media.id),
                Rc::clone(play),
                cx,
            ));
        }
        if let Some(progress) = render_progress(&self.media, cx) {
            artwork = artwork.child(progress);
        }
        artwork.into_any_element()
    }
}

fn artwork_title(media: &MediaRef, cx: &mut App) -> AnyElement {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom_0()
        .px(rems(0.75))
        .pt(rems(1.25))
        .pb(rems(2.75))
        .font_family(FONT_DISPLAY)
        .text_size(rems(1.0625))
        .font_bold()
        .line_height(relative(1.0))
        .line_clamp(2)
        .overflow_hidden()
        .text_color(cx.theme().foreground)
        .child(media.title.clone())
        .into_any_element()
}

impl RenderOnce for EpisodeCard {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let open_media = self.media.clone();
        let open = Rc::clone(&self.on_open);
        let artwork = self.artwork(cx);
        let subline = episode_subline(&self.media);
        let focus_key = self.focus_key.as_deref().unwrap_or(self.media.id.as_str());
        let focus_handle = card_focus_handle(window, cx, &format!("episode-card-{focus_key}"));
        let focus_visible = focus_handle.is_focused(window) && window.last_input_was_keyboard();
        div()
            .id(format!("episode-card-{}", self.media.id))
            .test_support()
            .group(EPISODE_CARD_GROUP)
            .track_focus(&focus_handle)
            .tab_index(0)
            .role(Role::Button)
            .aria_label(open_aria_label(&self.media.title))
            .when(focus_visible, |this| this.focus_ring_style(window, cx))
            .w(rems(self.width_rems))
            .flex_shrink_0()
            .rounded(rems(RADIUS_CARD_REMS))
            .cursor_pointer()
            .on_click(move |_, window, cx| open(open_media.clone(), window, cx))
            .child(v_flex().gap(rems(0.5)).child(artwork).child(caption_zone(
                &self.media.title,
                &subline,
                cx,
            )))
    }
}

#[cfg(test)]
mod tests {
    use super::episode_subline;
    use crate::services::MediaRef;

    #[test]
    fn episode_card_dimensions_pin_design_sizes() {
        assert_eq!(super::EPISODE_WIDTH_REMS, 16.875);
        assert_eq!(super::EPISODE_WIDTH_NARROW_REMS, 13.5);
        assert_eq!(super::EPISODE_HEIGHT_FACTOR, 9.0 / 16.0);
    }

    #[test]
    fn episode_subline_formats_real_episode_metadata() {
        let episode = MediaRef {
            title: "Show".to_string(),
            episode_label: Some("S03E02".to_string()),
            year: Some(2024),
            genres: vec!["Drama".to_string()],
            ..MediaRef::default()
        };
        assert_eq!(episode_subline(&episode), "Season 3 · Episode 2");
        let unavailable = MediaRef {
            available: false,
            ..episode.clone()
        };
        assert_eq!(
            episode_subline(&unavailable),
            "Season 3 · Episode 2 · Unavailable"
        );
        let fallback = MediaRef {
            episode_label: None,
            ..episode
        };
        assert_eq!(episode_subline(&fallback), "2024 · Drama");
    }
}
