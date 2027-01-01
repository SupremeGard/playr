use std::fmt;

pub(crate) const OS_INTEGRATION_ENABLED: bool = !cfg!(test) && !cfg!(feature = "vistora-tests");
pub(crate) const APP_NAME: &str = "Vistora";
pub(crate) const INHIBIT_REASON: &str = "Vistora is playing media";

pub(crate) trait AwakeBackend {
    fn acquire(&mut self, app: &str, reason: &str) -> Option<u32>;
    fn release(&mut self, cookie: u32);
}

pub(crate) struct PlaybackAwakeController<B: AwakeBackend> {
    backend: B,
    cookie: Option<u32>,
    requested: Option<bool>,
}

impl<B: AwakeBackend> fmt::Debug for PlaybackAwakeController<B> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PlaybackAwakeController")
            .field("held", &self.cookie.is_some())
            .field("requested", &self.requested)
            .finish_non_exhaustive()
    }
}

impl<B: AwakeBackend> PlaybackAwakeController<B> {
    pub(crate) const fn new(backend: B) -> Self {
        Self {
            backend,
            cookie: None,
            requested: None,
        }
    }

    pub(crate) const fn is_held(&self) -> bool {
        self.cookie.is_some()
    }

    pub(crate) fn sync(&mut self, playing: bool) -> bool {
        if self.requested == Some(playing) {
            return self.is_held();
        }
        self.requested = Some(playing);
        if playing {
            if self.cookie.is_none() {
                self.cookie = self.backend.acquire(APP_NAME, INHIBIT_REASON);
                if let Some(cookie) = self.cookie {
                    tracing::info!(cookie, "display sleep inhibited for playback");
                } else {
                    tracing::debug!("display sleep inhibition unavailable");
                }
            }
        } else {
            self.release_cookie();
        }
        self.is_held()
    }

    pub(crate) fn release(&mut self) {
        self.requested = Some(false);
        self.release_cookie();
    }

    fn release_cookie(&mut self) {
        if let Some(cookie) = self.cookie.take() {
            self.backend.release(cookie);
            tracing::info!(cookie, "display sleep inhibition released");
        }
    }
}

impl<B: AwakeBackend> Drop for PlaybackAwakeController<B> {
    fn drop(&mut self) {
        self.release_cookie();
    }
}

pub(crate) type PlatformPlaybackAwake = PlaybackAwakeController<PlatformAwake>;

#[cfg(target_os = "linux")]
mod platform {
    use zbus::blocking::Connection;

    use super::{AwakeBackend, OS_INTEGRATION_ENABLED};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum InhibitService {
        ScreenSaver,
        GnomeSessionManager,
    }

    #[derive(Debug, Default)]
    pub(crate) struct PlatformAwake {
        connection: Option<Connection>,
        service: Option<InhibitService>,
        disabled: bool,
    }

    impl PlatformAwake {
        pub(crate) const fn new() -> Self {
            Self {
                connection: None,
                service: None,
                disabled: !OS_INTEGRATION_ENABLED,
            }
        }

        fn connection(&mut self) -> Option<&Connection> {
            if self.disabled {
                return None;
            }
            if self.connection.is_none() {
                match Connection::session() {
                    Ok(connection) => self.connection = Some(connection),
                    Err(error) => {
                        self.disabled = true;
                        tracing::debug!(%error, "display sleep D-Bus session unavailable");
                    }
                }
            }
            self.connection.as_ref()
        }

        fn inhibit(&mut self, app: &str, reason: &str) -> Option<(InhibitService, u32)> {
            let connection = self.connection()?;
            match inhibit_screen_saver(connection, app, reason) {
                Ok(cookie) => return Some((InhibitService::ScreenSaver, cookie)),
                Err(error) => {
                    tracing::debug!(%error, "org.freedesktop.ScreenSaver Inhibit unavailable");
                }
            }
            match inhibit_gnome_session_manager(connection, app, reason) {
                Ok(cookie) => Some((InhibitService::GnomeSessionManager, cookie)),
                Err(error) => {
                    tracing::debug!(%error, "org.gnome.SessionManager Inhibit unavailable");
                    None
                }
            }
        }
    }

    fn inhibit_screen_saver(connection: &Connection, app: &str, reason: &str) -> zbus::Result<u32> {
        let reply = connection.call_method(
            Some("org.freedesktop.ScreenSaver"),
            "/org/freedesktop/ScreenSaver",
            Some("org.freedesktop.ScreenSaver"),
            "Inhibit",
            &(app, reason),
        )?;
        reply.body().deserialize()
    }

    fn inhibit_gnome_session_manager(
        connection: &Connection,
        app: &str,
        reason: &str,
    ) -> zbus::Result<u32> {
        let reply = connection.call_method(
            Some("org.gnome.SessionManager"),
            "/org/gnome/SessionManager",
            Some("org.gnome.SessionManager"),
            "Inhibit",
            &(app, 0_u32, reason, 8_u32),
        )?;
        reply.body().deserialize()
    }

