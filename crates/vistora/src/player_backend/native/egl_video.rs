#![expect(
    unsafe_code,
    reason = "EGL and libwayland-egl are loaded at runtime for the render thread's OpenGL video context; every call crosses a C ABI boundary"
)]

use std::cell::Cell;
use std::ffi::{c_char, c_int, c_void};
use std::ptr;
use std::sync::OnceLock;

use libloading::Library;

use super::wayland_video::SharedSurface;

type EglDisplay = *mut c_void;
type EglConfig = *mut c_void;
type EglContext = *mut c_void;
type EglSurface = *mut c_void;

const EGL_TRUE: u32 = 1;
const EGL_NONE: i32 = 0x3038;
const EGL_ALPHA_SIZE: i32 = 0x3021;
const EGL_BLUE_SIZE: i32 = 0x3022;
const EGL_GREEN_SIZE: i32 = 0x3023;
const EGL_RED_SIZE: i32 = 0x3024;
const EGL_SURFACE_TYPE: i32 = 0x3033;
const EGL_RENDERABLE_TYPE: i32 = 0x3040;
const EGL_WINDOW_BIT: i32 = 0x0004;
const EGL_OPENGL_ES2_BIT: i32 = 0x0004;
const EGL_OPENGL_BIT: i32 = 0x0008;
const EGL_OPENGL_ES3_BIT: i32 = 0x0040;
const EGL_OPENGL_ES_API: u32 = 0x30A0;
const EGL_OPENGL_API: u32 = 0x30A2;
const EGL_CONTEXT_MAJOR_VERSION: i32 = 0x3098;
const EGL_CONTEXT_MINOR_VERSION: i32 = 0x30FB;
const EGL_CONTEXT_OPENGL_PROFILE_MASK: i32 = 0x30FD;
const EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT: i32 = 0x0001;
const EGL_PLATFORM_WAYLAND: u32 = 0x31D8;

type GetProcAddress = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type GetPlatformDisplay = unsafe extern "C" fn(u32, *mut c_void, *const isize) -> EglDisplay;
type GetDisplay = unsafe extern "C" fn(*mut c_void) -> EglDisplay;
type Initialize = unsafe extern "C" fn(EglDisplay, *mut c_int, *mut c_int) -> u32;
type BindApi = unsafe extern "C" fn(u32) -> u32;
type ChooseConfig =
    unsafe extern "C" fn(EglDisplay, *const c_int, *mut EglConfig, c_int, *mut c_int) -> u32;
type GetConfigAttrib = unsafe extern "C" fn(EglDisplay, EglConfig, c_int, *mut c_int) -> u32;
type CreateContext =
    unsafe extern "C" fn(EglDisplay, EglConfig, EglContext, *const c_int) -> EglContext;
type CreateWindowSurface =
    unsafe extern "C" fn(EglDisplay, EglConfig, *mut c_void, *const c_int) -> EglSurface;
type MakeCurrent = unsafe extern "C" fn(EglDisplay, EglSurface, EglSurface, EglContext) -> u32;
type SwapInterval = unsafe extern "C" fn(EglDisplay, c_int) -> u32;
type SwapBuffers = unsafe extern "C" fn(EglDisplay, EglSurface) -> u32;
type DestroySurface = unsafe extern "C" fn(EglDisplay, EglSurface) -> u32;
type DestroyContext = unsafe extern "C" fn(EglDisplay, EglContext) -> u32;
type GetError = unsafe extern "C" fn() -> c_int;
type WindowCreate = unsafe extern "C" fn(*mut c_void, c_int, c_int) -> *mut c_void;
type WindowResize = unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int, c_int);
type WindowDestroy = unsafe extern "C" fn(*mut c_void);

struct Libraries {
    _egl: Library,
    _wayland_egl: Library,
    get_proc_address: GetProcAddress,
    get_platform_display: Option<GetPlatformDisplay>,
    get_display: GetDisplay,
    initialize: Initialize,
    bind_api: BindApi,
    choose_config: ChooseConfig,
    get_config_attrib: GetConfigAttrib,
    create_context: CreateContext,
    create_window_surface: CreateWindowSurface,
    make_current: MakeCurrent,
    swap_interval: SwapInterval,
    swap_buffers: SwapBuffers,
    destroy_surface: DestroySurface,
    destroy_context: DestroyContext,
    get_error: GetError,
    window_create: WindowCreate,
    window_resize: WindowResize,
    window_destroy: WindowDestroy,
}

