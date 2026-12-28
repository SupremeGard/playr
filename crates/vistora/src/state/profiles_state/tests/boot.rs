use super::*;

#[test]
fn boot_plan_boot_error_precedes_pin_gate_and_loads_nothing() {
    let boot_profile = profile_with_status("alice", PinStatus::Protected);
    let profile_list = profile_list_fixture();

    let plan = ProfilesState::boot_plan_with(
        Err(ServiceError::External("boot failed sentinel".to_string())),
        boot_profile.clone(),
        profile_list.clone(),
        visibility_service::VisibilityPolicy::new(visibility_service::Visibility::Enforce),
        None,
    );

    assert_eq!(plan.phase(), BootPhase::BootError, "boot error wins");
    assert!(plan.pin_gate.is_none(), "no PIN gate behind a boot error");
    assert!(plan.profile_ctx.is_none(), "boot error yields no ctx");
    assert_eq!(
        plan.settings,
        UserSettings::default(),
        "boot error yields default settings"
    );
    assert_eq!(
        plan.profile_boot_error.as_deref(),
        Some("boot failed sentinel")
    );
    assert!(plan.initial_recents.is_empty(), "recents stay empty");
    assert!(
        plan.initial_recent_commands.is_empty(),
        "recent commands stay empty"
    );
    assert!(plan.initial_watchlist.is_empty(), "watchlist stays empty");
    assert!(
        plan.initial_collections.is_empty(),
        "collections stay empty"
    );
    assert!(plan.initial_ratings.is_empty(), "ratings stay empty");
    assert_eq!(plan.current_profile, boot_profile, "profile passes through");
    assert_eq!(plan.profile_list, profile_list, "list passes through");
    assert!(!plan.pin_locked(), "boot error is not a PIN lock");
    assert!(plan.gated(), "boot error gates loads");
}

#[test]
fn boot_plan_locked_protected_blanks_settings_and_loads_nothing() {
    let plan = ProfilesState::boot_plan_with(
        Ok(alice_settings()),
        profile_with_status("alice", PinStatus::Protected),
        profile_list_fixture(),
        visibility_service::VisibilityPolicy::new(visibility_service::Visibility::Enforce),
        None,
    );

    assert_eq!(plan.phase(), BootPhase::Locked);
    let gate = plan.pin_gate.as_ref().expect("protected profile gates");
    assert_eq!(gate.slug, "alice");
    assert_eq!(gate.label, "alice");
    assert!(!gate.corrupt, "protected is not corrupt");
    assert!(gate.message.is_none(), "fresh gate has no message");
    assert!(!gate.verifying, "fresh gate is not verifying");
    assert_eq!(
        plan.profile_ctx,
        Some(ProfileContext::with_state_root(
            Some("alice".to_string()),
            None
        )),
        "ctx derives from the validated slug and explicit root exactly once"
    );
    assert_eq!(plan.settings.profile, "alice", "slug survives blanking");
    assert_eq!(
        plan.settings,
        UserSettings {
            profile: "alice".to_string(),
            ..UserSettings::default()
        },
        "everything else is blanked while locked"
    );
    assert!(plan.initial_recents.is_empty(), "recents stay empty");
    assert!(
        plan.initial_recent_commands.is_empty(),
        "recent commands stay empty"
    );
    assert!(plan.initial_watchlist.is_empty(), "watchlist stays empty");
    assert!(
        plan.initial_collections.is_empty(),
        "collections stay empty"
    );
    assert!(plan.initial_ratings.is_empty(), "ratings stay empty");
    assert!(plan.pin_locked(), "gate set means PIN-locked");
    assert!(plan.gated(), "PIN lock gates loads");
}

#[test]
fn boot_plan_corrupt_pin_fails_closed_with_damaged_message() {
    let plan = ProfilesState::boot_plan_with(
        Ok(alice_settings()),
        profile_with_status("alice", PinStatus::Corrupt),
        profile_list_fixture(),
        visibility_service::VisibilityPolicy::new(visibility_service::Visibility::Enforce),
        None,
    );

    assert_eq!(plan.phase(), BootPhase::Locked);
    let gate = plan.pin_gate.as_ref().expect("corrupt profile gates");
    assert!(gate.corrupt, "corrupt credential block fails closed");
    assert_eq!(
        gate.message.as_deref(),
        Some("This profile's PIN data is damaged and it stays locked.")
    );
}

