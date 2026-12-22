use super::{
    BootPlan, PinGateState, PinStatus, PinThrottle, Profile, ProfileContext, ProfileList,
    ProfilesState, Result, ServiceError, StateLockError, StateLockGuard, UserSettings,
    collections_service, command_palette, gated, profile_service, ratings_service, search_recents,
    settings_service, visibility_service, watchlist_service,
};

impl ProfilesState {
    pub(crate) fn boot_plan(visibility: visibility_service::VisibilityPolicy) -> BootPlan {
        let state_root = ProfileContext::capture_state_root_from_env();
        let guard = match StateLockGuard::try_acquire(state_root.as_deref()) {
            Ok(guard) => guard,
            Err(error) => {
                let mut plan = Self::boot_plan_lock_error(&error, state_root, visibility);
                plan.fallback_slug = profile_service::env_profile_slug();
                return plan;
            }
        };
        let boot = settings_service::load_for_boot(state_root.as_deref());
        let slug = boot
            .as_ref()
            .ok()
            .map_or_else(String::new, |settings| settings.profile.clone());
        let boot_profile = profile_service::load(state_root.as_deref(), &slug)
            .unwrap_or_else(|_| Profile::new(&slug));
        let profile_list = profile_service::list(state_root.as_deref());
        let mut plan = Self::boot_plan_with(
            boot,
            boot_profile,
            profile_list,
            visibility,
            state_root.clone(),
        );
        plan.state_lock = Some(guard);
        if plan.profile_boot_error.is_some() {
            plan.fallback_slug = profile_service::env_profile_slug();
        }
        plan
    }

    fn boot_plan_lock_error(
        error: &StateLockError,
        state_root: Option<std::path::PathBuf>,
        visibility: visibility_service::VisibilityPolicy,
    ) -> BootPlan {
        Self::boot_plan_with(
            Err(ServiceError::External(lock_error_message(error))),
            Profile::new(""),
            ProfileList::default(),
            visibility,
            state_root,
        )
    }

    pub(crate) fn boot_plan_with(
        boot: Result<UserSettings>,
        boot_profile: Profile,
        profile_list: ProfileList,
        visibility: visibility_service::VisibilityPolicy,
        state_root: Option<std::path::PathBuf>,
    ) -> BootPlan {
        let (settings, profile_boot_error, profile_ctx, fallback_slug) = match boot {
            Ok(settings) => {
                let slug = profile_service::parse_profile_slug(Some(&settings.profile));
                let ctx = ProfileContext::with_state_root(slug.clone(), state_root.clone());
                (settings, None, Some(ctx), slug)
            }
            Err(error) => (UserSettings::default(), Some(error.to_string()), None, None),
        };
        let pin_gate = if profile_boot_error.is_none() && boot_profile.pin_status.requires_unlock()
        {
            let corrupt = boot_profile.pin_status == PinStatus::Corrupt;
            Some(PinGateState {
                slug: settings.profile.clone(),
                label: boot_profile.label().to_string(),
                corrupt,
                throttle: PinThrottle::new(),
                verifying: false,
                message: corrupt
                    .then(|| "This profile's PIN data is damaged and it stays locked.".to_string()),
            })
        } else {
            None
        };
        let pin_locked = pin_gate.is_some();
        let settings = if pin_locked {
            UserSettings {
                profile: settings.profile.clone(),
                ..UserSettings::default()
            }
        } else {
            settings
        };
        let blocked = profile_boot_error.is_some() || pin_locked;
        let initial_recents = gated(blocked, profile_ctx.as_ref(), search_recents::list);
        let initial_recent_commands = gated(blocked, profile_ctx.as_ref(), command_palette::list);
        let initial_watchlist = gated(blocked, profile_ctx.as_ref(), |ctx| {
            visibility_service::visible_watchlist_items(watchlist_service::list(ctx), visibility)
        });
        let initial_collections = gated(blocked, profile_ctx.as_ref(), |ctx| {
            visibility_service::visible_collections(collections_service::list(ctx), visibility)
        });
        let initial_ratings = gated(blocked, profile_ctx.as_ref(), |ctx| {
            visibility_service::visible_rating_items(ratings_service::list(ctx), visibility)
        });
        BootPlan {
            settings,
            profile_boot_error,
            profile_ctx,
            state_root,
            fallback_slug,
            pin_gate,
            current_profile: boot_profile,
            profile_list,
            initial_recents,
            initial_recent_commands,
            initial_watchlist,
            initial_collections,
            initial_ratings,
            state_lock: None,
        }
    }
}

fn lock_error_message(error: &StateLockError) -> String {
    match error {
        StateLockError::Busy { path } => format!(
            "Another playr process is already using this state directory (lock file {}). Close it and restart VISTORA.",
            path.display()
        ),
        StateLockError::Io { path, source } => {
            format!(
                "Could not lock the state directory at {}: {source}",
                path.display()
            )
        }
    }
}
