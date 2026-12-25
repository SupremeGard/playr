use std::rc::Rc;
use std::sync::Arc;
#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicBool, Ordering};

use gpui_kit::component::ActiveTheme as _;
#[cfg(target_os = "linux")]
use gpui_kit::fill;
use gpui_kit::{
    App, Bounds, Context, DevicePixels, DynamicTexture, Element, ElementId, GlobalElementId, Hsla,
    InspectorElementId, IntoElement, LayoutId, ParentElement as _, Pixels, Refineable as _, Render,
    Style, StyleRefinement, Styled, Window, div, point, px, size,
};

use super::ffi::RenderBuffer;
use super::gpu_texture::GpuVideoTexture;
use super::render::{
    FRAME_BYTES, FrameMailbox, FrameSignalReceiver, VIDEO_HEIGHT_PX, VIDEO_STRIDE_U32,
    VIDEO_WIDTH_PX, force_opaque_alpha,
};
use super::session::{FatalSlot, NativeFailure};
#[cfg(target_os = "linux")]
use super::wayland_video::WaylandVideoSurface;

#[derive(Clone)]
pub(crate) enum NativeTexture {
    Gpu(Rc<GpuVideoTexture>),
    Cpu(DynamicTexture),
}

impl NativeTexture {
    pub(crate) fn new(window: &mut Window) -> Result<Self, String> {
        match GpuVideoTexture::new(window) {
            Ok(texture) => {
                tracing::info!("native video texture path: gpu-written");
                Ok(Self::Gpu(Rc::new(texture)))
            }
            Err(error) => {
                tracing::warn!("native video texture path: cpu-fallback ({error})");
                Self::new_cpu(window)
            }
        }
    }

    fn new_cpu(window: &mut Window) -> Result<Self, String> {
        let initial = initial_frame_bytes();
        window
            .create_dynamic_texture(
                size(DevicePixels(VIDEO_WIDTH_PX), DevicePixels(VIDEO_HEIGHT_PX)),
                &initial,
                VIDEO_STRIDE_U32,
            )
            .map(Self::Cpu)
            .map_err(|error| error.to_string())
    }

    fn upload(&self, window: &mut Window, pixels: &mut RenderBuffer) -> Result<(), String> {
        match self {
            Self::Gpu(texture) => texture.upload(window, pixels.as_slice()),
            Self::Cpu(texture) => {
                force_opaque_alpha(pixels.as_mut_slice());
                let bounds = Bounds {
                    origin: point(DevicePixels(0), DevicePixels(0)),
                    size: size(DevicePixels(VIDEO_WIDTH_PX), DevicePixels(VIDEO_HEIGHT_PX)),
                };
                window
                    .update_dynamic_texture(*texture, bounds, pixels.as_slice(), VIDEO_STRIDE_U32)
                    .map_err(|error| error.to_string())
            }
        }
    }

    fn paint(&self, window: &mut Window, bounds: Bounds<Pixels>) -> Result<(), String> {
        match self {
            Self::Gpu(texture) => texture.paint(window, bounds),
            Self::Cpu(texture) => window
                .paint_dynamic_texture(bounds, *texture)
                .map_err(|error| error.to_string()),
        }
    }

    pub(crate) fn release(&self) {
        if let Self::Cpu(texture) = self {
            texture.remove();
        }
    }
}

fn initial_frame_bytes() -> Vec<u8> {
    let mut pixels = vec![0_u8; FRAME_BYTES];
    force_opaque_alpha(&mut pixels);
    pixels
}

enum SurfaceContent {
    Texture {
        texture: NativeTexture,
        mailbox: Arc<FrameMailbox>,
        uploaded_seq: u64,
        _frame_task: gpui_kit::Task<()>,
    },
    #[cfg(target_os = "linux")]
    WaylandGpu {
        surface: Rc<WaylandVideoSurface>,
        presented: Arc<AtomicBool>,
        _first_frame_task: gpui_kit::Task<()>,
    },
}

pub(crate) struct NativeSurface {
    content: SurfaceContent,
    failure: Arc<FatalSlot>,
}