#[test]
fn boot_plan_corrupt_metadata_json_fails_closed_across_restart() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = StateHomeGuard::set(dir.path());
    let playr_dir = dir.path().join("playr");
    std::fs::create_dir_all(&playr_dir).expect("state dir");
    std::fs::write(playr_dir.join("vistora-settings.json"), r#"{"profile":""}"#)
        .expect("seed settings");
    std::fs::write(playr_dir.join("profile.json"), "{not valid json")
        .expect("seed corrupt profile metadata");

    for attempt in 0..2 {
        let plan = ProfilesState::boot_plan(visibility_service::VisibilityPolicy::new(
            visibility_service::Visibility::Enforce,
        ));

        assert_eq!(plan.phase(), BootPhase::Locked, "attempt {attempt}");
        let gate = plan.pin_gate.as_ref().expect("corrupt metadata gates");
        assert!(
            gate.corrupt,
            "corrupt metadata fails closed on attempt {attempt}"
        );
        assert_eq!(
            gate.message.as_deref(),
            Some("This profile's PIN data is damaged and it stays locked.")
        );
        assert_eq!(plan.current_profile.pin_status, PinStatus::Corrupt);
        assert!(plan.gated(), "no state loads while corrupt and locked");
        assert!(plan.initial_recents.is_empty(), "recents stay empty");
        assert!(plan.initial_watchlist.is_empty(), "watchlist stays empty");
    }
}

#[test]
fn boot_plan_unlocked_derives_ctx_once_and_loads_from_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = StateHomeGuard::set(dir.path());
    let alice_ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let default_ctx = ProfileContext::from_validated_slug(None);
    search_recents::save(&alice_ctx, &["alice-only".to_string()]).expect("save alice recents");
    search_recents::save(&default_ctx, &["default-only".to_string()])
        .expect("save default recents");

    let plan = ProfilesState::boot_plan_with(
        Ok(alice_settings()),
        Profile::new("alice"),
        profile_list_fixture(),
        visibility_service::VisibilityPolicy::new(visibility_service::Visibility::Enforce),
        Some(dir.path().to_path_buf()),
    );

    assert_eq!(plan.phase(), BootPhase::Ready);
    assert_eq!(plan.profile_ctx.as_ref(), Some(&alice_ctx));
    assert_eq!(
        plan.profile_ctx.as_ref().map(|ctx| ctx.slug()),
        Some(Some("alice")),
        "ctx slug is alice"
    );
    assert_eq!(
        plan.settings.player, "alice-player-sentinel",
        "unlocked settings are not blanked"
    );
    assert_eq!(plan.settings.profile, "alice");
    assert_eq!(
        plan.initial_recents,
        vec!["alice-only".to_string()],
        "recents load from alice's ctx, not the default profile"
    );
    assert!(!plan.pin_locked(), "unprotected profile is not locked");
    assert!(!plan.gated(), "ready boot does not gate loads");
}

#[test]
fn boot_plan_default_profile_boots_ready() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = StateHomeGuard::set(dir.path());

    let plan = ProfilesState::boot_plan_with(
        Ok(UserSettings::default()),
        Profile::new(""),
        profile_list_fixture(),
        visibility_service::VisibilityPolicy::new(visibility_service::Visibility::Enforce),
        Some(dir.path().to_path_buf()),
    );

    assert_eq!(plan.phase(), BootPhase::Ready);
    assert_eq!(
        plan.profile_ctx,
        Some(ProfileContext::with_state_root(
            None,
            Some(dir.path().to_path_buf())
        )),
        "default profile ctx is the validated None slug at the explicit root"
    );
    assert!(plan.pin_gate.is_none(), "default profile has no gate");
    assert_eq!(plan.settings, UserSettings::default());
    assert!(
        plan.initial_recents.is_empty(),
        "empty state home loads empty"
    );
}

fn sorted_entries(dir: &std::path::Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .expect("read dir")
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn boot_plan_busy_returns_boot_error_without_state_reads_or_writes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = StateHomeGuard::set(dir.path());
    let playr_dir = dir.path().join("playr");
    std::fs::create_dir_all(&playr_dir).expect("state dir");
    let settings_path = playr_dir.join("vistora-settings.json");
    std::fs::write(&settings_path, "{not valid json").expect("seed corrupt settings");
    let profile_path = playr_dir.join("profile.json");
    std::fs::write(&profile_path, "{also not json").expect("seed corrupt profile metadata");
    let lock_path = playr_dir.join("playr-state.lock");
    let held = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .expect("open lock file");
    held.try_lock()
        .expect("hold raw OS lock simulating another process");
    let entries_before = sorted_entries(&playr_dir);

    let plan = ProfilesState::boot_plan(visibility_service::VisibilityPolicy::new(
        visibility_service::Visibility::Enforce,
    ));

    assert_eq!(plan.phase(), BootPhase::BootError);
    assert!(plan.profile_ctx.is_none(), "boot error yields no ctx");
    assert!(
        plan.state_lock.is_none(),
        "busy boot does not carry a guard"
    );
    assert_eq!(plan.settings, UserSettings::default());
    assert!(plan.initial_recents.is_empty(), "recents stay empty");
    assert!(
        plan.initial_recent_commands.is_empty(),
        "recent commands stay empty"
    );
    assert!(plan.initial_watchlist.is_empty(), "watchlist stays empty");
    assert!(
        plan.initial_collections.is_empty(),
        "collections stay empty"
    );
    assert!(plan.initial_ratings.is_empty(), "ratings stay empty");
    let message = plan.profile_boot_error.as_deref().expect("boot error");
    assert!(
        message.contains("already using this state directory"),
        "clear busy message: {message}"
    );
    assert_eq!(plan.fallback_slug, profile_service::env_profile_slug());
    assert_eq!(
        std::fs::read_to_string(&settings_path).expect("settings unchanged"),
        "{not valid json"
    );
    assert_eq!(
        std::fs::read_to_string(&profile_path).expect("profile metadata unchanged"),
        "{also not json"
    );
    assert_eq!(
        sorted_entries(&playr_dir),
        entries_before,
        "busy boot must not read/write or quarantine state files"
    );
    drop(held);
}

