#![expect(
    unsafe_code,
    reason = "GPUI exposes its Wayland display and surface as raw handles; wrapping them in a foreign Wayland connection and binding compositor protocols requires the Wayland backend's documented unsafe entry points"
)]

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::ptr::NonNull;
use std::sync::{Arc, Mutex, MutexGuard};

use super::render::RenderTarget;
use super::sizing::RenderTargetSize;

use gpui_kit::{Bounds, Pixels, Window};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_backend::client::{Backend, ObjectId};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_region::WlRegion;
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_subcompositor::WlSubcompositor;
use wayland_client::protocol::wl_subsurface::WlSubsurface;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, delegate_noop};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;

struct SurfaceEvents;

impl Dispatch<WlRegistry, GlobalListContents> for SurfaceEvents {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(SurfaceEvents: WlCompositor);
delegate_noop!(SurfaceEvents: WlSubcompositor);
delegate_noop!(SurfaceEvents: WlSubsurface);
delegate_noop!(SurfaceEvents: WlRegion);
delegate_noop!(SurfaceEvents: WpViewporter);
delegate_noop!(SurfaceEvents: WpViewport);
delegate_noop!(SurfaceEvents: ignore WlSurface);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SurfaceRect {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) width: i32,
    pub(crate) height: i32,
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "the finite value is an integer checked against the i32 range before conversion"
)]
fn whole_i32(value: f64) -> Option<i32> {
    (value.is_finite() && value >= f64::from(i32::MIN) && value <= f64::from(i32::MAX))
        .then_some(value as i32)
}

pub(crate) fn covering(left: f64, top: f64, width: f64, height: f64) -> Option<SurfaceRect> {
    let x = whole_i32(left.floor())?;
    let y = whole_i32(top.floor())?;
    let right = whole_i32((left + width).ceil())?;
    let bottom = whole_i32((top + height).ceil())?;
    let width = right.checked_sub(x)?;
    let height = bottom.checked_sub(y)?;
    (width > 0 && height > 0).then_some(SurfaceRect {
        x,
        y,
        width,
        height,
    })
}

pub(crate) struct SharedSurface {
    connection: ManuallyDrop<Connection>,
    surface: WlSurface,
    viewport: WpViewport,
    commits: Mutex<()>,
}

impl SharedSurface {
    pub(crate) fn display_ptr(&self) -> *mut c_void {
        self.connection.backend().display_ptr().cast::<c_void>()
    }

    pub(crate) fn surface_ptr(&self) -> *mut c_void {
        self.surface.id().as_ptr().cast::<c_void>()
    }

    pub(crate) fn lock_surface(&self) -> MutexGuard<'_, ()> {
        self.commits
            .lock()
            .expect("wayland video commit mutex poisoned")
    }

    fn flush(&self) {
        if let Err(error) = self.connection.flush() {
            tracing::debug!(%error, "wayland video connection flush failed");
        }
    }
}

impl Drop for SharedSurface {
    fn drop(&mut self) {
        let _commit = self
            .commits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        self.viewport.destroy();
        self.surface.destroy();
        self.flush();
    }
}

struct VideoSubsurface {
    shared: Arc<SharedSurface>,
    queue: RefCell<EventQueue<SurfaceEvents>>,
    qh: QueueHandle<SurfaceEvents>,
    compositor: WlCompositor,
    subcompositor: WlSubcompositor,
    parent: RefCell<Option<WlSurface>>,
    role: RefCell<Option<WlSubsurface>>,
    wanted: Cell<Option<(i32, i32)>>,
    position: Cell<Option<(i32, i32)>>,
    destination: Cell<Option<(i32, i32)>>,
    visible: Cell<bool>,
}

impl Drop for VideoSubsurface {
    fn drop(&mut self) {
        self.unmap();
        *self.parent.borrow_mut() = None;
        self.subcompositor.destroy();
        self.shared.flush();
    }
}

