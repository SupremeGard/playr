use std::thread::{self, JoinHandle};

#[cfg(test)]
use std::sync::Arc;
#[cfg(test)]
use std::sync::{Condvar, Mutex};
#[cfg(test)]
use std::thread::ThreadId;

pub(super) struct WorkerJoin {
    handle: JoinHandle<()>,
    #[cfg(test)]
    probe: Option<Arc<GatedJoinProbe>>,
}

impl WorkerJoin {
    pub(super) const fn new(handle: JoinHandle<()>) -> Self {
        Self {
            handle,
            #[cfg(test)]
            probe: None,
        }
    }

    #[cfg(test)]
    pub(super) fn attach_probe(&mut self, probe: Arc<GatedJoinProbe>) {
        self.probe = Some(probe);
    }

    #[cfg(test)]
    pub(super) fn join_blocking(self) -> bool {
        self.handle.join().is_err()
    }

    pub(super) fn retire(self, thread_name: &str, after_join: fn(bool)) {
        let spawned = thread::Builder::new()
            .name(thread_name.to_string())
            .spawn(move || {
                let panicked = self.join_off_thread();
                after_join(panicked);
            });
        if let Err(error) = spawned {
            tracing::warn!(
                %error,
                reaper = thread_name,
                "could not start session reaper; detaching worker join"
            );
            after_join(false);
        }
    }

    #[cfg(not(test))]
    fn join_off_thread(self) -> bool {
        self.handle.join().is_err()
    }

    #[cfg(test)]
    fn join_off_thread(self) -> bool {
        let Self { handle, probe } = self;
        match probe {
            Some(probe) => probe.join(handle),
            None => handle.join().is_err(),
        }
    }
}

#[cfg(test)]
pub(crate) struct GatedJoinProbe {
    label: String,
    ui_thread: ThreadId,
    state: Mutex<JoinProbeState>,
    ready: Condvar,
}

#[cfg(test)]
struct JoinProbeState {
    gate_closed: bool,
    violations: Vec<String>,
    entered: Vec<ThreadId>,
    completed: Vec<ThreadId>,
}

#[cfg(test)]
impl GatedJoinProbe {
    pub(super) fn new(label: &str) -> Self {
        Self {
            label: label.to_string(),
            ui_thread: thread::current().id(),
            state: Mutex::new(JoinProbeState {
                gate_closed: true,
                violations: Vec::new(),
                entered: Vec::new(),
                completed: Vec::new(),
            }),
            ready: Condvar::new(),
        }
    }

    pub(super) fn open_on_drop(&self) -> GateRelease<'_> {
        GateRelease(self)
    }

    pub(super) fn violations(&self) -> Vec<String> {
        self.lock_state().violations.clone()
    }

    pub(super) fn entered_threads(&self) -> Vec<ThreadId> {
        self.lock_state().entered.clone()
    }

    pub(super) fn completed_threads(&self) -> Vec<ThreadId> {
        self.lock_state().completed.clone()
    }

    pub(super) fn open_gate(&self) {
        let mut state = self.lock_state();
        state.gate_closed = false;
        drop(state);
        self.ready.notify_all();
    }

    pub(super) fn wait_for_entered(&self, count: usize) {
        let mut state = self.lock_state();
        while state.entered.len() < count {
            state = self
                .ready
                .wait(state)
                .expect("join probe state lock poisoned");
        }
        drop(state);
    }

    pub(super) fn wait_for_completed(&self, count: usize) {
        let mut state = self.lock_state();
        while state.completed.len() < count {
            state = self
                .ready
                .wait(state)
                .expect("join probe state lock poisoned");
        }
        drop(state);
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, JoinProbeState> {
        self.state.lock().expect("join probe state lock poisoned")
    }

    fn join(&self, handle: JoinHandle<()>) -> bool {
        let current = thread::current().id();
        {
            let mut state = self.lock_state();
            if current == self.ui_thread {
                state
                    .violations
                    .push(format!("worker join ran on UI thread for {}", self.label));
                drop(state);
                self.ready.notify_all();
                drop(handle);
                return false;
            }
            state.entered.push(current);
        }
        self.ready.notify_all();
        {
            let mut state = self.lock_state();
            while state.gate_closed {
                state = self
                    .ready
                    .wait(state)
                    .expect("join probe state lock poisoned");
            }
            drop(state);
        }
        let panicked = handle.join().is_err();
        self.lock_state().completed.push(current);
        self.ready.notify_all();
        panicked
    }
}

#[cfg(test)]
pub(super) struct GateRelease<'a>(&'a GatedJoinProbe);

#[cfg(test)]
impl Drop for GateRelease<'_> {
    fn drop(&mut self) {
        self.0.open_gate();
    }
}
