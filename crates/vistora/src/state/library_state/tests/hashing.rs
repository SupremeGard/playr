use super::*;

#[test]
fn duplicate_hashing_begin_and_stop_transitions_on_library_state() {
    let mut state = super::LibraryState {
        library: Vec::new(),
        library_dirs: Vec::new(),
        library_state: super::LoadState::Ready,
        library_generation: 0,
        library_scan_report: super::library_service::ScanReport::default(),
        library_scan_progress: super::library_service::ScanProgress::default(),
        library_scan_cancel: None,
        library_sizes: std::collections::BTreeMap::new(),
        duplicate_view: false,
        duplicate_hashes: super::library_service::HashCache::new(),
        duplicate_hash_running: false,
        duplicate_hash_progress: super::library_service::HashProgress::default(),
        duplicate_hash_generation: 0,
        duplicate_hash_cancel: None,
        duplicate_hash_message: Some("stale".to_string()),
        duplicate_hash_playback_blocked: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(
            false,
        )),
        pool_rev: 0,
    };

    let (generation, cancel) = state.begin_hashing(3);
    assert_eq!(generation, 1, "begin_hashing bumps the generation once");
    assert_eq!(
        state.duplicate_hash_generation, 1,
        "state generation matches the returned generation"
    );
    assert!(
        state.duplicate_hash_running,
        "begin_hashing marks the job running"
    );
    assert_eq!(
        state.duplicate_hash_progress,
        super::library_service::HashProgress {
            completed: 0,
            total: 3,
        },
        "begin_hashing resets progress to 0 of total"
    );
    assert!(
        state.duplicate_hash_message.is_none(),
        "begin_hashing clears the stale message"
    );
    assert!(
        !cancel.is_cancelled(),
        "a fresh begin_hashing token is not cancelled"
    );

    state.stop_hashing();
    assert_eq!(
        state.duplicate_hash_generation, 2,
        "stop_hashing bumps the generation again"
    );
    assert!(
        !state.duplicate_hash_running,
        "stop_hashing marks the job not running"
    );
    assert!(
        cancel.is_cancelled(),
        "stop_hashing cancels the running job's token"
    );
    assert!(
        state.duplicate_hash_cancel.is_none(),
        "stop_hashing drops the job's token"
    );
    assert_eq!(
        state.duplicate_hash_message.as_deref(),
        Some("Hashing cancelled."),
        "stop_hashing states the cancellation when a job was running"
    );

    state.stop_hashing();
    assert_eq!(
        state.duplicate_hash_generation, 3,
        "a second stop_hashing still bumps the generation"
    );
    assert!(
        state.duplicate_hash_message.is_none(),
        "stop_hashing with no job running clears the message"
    );
}

#[test]
fn library_pool_rev_bumps_and_wraps() {
    let mut state = library_state_fixture();
    assert_eq!(state.pool_rev, 0, "fixture starts at revision 0");
    state.bump_pool_rev();
    assert_eq!(state.pool_rev, 1, "bump increments by one");
    state.pool_rev = u64::MAX;
    state.bump_pool_rev();
    assert_eq!(state.pool_rev, 0, "bump wraps instead of overflowing");
}

#[test]
fn library_hash_start_gates_refusals_and_ready_targets() {
    let gate = |locked: bool, opted_in: bool, playback_active: bool| super::HashStartGate {
        locked,
        opted_in,
        playback_active,
    };
    let mut state = library_state_fixture();
    assert_eq!(
        state.hash_start(gate(true, true, false)),
        super::HashStart::RefusedSilently,
        "locked profile refuses silently"
    );
    assert_eq!(
        state.hash_start(gate(false, false, false)),
        super::HashStart::RefusedSilently,
        "opted-out refuses silently"
    );
    state.duplicate_hash_running = true;
    assert_eq!(
        state.hash_start(gate(false, true, false)),
        super::HashStart::RefusedSilently,
        "already running refuses silently"
    );
    state.duplicate_hash_running = false;
    assert_eq!(
        state.duplicate_hash_message, None,
        "silent refusals state nothing"
    );

    assert_eq!(
        state.hash_start(gate(false, true, true)),
        super::HashStart::RefusedWithMessage,
        "playback active refuses with a message"
    );
    assert!(
        state
            .duplicate_hash_message
            .as_deref()
            .is_some_and(|m| m.starts_with("Hashing will not run while playback")),
        "playback message states the block"
    );

    state.library_state = super::LoadState::Loading;
    assert_eq!(
        state.hash_start(gate(false, true, false)),
        super::HashStart::RefusedWithMessage,
        "scan in flight refuses with a message"
    );
    assert!(
        state
            .duplicate_hash_message
            .as_deref()
            .is_some_and(|m| m.starts_with("Wait for the library scan")),
        "scan message states the wait"
    );
    state.library_state = super::LoadState::Ready;

    assert_eq!(
        state.hash_start(gate(false, true, false)),
        super::HashStart::RefusedWithMessage,
        "no candidates refuses with a message"
    );
    assert_eq!(
        state.duplicate_hash_message.as_deref(),
        Some("No same-size duplicate candidates to hash.")
    );

    let local_ref = |path: &str| super::MediaRef {
        id: path.to_string(),
        title: "Sintel".to_string(),
        kind: crate::services::MediaKind::Movie,
        source_label: "Local Library".to_string(),
        play_target: Some(path.to_string()),
        ..super::MediaRef::default()
    };
    state.library = vec![local_ref("/films/a.mp4"), local_ref("/films/b.mp4")];
    state.library_sizes = std::collections::BTreeMap::from([
        ("/films/a.mp4".to_string(), 100_u64),
        ("/films/b.mp4".to_string(), 100_u64),
    ]);
    match state.hash_start(gate(false, true, false)) {
        super::HashStart::Ready(targets) => {
            assert_eq!(targets.len(), 2, "both same-size members are targets");
        }
        other => panic!("expected Ready targets, got {other:?}"),
    }
}
