use std::ffi::{c_char, c_int, c_void};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use libloading::Library;

use super::ffi::{MpvEvent, MpvHandle, MpvNode, MpvRenderContext, MpvRenderParam, RenderUpdateFn};

type MpvCreate = unsafe extern "C" fn() -> *mut MpvHandle;
type MpvInitialize = unsafe extern "C" fn(*mut MpvHandle) -> c_int;
type MpvTerminateDestroy = unsafe extern "C" fn(*mut MpvHandle);
type MpvSetOptionString =
    unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int;
type MpvSetProperty =
    unsafe extern "C" fn(*mut MpvHandle, *const c_char, c_int, *mut c_void) -> c_int;
type MpvSetPropertyString =
    unsafe extern "C" fn(*mut MpvHandle, *const c_char, *const c_char) -> c_int;
type MpvGetProperty =
    unsafe extern "C" fn(*mut MpvHandle, *const c_char, c_int, *mut c_void) -> c_int;
type MpvGetPropertyString = unsafe extern "C" fn(*mut MpvHandle, *const c_char) -> *mut c_char;
type MpvObserveProperty = unsafe extern "C" fn(*mut MpvHandle, u64, *const c_char, c_int) -> c_int;
type MpvCommand = unsafe extern "C" fn(*mut MpvHandle, *const *const c_char) -> c_int;
type MpvWaitEvent = unsafe extern "C" fn(*mut MpvHandle, f64) -> *const MpvEvent;
type MpvRequestLogMessages = unsafe extern "C" fn(*mut MpvHandle, *const c_char) -> c_int;
type MpvFree = unsafe extern "C" fn(*mut c_void);
type MpvFreeNodeContents = unsafe extern "C" fn(*mut MpvNode);
type MpvErrorString = unsafe extern "C" fn(c_int) -> *const c_char;
type MpvRenderContextCreate =
    unsafe extern "C" fn(*mut *mut MpvRenderContext, *mut MpvHandle, *mut MpvRenderParam) -> c_int;
type MpvRenderContextSetUpdateCallback =
    unsafe extern "C" fn(*mut MpvRenderContext, Option<RenderUpdateFn>, *mut c_void);
type MpvRenderContextUpdate = unsafe extern "C" fn(*mut MpvRenderContext) -> u64;
type MpvRenderContextGetInfo = unsafe extern "C" fn(*mut MpvRenderContext, MpvRenderParam) -> c_int;
type MpvRenderContextRender =
    unsafe extern "C" fn(*mut MpvRenderContext, *mut MpvRenderParam) -> c_int;
type MpvRenderContextFree = unsafe extern "C" fn(*mut MpvRenderContext);

pub(crate) struct MpvLibrary {
    _library: Library,
    pub(super) mpv_create: MpvCreate,
    pub(super) mpv_initialize: MpvInitialize,
    pub(super) mpv_terminate_destroy: MpvTerminateDestroy,
    pub(super) mpv_set_option_string: MpvSetOptionString,
    pub(super) mpv_set_property: MpvSetProperty,
    pub(super) mpv_set_property_string: MpvSetPropertyString,
    pub(super) mpv_get_property: MpvGetProperty,
    pub(super) mpv_get_property_string: MpvGetPropertyString,
    pub(super) mpv_observe_property: MpvObserveProperty,
    pub(super) mpv_command: MpvCommand,
    pub(super) mpv_wait_event: MpvWaitEvent,
    pub(super) mpv_request_log_messages: MpvRequestLogMessages,
    pub(super) mpv_free: MpvFree,
    pub(super) mpv_free_node_contents: MpvFreeNodeContents,
    pub(super) mpv_error_string: MpvErrorString,
    pub(super) mpv_render_context_create: MpvRenderContextCreate,
    pub(super) mpv_render_context_set_update_callback: MpvRenderContextSetUpdateCallback,
    pub(super) mpv_render_context_update: MpvRenderContextUpdate,
    pub(super) mpv_render_context_get_info: MpvRenderContextGetInfo,
    pub(super) mpv_render_context_render: MpvRenderContextRender,
    pub(super) mpv_render_context_free: MpvRenderContextFree,
}

