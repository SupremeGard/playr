//! Pure UI geometry for the seek-bar timeline preview overlay.

pub(crate) const PREVIEW_CARD_WIDTH_REMS: f32 = 12.0;
pub(crate) const PREVIEW_CARD_FRAME_HEIGHT_REMS: f32 = 6.75;
pub(crate) const PREVIEW_CARD_CAPTION_HEIGHT_REMS: f32 = 1.5;
pub(crate) const PREVIEW_CARD_GAP_REMS: f32 = 0.5;
pub(crate) const PREVIEW_CARD_MARGIN_REMS: f32 = 0.5;

/// Existing text fallback bubble dimensions in px.
pub(crate) const PREVIEW_TEXT_WIDTH_PX: f32 = 160.0;
pub(crate) const PREVIEW_TEXT_HEIGHT_PX: f32 = 28.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PreviewSize {
    pub(crate) width: f32,
    pub(crate) height: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PreviewRect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PreviewPosition {
    pub(crate) left_px: f32,
    pub(crate) top_px: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PreviewCardMetrics {
    pub(crate) card: PreviewSize,
    pub(crate) text: PreviewSize,
    pub(crate) margin_px: f32,
    pub(crate) gap_px: f32,
}

impl PreviewCardMetrics {
    pub(crate) fn from_rem_base(rem_base_px: f32) -> Self {
        Self {
            card: PreviewSize {
                width: PREVIEW_CARD_WIDTH_REMS * rem_base_px,
                height: (PREVIEW_CARD_FRAME_HEIGHT_REMS + PREVIEW_CARD_CAPTION_HEIGHT_REMS)
                    * rem_base_px,
            },
            text: PreviewSize {
                width: PREVIEW_TEXT_WIDTH_PX,
                height: PREVIEW_TEXT_HEIGHT_PX,
            },
            margin_px: PREVIEW_CARD_MARGIN_REMS * rem_base_px,
            gap_px: PREVIEW_CARD_GAP_REMS * rem_base_px,
        }
    }
}

struct PreviewOverlayGeometry {
    fraction: f32,
    seek_bar: PreviewRect,
    viewport: PreviewSize,
    overlay: PreviewSize,
}

/// Place a preview overlay above the seek bar and keep it inside the window.
///
/// Horizontally the card centres on the hover anchor and clamps to the window
/// margins; vertically it sits `gap_px` above the seek bar and clamps to the
/// window bounds. Returns `None` for non-finite or non-positive geometry.
fn preview_overlay_position_in(
    geometry: PreviewOverlayGeometry,
    margin_px: f32,
    gap_px: f32,
) -> Option<PreviewPosition> {
    let PreviewOverlayGeometry {
        fraction,
        seek_bar,
        viewport,
        overlay,
    } = geometry;
    let finite = [
        fraction,
        seek_bar.x,
        seek_bar.y,
        seek_bar.width,
        viewport.width,
        viewport.height,
        overlay.width,
        overlay.height,
        margin_px,
        gap_px,
    ]
    .into_iter()
    .all(f32::is_finite);
    if !finite
        || seek_bar.width < 0.0
        || viewport.width <= 0.0
        || viewport.height <= 0.0
        || overlay.width <= 0.0
        || overlay.height <= 0.0
        || margin_px < 0.0
        || gap_px < 0.0
    {
        return None;
    }
    let fraction = fraction.clamp(0.0, 1.0);
    let anchor_x = seek_bar.x + fraction * seek_bar.width;
    let max_left = (viewport.width - margin_px - overlay.width).max(margin_px);
    let left_px = (anchor_x - overlay.width * 0.5).clamp(margin_px, max_left);
    let max_top = (viewport.height - margin_px - overlay.height).max(margin_px);
    let desired_top = seek_bar.y - gap_px - overlay.height;
    let top_px = desired_top.clamp(margin_px, max_top);
    Some(PreviewPosition { left_px, top_px })
}

pub(crate) const PREVIEW_OVERLAY_POSITION: fn(
    f32,
    PreviewRect,
    PreviewSize,
    PreviewSize,
    f32,
    f32,
) -> Option<PreviewPosition> = |fraction, seek_bar, viewport, overlay, margin_px, gap_px| {
    preview_overlay_position_in(
        PreviewOverlayGeometry {
            fraction,
            seek_bar,
            viewport,
            overlay,
        },
        margin_px,
        gap_px,
    )
};

pub(crate) use PREVIEW_OVERLAY_POSITION as preview_overlay_position;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::REM_BASE_PX;

    fn card_metrics() -> PreviewCardMetrics {
        PreviewCardMetrics::from_rem_base(REM_BASE_PX)
    }

    #[test]
    fn preview_card_metrics_scale_with_theme_rem_base() {
        let metrics = card_metrics();
        assert_eq!(metrics.card.width, 192.0);
        assert_eq!(metrics.card.height, 132.0);
        assert_eq!(metrics.text.width, 160.0);
        assert_eq!(metrics.text.height, 28.0);
        assert_eq!(metrics.margin_px, 8.0);
        assert_eq!(metrics.gap_px, 8.0);
        let doubled = PreviewCardMetrics::from_rem_base(32.0);
        assert_eq!(doubled.card.width, 384.0);
        assert_eq!(doubled.card.height, 264.0);
    }

    #[test]
    fn preview_overlay_position_clamps_horizontal_edges_and_text() {
        let metrics = card_metrics();
        let viewport = PreviewSize {
            width: 1280.0,
            height: 800.0,
        };
        let seek = PreviewRect {
            x: 80.0,
            y: 700.0,
            width: 1120.0,
        };

        let center = preview_overlay_position(
            0.5,
            seek,
            viewport,
            metrics.card,
            metrics.margin_px,
            metrics.gap_px,
        )
        .expect("center position");
        assert_eq!(center.left_px, 544.0);
        assert_eq!(center.top_px, 560.0);

        let left = preview_overlay_position(
            0.0,
            seek,
            viewport,
            metrics.card,
            metrics.margin_px,
            metrics.gap_px,
        )
        .expect("left edge position");
        assert_eq!(left.left_px, metrics.margin_px);
        assert!(left.top_px + metrics.card.height <= viewport.height - metrics.margin_px);

        let right = preview_overlay_position(
            1.0,
            seek,
            viewport,
            metrics.card,
            metrics.margin_px,
            metrics.gap_px,
        )
        .expect("right edge position");
        assert_eq!(
            right.left_px + metrics.card.width,
            viewport.width - metrics.margin_px
        );

        let text = preview_overlay_position(
            0.0,
            seek,
            viewport,
            metrics.text,
            metrics.margin_px,
            metrics.gap_px,
        )
        .expect("text fallback position");
        assert_eq!(text.left_px, metrics.margin_px);
        assert_eq!(text.top_px + metrics.text.height, seek.y - metrics.gap_px);

        assert_eq!(
            preview_overlay_position(
                0.5,
                PreviewRect {
                    x: 0.0,
                    y: 700.0,
                    width: 0.0,
                },
                viewport,
                metrics.card,
                metrics.margin_px,
                metrics.gap_px
            ),
            Some(PreviewPosition {
                left_px: metrics.margin_px,
                top_px: 560.0,
            }),
            "zero-width seek bar still places a clamped anchor"
        );
    }

    #[test]
    fn preview_overlay_position_clamps_vertical_edges_and_rejects_bad_geometry() {
        let metrics = card_metrics();
        let viewport = PreviewSize {
            width: 1280.0,
            height: 800.0,
        };
        let seek = PreviewRect {
            x: 80.0,
            y: 700.0,
            width: 1120.0,
        };

        let short_viewport = PreviewSize {
            width: 390.0,
            height: 160.0,
        };
        let low_bar = PreviewRect {
            x: 12.0,
            y: 130.0,
            width: 366.0,
        };
        let top_edge = preview_overlay_position(
            0.5,
            low_bar,
            short_viewport,
            metrics.card,
            metrics.margin_px,
            metrics.gap_px,
        )
        .expect("top edge position");
        assert_eq!(top_edge.top_px, metrics.margin_px);
        assert!(
            top_edge.top_px + metrics.card.height <= short_viewport.height - metrics.margin_px,
            "card fits inside the short viewport"
        );

        let bottom_clamped = preview_overlay_position(
            0.5,
            PreviewRect {
                x: 80.0,
                y: 400.0,
                width: 1120.0,
            },
            PreviewSize {
                width: 1280.0,
                height: 300.0,
            },
            metrics.card,
            metrics.margin_px,
            metrics.gap_px,
        )
        .expect("bottom edge position");
        assert_eq!(
            bottom_clamped.top_px + metrics.card.height,
            300.0 - metrics.margin_px
        );

        assert_eq!(
            preview_overlay_position(
                f32::NAN,
                seek,
                viewport,
                metrics.card,
                metrics.margin_px,
                metrics.gap_px
            ),
            None
        );
        assert_eq!(
            preview_overlay_position(
                0.5,
                seek,
                PreviewSize {
                    width: 0.0,
                    height: 800.0,
                },
                metrics.card,
                metrics.margin_px,
                metrics.gap_px
            ),
            None
        );
    }
}
