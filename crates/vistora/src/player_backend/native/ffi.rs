use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr::{self, NonNull};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use super::library::MpvLibrary;

pub(crate) const MPV_ERROR_AO_INIT_FAILED: c_int = -14;
pub(crate) const MPV_ERROR_VO_INIT_FAILED: c_int = -15;

const MPV_FORMAT_STRING: c_int = 1;
const MPV_FORMAT_FLAG: c_int = 3;
const MPV_FORMAT_INT64: c_int = 4;
const MPV_FORMAT_DOUBLE: c_int = 5;
const MPV_FORMAT_NODE: c_int = 6;
const MPV_FORMAT_NODE_ARRAY: c_int = 7;
const MPV_FORMAT_NODE_MAP: c_int = 8;

const MPV_EVENT_NONE: c_int = 0;
const MPV_EVENT_SHUTDOWN: c_int = 1;
const MPV_EVENT_LOG_MESSAGE: c_int = 2;
const MPV_EVENT_END_FILE: c_int = 7;
const MPV_EVENT_FILE_LOADED: c_int = 8;
const MPV_EVENT_PLAYBACK_RESTART: c_int = 21;
const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;

const MPV_RENDER_PARAM_API_TYPE: c_int = 1;
#[cfg(target_os = "linux")]
const MPV_RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
#[cfg(target_os = "linux")]
const MPV_RENDER_PARAM_OPENGL_FBO: c_int = 3;
#[cfg(target_os = "linux")]
const MPV_RENDER_PARAM_FLIP_Y: c_int = 4;
#[cfg(target_os = "linux")]
const MPV_RENDER_PARAM_WL_DISPLAY: c_int = 9;
const MPV_RENDER_PARAM_NEXT_FRAME_INFO: c_int = 11;
const MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME: c_int = 12;
const MPV_RENDER_PARAM_SW_SIZE: c_int = 17;
const MPV_RENDER_PARAM_SW_FORMAT: c_int = 18;
const MPV_RENDER_PARAM_SW_STRIDE: c_int = 19;
const MPV_RENDER_PARAM_SW_POINTER: c_int = 20;
const MPV_RENDER_PARAM_INVALID: c_int = 0;

const MPV_RENDER_FRAME_INFO_PRESENT: u64 = 1 << 0;
const MPV_RENDER_FRAME_INFO_REDRAW: u64 = 1 << 1;
const MPV_RENDER_FRAME_INFO_REPEAT: u64 = 1 << 2;

const SW_ALIGNMENT: usize = 64;
const MAX_NODE_DEPTH: usize = 8;
const MAX_NODE_ITEMS: usize = 512;

#[repr(C)]
pub(super) struct MpvHandle {
    _private: [u8; 0],
}