impl MpvLibrary {
    pub(crate) fn get() -> Result<&'static Self, String> {
        static LOADED: OnceLock<Result<MpvLibrary, String>> = OnceLock::new();
        LOADED
            .get_or_init(Self::load)
            .as_ref()
            .map_err(Clone::clone)
    }

    fn load() -> Result<Self, String> {
        let candidates = crate::services::system::mpv_library::current_candidates();
        Self::load_paths(&candidates, open_platform_library)
    }

    pub(crate) fn load_paths(
        candidates: &[PathBuf],
        mut open: impl FnMut(&Path) -> Result<Library, String>,
    ) -> Result<Self, String> {
        if candidates.is_empty() {
            return Err(
                "no libmpv library candidates are configured for this platform".to_string(),
            );
        }
        let mut failures = Vec::with_capacity(candidates.len());
        for candidate in candidates {
            match open(candidate) {
                Ok(library) => match Self::from_library(library) {
                    Ok(loaded) => return Ok(loaded),
                    Err(error) => failures.push(format!("{}: {error}", candidate.display())),
                },
                Err(error) => failures.push(format!("{}: {error}", candidate.display())),
            }
        }
        Err(format!("could not load libmpv: {}", failures.join("; ")))
    }

    fn from_library(library: Library) -> Result<Self, String> {
        Ok(Self {
            mpv_create: load_symbol(&library, b"mpv_create\0")?,
            mpv_initialize: load_symbol(&library, b"mpv_initialize\0")?,
            mpv_terminate_destroy: load_symbol(&library, b"mpv_terminate_destroy\0")?,
            mpv_set_option_string: load_symbol(&library, b"mpv_set_option_string\0")?,
            mpv_set_property: load_symbol(&library, b"mpv_set_property\0")?,
            mpv_set_property_string: load_symbol(&library, b"mpv_set_property_string\0")?,
            mpv_get_property: load_symbol(&library, b"mpv_get_property\0")?,
            mpv_get_property_string: load_symbol(&library, b"mpv_get_property_string\0")?,
            mpv_observe_property: load_symbol(&library, b"mpv_observe_property\0")?,
            mpv_command: load_symbol(&library, b"mpv_command\0")?,
            mpv_wait_event: load_symbol(&library, b"mpv_wait_event\0")?,
            mpv_request_log_messages: load_symbol(&library, b"mpv_request_log_messages\0")?,
            mpv_free: load_symbol(&library, b"mpv_free\0")?,
            mpv_free_node_contents: load_symbol(&library, b"mpv_free_node_contents\0")?,
            mpv_error_string: load_symbol(&library, b"mpv_error_string\0")?,
            mpv_render_context_create: load_symbol(&library, b"mpv_render_context_create\0")?,
            mpv_render_context_set_update_callback: load_symbol(
                &library,
                b"mpv_render_context_set_update_callback\0",
            )?,
            mpv_render_context_update: load_symbol(&library, b"mpv_render_context_update\0")?,
            mpv_render_context_get_info: load_symbol(&library, b"mpv_render_context_get_info\0")?,
            mpv_render_context_render: load_symbol(&library, b"mpv_render_context_render\0")?,
            mpv_render_context_free: load_symbol(&library, b"mpv_render_context_free\0")?,
            _library: library,
        })
    }

    pub(crate) fn availability() -> Result<(), String> {
        Self::get().map(|_| ())
    }
}

impl std::fmt::Debug for MpvLibrary {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("MpvLibrary").finish_non_exhaustive()
    }
}

#[expect(
    unsafe_code,
    reason = "libloading constructs a dynamic library from a fixed, trusted libmpv path supplied by the platform candidate list"
)]
fn open_platform_library(path: &Path) -> Result<Library, String> {
    // SAFETY: `path` comes only from `current_candidates`, which names bundled or system
    // libmpv builds; the loaded library stays resident in the returned table for process life.
    unsafe { Library::new(path) }.map_err(|error| error.to_string())
}

#[expect(
    unsafe_code,
    reason = "libloading symbol resolution returns a typed function pointer only when the requested libmpv symbol exists"
)]
fn load_symbol<T: Copy>(library: &Library, name: &[u8]) -> Result<T, String> {
    // SAFETY: each caller names a libmpv C entry point with the matching function pointer type;
    // the loaded library remains resident for the lifetime of the table.
    let symbol = unsafe { library.get::<T>(name) }.map_err(|error| {
        format!(
            "missing libmpv symbol {}: {error}",
            String::from_utf8_lossy(name)
        )
    })?;
    Ok(*symbol)
}