    impl AwakeBackend for PlatformAwake {
        fn acquire(&mut self, app: &str, reason: &str) -> Option<u32> {
            let (service, cookie) = self.inhibit(app, reason)?;
            self.service = Some(service);
            Some(cookie)
        }

        fn release(&mut self, cookie: u32) {
            let Some(service) = self.service.take() else {
                return;
            };
            let Some(connection) = self.connection.as_ref() else {
                return;
            };
            let result = match service {
                InhibitService::ScreenSaver => connection.call_method(
                    Some("org.freedesktop.ScreenSaver"),
                    "/org/freedesktop/ScreenSaver",
                    Some("org.freedesktop.ScreenSaver"),
                    "UnInhibit",
                    &(cookie,),
                ),
                InhibitService::GnomeSessionManager => connection.call_method(
                    Some("org.gnome.SessionManager"),
                    "/org/gnome/SessionManager",
                    Some("org.gnome.SessionManager"),
                    "Uninhibit",
                    &(cookie,),
                ),
            };
            if let Err(error) = result {
                tracing::debug!(%error, "display sleep inhibition release failed");
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use std::ffi::{c_char, c_void};

    use super::{AwakeBackend, OS_INTEGRATION_ENABLED};

    const UTF8_ENCODING: u32 = 0x0800_0100;
    const ASSERTION_LEVEL_ON: u32 = 255;

    #[expect(unsafe_code, reason = "IOKit display-sleep assertion FFI")]
    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOPMAssertionCreateWithName(
            assertion_type: *const c_void,
            assertion_level: u32,
            assertion_name: *const c_void,
            assertion_id: *mut u32,
        ) -> i32;
        fn IOPMAssertionRelease(assertion_id: u32) -> i32;
    }

    #[expect(unsafe_code, reason = "CoreFoundation string FFI")]
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithCString(
            alloc: *const c_void,
            string: *const c_char,
            encoding: u32,
        ) -> *const c_void;
        fn CFRelease(value: *const c_void);
    }

    #[derive(Debug, Default)]
    pub(crate) struct PlatformAwake {
        disabled: bool,
    }

    impl PlatformAwake {
        pub(crate) const fn new() -> Self {
            Self {
                disabled: !OS_INTEGRATION_ENABLED,
            }
        }
    }

    #[expect(unsafe_code, reason = "IOKit display-sleep assertion FFI")]
    fn create_assertion(reason: &str) -> Option<u32> {
        let Ok(text) = std::ffi::CString::new(reason) else {
            return None;
        };
        // SAFETY: `c"NoDisplaySleepAssertion"` is a live NUL-terminated C string for this
        // call; a null allocator selects CoreFoundation's default, and the result is
        // null-checked.
        let assertion_type = unsafe {
            CFStringCreateWithCString(
                std::ptr::null(),
                c"NoDisplaySleepAssertion".as_ptr(),
                UTF8_ENCODING,
            )
        };
        if assertion_type.is_null() {
            return None;
        }
        // SAFETY: `text` is a live NUL-terminated CString for this call; a null
        // allocator selects CoreFoundation's default, and the result is null-checked.
        let name =
            unsafe { CFStringCreateWithCString(std::ptr::null(), text.as_ptr(), UTF8_ENCODING) };
        if name.is_null() {
            // SAFETY: `assertion_type` is a non-null CFString from CFStringCreateWithCString
            // (Create rule) and is released here because the assertion is not created.
            unsafe { CFRelease(assertion_type) };
            return None;
        }
        let mut assertion_id = 0_u32;
        // SAFETY: `name` and `assertion_type` are non-null CFString refs returned by
        // CFStringCreateWithCString and not yet released; `assertion_id` is a valid
        // out-pointer.
        let status = unsafe {
            IOPMAssertionCreateWithName(
                assertion_type,
                ASSERTION_LEVEL_ON,
                name,
                &raw mut assertion_id,
            )
        };
        // SAFETY: `name` is an owned non-null CFString from CFStringCreateWithCString
        // (Create rule) and this is its single CFRelease.
        unsafe { CFRelease(name) };
        // SAFETY: `assertion_type` is an owned non-null CFString from
        // CFStringCreateWithCString (Create rule) and this is its single CFRelease.
        unsafe { CFRelease(assertion_type) };
        (status == 0).then_some(assertion_id)
    }

    #[expect(unsafe_code, reason = "IOKit display-sleep assertion release FFI")]
    fn release_assertion(cookie: u32) {
        // SAFETY: `cookie` is an IOPMAssertionID from a successful
        // IOPMAssertionCreateWithName; PlaybackAwakeController releases it at most once.
        unsafe {
            IOPMAssertionRelease(cookie);
        }
    }

    impl AwakeBackend for PlatformAwake {
        fn acquire(&mut self, _app: &str, reason: &str) -> Option<u32> {
            if self.disabled {
                return None;
            }
            create_assertion(reason)
        }

        fn release(&mut self, cookie: u32) {
            release_assertion(cookie);
        }
    }
}

#[cfg(target_os = "windows")]
mod platform {
    use super::{AwakeBackend, OS_INTEGRATION_ENABLED};

