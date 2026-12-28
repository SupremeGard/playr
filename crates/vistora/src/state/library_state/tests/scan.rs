use super::*;

#[test]
fn library_scan_begin_scan_cancels_previous_token() {
    let mut state = library_state_fixture();
    let (first_generation, first_cancel) = state.begin_scan();
    assert_eq!(
        first_generation, 1,
        "first begin_scan starts at generation 1"
    );
    assert!(
        !first_cancel.is_cancelled(),
        "first token starts uncancelled"
    );

    let (second_generation, second_cancel) = state.begin_scan();

    assert_eq!(
        second_generation, 2,
        "second begin_scan bumps generation 1 -> 2"
    );
    assert!(
        first_cancel.is_cancelled(),
        "the superseded scan token observes cancellation"
    );
    assert!(
        !second_cancel.is_cancelled(),
        "the replacement scan token stays uncancelled"
    );
    assert!(
        state
            .library_scan_cancel
            .as_ref()
            .is_some_and(|token| !token.is_cancelled()),
        "begin_scan installs the fresh replacement token"
    );
    assert_eq!(
        state.library_state,
        super::LoadState::Loading,
        "begin_scan keeps the scan loading"
    );
}

#[test]
fn library_scan_begin_scan_bumps_generation_and_installs_token() {
    let mut state = library_state_fixture();
    state.library_scan_progress = super::library_service::ScanProgress {
        files_seen: 7,
        dirs_seen: 3,
    };

    let (generation, cancel) = state.begin_scan();
    assert_eq!(generation, 1, "begin_scan bumps generation 0 -> 1");
    assert_eq!(
        state.library_generation, 1,
        "state generation matches the returned generation"
    );
    assert_eq!(
        state.library_state,
        super::LoadState::Loading,
        "begin_scan marks the scan loading"
    );
    assert!(
        state
            .library_scan_cancel
            .as_ref()
            .is_some_and(|token| !token.is_cancelled()),
        "begin_scan installs a fresh, uncancelled token"
    );
    assert!(
        !cancel.is_cancelled(),
        "the returned begin_scan token is not cancelled"
    );
    assert_eq!(
        state.library_scan_progress,
        super::library_service::ScanProgress::default(),
        "begin_scan resets the progress mirror"
    );
    assert!(
        state.is_scan_current(generation),
        "the fresh generation is scan-current while loading"
    );
    assert!(
        !state.is_scan_current(0),
        "the previous generation is no longer scan-current"
    );

    state.library_scan_progress = super::library_service::ScanProgress {
        files_seen: 9,
        dirs_seen: 4,
    };
    let (generation, cancel) = state.begin_scan();
    assert_eq!(generation, 2, "a second begin_scan bumps generation to 2");
    assert_eq!(
        state.library_generation, 2,
        "state generation matches the second returned generation"
    );
    assert!(
        !cancel.is_cancelled(),
        "the second begin_scan token is fresh and uncancelled"
    );
    assert_eq!(
        state.library_scan_progress,
        super::library_service::ScanProgress::default(),
        "the second begin_scan resets the progress mirror again"
    );
    assert!(
        state.is_scan_current(2),
        "the second generation is scan-current while loading"
    );
    assert!(
        !state.is_scan_current(1),
        "the first generation is stale after the second begin_scan"
    );
}
#[test]
fn library_scan_apply_complete_replaces_library_and_prunes_hashes() {
    let mut state = library_state_fixture();
    let (generation, _) = state.begin_scan();
    state.library = vec![MediaRef {
        id: "/lib/Old (2000).mkv".to_string(),
        title: "Old".to_string(),
        ..MediaRef::default()
    }];
    state.library_scan_progress = super::library_service::ScanProgress {
        files_seen: 4,
        dirs_seen: 2,
    };
    state.duplicate_hashes.insert(
        "/lib/Stale (1999).mkv".to_string(),
        scan_test_file_hash("/lib/Stale (1999).mkv", "stale", 999),
    );
    state.duplicate_hashes.insert(
        "/lib/New (2024).mkv".to_string(),
        scan_test_file_hash("/lib/New (2024).mkv", "valid", 123),
    );

    let report = super::library_service::ScanReport {
        missing_dirs: vec![std::path::PathBuf::from("/missing")],
        ..Default::default()
    };
    let sizes = std::collections::BTreeMap::from([("/lib/New (2024).mkv".to_string(), 123)]);
    let applied = state.apply_scan_outcome(
        generation,
        vec!["/lib".to_string()],
        super::library_service::IndexedScanOutcome::Complete(
            vec![MediaRef {
                id: "/lib/New (2024).mkv".to_string(),
                title: "New".to_string(),
                ..MediaRef::default()
            }],
            report.clone(),
            sizes.clone(),
        ),
    );

    assert_eq!(
        applied,
        super::ScanApplied::Complete,
        "a current completion applies as Complete"
    );
    assert_eq!(
        state.library_dirs,
        vec!["/lib".to_string()],
        "a complete scan replaces the library dirs"
    );
    assert_eq!(
        state.library.len(),
        1,
        "a complete scan replaces the library"
    );
    assert_eq!(
        state.library[0].id, "/lib/New (2024).mkv",
        "a complete scan installs the scanned ref"
    );
    assert_eq!(
        state.library_sizes, sizes,
        "a complete scan replaces the size map"
    );
    assert_eq!(
        state.library_scan_report, report,
        "a complete scan replaces the scan report"
    );
    assert!(
        state.library_scan_cancel.is_none(),
        "applying a completion clears the scan token"
    );
    assert_eq!(
        state.library_scan_progress,
        super::library_service::ScanProgress::default(),
        "applying a completion resets the progress mirror"
    );
    assert_eq!(
        state.library_state,
        super::LoadState::Ready,
        "applying a completion marks the library ready"
    );
    assert!(
        !state.is_scan_current(generation),
        "a ready scan is no longer scan-current"
    );
    assert_eq!(
        state.duplicate_hashes.len(),
        1,
        "pruning keeps only the hash still matching the new library"
    );
    assert!(
        state.duplicate_hashes.contains_key("/lib/New (2024).mkv"),
        "the stamp-matching hash survives pruning"
    );
    assert!(
        !state.duplicate_hashes.contains_key("/lib/Stale (1999).mkv"),
        "the stale hash is pruned on completion"
    );
}
#[test]
fn library_scan_apply_cancelled_keeps_previous_library() {
    let mut state = library_state_fixture();
    let (generation, _) = state.begin_scan();
    let old_report = super::library_service::ScanReport {
        missing_dirs: vec![std::path::PathBuf::from("/old-missing")],
        ..Default::default()
    };
    let old_sizes = std::collections::BTreeMap::from([("/lib/Old (2000).mkv".to_string(), 42)]);
    state.library = vec![MediaRef {
        id: "/lib/Old (2000).mkv".to_string(),
        title: "Old".to_string(),
        ..MediaRef::default()
    }];
    state.library_dirs = vec!["/old".to_string()];
    state.library_scan_report = old_report.clone();
    state.library_sizes = old_sizes.clone();
    state.library_scan_progress = super::library_service::ScanProgress {
        files_seen: 6,
        dirs_seen: 2,
    };

    let applied = state.apply_scan_outcome(
        generation,
        vec!["/new".to_string()],
        super::library_service::IndexedScanOutcome::Cancelled,
    );

    assert_eq!(
        applied,
        super::ScanApplied::Cancelled,
        "a current cancellation applies as Cancelled"
    );
    assert_eq!(
        state.library.len(),
        1,
        "a cancelled scan keeps the previous library"
    );
    assert_eq!(
        state.library[0].id, "/lib/Old (2000).mkv",
        "a cancelled scan keeps the previous ref"
    );
    assert_eq!(
        state.library_dirs,
        vec!["/old".to_string()],
        "a cancelled scan keeps the previous dirs"
    );
    assert_eq!(
        state.library_scan_report, old_report,
        "a cancelled scan keeps the previous report"
    );
    assert_eq!(
        state.library_sizes, old_sizes,
        "a cancelled scan keeps the previous size map"
    );
    assert!(
        state.library_scan_cancel.is_none(),
        "applying a cancellation clears the scan token"
    );
    assert_eq!(
        state.library_scan_progress,
        super::library_service::ScanProgress::default(),
        "applying a cancellation resets the progress mirror"
    );
    assert_eq!(
        state.library_state,
        super::LoadState::Ready,
        "applying a cancellation marks the library ready"
    );
    assert!(
        !state.is_scan_current(generation),
        "a ready (cancelled) scan is no longer scan-current"
    );
}
#[test]
fn library_scan_apply_stale_changes_nothing() {
    let mut state = library_state_fixture();
    let (generation, _) = state.begin_scan();
    let old_report = super::library_service::ScanReport {
        missing_dirs: vec![std::path::PathBuf::from("/old-missing")],
        ..Default::default()
    };
    let old_sizes = std::collections::BTreeMap::from([("/lib/Old (2000).mkv".to_string(), 42)]);
    let progress = super::library_service::ScanProgress {
        files_seen: 5,
        dirs_seen: 1,
    };
    state.library = vec![MediaRef {
        id: "/lib/Old (2000).mkv".to_string(),
        title: "Old".to_string(),
        ..MediaRef::default()
    }];
    state.library_dirs = vec!["/old".to_string()];
    state.library_scan_report = old_report.clone();
    state.library_sizes = old_sizes.clone();
    state.library_scan_progress = progress;

    let applied = state.apply_scan_outcome(
        generation + 1,
        vec!["/new".to_string()],
        super::library_service::IndexedScanOutcome::Complete(
            vec![MediaRef {
                id: "/lib/New (2024).mkv".to_string(),
                title: "New".to_string(),
                ..MediaRef::default()
            }],
            super::library_service::ScanReport::default(),
            std::collections::BTreeMap::from([("/lib/New (2024).mkv".to_string(), 123)]),
        ),
    );

    assert_eq!(
        applied,
        super::ScanApplied::Stale,
        "a wrong generation applies as Stale"
    );
    assert_eq!(
        state.library.len(),
        1,
        "a stale completion keeps the library intact"
    );
    assert_eq!(
        state.library[0].id, "/lib/Old (2000).mkv",
        "a stale completion does not install its ref"
    );
    assert_eq!(
        state.library_dirs,
        vec!["/old".to_string()],
        "a stale completion keeps the previous dirs"
    );
    assert_eq!(
        state.library_scan_report, old_report,
        "a stale completion keeps the previous report"
    );
    assert_eq!(
        state.library_sizes, old_sizes,
        "a stale completion keeps the previous size map"
    );
    assert!(
        state
            .library_scan_cancel
            .as_ref()
            .is_some_and(|token| !token.is_cancelled()),
        "a stale completion leaves the in-flight token installed"
    );
    assert_eq!(
        state.library_scan_progress, progress,
        "a stale completion leaves the progress mirror untouched"
    );
    assert_eq!(
        state.library_state,
        super::LoadState::Loading,
        "a stale completion leaves the scan loading"
    );
    assert!(
        state.is_scan_current(generation),
        "the current generation is still scan-current after a stale apply"
    );
}

