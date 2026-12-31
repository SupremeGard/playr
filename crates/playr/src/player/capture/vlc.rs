use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

#[cfg(unix)]
use tracing::debug;

use super::mpv::IPC_POSITION_NONE;
#[cfg(unix)]
use super::parse_rc_time;
#[cfg(unix)]
use super::path::{connect_unix_socket, remove_stale_socket};

pub(crate) struct VlcRcWatcher {
    position: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    handle: std::thread::JoinHandle<()>,
}

impl VlcRcWatcher {
    pub(crate) fn start(socket_path: &Path) -> Self {
        #[cfg(unix)]
        {
            remove_stale_socket(socket_path);
            Self::start_unix(socket_path.to_path_buf())
        }
        #[cfg(not(unix))]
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
        use std::time::{Duration, Instant};

        let position = Arc::new(AtomicU64::new(IPC_POSITION_NONE));
        let stop = Arc::new(AtomicBool::new(false));
        let thread_position = Arc::clone(&position);
        let thread_stop = Arc::clone(&stop);
        let handle = std::thread::spawn(move || {
            let Some(stream) = connect_unix_socket(&socket_path, &thread_stop, "vlc RC") else {
                return;
            };
            if let Err(error) = stream.set_read_timeout(Some(Duration::from_millis(200))) {
                debug!(path = %socket_path.display(), %error, "vlc RC: set_read_timeout failed; no position capture");
                return;
            }
            if let Err(error) = stream.set_write_timeout(Some(Duration::from_secs(2))) {
                debug!(path = %socket_path.display(), %error, "vlc RC: set_write_timeout failed; no position capture");
                return;
            }
            let mut writer = match stream.try_clone() {
                Ok(writer) => writer,
                Err(error) => {
                    debug!(path = %socket_path.display(), %error, "vlc RC: could not clone socket; no position capture");
                    return;
                }
            };
            let mut reader = BufReader::new(stream);
            let mut line = String::new();
            'poll: loop {
                if thread_stop.load(Ordering::Relaxed) {
                    break;
                }
                let poll_start = Instant::now();
                if let Err(error) = writeln!(writer, "get_time") {
                    debug!(path = %socket_path.display(), %error, "vlc RC: get_time write failed; stopping capture");
                    break;
                }
                let reply_deadline = poll_start + Duration::from_millis(900);
                while !thread_stop.load(Ordering::Relaxed) && Instant::now() < reply_deadline {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) => break 'poll,
                        Ok(_) => {
                            if let Some(secs) = parse_rc_time(&line) {
                                thread_position.store(secs, Ordering::Relaxed);
                                break;
                            }
                        }
                        Err(error)
                            if matches!(
                                error.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) => {}
                        Err(error) => {
                            debug!(path = %socket_path.display(), %error, "vlc RC: read failed; stopping capture");
                            break 'poll;
                        }
                    }
                }
                while !thread_stop.load(Ordering::Relaxed)
                    && poll_start.elapsed() < Duration::from_secs(1)
                {
                    std::thread::sleep(Duration::from_millis(50));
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
