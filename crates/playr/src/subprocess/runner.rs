use std::io;
use std::process::{Child, ExitStatus};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::JoinHandle;
use std::time::Instant;

use super::{POLL_INTERVAL, stop_child};

pub(crate) struct ReaderTask<T> {
    handle: JoinHandle<()>,
    receiver: Receiver<io::Result<T>>,
}

pub(crate) fn spawn_reader_task<T>(
    thread_name: String,
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<ReaderTask<T>>
where
    T: Send + 'static,
{
    let (sender, receiver) = mpsc::channel();
    let handle = std::thread::Builder::new()
        .name(thread_name)
        .spawn(move || {
            let result = work();
            let _ = sender.send(result);
        })?;
    Ok(ReaderTask { handle, receiver })
}

pub(crate) struct StreamLabels {
    pub(crate) stopped: &'static str,
    pub(crate) join: &'static str,
}

pub(crate) struct RunnerLabels {
    pub(crate) stdout: StreamLabels,
    pub(crate) stderr: StreamLabels,
    pub(crate) fallback: &'static str,
}

pub(crate) struct RunnerOptions<C, W, T> {
    pub(crate) started: Instant,
    pub(crate) activity: Arc<AtomicU64>,
    pub(crate) cancellation: C,
    pub(crate) wait_expired: W,
    pub(crate) timeout_error: T,
    pub(crate) labels: RunnerLabels,
}

pub(crate) struct CollectedOutput<O, E> {
    pub(crate) status: ExitStatus,
    pub(crate) stdout: O,
    pub(crate) stderr: E,
}

pub(crate) fn collect_output<O, E, C, W, T>(
    mut child: Child,
    stdout: Option<ReaderTask<O>>,
    stderr: Option<ReaderTask<E>>,
    options: RunnerOptions<C, W, T>,
) -> io::Result<CollectedOutput<O, E>>
where
    O: Default,
    E: Default,
    C: Fn() -> Option<io::Error>,
    W: Fn(Instant, &AtomicU64) -> bool,
    T: Fn() -> io::Error,
{
    let RunnerOptions {
        started,
        activity,
        cancellation,
        wait_expired,
        timeout_error,
        labels,
    } = options;
    let mut stdout_result = stdout.is_none().then(|| Ok(O::default()));
    let mut stderr_result = stderr.is_none().then(|| Ok(E::default()));
    let mut status: Option<ExitStatus> = None;
    let mut timed_out = false;
    let mut cancelled_error: Option<io::Error> = None;
    let mut wait_error: Option<io::Error> = None;

    loop {
        poll_reader(stdout.as_ref(), &mut stdout_result, labels.stdout.stopped);
        poll_reader(stderr.as_ref(), &mut stderr_result, labels.stderr.stopped);
        if status.is_none() {
            match child.try_wait() {
                Ok(Some(exited)) => status = Some(exited),
                Ok(None) => {}
                Err(error) => {
                    wait_error = Some(error);
                    break;
                }
            }
        }
        let reader_failed =
            matches!(&stdout_result, Some(Err(_))) || matches!(&stderr_result, Some(Err(_)));
        let finished = status.is_some() && stdout_result.is_some() && stderr_result.is_some();
        if finished || reader_failed {
            break;
        }
        if let Some(error) = cancellation() {
            cancelled_error = Some(error);
            break;
        }
        if wait_expired(started, &activity) {
            timed_out = true;
            break;
        }
        std::thread::sleep(POLL_INTERVAL);
    }

    let reader_failed =
        matches!(&stdout_result, Some(Err(_))) || matches!(&stderr_result, Some(Err(_)));
    if wait_error.is_some() || cancelled_error.is_some() || timed_out || reader_failed {
        stop_child(&mut child, status);
        drop(stdout);
        drop(stderr);
        if let Some(error) = wait_error {
            return Err(error);
        }
        if let Some(error) = cancelled_error {
            return Err(error);
        }
        if timed_out {
            return Err(timeout_error());
        }
        if let Some(Err(error)) = stdout_result {
            return Err(error);
        }
        if let Some(Err(error)) = stderr_result {
            return Err(error);
        }
        return Err(io::Error::other(labels.fallback));
    }

    let stdout = join_task(stdout, stdout_result, labels.stdout.join);
    let stderr = join_task(stderr, stderr_result, labels.stderr.join);
    let stdout = stdout?;
    let stderr = stderr?;
    let status = match status {
        Some(status) => status,
        None => child.wait()?,
    };
    Ok(CollectedOutput {
        status,
        stdout,
        stderr,
    })
}

fn poll_reader<T: Default>(
    task: Option<&ReaderTask<T>>,
    slot: &mut Option<io::Result<T>>,
    stopped_label: &str,
) {
    if slot.is_some() {
        return;
    }
    let Some(task) = task else {
        *slot = Some(Ok(T::default()));
        return;
    };
    match task.receiver.try_recv() {
        Ok(result) => *slot = Some(result),
        Err(TryRecvError::Empty) => {}
        Err(TryRecvError::Disconnected) => {
            *slot = Some(Err(io::Error::other(stopped_label)));
        }
    }
}

fn join_task<T: Default>(
    task: Option<ReaderTask<T>>,
    result: Option<io::Result<T>>,
    label: &str,
) -> io::Result<T> {
    let Some(ReaderTask { handle, receiver }) = task else {
        return result.unwrap_or_else(|| Ok(T::default()));
    };
    join_reader_parts(handle, &receiver, result, label)
}

pub(crate) fn join_reader_parts<T>(
    handle: JoinHandle<()>,
    receiver: &Receiver<io::Result<T>>,
    result: Option<io::Result<T>>,
    label: &str,
) -> io::Result<T> {
    if handle.join().is_err() {
        return Err(io::Error::other(format!("{label} reader panicked")));
    }
    let result = result.or_else(|| receiver.try_recv().ok());
    result.unwrap_or_else(|| Err(io::Error::other(format!("{label} capture missing"))))
}
