use super::super::poster_card::{OpenHandler, PlayHandler};
use crate::state::home_state::HeroSlide;
use crate::theme::{TABLET_BREAKPOINT_PX, is_narrow, page_padding_rems};

const HERO_MIN_HEIGHT_WIDE_REMS: f32 = 26.0;
const HERO_MIN_HEIGHT_TABLET_REMS: f32 = 25.0;
const HERO_MIN_HEIGHT_NARROW_REMS: f32 = 22.5;
const HERO_TITLE_WIDE_REMS: f32 = 4.5;
const HERO_TITLE_TABLET_REMS: f32 = 3.5;
const HERO_TITLE_NARROW_REMS: f32 = 2.5;
pub(super) const HERO_OVERVIEW_MAX_WIDTH_REMS: f32 = 28.0;
pub(super) const HERO_CONTENT_MAX_WIDTH_REMS: f32 = 42.0;
pub(super) const HERO_PROGRESS_MAX_WIDTH_REMS: f32 = 23.75;

pub(crate) struct HeroInputs<'a> {
    pub(crate) slides: &'a [HeroSlide],
    pub(crate) viewport_width: f32,
    pub(crate) env_reduce_motion: bool,
    pub(crate) on_play: &'a PlayHandler,
    pub(crate) on_open: &'a OpenHandler,
}

#[derive(Clone, Copy)]
pub(super) struct HeroLayout {
    viewport_width: f32,
    pub(super) padding_rems: f32,
    narrow: bool,
}

impl HeroLayout {
    pub(super) fn new(viewport_width: f32) -> Self {
        Self {
            viewport_width,
            padding_rems: page_padding_rems(viewport_width),
            narrow: is_narrow(viewport_width),
        }
    }

    pub(super) fn title_size_rems(self) -> f32 {
        if self.narrow {
            HERO_TITLE_NARROW_REMS
        } else if self.viewport_width < TABLET_BREAKPOINT_PX {
            HERO_TITLE_TABLET_REMS
        } else {
            HERO_TITLE_WIDE_REMS
        }
    }

    pub(super) const fn min_height_rems(self) -> f32 {
        if self.narrow {
            HERO_MIN_HEIGHT_NARROW_REMS
        } else if self.viewport_width < TABLET_BREAKPOINT_PX {
            HERO_MIN_HEIGHT_TABLET_REMS
        } else {
            HERO_MIN_HEIGHT_WIDE_REMS
        }
    }

    pub(super) const fn body_bottom_padding_rems(self) -> f32 {
        if self.narrow { 2.5 } else { 2.25 }
    }

    pub(super) const fn dots_bottom_rems(self) -> f32 {
        if self.narrow { 1.25 } else { 2.625 }
    }
}