#[repr(C)]
pub(super) struct MpvRenderContext {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct MpvRenderParam {
    type_: c_int,
    data: *mut c_void,
}

#[repr(C)]
struct MpvRenderFrameInfo {
    flags: u64,
    target_time: i64,
}

#[repr(C)]
pub(super) struct MpvEvent {
    event_id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *mut c_void,
}

#[repr(C)]
struct MpvEventLogMessage {
    prefix: *const c_char,
    level: *const c_char,
    text: *const c_char,
    log_level: c_int,
}

#[repr(C)]
struct MpvEventEndFile {
    reason: c_int,
    error: c_int,
    playlist_entry_id: i64,
    playlist_insert_id: i64,
    playlist_insert_num_entries: c_int,
}

#[repr(C)]
struct MpvEventProperty {
    name: *const c_char,
    format: c_int,
    data: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
union MpvNodeData {
    string: *mut c_char,
    flag: c_int,
    int64: i64,
    double_: f64,
    list: *mut MpvNodeList,
    byte_array: *mut c_void,
}

#[repr(C)]
pub(super) struct MpvNode {
    data: MpvNodeData,
    format: c_int,
}

#[repr(C)]
struct MpvNodeList {
    num: c_int,
    values: *mut MpvNode,
    keys: *mut *mut c_char,
}

pub(super) type RenderUpdateFn = extern "C" fn(*mut c_void);
#[cfg(target_os = "linux")]
pub(crate) type GlProcAddress = extern "C" fn(*mut c_void, *const c_char) -> *mut c_void;

#[cfg(target_os = "linux")]
#[repr(C)]
struct MpvGlInitParams {
    get_proc_address: GlProcAddress,
    get_proc_address_ctx: *mut c_void,
}

#[cfg(target_os = "linux")]
#[repr(C)]
struct MpvGlFbo {
    fbo: c_int,
    width: c_int,
    height: c_int,
    internal_format: c_int,
}

pub(crate) const fn render_update_frame_flag() -> u64 {
    1
}

#[cfg(test)]
pub(crate) const fn render_frame_info_present() -> u64 {
    1 << 0
}

#[cfg(test)]
pub(crate) const fn render_frame_info_redraw() -> u64 {
    1 << 1
}

#[cfg(test)]
pub(crate) const fn render_frame_info_repeat() -> u64 {
    1 << 2
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RenderFrameInfo {
    pub(crate) flags: u64,
}

impl RenderFrameInfo {
    pub(crate) const fn present(self) -> bool {
        self.flags & MPV_RENDER_FRAME_INFO_PRESENT != 0
    }

    pub(crate) const fn is_redraw(self) -> bool {
        self.flags & MPV_RENDER_FRAME_INFO_REDRAW != 0
    }

    pub(crate) const fn is_repeat(self) -> bool {
        self.flags & MPV_RENDER_FRAME_INFO_REPEAT != 0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum NodeValue {
    String(String),
    Flag(bool),
    Int(i64),
    Float(f64),
    Array(Vec<NodeValue>),
    Map(Vec<(String, NodeValue)>),
    None,
}

#[derive(Debug)]
pub(crate) enum Event {
    Log {
        level: String,
        prefix: String,
        text: String,
    },
    FileLoaded,
    EndFile {
        reason: i32,
        error: i32,
    },
    PlaybackRestart,
    PropertyChange {
        name: String,
        value: NodeValue,
    },
    Shutdown,
    Other {
        id: i32,
        error: i32,
    },
}

fn cstring(value: &str) -> Result<CString, String> {
    CString::new(value).map_err(|_| format!("string contains an interior NUL byte: {value:?}"))
}

#[expect(
    unsafe_code,
    reason = "reads the static error string returned by libmpv"
)]
pub(crate) fn error_string(code: c_int) -> String {
    let Ok(library) = MpvLibrary::get() else {
        return format!("unknown mpv error {code}");
    };
    // SAFETY: mpv_error_string returns a static NUL-terminated string for every code.
    let ptr = unsafe { (library.mpv_error_string)(code) };
    if ptr.is_null() {
        return format!("unknown mpv error {code}");
    }
    // SAFETY: ptr is a valid static NUL-terminated C string owned by libmpv.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

fn check(rc: c_int, what: &str) -> Result<(), String> {
    if rc < 0 {
        return Err(format!("{what} failed: {} (code {rc})", error_string(rc)));
    }
    Ok(())
}

#[expect(
    unsafe_code,
    reason = "reads a libmpv event string valid for the current event"
)]
fn event_string(ptr: *const c_char) -> String {
    if ptr.is_null() {
        return "<null>".to_string();
    }
    // SAFETY: libmpv event strings are NUL-terminated and valid until the next event call.
    unsafe { CStr::from_ptr(ptr) }
        .to_string_lossy()
        .into_owned()
}

#[derive(Debug)]
pub(crate) struct Mpv {
    raw: NonNull<MpvHandle>,
    library: &'static MpvLibrary,
}

impl Mpv {
    #[expect(unsafe_code, reason = "creates an owned libmpv core handle")]
    pub(crate) fn new() -> Result<Self, String> {
        let library = MpvLibrary::get()?;
        // SAFETY: library keeps libmpv loaded; mpv_create allocates a new independent core handle.
        let raw = unsafe { (library.mpv_create)() };
        let raw = NonNull::new(raw).ok_or_else(|| "mpv_create returned null".to_string())?;
        Ok(Self { raw, library })
    }

    #[expect(
        unsafe_code,
        reason = "initializes the owned uninitialized libmpv handle"
    )]
    pub(crate) fn initialize(&self) -> Result<(), String> {
        // SAFETY: self.raw is a live uninitialized handle owned by self.
        let rc = unsafe { (self.library.mpv_initialize)(self.raw.as_ptr()) };
        check(rc, "mpv_initialize")
    }

    pub(crate) fn handle_addr(&self) -> usize {
        self.raw.as_ptr().expose_provenance()
    }

