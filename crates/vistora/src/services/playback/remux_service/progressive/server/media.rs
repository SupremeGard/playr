use std::io::{self, Read};
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::super::{
    ProgressiveEvent, ProgressiveEventSink, first_output_timeout, progressive_args, queue_chunks,
    read_chunk_bytes, stream_inactivity,
};
use super::http::{
    HEADER_READ_TIMEOUT, write_all_cancellable, write_chunk, write_failure_response,
};
use super::{CORS_HEADER, Config, WRITE_POLL, is_stopped};
use crate::services::playback::remux_service::hardware::{self, GpuBackend};

fn notify_failed(events: &ProgressiveEventSink, message: String) {
    events(ProgressiveEvent::Failed(message));
}

fn spawn_ffmpeg(cfg: &Config, backend: GpuBackend) -> Result<Child, String> {
    let mut command = Command::new("ffmpeg");
    command.args(progressive_args(&cfg.input, cfg.plan, cfg.options, backend));
    if let Some((key, value)) = hardware::backend_env(backend) {
        command.env(key, value);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
        .spawn()
        .map_err(|error| format!("could not start ffmpeg for progressive stream: {error}"))
}

fn spawn_stdout_reader(
    mut stdout: impl Read + Send + 'static,
) -> (mpsc::Receiver<Vec<u8>>, JoinHandle<()>) {
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(queue_chunks());
    let handle = thread::spawn(move || {
        let mut buf = vec![0_u8; read_chunk_bytes()];
        loop {
            match stdout.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if tx.send(buf[..n].to_vec()).is_err() {
                        break;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    });
    (rx, handle)
}

fn spawn_stderr_reader(mut stderr: impl Read + Send + 'static) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut buf = [0_u8; 4096];
        loop {
            match stderr.read(&mut buf) {
                Ok(0) => break,
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
    })
}

fn reap(child: &mut Child, kill: bool) -> Option<std::process::ExitStatus> {
    if kill {
        let _ = child.kill();
    }
    child.wait().ok()
}

struct MediaChild {
    child: Option<Child>,
    rx: Option<mpsc::Receiver<Vec<u8>>>,
    stdout_reader: Option<JoinHandle<()>>,
    stderr_reader: Option<JoinHandle<()>>,
}

enum FirstOutput {
    Chunk(Vec<u8>),
    Cancelled,
    Failed(String),
}

impl MediaChild {
    fn spawn(cfg: &Config, backend: GpuBackend) -> Result<Self, String> {
        let mut child = spawn_ffmpeg(cfg, backend)?;
        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            let _ = reap(&mut child, true);
            return Err("ffmpeg stdio pipes unavailable".to_string());
        };
        let (rx, stdout_reader) = spawn_stdout_reader(stdout);
        let stderr_reader = spawn_stderr_reader(stderr);
        Ok(Self {
            child: Some(child),
            rx: Some(rx),
            stdout_reader: Some(stdout_reader),
            stderr_reader: Some(stderr_reader),
        })
    }

    fn wait_first(&mut self, cfg: &Config) -> FirstOutput {
        let started = Instant::now();
        loop {
            if is_stopped(&cfg.shutdown, &cfg.cancel) {
                return FirstOutput::Cancelled;
            }
            let Some(rx) = self.rx.as_ref() else {
                return FirstOutput::Failed("ffmpeg output channel closed".to_string());
            };
            match rx.recv_timeout(WRITE_POLL) {
                Ok(chunk) => return FirstOutput::Chunk(chunk),
                Err(RecvTimeoutError::Timeout) => {
                    if started.elapsed() >= first_output_timeout() {
                        return FirstOutput::Failed(
                            "timed out waiting for ffmpeg media output".to_string(),
                        );
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    return FirstOutput::Failed("ffmpeg produced no media output".to_string());
                }
            }
        }
    }

    fn terminate(&mut self, kill: bool) -> Option<std::process::ExitStatus> {
        let child = self.child.as_mut()?;
        if kill {
            let _ = child.kill();
        }
        let status = child.wait().ok();
        self.child.take();
        drop(self.rx.take());
        if let Some(handle) = self.stdout_reader.take() {
            let _ = handle.join();
        }
        if let Some(handle) = self.stderr_reader.take() {
            let _ = handle.join();
        }
        status
    }

    fn finish(mut self, kill: bool) -> Option<std::process::ExitStatus> {
        self.terminate(kill)
    }
}

impl Drop for MediaChild {
    fn drop(&mut self) {
        let _ = self.terminate(true);
    }
}

fn relay_media(mut stream: TcpStream, cfg: &Config, first_chunk: Vec<u8>, media: MediaChild) {
    let headers = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nCache-Control: no-store\r\n{CORS_HEADER}Transfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
        cfg.plan.mime()
    );
    if write_all_cancellable(&mut stream, headers.as_bytes(), &cfg.cancel, &cfg.shutdown).is_err() {
        let _ = media.finish(true);
        return;
    }
    let mut stream_error =
        write_chunk(&mut stream, &first_chunk, &cfg.cancel, &cfg.shutdown).is_err();
    let mut last_output = Instant::now();
    while !stream_error {
        if is_stopped(&cfg.shutdown, &cfg.cancel) {
            stream_error = true;
            break;
        }
        let Some(rx) = media.rx.as_ref() else {
            stream_error = true;
            break;
        };
        match rx.recv_timeout(WRITE_POLL) {
            Ok(chunk) => {
                last_output = Instant::now();
                if write_chunk(&mut stream, &chunk, &cfg.cancel, &cfg.shutdown).is_err() {
                    stream_error = true;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if last_output.elapsed() >= stream_inactivity() {
                    stream_error = true;
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    let stopped = is_stopped(&cfg.shutdown, &cfg.cancel);
    let status = media.finish(stream_error || stopped);
    let success = !stream_error
        && !stopped
        && status
            .as_ref()
            .is_some_and(std::process::ExitStatus::success);
    if success {
        let _ = write_all_cancellable(&mut stream, b"0\r\n\r\n", &cfg.cancel, &cfg.shutdown);
    } else if !stopped {
        let detail = status.and_then(|status| status.code()).map_or_else(
            || "progressive ffmpeg stream failed".to_string(),
            |code| format!("progressive ffmpeg stream failed (exit {code})"),
        );
        notify_failed(&cfg.events, detail);
    }
}

enum MediaStart {
    Ready(MediaChild, Vec<u8>),
    Cancelled,
    Failed(String),
}

fn start_media(cfg: &Config, backend: GpuBackend) -> MediaStart {
    let mut media = match MediaChild::spawn(cfg, backend) {
        Ok(media) => media,
        Err(message) => return MediaStart::Failed(message),
    };
    match media.wait_first(cfg) {
        FirstOutput::Chunk(chunk) => MediaStart::Ready(media, chunk),
        FirstOutput::Cancelled => {
            let _ = media.finish(true);
            MediaStart::Cancelled
        }
        FirstOutput::Failed(message) => {
            let status = media.finish(true);
            let detail = status.and_then(|status| status.code()).map_or_else(
                || message.clone(),
                |code| format!("{message} (exit {code})"),
            );
            MediaStart::Failed(detail)
        }
    }
}

fn fail_stream(stream: TcpStream, cfg: &Config, message: String) {
    if !is_stopped(&cfg.shutdown, &cfg.cancel) {
        notify_failed(&cfg.events, message);
    }
    let _ = stream.set_write_timeout(Some(HEADER_READ_TIMEOUT));
    write_failure_response(stream);
}

pub(super) fn stream_media(stream: TcpStream, cfg: &Config) {
    let _ = stream.set_write_timeout(Some(Duration::from_millis(200)));
    let (media, first_chunk) = match start_media(cfg, cfg.backend) {
        MediaStart::Ready(media, chunk) => (media, chunk),
        MediaStart::Cancelled => return,
        MediaStart::Failed(message) if cfg.backend != GpuBackend::Cpu => {
            tracing::warn!(
                "progressive {} stream failed ({message}); retrying with {}",
                cfg.backend.label(),
                GpuBackend::Cpu.label()
            );
            match start_media(cfg, GpuBackend::Cpu) {
                MediaStart::Ready(media, chunk) => (media, chunk),
                MediaStart::Cancelled => return,
                MediaStart::Failed(fallback) => {
                    fail_stream(
                        stream,
                        cfg,
                        format!("{message}; CPU fallback failed: {fallback}"),
                    );
                    return;
                }
            }
        }
        MediaStart::Failed(message) => {
            fail_stream(stream, cfg, message);
            return;
        }
    };
    relay_media(stream, cfg, first_chunk, media);
}