    const ES_CONTINUOUS: u32 = 0x8000_0000;
    const ES_DISPLAY_REQUIRED: u32 = 0x0000_0002;
    const ES_SYSTEM_REQUIRED: u32 = 0x0000_0001;

    #[expect(unsafe_code, reason = "SetThreadExecutionState display-awake FFI")]
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetThreadExecutionState(flags: u32) -> u32;
    }

    #[derive(Debug, Default)]
    pub(crate) struct PlatformAwake {
        disabled: bool,
    }

    impl PlatformAwake {
        pub(crate) const fn new() -> Self {
            Self {
                disabled: !OS_INTEGRATION_ENABLED,
            }
        }
    }

    #[expect(unsafe_code, reason = "SetThreadExecutionState display-awake FFI")]
    fn set_awake(flags: u32) -> bool {
        // SAFETY: `flags` is built only from the documented ES_* constants; the call takes
        // no pointers and affects the calling thread's execution state.
        unsafe { SetThreadExecutionState(flags) != 0 }
    }

    impl AwakeBackend for PlatformAwake {
        fn acquire(&mut self, _app: &str, _reason: &str) -> Option<u32> {
            if self.disabled {
                return None;
            }
            (set_awake(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED)).then_some(1)
        }

        fn release(&mut self, _cookie: u32) {
            set_awake(ES_CONTINUOUS);
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod platform {
    use super::AwakeBackend;

    #[derive(Debug, Default)]
    pub(crate) struct PlatformAwake;

    impl PlatformAwake {
        pub(crate) const fn new() -> Self {
            Self
        }
    }

    impl AwakeBackend for PlatformAwake {
        fn acquire(&mut self, _app: &str, _reason: &str) -> Option<u32> {
            None
        }

        fn release(&mut self, _cookie: u32) {}
    }
}

pub(crate) use platform::PlatformAwake;

pub(crate) const fn new_platform_controller() -> PlatformPlaybackAwake {
    PlaybackAwakeController::new(PlatformAwake::new())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Default)]
    struct FakeRecord {
        acquires: Vec<String>,
        releases: Vec<u32>,
    }

    #[derive(Debug)]
    struct FakeAwake {
        record: std::sync::Arc<std::sync::Mutex<FakeRecord>>,
        next_cookie: u32,
        fail: bool,
    }

    impl FakeAwake {
        fn new(fail: bool) -> (Self, std::sync::Arc<std::sync::Mutex<FakeRecord>>) {
            let record = std::sync::Arc::new(std::sync::Mutex::new(FakeRecord::default()));
            (
                Self {
                    record: std::sync::Arc::clone(&record),
                    next_cookie: 9,
                    fail,
                },
                record,
            )
        }
    }

    impl AwakeBackend for FakeAwake {
        fn acquire(&mut self, app: &str, reason: &str) -> Option<u32> {
            if self.fail {
                return None;
            }
            self.record
                .lock()
                .expect("fake record")
                .acquires
                .push(format!("{app}:{reason}"));
            let cookie = self.next_cookie;
            self.next_cookie += 1;
            Some(cookie)
        }

        fn release(&mut self, cookie: u32) {
            self.record
                .lock()
                .expect("fake record")
                .releases
                .push(cookie);
        }
    }

    #[test]
    fn holds_once_while_playing_and_releases_on_pause_end_and_drop() {
        let (backend, record) = FakeAwake::new(false);
        let mut controller = PlaybackAwakeController::new(backend);
        assert!(!controller.is_held());
        assert!(controller.sync(true));
        assert!(controller.sync(true));
        assert_eq!(record.lock().expect("record").acquires.len(), 1);
        assert_eq!(record.lock().expect("record").releases, Vec::<u32>::new());
        assert!(!controller.sync(false));
        assert!(!controller.sync(false));
        assert_eq!(record.lock().expect("record").releases, vec![9]);
        assert!(controller.sync(true));
        assert_eq!(record.lock().expect("record").acquires.len(), 2);
        drop(controller);
        assert_eq!(record.lock().expect("record").releases, vec![9, 10]);
    }

    #[test]
    fn controller_releases_on_shutdown_and_drop() {
        let (backend, record) = FakeAwake::new(false);
        let mut controller = PlaybackAwakeController::new(backend);
        assert!(controller.sync(true));
        controller.release();
        assert_eq!(record.lock().expect("record").releases, vec![9]);
        assert!(controller.sync(true));
        assert_eq!(record.lock().expect("record").acquires.len(), 2);
        drop(controller);
        assert_eq!(record.lock().expect("record").releases, vec![9, 10]);
    }

    #[test]
    fn unavailable_inhibitor_does_not_retry_until_playback_state_changes() {
        let (backend, record) = FakeAwake::new(true);
        let mut controller = PlaybackAwakeController::new(backend);
        assert!(!controller.sync(true));
        assert!(!controller.sync(true));
        assert!(!controller.is_held());
        controller.backend.fail = false;
        assert!(!controller.sync(false));
        assert!(controller.sync(true));
        assert!(controller.is_held());
        assert_eq!(record.lock().expect("record").acquires.len(), 1);
    }
}