    #[expect(
        unsafe_code,
        reason = "passes NUL-terminated strings to a live libmpv handle"
    )]
    pub(crate) fn set_option(&self, name: &str, value: &str) -> Result<(), String> {
        let name = cstring(name)?;
        let value = cstring(value)?;
        // SAFETY: self.raw is live and both strings are valid NUL-terminated C strings.
        let rc = unsafe {
            (self.library.mpv_set_option_string)(self.raw.as_ptr(), name.as_ptr(), value.as_ptr())
        };
        check(rc, &format!("set option {name:?}"))
    }

    #[expect(
        unsafe_code,
        reason = "passes NUL-terminated strings to a live libmpv handle"
    )]
    pub(crate) fn set_property_string(&self, name: &str, value: &str) -> Result<(), String> {
        let name = cstring(name)?;
        let value = cstring(value)?;
        // SAFETY: self.raw is live and name/value are valid NUL-terminated C strings.
        let rc = unsafe {
            (self.library.mpv_set_property_string)(self.raw.as_ptr(), name.as_ptr(), value.as_ptr())
        };
        check(rc, &format!("set property {name:?}"))
    }

    #[expect(
        unsafe_code,
        reason = "passes a valid flag pointer to a live libmpv handle"
    )]
    pub(crate) fn set_property_flag(&self, name: &str, value: bool) -> Result<(), String> {
        let name = cstring(name)?;
        let mut flag: c_int = i32::from(value);
        // SAFETY: self.raw is live and flag points to a valid c_int for MPV_FORMAT_FLAG.
        let rc = unsafe {
            (self.library.mpv_set_property)(
                self.raw.as_ptr(),
                name.as_ptr(),
                MPV_FORMAT_FLAG,
                ptr::from_mut(&mut flag).cast::<c_void>(),
            )
        };
        check(rc, &format!("set property {name:?}"))
    }

    #[expect(
        unsafe_code,
        reason = "passes a valid i64 pointer to a live libmpv handle"
    )]
    pub(crate) fn set_property_i64(&self, name: &str, value: i64) -> Result<(), String> {
        let name = cstring(name)?;
        let mut value = value;
        // SAFETY: self.raw is live and value points to a valid i64 for MPV_FORMAT_INT64.
        let rc = unsafe {
            (self.library.mpv_set_property)(
                self.raw.as_ptr(),
                name.as_ptr(),
                MPV_FORMAT_INT64,
                ptr::from_mut(&mut value).cast::<c_void>(),
            )
        };
        check(rc, &format!("set property {name:?}"))
    }

    #[expect(
        unsafe_code,
        reason = "passes a valid f64 pointer to a live libmpv handle"
    )]
    pub(crate) fn set_property_f64(&self, name: &str, value: f64) -> Result<(), String> {
        let name = cstring(name)?;
        let mut value = value;
        // SAFETY: self.raw is live and value points to a valid f64 for MPV_FORMAT_DOUBLE.
        let rc = unsafe {
            (self.library.mpv_set_property)(
                self.raw.as_ptr(),
                name.as_ptr(),
                MPV_FORMAT_DOUBLE,
                ptr::from_mut(&mut value).cast::<c_void>(),
            )
        };
        check(rc, &format!("set property {name:?}"))
    }

    #[expect(
        unsafe_code,
        reason = "reads and frees a libmpv-allocated property string"
    )]
    pub(crate) fn get_property_string(&self, name: &str) -> Option<String> {
        let name = cstring(name).ok()?;
        // SAFETY: self.raw is live and name is a valid NUL-terminated C string.
        let ptr =
            unsafe { (self.library.mpv_get_property_string)(self.raw.as_ptr(), name.as_ptr()) };
        if ptr.is_null() {
            return None;
        }
        // SAFETY: libmpv returns an owned NUL-terminated allocation until freed below.
        let value = unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned();
        // SAFETY: ptr came from mpv_get_property_string and is freed with mpv_free.
        unsafe { (self.library.mpv_free)(ptr.cast::<c_void>()) };
        Some(value)
    }

    #[expect(
        unsafe_code,
        reason = "passes a valid flag pointer to a live libmpv handle"
    )]
    pub(crate) fn get_property_flag(&self, name: &str) -> Option<bool> {
        let name = cstring(name).ok()?;
        let mut value: c_int = 0;
        // SAFETY: self.raw is live and value points to a valid c_int for MPV_FORMAT_FLAG.
        let rc = unsafe {
            (self.library.mpv_get_property)(
                self.raw.as_ptr(),
                name.as_ptr(),
                MPV_FORMAT_FLAG,
                ptr::from_mut(&mut value).cast::<c_void>(),
            )
        };
        (rc >= 0).then_some(value != 0)
    }

    #[expect(
        unsafe_code,
        reason = "reads and frees a libmpv node tree owned by the call"
    )]
    pub(crate) fn get_property_node(&self, name: &str) -> Option<NodeValue> {
        let name = cstring(name).ok()?;
        let mut node = MpvNode {
            data: MpvNodeData { int64: 0 },
            format: 0,
        };
        // SAFETY: self.raw is live and node points to a valid mpv_node for MPV_FORMAT_NODE.
        let rc = unsafe {
            (self.library.mpv_get_property)(
                self.raw.as_ptr(),
                name.as_ptr(),
                MPV_FORMAT_NODE,
                ptr::from_mut(&mut node).cast::<c_void>(),
            )
        };
        if rc < 0 {
            return None;
        }
        let value = node_to_value(&node);
        // SAFETY: mpv_get_property succeeded with MPV_FORMAT_NODE; its contents must be freed once.
        unsafe { (self.library.mpv_free_node_contents)(ptr::from_mut(&mut node)) };
        Some(value)
    }

    #[expect(
        unsafe_code,
        reason = "passes a NUL-terminated property name to a live libmpv handle"
    )]
    pub(crate) fn observe_property_node(
        &self,
        reply_userdata: u64,
        name: &str,
    ) -> Result<(), String> {
        let name = cstring(name)?;
        // SAFETY: self.raw is live and name is a valid NUL-terminated C string.
        let rc = unsafe {
            (self.library.mpv_observe_property)(
                self.raw.as_ptr(),
                reply_userdata,
                name.as_ptr(),
                MPV_FORMAT_NODE,
            )
        };
        check(rc, &format!("observe property {name:?}"))
    }

    #[expect(
        unsafe_code,
        reason = "passes a null-terminated argument array to a live libmpv handle"
    )]
    pub(crate) fn command(&self, args: &[&str]) -> Result<(), String> {
        if args.is_empty() {
            return Err("mpv_command requires at least one argument".to_string());
        }
        let args = args
            .iter()
            .map(|arg| cstring(arg))
            .collect::<Result<Vec<_>, _>>()?;
        let mut pointers: Vec<*const c_char> = args.iter().map(|arg| arg.as_ptr()).collect();
        pointers.push(ptr::null());
        // SAFETY: self.raw is live and pointers is a null-terminated array of valid C strings.
        let rc = unsafe { (self.library.mpv_command)(self.raw.as_ptr(), pointers.as_ptr()) };
        check(rc, "mpv_command")
    }

    #[expect(
        unsafe_code,
        reason = "passes a NUL-terminated log level to a live libmpv handle"
    )]
    pub(crate) fn request_log_messages(&self, level: &str) -> Result<(), String> {
        let level = cstring(level)?;
        // SAFETY: self.raw is live and level is a valid NUL-terminated C string.
        let rc =
            unsafe { (self.library.mpv_request_log_messages)(self.raw.as_ptr(), level.as_ptr()) };
        check(rc, "mpv_request_log_messages")
    }

    #[expect(
        unsafe_code,
        reason = "reads event payloads valid until the next libmpv wait call"
    )]
    pub(crate) fn next_event(&self, timeout: f64) -> Option<Event> {
        // SAFETY: self.raw is live and timeout is non-negative.
        let event_ptr = unsafe { (self.library.mpv_wait_event)(self.raw.as_ptr(), timeout) };
        if event_ptr.is_null() {
            return None;
        }
        // SAFETY: the event is valid until the next mpv_wait_event call on this handle.
        let event = unsafe { &*event_ptr };
        match event.event_id {
            MPV_EVENT_NONE => None,
            MPV_EVENT_LOG_MESSAGE => {
                if event.data.is_null() {
                    return Some(Event::Other {
                        id: event.event_id,
                        error: event.error,
                    });
                }
                // SAFETY: log events carry an mpv_event_log_message valid for this event.
                let message = unsafe { &*event.data.cast::<MpvEventLogMessage>() };
                Some(Event::Log {
                    level: event_string(message.level),
                    prefix: event_string(message.prefix),
                    text: event_string(message.text),
                })
            }
            MPV_EVENT_FILE_LOADED => Some(Event::FileLoaded),
            MPV_EVENT_END_FILE => {
                if event.data.is_null() {
                    return Some(Event::Other {
                        id: event.event_id,
                        error: event.error,
                    });
                }
                // SAFETY: end-file events carry an mpv_event_end_file valid for this event.
                let end = unsafe { &*event.data.cast::<MpvEventEndFile>() };
                Some(Event::EndFile {
                    reason: end.reason,
                    error: end.error,
                })
            }
            MPV_EVENT_PLAYBACK_RESTART => Some(Event::PlaybackRestart),
            MPV_EVENT_PROPERTY_CHANGE => {
                if event.data.is_null() {
                    return Some(Event::Other {
                        id: event.event_id,
                        error: event.error,
                    });
                }
                // SAFETY: property change events carry an mpv_event_property valid for this event.
                let property = unsafe { &*event.data.cast::<MpvEventProperty>() };
                Some(Event::PropertyChange {
                    name: event_string(property.name),
                    value: property_node_value(property.format, property.data),
                })
            }
            MPV_EVENT_SHUTDOWN => Some(Event::Shutdown),
            id => Some(Event::Other {
                id,
                error: event.error,
            }),
        }
    }
}