impl VideoSubsurface {
    fn attach(&self, window_surface: NonNull<c_void>) -> Result<(), String> {
        // SAFETY: the caller passes GPUI's live Wayland wl_surface pointer for a window.
        let id =
            unsafe { ObjectId::from_ptr(WlSurface::interface(), window_surface.as_ptr().cast()) }
                .map_err(|_| "window surface is not a Wayland wl_surface".to_string())?;
        let same = self
            .parent
            .borrow()
            .as_ref()
            .is_some_and(|parent| parent.id() == id && parent.is_alive());
        if same {
            return Ok(());
        }
        let parent = WlSurface::from_id(&self.shared.connection, id)
            .map_err(|_| "window surface belongs to another Wayland connection".to_string())?;
        self.unmap();
        *self.parent.borrow_mut() = Some(parent);
        if self.visible.get() {
            self.map();
        }
        self.shared.flush();
        Ok(())
    }

    fn place(&self, left: f64, top: f64, width: f64, height: f64) -> bool {
        self.drain();
        let Some(rect) = covering(left, top, width, height) else {
            return false;
        };
        let destination = (rect.width, rect.height);
        if self.destination.get() != Some(destination) {
            let region = self.compositor.create_region(&self.qh, ());
            region.add(0, 0, destination.0, destination.1);
            {
                let _commit = self.shared.lock_surface();
                self.shared
                    .viewport
                    .set_destination(destination.0, destination.1);
                self.shared.surface.set_opaque_region(Some(&region));
                self.shared.surface.commit();
            }
            region.destroy();
            self.destination.set(Some(destination));
        }
        self.wanted.set(Some((rect.x, rect.y)));
        self.place_role();
        self.shared.flush();
        true
    }

    fn set_visible(&self, visible: bool) {
        if self.visible.replace(visible) == visible {
            return;
        }
        if visible {
            self.map();
        } else {
            self.unmap();
        }
        self.shared.flush();
    }

    fn map(&self) {
        if self.role.borrow().is_some() {
            return;
        }
        let parent = self.parent.borrow();
        let Some(parent) = parent.as_ref().filter(|parent| parent.is_alive()) else {
            return;
        };
        let role = self
            .subcompositor
            .get_subsurface(&self.shared.surface, parent, &self.qh, ());
        role.place_below(parent);
        role.set_desync();
        *self.role.borrow_mut() = Some(role);
        self.position.set(None);
        self.place_role();
        let _commit = self.shared.lock_surface();
        self.shared.surface.commit();
    }

    fn unmap(&self) {
        if let Some(role) = self.role.borrow_mut().take() {
            role.destroy();
        }
        self.position.set(None);
    }

    fn place_role(&self) {
        let (Some(role), Some(origin)) = (self.role.borrow().clone(), self.wanted.get()) else {
            return;
        };
        if self.position.get() != Some(origin) {
            role.set_position(origin.0, origin.1);
            self.position.set(Some(origin));
        }
    }

    fn drain(&self) {
        if let Err(error) = self.queue.borrow_mut().dispatch_pending(&mut SurfaceEvents) {
            tracing::debug!(%error, "could not drain wayland video surface events");
        }
    }
}

pub(crate) struct WaylandVideoSurface {
    shared: Arc<SharedSurface>,
    subsurface: VideoSubsurface,
    target: Arc<RenderTarget>,
}

impl WaylandVideoSurface {
    pub(crate) fn connect(window: &Window, target: Arc<RenderTarget>) -> Result<Self, String> {
        let (display, window_surface) = wayland_handles(window)?;
        // SAFETY: GPUI owns the Wayland display for the whole application lifetime; the
        // wrapping connection is kept in ManuallyDrop so it never closes that display.
        let backend = unsafe { Backend::from_foreign_display(display.as_ptr().cast()) };
        let connection = Connection::from_backend(backend);
        let (globals, queue) = registry_queue_init::<SurfaceEvents>(&connection)
            .map_err(|error| format!("could not list Wayland globals: {error}"))?;
        let qh = queue.handle();
        let compositor: WlCompositor = globals
            .bind(&qh, 1..=4, ())
            .map_err(|error| format!("compositor has no wl_compositor: {error}"))?;
        let subcompositor: WlSubcompositor = globals
            .bind(&qh, 1..=1, ())
            .map_err(|error| format!("compositor has no wl_subcompositor: {error}"))?;
        let viewporter: WpViewporter = globals
            .bind(&qh, 1..=1, ())
            .map_err(|error| format!("compositor has no wp_viewporter: {error}"))?;
        let surface = compositor.create_surface(&qh, ());
        let viewport = viewporter.get_viewport(&surface, &qh, ());
        viewporter.destroy();
        let input = compositor.create_region(&qh, ());
        surface.set_input_region(Some(&input));
        input.destroy();
        surface.commit();
        let shared = Arc::new(SharedSurface {
            connection: ManuallyDrop::new(connection),
            surface,
            viewport,
            commits: Mutex::new(()),
        });
        let subsurface = VideoSubsurface {
            shared: Arc::clone(&shared),
            queue: RefCell::new(queue),
            qh,
            compositor,
            subcompositor,
            parent: RefCell::new(None),
            role: RefCell::new(None),
            wanted: Cell::new(None),
            position: Cell::new(None),
            destination: Cell::new(None),
            visible: Cell::new(false),
        };
        subsurface.attach(window_surface)?;
        Ok(Self {
            shared,
            subsurface,
            target,
        })
    }