fn load_symbol<T: Copy>(library: &Library, name: &[u8]) -> Result<T, String> {
    // SAFETY: callers name C entry points with the function pointer types declared above;
    // both loaded libraries remain resident for the process lifetime.
    let symbol = unsafe { library.get::<T>(name) }.map_err(|error| {
        format!(
            "missing EGL symbol {}: {error}",
            String::from_utf8_lossy(name)
        )
    })?;
    Ok(*symbol)
}

impl Libraries {
    fn get() -> Result<&'static Self, String> {
        static LOADED: OnceLock<Result<Libraries, String>> = OnceLock::new();
        LOADED
            .get_or_init(Self::load)
            .as_ref()
            .map_err(Clone::clone)
    }

    fn load() -> Result<Self, String> {
        Self::load_using(|name| {
            // SAFETY: loading the system EGL and libwayland-egl libraries; the Libraries
            // value resolved from them stays alive once.
            unsafe { Library::new(name) }.map_err(|error| error.to_string())
        })
    }

    fn load_using(mut open: impl FnMut(&str) -> Result<Library, String>) -> Result<Self, String> {
        let egl_name = "libEGL.so.1";
        let egl = open(egl_name).map_err(|error| format!("{egl_name} is unavailable: {error}"))?;
        let wayland_egl_name = "libwayland-egl.so.1";
        let wayland_egl = open(wayland_egl_name)
            .map_err(|error| format!("{wayland_egl_name} is unavailable: {error}"))?;
        // SAFETY: eglGetPlatformDisplay may be absent from older EGL implementations.
        let get_platform_display =
            unsafe { egl.get::<GetPlatformDisplay>(b"eglGetPlatformDisplay\0") }
                .ok()
                .map(|symbol| *symbol);
        Ok(Self {
            get_proc_address: load_symbol(&egl, b"eglGetProcAddress\0")?,
            get_platform_display,
            get_display: load_symbol(&egl, b"eglGetDisplay\0")?,
            initialize: load_symbol(&egl, b"eglInitialize\0")?,
            bind_api: load_symbol(&egl, b"eglBindAPI\0")?,
            choose_config: load_symbol(&egl, b"eglChooseConfig\0")?,
            get_config_attrib: load_symbol(&egl, b"eglGetConfigAttrib\0")?,
            create_context: load_symbol(&egl, b"eglCreateContext\0")?,
            create_window_surface: load_symbol(&egl, b"eglCreateWindowSurface\0")?,
            make_current: load_symbol(&egl, b"eglMakeCurrent\0")?,
            swap_interval: load_symbol(&egl, b"eglSwapInterval\0")?,
            swap_buffers: load_symbol(&egl, b"eglSwapBuffers\0")?,
            destroy_surface: load_symbol(&egl, b"eglDestroySurface\0")?,
            destroy_context: load_symbol(&egl, b"eglDestroyContext\0")?,
            get_error: load_symbol(&egl, b"eglGetError\0")?,
            window_create: load_symbol(&wayland_egl, b"wl_egl_window_create\0")?,
            window_resize: load_symbol(&wayland_egl, b"wl_egl_window_resize\0")?,
            window_destroy: load_symbol(&wayland_egl, b"wl_egl_window_destroy\0")?,
            _egl: egl,
            _wayland_egl: wayland_egl,
        })
    }

    fn error(&self) -> String {
        // SAFETY: eglGetError takes no arguments and reads this thread's EGL state.
        format!("EGL error {:#x}", unsafe { (self.get_error)() })
    }
}

pub(crate) extern "C" fn proc_address(_context: *mut c_void, name: *const c_char) -> *mut c_void {
    if name.is_null() {
        return ptr::null_mut();
    }
    let Ok(libraries) = Libraries::get() else {
        return ptr::null_mut();
    };
    // SAFETY: libmpv passes a NUL-terminated GL entry point name and expects EGL's
    // eglGetProcAddress result for this thread's current context.
    unsafe { (libraries.get_proc_address)(name) }
}

#[derive(Default)]
struct SwapFailure {
    logged: Cell<bool>,
}

impl SwapFailure {
    const fn should_warn(&self, swapped: u32) -> bool {
        swapped != EGL_TRUE && !self.logged.replace(true)
    }
}

pub(crate) struct EglPresenter {
    libraries: &'static Libraries,
    display: EglDisplay,
    context: EglContext,
    surface: EglSurface,
    window: *mut c_void,
    size: (u32, u32),
    swap_failure: SwapFailure,
}