#[expect(
    unsafe_code,
    reason = "reads an mpv_node owned by the current property-change event"
)]
fn property_node_value(format: c_int, data: *mut c_void) -> NodeValue {
    if format != MPV_FORMAT_NODE || data.is_null() {
        return NodeValue::None;
    }
    // SAFETY: for MPV_FORMAT_NODE, data points to a valid mpv_node for this event.
    let node = unsafe { &*data.cast::<MpvNode>() };
    node_to_value(node)
}

impl Drop for Mpv {
    #[expect(
        unsafe_code,
        reason = "destroys the owned libmpv handle after its render context is gone"
    )]
    fn drop(&mut self) {
        // SAFETY: self.raw is an owned live libmpv handle and the render context is freed first.
        unsafe { (self.library.mpv_terminate_destroy)(self.raw.as_ptr()) };
    }
}

fn node_to_value(node: &MpvNode) -> NodeValue {
    node_to_value_at(node, 0)
}

#[expect(
    unsafe_code,
    reason = "reads union fields and child nodes of a libmpv node value"
)]
fn node_to_value_at(node: &MpvNode, depth: usize) -> NodeValue {
    if depth > MAX_NODE_DEPTH {
        return NodeValue::None;
    }
    match node.format {
        MPV_FORMAT_STRING => {
            // SAFETY: format is MPV_FORMAT_STRING, so the string union field is valid.
            let ptr = unsafe { node.data.string };
            if ptr.is_null() {
                return NodeValue::None;
            }
            // SAFETY: libmpv owns a NUL-terminated string until node contents are freed.
            NodeValue::String(
                unsafe { CStr::from_ptr(ptr) }
                    .to_string_lossy()
                    .into_owned(),
            )
        }
        MPV_FORMAT_FLAG => {
            // SAFETY: format is MPV_FORMAT_FLAG, so the flag union field is valid.
            NodeValue::Flag(unsafe { node.data.flag } != 0)
        }
        MPV_FORMAT_INT64 => {
            // SAFETY: format is MPV_FORMAT_INT64, so the int64 union field is valid.
            NodeValue::Int(unsafe { node.data.int64 })
        }
        MPV_FORMAT_DOUBLE => {
            // SAFETY: format is MPV_FORMAT_DOUBLE, so the double union field is valid.
            NodeValue::Float(unsafe { node.data.double_ })
        }
        MPV_FORMAT_NODE_ARRAY => node_array_value(node, depth),
        MPV_FORMAT_NODE_MAP => node_map_value(node, depth),
        _ => NodeValue::None,
    }
}