#[test]
fn boot_plan_ready_acquires_lock_and_drops_it_with_the_plan() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = StateHomeGuard::set(dir.path());

    let plan = ProfilesState::boot_plan(visibility_service::VisibilityPolicy::new(
        visibility_service::Visibility::Enforce,
    ));

    assert_eq!(plan.phase(), BootPhase::Ready);
    assert!(
        plan.state_lock.is_some(),
        "ready plan carries the lock guard"
    );
    let lock_path = dir.path().join("playr").join("playr-state.lock");
    assert!(
        lock_path.is_file(),
        "lock file created at canonical state dir"
    );
    let probe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock_path)
        .expect("open lock file");
    assert!(
        probe.try_lock().is_err(),
        "ready plan holds the OS lock against another process"
    );
    drop(probe);

    drop(plan);
    let probe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock_path)
        .expect("open lock file");
    probe
        .try_lock()
        .expect("dropping the ready plan releases the OS lock");
}

#[test]
fn boot_plan_boot_error_still_holds_state_lock_until_plan_drops() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = StateHomeGuard::set(dir.path());
    let playr_dir = dir.path().join("playr");
    std::fs::create_dir_all(&playr_dir).expect("state dir");
    std::fs::write(
        playr_dir.join("vistora-settings.json"),
        r#"{"profile":"Invalid Slug!"}"#,
    )
    .expect("seed invalid profile settings");

    let plan = ProfilesState::boot_plan(visibility_service::VisibilityPolicy::new(
        visibility_service::Visibility::Enforce,
    ));

    assert_eq!(plan.phase(), BootPhase::BootError);
    assert!(plan.profile_boot_error.is_some(), "boot validation error");
    assert!(
        plan.state_lock.is_some(),
        "boot-error plan still carries the acquired view-lifetime lock"
    );
    let lock_path = playr_dir.join("playr-state.lock");
    let probe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock_path)
        .expect("open lock file");
    assert!(
        probe.try_lock().is_err(),
        "boot-error plan holds the OS lock against another process"
    );
    drop(probe);

    drop(plan);
    let probe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&lock_path)
        .expect("open lock file");
    probe
        .try_lock()
        .expect("dropping the boot-error plan releases the OS lock");
}

#[test]
fn boot_plan_lock_io_error_returns_boot_error_without_state_reads() {
    let dir = tempfile::tempdir().expect("tempdir");
    let _state_home = StateHomeGuard::set(dir.path());
    std::fs::write(dir.path().join("playr"), "not a directory").expect("block state dir");

    let plan = ProfilesState::boot_plan(visibility_service::VisibilityPolicy::new(
        visibility_service::Visibility::Enforce,
    ));

    assert_eq!(plan.phase(), BootPhase::BootError);
    assert!(plan.state_lock.is_none());
    let message = plan.profile_boot_error.as_deref().expect("boot error");
    assert!(
        message.contains("Could not lock the state directory"),
        "clear IO message: {message}"
    );
    assert_eq!(plan.fallback_slug, profile_service::env_profile_slug());
}

#[test]
fn boot_plan_gated_never_calls_loader_when_blocked_or_ctxless() {
    let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
    let calls = Cell::new(0);

    let blocked: Vec<String> = gated(true, Some(&ctx), |_ctx| {
        calls.set(calls.get() + 1);
        vec!["loaded".to_string()]
    });
    assert!(blocked.is_empty(), "blocked yields the default");
    assert_eq!(calls.get(), 0, "blocked never calls the loader");

    let ctxless: Vec<String> = gated(false, None, |_ctx| {
        calls.set(calls.get() + 1);
        vec!["loaded".to_string()]
    });
    assert!(ctxless.is_empty(), "ctx-less yields the default");
    assert_eq!(calls.get(), 0, "ctx-less never calls the loader");

    let loaded: Vec<String> = gated(false, Some(&ctx), |loaded_ctx| {
        calls.set(calls.get() + 1);
        assert_eq!(loaded_ctx.slug(), Some("alice"));
        vec!["loaded".to_string()]
    });
    assert_eq!(loaded, vec!["loaded".to_string()]);
    assert_eq!(calls.get(), 1, "unblocked with ctx calls the loader once");
}
