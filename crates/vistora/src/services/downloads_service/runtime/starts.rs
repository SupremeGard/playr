use std::collections::HashMap;

use super::super::handles::{ActiveHandle, ShareHandle};
use super::{PendingStart, RuntimeShared};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartCancelMode {
    Cancel,
    StopPreserving,
}

pub(crate) enum ActiveStartSubmission {
    AlreadyRunning,
    AlreadyStarting,
    Unavailable,
    Submitted(super::CompletionReceiver<ActiveStartOutcome>),
}

pub(crate) enum ActiveStartOutcome {
    Started,
    Failed(String),
    Discarded,
}

pub(crate) enum SeedStartSubmission {
    AlreadyRunning,
    AlreadyStarting,
    Unavailable,
    Submitted(super::CompletionReceiver<SeedStartOutcome>),
}

pub(crate) enum SeedStartOutcome {
    Started,
    NotEligible,
    Failed(String),
    Discarded,
}

pub(crate) enum SeedStartFailure {
    NotEligible,
    Failed(String),
}

pub(super) fn mark_pending_canceled(
    map: &mut HashMap<String, PendingStart>,
    id: &str,
    mode: StartCancelMode,
) -> bool {
    map.get_mut(id).is_some_and(|pending| {
        mark_canceled(pending, mode);
        true
    })
}

pub(super) const fn mark_canceled(pending: &mut PendingStart, mode: StartCancelMode) {
    pending.canceled = Some(match (pending.canceled, mode) {
        (Some(StartCancelMode::Cancel), _) | (_, StartCancelMode::Cancel) => {
            StartCancelMode::Cancel
        }
        _ => StartCancelMode::StopPreserving,
    });
}

fn stop_active_handle(handle: ActiveHandle, mode: StartCancelMode) {
    match mode {
        StartCancelMode::Cancel => handle.cancel(),
        StartCancelMode::StopPreserving => handle.stop_preserving_files(),
    }
}

pub(super) fn finish_active_start(
    shared: &RuntimeShared,
    id: &str,
    token: u64,
    result: Result<ActiveHandle, String>,
) -> ActiveStartOutcome {
    let cancel_mode = {
        let mut state = shared.state.lock().expect("download runtime lock poisoned");
        let pending = state.pending_active_starts.get(id).copied();
        let matching = pending.is_some_and(|pending| pending.token == token);
        if matching {
            state.pending_active_starts.remove(id);
        }
        let mut canceled = if matching {
            pending.and_then(|pending| pending.canceled)
        } else {
            Some(StartCancelMode::StopPreserving)
        };
        if state.shutting_down {
            canceled.get_or_insert(StartCancelMode::StopPreserving);
        }
        drop(state);
        canceled
    };
    match result {
        Ok(handle) => {
            if let Some(mode) = cancel_mode {
                stop_active_handle(handle, mode);
                return ActiveStartOutcome::Discarded;
            }
            let mut state = shared.state.lock().expect("download runtime lock poisoned");
            if state.shutting_down || state.active.contains_key(id) {
                drop(state);
                handle.stop_preserving_files();
                return ActiveStartOutcome::Discarded;
            }
            state.active.insert(id.to_string(), handle);
            ActiveStartOutcome::Started
        }
        Err(error) => {
            if cancel_mode.is_some() {
                ActiveStartOutcome::Discarded
            } else {
                ActiveStartOutcome::Failed(error)
            }
        }
    }
}

pub(super) fn finish_seed_start(
    shared: &RuntimeShared,
    id: &str,
    token: u64,
    result: Result<ShareHandle, SeedStartFailure>,
) -> SeedStartOutcome {
    let canceled = {
        let mut state = shared.state.lock().expect("download runtime lock poisoned");
        let pending = state.pending_seed_starts.get(id).copied();
        let matching = pending.is_some_and(|pending| pending.token == token);
        if matching {
            state.pending_seed_starts.remove(id);
        }
        !matching
            || pending.and_then(|pending| pending.canceled).is_some()
            || state.shutting_down
            || state.seeds.contains_key(id)
    };
    match result {
        Ok(handle) => {
            if canceled {
                handle.stop();
                return SeedStartOutcome::Discarded;
            }
            let mut state = shared.state.lock().expect("download runtime lock poisoned");
            if state.shutting_down || state.seeds.contains_key(id) {
                drop(state);
                handle.stop();
                return SeedStartOutcome::Discarded;
            }
            state.seeds.insert(id.to_string(), handle);
            SeedStartOutcome::Started
        }
        Err(SeedStartFailure::NotEligible) => {
            if canceled {
                SeedStartOutcome::Discarded
            } else {
                SeedStartOutcome::NotEligible
            }
        }
        Err(SeedStartFailure::Failed(error)) => {
            if canceled {
                SeedStartOutcome::Discarded
            } else {
                SeedStartOutcome::Failed(error)
            }
        }
    }
}