#[expect(
    unsafe_code,
    reason = "walks the bounded array slice owned by a libmpv node"
)]
fn node_array_value(node: &MpvNode, depth: usize) -> NodeValue {
    // SAFETY: format is MPV_FORMAT_NODE_ARRAY, so the list union field is valid.
    let list_ptr = unsafe { node.data.list };
    if list_ptr.is_null() {
        return NodeValue::Array(Vec::new());
    }
    // SAFETY: list_ptr points to a valid mpv_node_list owned by the node.
    let list = unsafe { &*list_ptr };
    let Ok(raw_count) = usize::try_from(list.num) else {
        return NodeValue::Array(Vec::new());
    };
    let count = raw_count.min(MAX_NODE_ITEMS);
    if count == 0 || list.values.is_null() {
        return NodeValue::Array(Vec::new());
    }
    let mut values = Vec::with_capacity(count);
    for index in 0..count {
        // SAFETY: values points to num entries and index < count <= num.
        let value = unsafe { &*list.values.add(index) };
        values.push(node_to_value_at(value, depth + 1));
    }
    NodeValue::Array(values)
}

#[expect(
    unsafe_code,
    reason = "walks the bounded map entries owned by a libmpv node"
)]
fn node_map_value(node: &MpvNode, depth: usize) -> NodeValue {
    // SAFETY: format is MPV_FORMAT_NODE_MAP, so the list union field is valid.
    let list_ptr = unsafe { node.data.list };
    if list_ptr.is_null() {
        return NodeValue::Map(Vec::new());
    }
    // SAFETY: list_ptr points to a valid mpv_node_list owned by the node.
    let list = unsafe { &*list_ptr };
    let Ok(raw_count) = usize::try_from(list.num) else {
        return NodeValue::Map(Vec::new());
    };
    let count = raw_count.min(MAX_NODE_ITEMS);
    if count == 0 || list.values.is_null() || list.keys.is_null() {
        return NodeValue::Map(Vec::new());
    }
    let mut entries = Vec::with_capacity(count);
    for index in 0..count {
        // SAFETY: keys and values arrays each have num entries and index < count <= num.
        let (key_ptr, value) = unsafe { (*list.keys.add(index), &*list.values.add(index)) };
        let key = if key_ptr.is_null() {
            String::new()
        } else {
            // SAFETY: map keys are NUL-terminated strings valid for the node lifetime.
            unsafe { CStr::from_ptr(key_ptr) }
                .to_string_lossy()
                .into_owned()
        };
        entries.push((key, node_to_value_at(value, depth + 1)));
    }
    NodeValue::Map(entries)
}

#[derive(Debug)]
pub(crate) struct RenderBuffer {
    bytes: Vec<u8>,
    offset: usize,
    len: usize,
}

impl RenderBuffer {
    pub(crate) fn new_zeroed(len: usize, align: usize) -> Result<Self, String> {
        if len == 0 {
            return Err("native render buffer size must be non-zero".to_string());
        }
        if align == 0 || !align.is_power_of_two() {
            return Err(format!("invalid native render buffer alignment {align}"));
        }
        let capacity = len
            .checked_add(align - 1)
            .ok_or_else(|| "native render buffer size overflow".to_string())?;
        let mut bytes = Vec::new();
        bytes.try_reserve_exact(capacity).map_err(|error| {
            format!("could not allocate native render buffer of {len} bytes: {error}")
        })?;
        bytes.resize(capacity, 0);
        let misalignment = bytes.as_ptr().addr() % align;
        let offset = if misalignment == 0 {
            0
        } else {
            align - misalignment
        };
        Ok(Self { bytes, offset, len })
    }