impl NativeSurface {
    pub(crate) fn new(
        cx: &mut Context<Self>,
        texture: NativeTexture,
        mailbox: Arc<FrameMailbox>,
        signal: FrameSignalReceiver,
        failure: Arc<FatalSlot>,
    ) -> Self {
        let task = cx.spawn(async move |this, cx| {
            while signal.recv().await {
                let updated = this.update_in(cx, |surface, window, _cx| {
                    surface.upload_latest(window);
                });
                if updated.is_err() {
                    break;
                }
            }
        });
        Self {
            content: SurfaceContent::Texture {
                texture,
                mailbox,
                uploaded_seq: 0,
                _frame_task: task,
            },
            failure,
        }
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn new_wayland_gpu(
        cx: &mut Context<Self>,
        surface: Rc<WaylandVideoSurface>,
        presented: Arc<AtomicBool>,
        signal: FrameSignalReceiver,
        failure: Arc<FatalSlot>,
    ) -> Self {
        let task = cx.spawn(async move |this, cx| {
            if signal.recv().await && this.update(cx, |_surface, cx| cx.notify()).is_err() {
                tracing::debug!("native GPU surface closed before first frame update");
            }
        });
        Self {
            content: SurfaceContent::WaylandGpu {
                surface,
                presented,
                _first_frame_task: task,
            },
            failure,
        }
    }

    fn upload_latest(&mut self, window: &mut Window) {
        let SurfaceContent::Texture {
            texture,
            mailbox,
            uploaded_seq,
            ..
        } = &mut self.content
        else {
            return;
        };
        let Some(mut snapshot) = mailbox.take_latest_after(*uploaded_seq) else {
            return;
        };
        let result = texture.upload(window, &mut snapshot.pixels);
        let seq = snapshot.seq;
        mailbox.recycle(snapshot.pixels);
        match result {
            Ok(()) => *uploaded_seq = seq,
            Err(error) => {
                let message = format!("native video texture upload failed: {error}");
                tracing::error!("{message}");
                self.failure.record(NativeFailure::decoder_init(message));
            }
        }
    }
}

impl Drop for NativeSurface {
    fn drop(&mut self) {
        if let SurfaceContent::Texture { texture, .. } = &self.content {
            texture.release();
        }
    }
}

impl Render for NativeSurface {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let background = cx.theme().background;
        let surface = match &self.content {
            SurfaceContent::Texture { texture, .. } => {
                VideoElementSurface::Texture(texture.clone())
            }
            #[cfg(target_os = "linux")]
            SurfaceContent::WaylandGpu {
                surface, presented, ..
            } => VideoElementSurface::WaylandGpu {
                surface: Rc::clone(surface),
                presented: presented.load(Ordering::Acquire),
            },
        };
        div().size_full().child(
            VideoSurfaceElement::new(surface, Arc::clone(&self.failure), background).size_full(),
        )
    }
}

#[derive(Clone)]
enum VideoElementSurface {
    Texture(NativeTexture),
    #[cfg(target_os = "linux")]
    WaylandGpu {
        surface: Rc<WaylandVideoSurface>,
        presented: bool,
    },
}

struct VideoSurfaceElement {
    surface: VideoElementSurface,
    failure: Arc<FatalSlot>,
    #[cfg(target_os = "linux")]
    background: Hsla,
    style: StyleRefinement,
}

impl VideoSurfaceElement {
    fn new(surface: VideoElementSurface, failure: Arc<FatalSlot>, background: Hsla) -> Self {
        #[cfg(not(target_os = "linux"))]
        let _ = background;
        Self {
            surface,
            failure,
            #[cfg(target_os = "linux")]
            background,
            style: StyleRefinement::default(),
        }
    }
}

