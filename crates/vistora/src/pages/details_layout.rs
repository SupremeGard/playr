use crate::theme::{TABLET_BREAKPOINT_PX, is_narrow, page_padding_rems};

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DetailsLayout {
    pub(crate) padding_rems: f32,
    pub(crate) narrow: bool,
    pub(crate) title_size_rems: f32,
}

impl DetailsLayout {
    #[must_use]
    pub(crate) fn new(viewport_width: f32, title: &str) -> Self {
        let narrow = is_narrow(viewport_width);
        Self {
            padding_rems: page_padding_rems(viewport_width),
            narrow,
            title_size_rems: title_size_rems(viewport_width, title.chars().count()),
        }
    }

    #[must_use]
    pub(crate) const fn hero_top_rems(self) -> f32 {
        if self.narrow { 1.0 } else { 1.5 }
    }

    #[must_use]
    pub(crate) const fn hero_bottom_rems(self) -> f32 {
        if self.narrow { 1.25 } else { 2.0 }
    }

    #[must_use]
    pub(crate) const fn hero_info_top_rems(self) -> f32 {
        if self.narrow { 1.0 } else { 2.0 }
    }

    #[must_use]
    pub(crate) const fn hero_min_height_rems(self) -> f32 {
        if self.narrow { 16.0 } else { 21.25 }
    }

    #[must_use]
    pub(crate) const fn hero_text_max_width_rems(self) -> Option<f32> {
        if self.narrow { None } else { Some(48.0) }
    }
}

#[must_use]
pub(crate) fn title_size_rems(viewport_width: f32, char_count: usize) -> f32 {
    if is_narrow(viewport_width) {
        if char_count > 34 {
            1.5
        } else if char_count > 20 {
            1.75
        } else {
            2.0
        }
    } else if viewport_width < TABLET_BREAKPOINT_PX {
        if char_count > 46 {
            1.875
        } else if char_count > 28 {
            2.25
        } else {
            2.5
        }
    } else if char_count > 48 {
        1.875
    } else if char_count > 30 {
        2.25
    } else {
        2.75
    }
}

#[cfg(test)]
mod tests {
    use super::{DetailsLayout, title_size_rems};
    use crate::theme::{
        PAGE_PADDING_NARROW_REMS, PAGE_PADDING_TABLET_REMS, PAGE_PADDING_WIDE_REMS,
    };

    #[test]
    fn padding_and_narrow_follow_viewport_breakpoints() {
        let desktop = DetailsLayout::new(1440., "The O.C.");
        assert_eq!(desktop.padding_rems, PAGE_PADDING_WIDE_REMS);
        assert!(!desktop.narrow);
        let tablet = DetailsLayout::new(820., "The O.C.");
        assert_eq!(tablet.padding_rems, PAGE_PADDING_TABLET_REMS);
        assert!(!tablet.narrow);
        let phone = DetailsLayout::new(390., "The O.C.");
        assert_eq!(phone.padding_rems, PAGE_PADDING_NARROW_REMS);
        assert!(phone.narrow);
    }

    #[test]
    fn long_titles_scale_down_on_every_breakpoint() {
        let short = title_size_rems(1440., 8);
        let long = title_size_rems(1440., 60);
        assert!(long < short, "desktop long title shrinks: {long} < {short}");
        assert!(title_size_rems(820., 60) < title_size_rems(820., 8));
        assert!(title_size_rems(390., 50) < title_size_rems(390., 8));
        assert!(title_size_rems(390., 8) <= title_size_rems(1440., 8));
    }
}