    pub(crate) fn as_mut_ptr(&mut self) -> *mut u8 {
        self.as_mut_slice().as_mut_ptr()
    }

    pub(crate) fn as_slice(&self) -> &[u8] {
        let end = self.offset + self.len;
        &self.bytes[self.offset..end]
    }

    pub(crate) fn as_mut_slice(&mut self) -> &mut [u8] {
        let end = self.offset + self.len;
        &mut self.bytes[self.offset..end]
    }

    pub(crate) const fn len(&self) -> usize {
        self.len
    }
}

pub(crate) struct UpdateWake {
    pending: Mutex<bool>,
    condvar: Condvar,
}

impl UpdateWake {
    pub(crate) const fn new() -> Self {
        Self {
            pending: Mutex::new(false),
            condvar: Condvar::new(),
        }
    }

    pub(crate) fn signal(&self) {
        let mut pending = self
            .pending
            .lock()
            .expect("native update wake mutex poisoned");
        *pending = true;
        drop(pending);
        self.condvar.notify_one();
    }

    #[expect(
        clippy::significant_drop_tightening,
        reason = "the pending flag and condvar wait must stay under one lock scope"
    )]
    pub(crate) fn wait_timeout(&self, timeout: Duration) {
        let mut pending = self
            .pending
            .lock()
            .expect("native update wake mutex poisoned");
        if *pending {
            *pending = false;
            drop(pending);
            return;
        }
        let (mut pending, _) = self
            .condvar
            .wait_timeout(pending, timeout)
            .expect("native update wake condvar poisoned");
        *pending = false;
        drop(pending);
    }
}

#[expect(
    unsafe_code,
    reason = "borrows the wake context kept alive by the owning render context"
)]
extern "C" fn render_update_callback(callback_ctx: *mut c_void) {
    if callback_ctx.is_null() {
        return;
    }
    // SAFETY: callback_ctx is the Arc<UpdateWake> pointer installed by SwRenderContext::new,
    // which keeps the allocation alive until after the callback is cleared in Drop.
    let wake = unsafe { &*callback_ctx.cast::<UpdateWake>() };
    wake.signal();
}

pub(crate) struct SwRenderContext {
    raw: NonNull<MpvRenderContext>,
    library: &'static MpvLibrary,
    _wake: Arc<UpdateWake>,
}

