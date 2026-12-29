use std::collections::HashMap;
use std::path::PathBuf;

use super::super::handles::{ActiveHandle, ShareHandle};
use super::super::{ProfileContext, ShareProgress};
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StartedShare {
    pub(crate) name: String,
    pub(crate) source: PathBuf,
    pub(crate) infohash: String,
    pub(crate) magnet: String,
    pub(crate) progress: ShareProgress,
}

pub(crate) struct PreparedShare {
    pub(crate) handle: ShareHandle,
    pub(crate) started: StartedShare,
}

pub(crate) enum ShareStartSubmission {
    Unavailable,
    Submitted(super::CompletionReceiver<ShareStartOutcome>),
}

pub(crate) enum ShareStartOutcome {
    Started(StartedShare),
    Failed(String),
    Unavailable,
}

pub(super) fn run_share_start<F>(
    shared: &RuntimeShared,
    id: &str,
    profile_ctx: &ProfileContext,
    start: F,
) -> ShareStartOutcome
where
    F: FnOnce() -> Result<PreparedShare, String>,
{
    {
        let state = shared.state.lock().expect("download runtime lock poisoned");
        if state.shutting_down {
            return ShareStartOutcome::Unavailable;
        }
    }
    match start() {
        Ok(prepared) => finish_share_start(shared, id, profile_ctx, prepared),
        Err(message) => ShareStartOutcome::Failed(message),
    }
}

fn finish_share_start(
    shared: &RuntimeShared,
    id: &str,
    profile_ctx: &ProfileContext,
    prepared: PreparedShare,
) -> ShareStartOutcome {
    let PreparedShare { handle, started } = prepared;
    let mut state = shared.state.lock().expect("download runtime lock poisoned");
    if state.shutting_down || state.shares.contains_key(id) {
        drop(state);
        handle.stop();
        super::remove_share_torrent(profile_ctx, id);
        return ShareStartOutcome::Unavailable;
    }
    state.shares.insert(id.to_string(), handle);
    state
        .pending_share_cleanups
        .insert(id.to_string(), profile_ctx.clone());
    drop(state);
    ShareStartOutcome::Started(started)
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