impl EglPresenter {
    pub(crate) fn new(layer: &SharedSurface) -> Result<Self, String> {
        let libraries = Libraries::get()?;
        let native_display = layer.display_ptr();
        // SAFETY: native_display is GPUI's live Wayland wl_display pointer.
        let display = unsafe {
            libraries.get_platform_display.map_or_else(
                || (libraries.get_display)(native_display),
                |get| {
                    let display = get(EGL_PLATFORM_WAYLAND, native_display, ptr::null());
                    if display.is_null() {
                        (libraries.get_display)(native_display)
                    } else {
                        display
                    }
                },
            )
        };
        if display.is_null() {
            return Err("EGL has no display for the Wayland display".to_string());
        }
        let (mut major, mut minor) = (0, 0);
        // SAFETY: display came from EGL and both version outputs are valid for this call.
        let initialized =
            unsafe { (libraries.initialize)(display, &raw mut major, &raw mut minor) };
        if initialized != EGL_TRUE {
            return Err(format!("EGL initialization failed ({})", libraries.error()));
        }
        let mut presenter = Self {
            libraries,
            display,
            context: ptr::null_mut(),
            surface: ptr::null_mut(),
            window: ptr::null_mut(),
            size: (1, 1),
            swap_failure: SwapFailure::default(),
        };
        let (config, context, api) = presenter.create_context()?;
        presenter.context = context;
        // SAFETY: the video surface is live and EGL windows start at least 1x1.
        let window = unsafe { (libraries.window_create)(layer.surface_ptr(), 1, 1) };
        if window.is_null() {
            return Err("could not create an EGL window for the video surface".to_string());
        }
        presenter.window = window;
        // SAFETY: display, config, and the wl_egl_window are live.
        presenter.surface =
            unsafe { (libraries.create_window_surface)(display, config, window, ptr::null()) };
        if presenter.surface.is_null() {
            return Err(format!(
                "could not create the EGL video surface ({})",
                libraries.error()
            ));
        }
        // SAFETY: surface and context were created on this thread and are live.
        let current = unsafe {
            (libraries.make_current)(
                display,
                presenter.surface,
                presenter.surface,
                presenter.context,
            )
        };
        if current != EGL_TRUE {
            return Err(format!(
                "could not make the EGL video context current ({})",
                libraries.error()
            ));
        }
        // SAFETY: the display and context are initialized; mpv paces frames itself and the
        // subsurface uses desynchronized commits, so swaps must not wait for vsync.
        unsafe {
            (libraries.swap_interval)(display, 0);
        }
        tracing::info!(egl = %format!("{major}.{minor}"), api, "native video EGL ready");
        Ok(presenter)
    }