impl SwRenderContext {
    /// Creates a software libmpv render context for a live core handle.
    ///
    /// # Safety
    ///
    /// `mpv_addr` must be the exposed address of an initialized `mpv_handle` whose core
    /// outlives the returned context and has no other render context attached.
    #[expect(
        unsafe_code,
        reason = "creates an SW render context for the live core handle guaranteed by the caller"
    )]
    pub(crate) unsafe fn new(mpv_addr: usize, wake: Arc<UpdateWake>) -> Result<Self, String> {
        if mpv_addr == 0 {
            return Err("mpv handle address is null".to_string());
        }
        let library = MpvLibrary::get()?;
        let api = c"sw";
        let mut params = [
            MpvRenderParam {
                type_: MPV_RENDER_PARAM_API_TYPE,
                data: api.as_ptr().cast_mut().cast::<c_void>(),
            },
            MpvRenderParam {
                type_: MPV_RENDER_PARAM_INVALID,
                data: ptr::null_mut(),
            },
        ];
        let mut raw: *mut MpvRenderContext = ptr::null_mut();
        // SAFETY: the caller guarantees mpv_addr is a live initialized handle; api is static.
        let rc = unsafe {
            (library.mpv_render_context_create)(
                ptr::from_mut(&mut raw),
                ptr::with_exposed_provenance_mut::<MpvHandle>(mpv_addr),
                params.as_mut_ptr(),
            )
        };
        check(rc, "mpv_render_context_create(SW)")?;
        let raw = NonNull::new(raw)
            .ok_or_else(|| "mpv_render_context_create returned null".to_string())?;
        let wake_ptr = Arc::as_ptr(&wake).cast_mut().cast::<c_void>();
        // SAFETY: raw is the live context just created; callback and wake pointer stay valid
        // until after mpv_render_context_free in Drop.
        unsafe {
            (library.mpv_render_context_set_update_callback)(
                raw.as_ptr(),
                Some(render_update_callback),
                wake_ptr,
            );
        }
        Ok(Self {
            raw,
            library,
            _wake: wake,
        })
    }

    #[expect(unsafe_code, reason = "queries the owned live SW render context")]
    pub(crate) fn update(&self) -> u64 {
        // SAFETY: self.raw is a live render context owned by self; calls are serialized.
        unsafe { (self.library.mpv_render_context_update)(self.raw.as_ptr()) }
    }

    #[expect(
        unsafe_code,
        reason = "queries next-frame info from the owned live SW render context"
    )]
    pub(crate) fn next_frame_info(&self) -> Result<RenderFrameInfo, String> {
        let mut info = MpvRenderFrameInfo {
            flags: 0,
            target_time: 0,
        };
        let param = MpvRenderParam {
            type_: MPV_RENDER_PARAM_NEXT_FRAME_INFO,
            data: ptr::from_mut(&mut info).cast::<c_void>(),
        };
        // SAFETY: self.raw is a live render context owned by self; param points to a live output struct.
        let rc = unsafe { (self.library.mpv_render_context_get_info)(self.raw.as_ptr(), param) };
        check(rc, "mpv_render_context_get_info(NEXT_FRAME_INFO)")?;
        Ok(RenderFrameInfo { flags: info.flags })
    }

    #[expect(
        unsafe_code,
        reason = "renders into a validated buffer through the owned SW context"
    )]
    pub(crate) fn render(
        &self,
        width: i32,
        height: i32,
        buffer: &mut RenderBuffer,
        stride: usize,
    ) -> Result<(), String> {
        if width <= 0 || height <= 0 {
            return Err(format!("invalid SW render size {width}x{height}"));
        }
        let width = usize::try_from(width).map_err(|_| "invalid render width".to_string())?;
        let height = usize::try_from(height).map_err(|_| "invalid render height".to_string())?;
        let row_bytes = width
            .checked_mul(4)
            .ok_or_else(|| "SW render row size overflow".to_string())?;
        if stride < row_bytes || !stride.is_multiple_of(SW_ALIGNMENT) {
            return Err(format!("SW render stride {stride} is invalid"));
        }
        let needed = stride
            .checked_mul(height)
            .ok_or_else(|| "SW render buffer size overflow".to_string())?;
        if buffer.len() < needed {
            return Err(format!(
                "SW render buffer is {} bytes, needs {needed}",
                buffer.len()
            ));
        }
        let pointer = buffer.as_mut_ptr();
        if !pointer.addr().is_multiple_of(SW_ALIGNMENT) {
            return Err("SW render buffer is not 64-byte aligned".to_string());
        }
        let width_i32 = i32::try_from(width).map_err(|_| "render width overflow".to_string())?;
        let height_i32 = i32::try_from(height).map_err(|_| "render height overflow".to_string())?;
        let mut size = [width_i32, height_i32];
        let mut stride = stride;
        let mut block: c_int = 0;
        let mut params = [
            MpvRenderParam {
                type_: MPV_RENDER_PARAM_SW_SIZE,
                data: ptr::from_mut(&mut size).cast::<c_void>(),
            },
            MpvRenderParam {
                type_: MPV_RENDER_PARAM_SW_FORMAT,
                data: c"bgr0".as_ptr().cast_mut().cast::<c_void>(),
            },
            MpvRenderParam {
                type_: MPV_RENDER_PARAM_SW_STRIDE,
                data: ptr::from_mut(&mut stride).cast::<c_void>(),
            },
            MpvRenderParam {
                type_: MPV_RENDER_PARAM_SW_POINTER,
                data: pointer.cast::<c_void>(),
            },
            MpvRenderParam {
                type_: MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                data: ptr::from_mut(&mut block).cast::<c_void>(),
            },
            MpvRenderParam {
                type_: MPV_RENDER_PARAM_INVALID,
                data: ptr::null_mut(),
            },
        ];
        // SAFETY: self.raw is live; render params point to valid locals and a writable buffer
        // with the checked size, 64-byte-aligned stride, and alignment for the duration of the call.
        let rc = unsafe {
            (self.library.mpv_render_context_render)(self.raw.as_ptr(), params.as_mut_ptr())
        };
        check(rc, "mpv_render_context_render(SW)")
    }
}