    pub(crate) fn render_target(&self) -> Arc<SharedSurface> {
        Arc::clone(&self.shared)
    }

    pub(crate) fn place(&self, window: &Window, bounds: Bounds<Pixels>) -> bool {
        let Ok((_, window_surface)) = wayland_handles(window) else {
            tracing::debug!("wayland video placement skipped: window has no Wayland surface");
            return false;
        };
        if let Err(error) = self.subsurface.attach(window_surface) {
            tracing::warn!(%error, "could not attach wayland video subsurface to window");
            return false;
        }
        let left = f64::from(bounds.origin.x.as_f32());
        let top = f64::from(bounds.origin.y.as_f32());
        let width = f64::from(bounds.size.width.as_f32());
        let height = f64::from(bounds.size.height.as_f32());
        if !self.subsurface.place(left, top, width, height) {
            return false;
        }
        if let Ok(size) = RenderTargetSize::from_logical_area(
            bounds.size.width.as_f32(),
            bounds.size.height.as_f32(),
            window.scale_factor(),
        ) {
            self.target.request(size);
        }
        true
    }

    pub(crate) fn set_visible(&self, visible: bool) {
        self.subsurface.set_visible(visible);
    }
}

fn wayland_handles(window: &Window) -> Result<(NonNull<c_void>, NonNull<c_void>), String> {
    let surface = match HasWindowHandle::window_handle(window).map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Wayland(handle)) => handle.surface,
        Ok(RawWindowHandle::Xlib(_) | RawWindowHandle::Xcb(_)) => {
            return Err("window is on X11 rather than Wayland".to_string());
        }
        Ok(_) => return Err("window is not a Wayland surface".to_string()),
        Err(error) => return Err(format!("window has no raw handle: {error}")),
    };
    let display = match HasDisplayHandle::display_handle(window).map(|handle| handle.as_raw()) {
        Ok(RawDisplayHandle::Wayland(handle)) => handle.display,
        Ok(_) => return Err("window is not on a Wayland display".to_string()),
        Err(error) => return Err(format!("window has no display handle: {error}")),
    };
    Ok((display, surface))
}

pub(crate) fn window_is_wayland(window: &Window) -> bool {
    wayland_handles(window).is_ok()
}

#[cfg(test)]
mod tests {
    use super::{SurfaceRect, covering};

    #[test]
    fn covering_expands_fractional_rectangles_to_whole_pixels() {
        assert_eq!(
            covering(0.0, 0.0, 1280.0, 720.0),
            Some(SurfaceRect {
                x: 0,
                y: 0,
                width: 1280,
                height: 720,
            })
        );
        assert_eq!(
            covering(10.5, 20.25, 100.25, 50.5),
            Some(SurfaceRect {
                x: 10,
                y: 20,
                width: 101,
                height: 51,
            })
        );
        assert_eq!(
            covering(-0.5, -0.5, 1.0, 1.0),
            Some(SurfaceRect {
                x: -1,
                y: -1,
                width: 2,
                height: 2,
            })
        );
    }

    #[test]
    fn covering_rejects_empty_and_unrepresentable_rectangles() {
        assert_eq!(covering(0.0, 0.0, 0.0, 10.0), None);
        assert_eq!(covering(0.0, 0.0, 10.0, -1.0), None);
        assert_eq!(covering(f64::NAN, 0.0, 10.0, 10.0), None);
        assert_eq!(covering(0.0, 0.0, f64::INFINITY, 10.0), None);
        assert_eq!(covering(f64::from(i32::MAX), 0.0, 10.0, 10.0), None);
    }
}