    fn create_context(&self) -> Result<(EglConfig, EglContext, &'static str), String> {
        let core = [
            EGL_CONTEXT_MAJOR_VERSION,
            3,
            EGL_CONTEXT_MINOR_VERSION,
            2,
            EGL_CONTEXT_OPENGL_PROFILE_MASK,
            EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT,
            EGL_NONE,
        ];
        let choices: [(&'static str, u32, i32, &[i32]); 4] = [
            ("OpenGL 3.2 core", EGL_OPENGL_API, EGL_OPENGL_BIT, &core),
            ("OpenGL", EGL_OPENGL_API, EGL_OPENGL_BIT, &[EGL_NONE]),
            (
                "OpenGL ES 3",
                EGL_OPENGL_ES_API,
                EGL_OPENGL_ES3_BIT,
                &[EGL_CONTEXT_MAJOR_VERSION, 3, EGL_NONE],
            ),
            (
                "OpenGL ES 2",
                EGL_OPENGL_ES_API,
                EGL_OPENGL_ES2_BIT,
                &[EGL_CONTEXT_MAJOR_VERSION, 2, EGL_NONE],
            ),
        ];
        let libraries = self.libraries;
        for (api_name, api, renderable, attributes) in choices {
            // SAFETY: binds this thread's EGL API selection for the context below.
            if unsafe { (libraries.bind_api)(api) } != EGL_TRUE {
                continue;
            }
            let Some(config) = self.choose_config(renderable) else {
                continue;
            };
            // SAFETY: self.display is initialized and config belongs to it; attributes are
            // NUL terminated with EGL_NONE.
            let context = unsafe {
                (libraries.create_context)(
                    self.display,
                    config,
                    ptr::null_mut(),
                    attributes.as_ptr(),
                )
            };
            if !context.is_null() {
                return Ok((config, context, api_name));
            }
        }
        Err(format!(
            "no OpenGL or OpenGL ES context for video ({})",
            libraries.error()
        ))
    }

    fn choose_config(&self, renderable: i32) -> Option<EglConfig> {
        let attributes = [
            EGL_SURFACE_TYPE,
            EGL_WINDOW_BIT,
            EGL_RENDERABLE_TYPE,
            renderable,
            EGL_RED_SIZE,
            8,
            EGL_GREEN_SIZE,
            8,
            EGL_BLUE_SIZE,
            8,
            EGL_NONE,
        ];
        let mut configs = [ptr::null_mut(); 64];
        let mut count = 0;
        // SAFETY: attributes end at EGL_NONE and configs holds 64 slots for the count.
        let chosen = unsafe {
            (self.libraries.choose_config)(
                self.display,
                attributes.as_ptr(),
                configs.as_mut_ptr(),
                c_int::try_from(configs.len()).ok()?,
                &raw mut count,
            )
        };
        let configs = configs.get(..usize::try_from(count).ok()?)?;
        if chosen != EGL_TRUE || configs.is_empty() {
            return None;
        }
        let attribute = |config: EglConfig, name: i32| {
            let mut value = -1;
            // SAFETY: config belongs to self.display and value is a valid output pointer.
            unsafe {
                (self.libraries.get_config_attrib)(self.display, config, name, &raw mut value);
            }
            value
        };
        let eight_bit_rgb = |config: EglConfig| {
            [EGL_RED_SIZE, EGL_GREEN_SIZE, EGL_BLUE_SIZE]
                .into_iter()
                .all(|name| attribute(config, name) == 8)
        };
        configs
            .iter()
            .copied()
            .find(|&config| eight_bit_rgb(config) && attribute(config, EGL_ALPHA_SIZE) == 0)
            .or_else(|| {
                configs
                    .iter()
                    .copied()
                    .find(|&config| eight_bit_rgb(config))
            })
            .or(configs.first().copied())
    }

    pub(crate) fn begin(&mut self, width: u32, height: u32) -> Result<(), String> {
        if self.size == (width, height) {
            return Ok(());
        }
        let width_i32 =
            c_int::try_from(width).map_err(|_| format!("invalid EGL video width {width}"))?;
        let height_i32 =
            c_int::try_from(height).map_err(|_| format!("invalid EGL video height {height}"))?;
        if width_i32 <= 0 || height_i32 <= 0 {
            return Err(format!("invalid EGL video size {width}x{height}"));
        }
        // SAFETY: the EGL window is live and EGL applies the new buffer size.
        unsafe {
            (self.libraries.window_resize)(self.window, width_i32, height_i32, 0, 0);
        }
        self.size = (width, height);
        Ok(())
    }

    /// Presents the rendered frame and returns whether the swap succeeded.
    pub(crate) fn present(&self, layer: &SharedSurface) -> bool {
        let _commit = layer.lock_surface();
        // SAFETY: this thread has the EGL context current and owns the window surface.
        let swapped = unsafe { (self.libraries.swap_buffers)(self.display, self.surface) };
        if self.swap_failure.should_warn(swapped) {
            tracing::warn!(
                error = %self.libraries.error(),
                "native video EGL swap failed"
            );
        }
        swapped == EGL_TRUE
    }
}

impl Drop for EglPresenter {
    fn drop(&mut self) {
        let libraries = self.libraries;
        // SAFETY: surface, context, and window were created on this thread; destroy them
        // while the context is cleared and before dropping the EGL window.
        unsafe {
            (libraries.make_current)(
                self.display,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            );
            if !self.surface.is_null() {
                (libraries.destroy_surface)(self.display, self.surface);
            }
            if !self.context.is_null() {
                (libraries.destroy_context)(self.display, self.context);
            }
            if !self.window.is_null() {
                (libraries.window_destroy)(self.window);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_egl_libraries_report_the_unavailable_library() {
        let error = Libraries::load_using(|name| Err(format!("{name} not found")))
            .err()
            .expect("missing libEGL must fail");
        assert_eq!(error, "libEGL.so.1 is unavailable: libEGL.so.1 not found");

        let error = Libraries::load_using(|name| {
            if name == "libEGL.so.1" {
                let library: Library = libloading::os::unix::Library::this().into();
                Ok(library)
            } else {
                Err(format!("{name} not found"))
            }
        })
        .err()
        .expect("missing libwayland-egl must fail");
        assert_eq!(
            error,
            "libwayland-egl.so.1 is unavailable: libwayland-egl.so.1 not found"
        );
    }

    #[test]
    fn swap_failure_warns_once_without_resetting_on_success() {
        let failure = SwapFailure::default();
        assert!(!failure.should_warn(EGL_TRUE));
        assert!(failure.should_warn(0));
        assert!(!failure.should_warn(0));
        assert!(!failure.should_warn(EGL_TRUE));
        assert!(!failure.should_warn(0));
    }
}