impl Drop for SwRenderContext {
    #[expect(
        unsafe_code,
        reason = "clears the callback and frees the owned SW render context"
    )]
    fn drop(&mut self) {
        // SAFETY: self.raw is a live owned context; clear the callback before freeing it.
        unsafe {
            (self.library.mpv_render_context_set_update_callback)(
                self.raw.as_ptr(),
                None,
                ptr::null_mut(),
            );
            (self.library.mpv_render_context_free)(self.raw.as_ptr());
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) struct GlRenderContext {
    raw: NonNull<MpvRenderContext>,
    library: &'static MpvLibrary,
    _wake: Arc<UpdateWake>,
}

#[cfg(target_os = "linux")]
impl GlRenderContext {
    /// Creates an OpenGL libmpv render context on the render thread.
    ///
    /// # Safety
    ///
    /// `mpv_addr` must be the exposed address of an initialized `mpv_handle` that outlives
    /// the context and has no other render context attached. The caller's EGL context must
    /// be current on this thread, and `wl_display` must stay valid for the same lifetime.
    #[expect(
        unsafe_code,
        reason = "creates a GL render context using the live core, EGL context, and display guaranteed by the caller"
    )]
    pub(crate) unsafe fn new(
        mpv_addr: usize,
        wake: Arc<UpdateWake>,
        wl_display: *mut c_void,
        proc_address: GlProcAddress,
    ) -> Result<Self, String> {
        if mpv_addr == 0 {
            return Err("mpv handle address is null".to_string());
        }
        if wl_display.is_null() {
            return Err("Wayland display pointer is null".to_string());
        }
        let library = MpvLibrary::get()?;
        let mut init = MpvGlInitParams {
            get_proc_address: proc_address,
            get_proc_address_ctx: ptr::null_mut(),
        };
        let mut params = [
            MpvRenderParam {
                type_: MPV_RENDER_PARAM_API_TYPE,
                data: c"opengl".as_ptr().cast_mut().cast::<c_void>(),
            },
            MpvRenderParam {
                type_: MPV_RENDER_PARAM_OPENGL_INIT_PARAMS,
                data: ptr::from_mut(&mut init).cast::<c_void>(),
            },
            MpvRenderParam {
                type_: MPV_RENDER_PARAM_WL_DISPLAY,
                data: wl_display,
            },
            MpvRenderParam {
                type_: MPV_RENDER_PARAM_INVALID,
                data: ptr::null_mut(),
            },
        ];
        let mut raw: *mut MpvRenderContext = ptr::null_mut();
        // SAFETY: the caller guarantees a live mpv handle, a valid current EGL context, and
        // a Wayland display that outlives the render context.
        let rc = unsafe {
            (library.mpv_render_context_create)(
                ptr::from_mut(&mut raw),
                ptr::with_exposed_provenance_mut::<MpvHandle>(mpv_addr),
                params.as_mut_ptr(),
            )
        };
        check(rc, "mpv_render_context_create(OpenGL)")?;
        let raw = NonNull::new(raw)
            .ok_or_else(|| "mpv_render_context_create returned null".to_string())?;
        let wake_ptr = Arc::as_ptr(&wake).cast_mut().cast::<c_void>();
        // SAFETY: raw is live and the wake allocation stays valid until Drop clears callback.
        unsafe {
            (library.mpv_render_context_set_update_callback)(
                raw.as_ptr(),
                Some(render_update_callback),
                wake_ptr,
            );
        }
        Ok(Self {
            raw,
            library,
            _wake: wake,
        })
    }

    #[expect(unsafe_code, reason = "queries the owned live GL render context")]
    pub(crate) fn update(&self) -> u64 {
        // SAFETY: self.raw is a live render context owned by self; calls are serialized.
        unsafe { (self.library.mpv_render_context_update)(self.raw.as_ptr()) }
    }

    #[expect(
        unsafe_code,
        reason = "renders into the current EGL framebuffer through the owned GL context"
    )]
    pub(crate) fn render_to_default_framebuffer(
        &self,
        width: i32,
        height: i32,
    ) -> Result<(), String> {
        if width <= 0 || height <= 0 {
            return Err(format!("invalid GL render size {width}x{height}"));
        }
        let mut fbo = MpvGlFbo {
            fbo: 0,
            width,
            height,
            internal_format: 0,
        };
        let mut flip_y: c_int = 1;
        let mut block: c_int = 0;
        let mut params = [
            MpvRenderParam {
                type_: MPV_RENDER_PARAM_OPENGL_FBO,
                data: ptr::from_mut(&mut fbo).cast::<c_void>(),
            },
            MpvRenderParam {
                type_: MPV_RENDER_PARAM_FLIP_Y,
                data: ptr::from_mut(&mut flip_y).cast::<c_void>(),
            },
            MpvRenderParam {
                type_: MPV_RENDER_PARAM_BLOCK_FOR_TARGET_TIME,
                data: ptr::from_mut(&mut block).cast::<c_void>(),
            },
            MpvRenderParam {
                type_: MPV_RENDER_PARAM_INVALID,
                data: ptr::null_mut(),
            },
        ];
        // SAFETY: self.raw is live, the EGL context is current on this thread, and the
        // parameter structs point to valid locals for the duration of the call.
        let rc = unsafe {
            (self.library.mpv_render_context_render)(self.raw.as_ptr(), params.as_mut_ptr())
        };
        check(rc, "mpv_render_context_render(OpenGL)")
    }
}

#[cfg(target_os = "linux")]
impl Drop for GlRenderContext {
    #[expect(
        unsafe_code,
        reason = "clears the callback and frees the owned GL render context"
    )]
    fn drop(&mut self) {
        // SAFETY: self.raw is a live owned context; clear the callback before freeing it.
        unsafe {
            (self.library.mpv_render_context_set_update_callback)(
                self.raw.as_ptr(),
                None,
                ptr::null_mut(),
            );
            (self.library.mpv_render_context_free)(self.raw.as_ptr());
        }
    }
}