impl Styled for VideoSurfaceElement {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl Element for VideoSurfaceElement {
    type RequestLayoutState = Style;
    type PrepaintState = Bounds<Pixels>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.refine(&self.style);
        let layout_id = window.request_layout(style.clone(), [], cx);
        (layout_id, style)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _style: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        contain_video_bounds(bounds)
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _style: &mut Self::RequestLayoutState,
        fitted_bounds: &mut Self::PrepaintState,
        window: &mut Window,
        _cx: &mut App,
    ) {
        #[cfg(not(target_os = "linux"))]
        let _ = bounds;
        match &self.surface {
            VideoElementSurface::Texture(texture) => {
                if let Err(error) = texture.paint(window, *fitted_bounds) {
                    let message = format!("native video texture paint failed: {error}");
                    tracing::warn!("{message}");
                    self.failure.record(NativeFailure::decoder_init(message));
                }
            }
            #[cfg(target_os = "linux")]
            VideoElementSurface::WaylandGpu { surface, presented } => {
                if *presented {
                    paint_wayland_gpu(window, bounds, *fitted_bounds, surface, self.background);
                } else {
                    surface.set_visible(false);
                    paint_rect(window, bounds, self.background);
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn paint_wayland_gpu(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    fitted_bounds: Bounds<Pixels>,
    surface: &WaylandVideoSurface,
    background: Hsla,
) {
    let has_fitted_area = fitted_bounds.size.width.as_f32() > 0.0
        && fitted_bounds.size.height.as_f32() > 0.0
        && bounds.size.width.as_f32() > 0.0
        && bounds.size.height.as_f32() > 0.0;
    if !has_fitted_area {
        surface.set_visible(false);
        paint_rect(window, bounds, background);
        return;
    }
    if !surface.place(window, fitted_bounds) {
        surface.set_visible(false);
        paint_rect(window, bounds, background);
        return;
    }
    surface.set_visible(true);
    paint_background_bands(window, bounds, fitted_bounds, background);
}

#[cfg(target_os = "linux")]
fn paint_background_bands(
    window: &mut Window,
    bounds: Bounds<Pixels>,
    fitted: Bounds<Pixels>,
    color: Hsla,
) {
    let (left, top, right, bottom) = edges(bounds);
    let (fit_left, fit_top, fit_right, fit_bottom) = edges(fitted);
    paint_rect(window, pixel_rect(left, right, top, fit_top), color);
    paint_rect(window, pixel_rect(left, right, fit_bottom, bottom), color);
    paint_rect(
        window,
        pixel_rect(left, fit_left, fit_top, fit_bottom),
        color,
    );
    paint_rect(
        window,
        pixel_rect(fit_right, right, fit_top, fit_bottom),
        color,
    );
}

#[cfg(target_os = "linux")]
fn edges(bounds: Bounds<Pixels>) -> (f32, f32, f32, f32) {
    let left = bounds.origin.x.as_f32();
    let top = bounds.origin.y.as_f32();
    (
        left,
        top,
        left + bounds.size.width.as_f32(),
        top + bounds.size.height.as_f32(),
    )
}

#[cfg(target_os = "linux")]
fn pixel_rect(left: f32, right: f32, top: f32, bottom: f32) -> Bounds<Pixels> {
    Bounds {
        origin: point(px(left), px(top)),
        size: size(px((right - left).max(0.0)), px((bottom - top).max(0.0))),
    }
}

#[cfg(target_os = "linux")]
fn paint_rect(window: &mut Window, rect: Bounds<Pixels>, color: Hsla) {
    if rect.size.width.as_f32() > 0.0 && rect.size.height.as_f32() > 0.0 {
        window.paint_quad(fill(rect, color));
    }
}

const VIDEO_ASPECT_RATIO: f32 = 16.0 / 9.0;

fn contain_video_bounds(container: Bounds<Pixels>) -> Bounds<Pixels> {
    let container_width = container.size.width.as_f32();
    let container_height = container.size.height.as_f32();
    if !container_width.is_finite()
        || !container_height.is_finite()
        || container_width <= 0.0
        || container_height <= 0.0
    {
        return Bounds {
            origin: container.origin,
            size: size(px(0.), px(0.)),
        };
    }
    let (width, height) = if container_width / container_height > VIDEO_ASPECT_RATIO {
        (container_height * VIDEO_ASPECT_RATIO, container_height)
    } else {
        (container_width, container_width / VIDEO_ASPECT_RATIO)
    };
    let x = container.origin.x.as_f32() + (container_width - width) / 2.0;
    let y = container.origin.y.as_f32() + (container_height - height) / 2.0;
    Bounds {
        origin: point(px(x), px(y)),
        size: size(px(width), px(height)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOLERANCE: f32 = 0.01;

    fn assert_close(actual: f32, expected: f32, context: &str) {
        assert!(
            (actual - expected).abs() <= TOLERANCE,
            "{context}: expected {expected}, got {actual}"
        );
    }

    fn container(origin: (f32, f32), width: f32, height: f32) -> Bounds<Pixels> {
        Bounds {
            origin: point(px(origin.0), px(origin.1)),
            size: size(px(width), px(height)),
        }
    }

    #[test]
    fn initial_cpu_frame_is_opaque_black() {
        let pixels = initial_frame_bytes();
        assert_eq!(pixels.len(), FRAME_BYTES);
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [0, 0, 0, 255]),
            "each initial CPU frame pixel must be opaque black"
        );
    }

    fn assert_fitted(
        container: Bounds<Pixels>,
        expected_width: f32,
        expected_height: f32,
        expected_origin: (f32, f32),
    ) {
        let fitted = contain_video_bounds(container);
        let width = fitted.size.width.as_f32();
        let height = fitted.size.height.as_f32();
        assert!(
            width > 0.0 && height > 0.0,
            "fitted video is empty: {fitted:?}"
        );
        assert_close(width, expected_width, "fitted width");
        assert_close(height, expected_height, "fitted height");
        assert_close(width / height, VIDEO_ASPECT_RATIO, "aspect ratio");
        assert_close(fitted.origin.x.as_f32(), expected_origin.0, "origin x");
        assert_close(fitted.origin.y.as_f32(), expected_origin.1, "origin y");

        let container_width = container.size.width.as_f32();
        let container_height = container.size.height.as_f32();
        let left = fitted.origin.x.as_f32() - container.origin.x.as_f32();
        let right =
            container.origin.x.as_f32() + container_width - (fitted.origin.x.as_f32() + width);
        let top = fitted.origin.y.as_f32() - container.origin.y.as_f32();
        let bottom =
            container.origin.y.as_f32() + container_height - (fitted.origin.y.as_f32() + height);
        assert_close(left, right, "horizontal centering");
        assert_close(top, bottom, "vertical centering");
    }

    #[test]
    fn contain_video_bounds_matches_exact_sixteen_by_nine() {
        for (width, height) in [(1920.0, 1080.0), (1280.0, 720.0), (640.0, 360.0)] {
            assert_fitted(
                container((0.0, 0.0), width, height),
                width,
                height,
                (0.0, 0.0),
            );
        }
    }

    #[test]
    fn contain_video_bounds_letterboxes_wide_container() {
        assert_fitted(
            container((0.0, 0.0), 1000.0, 1000.0),
            1000.0,
            562.5,
            (0.0, 218.75),
        );
    }

    #[test]
    fn contain_video_bounds_pillarboxes_tall_container() {
        assert_fitted(
            container((0.0, 0.0), 1000.0, 400.0),
            711.111_1,
            400.0,
            (144.444_44, 0.0),
        );
    }

    #[test]
    fn contain_video_bounds_handles_fractional_scaled_bounds() {
        assert_fitted(
            container((0.0, 0.0), 888.0, 641.0),
            888.0,
            499.5,
            (0.0, 70.75),
        );
    }

    #[test]
    fn contain_video_bounds_rejects_zero_negative_and_invalid_containers() {
        for (width, height) in [
            (0.0, 540.0),
            (960.0, 0.0),
            (0.0, 0.0),
            (-100.0, 540.0),
            (960.0, -10.0),
            (f32::NAN, 540.0),
        ] {
            let container = container((12.0, 34.0), width, height);
            let fitted = contain_video_bounds(container);
            assert_eq!(
                fitted.size.width.as_f32(),
                0.0,
                "invalid {width}x{height} container must not fit a width"
            );
            assert_eq!(
                fitted.size.height.as_f32(),
                0.0,
                "invalid {width}x{height} container must not fit a height"
            );
            assert_eq!(
                fitted.origin, container.origin,
                "invalid container keeps origin"
            );
        }
    }
}
