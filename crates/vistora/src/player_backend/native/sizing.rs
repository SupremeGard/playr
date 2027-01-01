use std::fmt;

const ROW_ALIGNMENT: u64 = 64;
const FALLBACK_WIDTH: u32 = 640;
const FALLBACK_HEIGHT: u32 = 360;
const FALLBACK_STRIDE: u32 = 2560;
const FALLBACK_BYTES: usize = 921_600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TargetSizeError {
    NonFinite,
    NonPositive,
    Overflow,
}

impl fmt::Display for TargetSizeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NonFinite => formatter.write_str("render target dimensions are not finite"),
            Self::NonPositive => formatter.write_str("render target dimensions must be positive"),
            Self::Overflow => formatter.write_str("render target dimensions overflow"),
        }
    }
}

impl std::error::Error for TargetSizeError {}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RenderTargetSize {
    width: u32,
    height: u32,
}

impl RenderTargetSize {
    pub(crate) const FALLBACK: Self = Self {
        width: FALLBACK_WIDTH,
        height: FALLBACK_HEIGHT,
    };

    pub(crate) const fn try_new(width: u32, height: u32) -> Result<Self, TargetSizeError> {
        if width == 0 || height == 0 {
            return Err(TargetSizeError::NonPositive);
        }
        if width > i32::MAX as u32 || height > i32::MAX as u32 {
            return Err(TargetSizeError::Overflow);
        }
        Ok(Self { width, height })
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "positive finite products are checked <= i32::MAX and rounded to at least 1 pixel"
    )]
    pub(crate) fn from_logical_area(
        width: f32,
        height: f32,
        scale_factor: f32,
    ) -> Result<Self, TargetSizeError> {
        if !width.is_finite() || !height.is_finite() || !scale_factor.is_finite() {
            return Err(TargetSizeError::NonFinite);
        }
        if width <= 0.0 || height <= 0.0 || scale_factor <= 0.0 {
            return Err(TargetSizeError::NonPositive);
        }
        let max = f64::from(i32::MAX);
        let width = f64::from(width) * f64::from(scale_factor);
        let height = f64::from(height) * f64::from(scale_factor);
        if !width.is_finite() || !height.is_finite() || width > max || height > max {
            return Err(TargetSizeError::Overflow);
        }
        let width = width.round().max(1.0);
        let height = height.round().max(1.0);
        Self::try_new(width as u32, height as u32)
    }

    pub(crate) fn from_logical_area_or_fallback(
        width: f32,
        height: f32,
        scale_factor: f32,
    ) -> Self {
        Self::from_logical_area(width, height, scale_factor).unwrap_or(Self::FALLBACK)
    }

    #[cfg(any(target_os = "linux", test))]
    pub(crate) const fn width(self) -> u32 {
        self.width
    }

    #[cfg(any(target_os = "linux", test))]
    pub(crate) const fn height(self) -> u32 {
        self.height
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn width_i32(self) -> i32 {
        i32::try_from(self.width).unwrap_or(i32::MAX)
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn height_i32(self) -> i32 {
        i32::try_from(self.height).unwrap_or(i32::MAX)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FrameLayout {
    width: u32,
    height: u32,
    stride: u32,
    frame_bytes: usize,
}

impl FrameLayout {
    pub(crate) fn new(size: RenderTargetSize) -> Result<Self, TargetSizeError> {
        let row_bytes = u64::from(size.width)
            .checked_mul(4)
            .ok_or(TargetSizeError::Overflow)?;
        let aligned = row_bytes
            .checked_add(ROW_ALIGNMENT - 1)
            .ok_or(TargetSizeError::Overflow)?
            & !(ROW_ALIGNMENT - 1);
        let stride = u32::try_from(aligned).map_err(|_| TargetSizeError::Overflow)?;
        let frame_bytes = usize::try_from(
            u64::from(stride)
                .checked_mul(u64::from(size.height))
                .ok_or(TargetSizeError::Overflow)?,
        )
        .map_err(|_| TargetSizeError::Overflow)?;
        Ok(Self {
            width: size.width,
            height: size.height,
            stride,
            frame_bytes,
        })
    }

    pub(crate) fn from_logical_area(
        width: f32,
        height: f32,
        scale_factor: f32,
    ) -> Result<Self, TargetSizeError> {
        Self::new(RenderTargetSize::from_logical_area(
            width,
            height,
            scale_factor,
        )?)
    }

    pub(crate) const fn fallback() -> Self {
        Self {
            width: FALLBACK_WIDTH,
            height: FALLBACK_HEIGHT,
            stride: FALLBACK_STRIDE,
            frame_bytes: FALLBACK_BYTES,
        }
    }

    pub(crate) const fn width(self) -> u32 {
        self.width
    }

    pub(crate) const fn height(self) -> u32 {
        self.height
    }

    pub(crate) fn width_i32(self) -> i32 {
        i32::try_from(self.width).unwrap_or(i32::MAX)
    }

    pub(crate) fn height_i32(self) -> i32 {
        i32::try_from(self.height).unwrap_or(i32::MAX)
    }

    pub(crate) const fn stride_u32(self) -> u32 {
        self.stride
    }

    pub(crate) fn stride_usize(self) -> usize {
        usize::try_from(self.stride).unwrap_or(usize::MAX)
    }

    pub(crate) const fn frame_bytes(self) -> usize {
        self.frame_bytes
    }
}

impl Default for FrameLayout {
    fn default() -> Self {
        Self::fallback()
    }
}
