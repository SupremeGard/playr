use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[cfg(any(unix, windows))]
use tracing::debug;

use super::parse_time_pos_event;
#[cfg(unix)]
use super::path::{connect_unix_socket, remove_stale_socket};

pub(super) const IPC_POSITION_NONE: u64 = u64::MAX;

pub(crate) struct IpcWatcher {
    position: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    handle: std::thread::JoinHandle<()>,
}

impl IpcWatcher {
    pub(crate) fn start(socket_path: &Path) -> Self {
        #[cfg(unix)]
        {
            remove_stale_socket(socket_path);
            Self::start_unix(socket_path.to_path_buf())
        }
        #[cfg(windows)]
        {
            Self::start_windows(socket_path.to_path_buf())
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = socket_path;
            Self {
                position: Arc::new(AtomicU64::new(IPC_POSITION_NONE)),
                stop: Arc::new(AtomicBool::new(false)),
                handle: std::thread::spawn(|| {}),
            }
        }
    }

    #[cfg(unix)]
    fn start_unix(socket_path: PathBuf) -> Self {
        use std::io::{BufRead, BufReader, Write};
        use std::time::Duration;

        let position = Arc::new(AtomicU64::new(IPC_POSITION_NONE));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_position = Arc::clone(&position);
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            let Some(mut stream) = connect_unix_socket(&socket_path, &thread_stop, "mpv IPC")
            else {
                return;
            };
            if let Err(error) = stream.set_read_timeout(Some(Duration::from_millis(200))) {
                debug!(path = %socket_path.display(), %error, "mpv IPC: set_read_timeout failed; no position capture");
                return;
            }
            if let Err(error) = stream.set_write_timeout(Some(Duration::from_secs(2))) {
                debug!(path = %socket_path.display(), %error, "mpv IPC: set_write_timeout failed; no position capture");
                return;
            }
            if let Err(error) = writeln!(
                stream,
                "{{\"command\":[\"observe_property\",1,\"time-pos\"]}}"
            ) {
                debug!(path = %socket_path.display(), %error, "mpv IPC: could not observe time-pos");
                return;
            }
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            loop {
                if thread_stop.load(Ordering::Relaxed) {
                    break;
                }
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        if let Some(secs) = parse_time_pos_event(&line) {
                            thread_position.store(secs, Ordering::Relaxed);
                        }
                    }
                    Err(error)
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) => {}
                    Err(error) => {
                        debug!(path = %socket_path.display(), %error, "mpv IPC: read failed; stopping capture");
                        break;
                    }
                }
            }
        });
        Self {
            position,
            stop,
            handle,
        }
    }

    #[cfg(windows)]
    fn start_windows(socket_path: PathBuf) -> Self {
        use std::io::{BufRead, BufReader, Write};
        use std::time::{Duration, Instant};

        let position = Arc::new(AtomicU64::new(IPC_POSITION_NONE));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_position = Arc::clone(&position);
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut last_error: Option<std::io::Error> = None;
            let mut file = loop {
                if thread_stop.load(Ordering::Relaxed) {
                    return;
                }
                if Instant::now() >= deadline {
                    debug!(path = %socket_path.display(), error = ?last_error, "mpv IPC (windows): open failed; no position capture");
                    return;
                }
                match std::fs::OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&socket_path)
                {
                    Ok(file) => break file,
                    Err(error) => {
                        last_error = Some(error);
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            };
            if let Err(error) = writeln!(
                file,
                "{{\"command\":[\"observe_property\",1,\"time-pos\"]}}"
            ) {
                debug!(path = %socket_path.display(), %error, "mpv IPC (windows): could not observe time-pos");
                return;
            }
            let mut reader = BufReader::new(file);
            let mut line = String::new();
            loop {
                if thread_stop.load(Ordering::Relaxed) {
                    break;
                }
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => break,
                    Ok(_) => {
                        if let Some(secs) = parse_time_pos_event(&line) {
                            thread_position.store(secs, Ordering::Relaxed);
                        }
                    }
                    Err(error) => {
                        debug!(path = %socket_path.display(), %error, "mpv IPC (windows): read failed; stopping capture");
                        break;
                    }
                }
            }
        });
        Self {
            position,
            stop,
            handle,
        }
    }

    pub(crate) fn finish(self) -> Option<u64> {
        self.stop.store(true, Ordering::Relaxed);
        #[cfg(unix)]
        let _ = self.handle.join();
        #[cfg(not(unix))]
        let _ = self.handle;
        let value = self.position.load(Ordering::Relaxed);
        if value == IPC_POSITION_NONE {
            None
        } else {
            Some(value)
        }
    }
}