#[test]
fn library_progress_mirroring_reports_change_and_poll_activity() {
    let mut state = library_state_fixture();
    let (generation, _cancel) = state.begin_scan();
    let snapshot = super::library_service::ScanProgress {
        files_seen: 3,
        dirs_seen: 0,
    };
    assert!(
        state.note_scan_progress(snapshot),
        "a differing snapshot is a change"
    );
    assert_eq!(state.library_scan_progress, snapshot, "snapshot stored");
    assert!(
        !state.note_scan_progress(snapshot),
        "repeating the same snapshot is not a change"
    );
    assert!(state.is_scan_current(generation), "scan still current");
    assert!(
        !state.is_scan_current(generation + 1),
        "a newer generation supersedes the poller"
    );

    let (hash_gen, _hash_cancel) = state.begin_hashing(2);
    assert!(
        state.hash_poll_active(hash_gen),
        "current running job polls"
    );
    assert!(
        !state.hash_poll_active(hash_gen + 1),
        "stale generation stops polling"
    );
    let hash_snapshot = super::library_service::HashProgress {
        completed: 1,
        total: 2,
    };
    assert!(
        state.note_hash_progress(hash_snapshot),
        "differing hash progress is a change"
    );
    assert!(
        !state.note_hash_progress(hash_snapshot),
        "repeated hash progress is not a change"
    );
    state.stop_hashing();
    assert!(
        !state.hash_poll_active(hash_gen),
        "a stopped job stops polling"
    );
}

#[test]
fn overlapping_library_loads_keep_only_the_fresh_generation() {
    let first_load = 1_u64;
    let second_load = 2_u64;
    assert!(!library_generation_is_current(first_load, second_load));
    assert!(library_generation_is_current(second_load, second_load));
    assert!(library_generation_is_current(0, 0));
    assert!(!library_generation_is_current(0, u64::MAX));
}
