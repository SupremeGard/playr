//! Effective torrent discovery policy shared by downloads and playback.

use std::path::PathBuf;

use playr::backend::download::{DiscoveryMode, TorrentDiscoveryConfig};

use crate::services::ProfileContext;

/// Environment override for torrent discovery. It can force local mode or
/// select the public default, but never downgrade an explicit local setting.
pub(crate) const TORRENT_DISCOVERY_ENV: &str = "PLAYR_TORRENT_DISCOVERY";

/// Resolve the effective discovery mode.
///
/// Explicit Local always wins. Test builds force Local. Otherwise an env
/// value may force Local; a public or invalid env value falls back to the
/// persisted mode.
#[must_use]
pub(crate) fn effective_discovery_mode(
    configured: DiscoveryMode,
    env_override: Option<&str>,
    force_local: bool,
) -> DiscoveryMode {
    if force_local || configured.is_local() {
        return DiscoveryMode::Local;
    }
    match env_override.and_then(DiscoveryMode::parse) {
        Some(DiscoveryMode::Local) => DiscoveryMode::Local,
        Some(DiscoveryMode::Public) | None => DiscoveryMode::Public,
    }
}

/// Build a discovery configuration from explicit inputs and policy.
#[must_use]
pub(crate) fn effective_torrent_discovery_config_with(
    state_dir: Option<PathBuf>,
    configured: DiscoveryMode,
    env_override: Option<&str>,
    force_local: bool,
) -> TorrentDiscoveryConfig {
    TorrentDiscoveryConfig::for_mode(
        effective_discovery_mode(configured, env_override, force_local),
        state_dir,
    )
}

/// Resolve the effective discovery configuration for the current profile and
/// environment.
#[must_use]
pub(crate) fn effective_torrent_discovery_config(
    ctx: Option<&ProfileContext>,
    configured: DiscoveryMode,
) -> TorrentDiscoveryConfig {
    let env_override = std::env::var(TORRENT_DISCOVERY_ENV).ok();
    effective_torrent_discovery_config_with(
        ctx.map(ProfileContext::state_dir),
        configured,
        env_override.as_deref(),
        cfg!(any(test, feature = "vistora-tests")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::StateHomeGuard;

    #[test]
    fn explicit_local_is_never_downgraded_by_environment() {
        assert_eq!(
            effective_discovery_mode(DiscoveryMode::Local, Some("public"), false),
            DiscoveryMode::Local
        );
        assert_eq!(
            effective_discovery_mode(DiscoveryMode::Local, Some("local"), false),
            DiscoveryMode::Local
        );
        assert_eq!(
            effective_discovery_mode(DiscoveryMode::Local, Some("garbage"), false),
            DiscoveryMode::Local
        );
        assert_eq!(
            effective_discovery_mode(DiscoveryMode::Public, Some("public"), false),
            DiscoveryMode::Public
        );
    }

    #[test]
    fn environment_and_test_builds_may_only_add_local_privacy() {
        assert_eq!(
            effective_discovery_mode(DiscoveryMode::Public, Some("local"), false),
            DiscoveryMode::Local
        );
        assert_eq!(
            effective_discovery_mode(DiscoveryMode::Public, None, true),
            DiscoveryMode::Local
        );
        assert_eq!(
            effective_discovery_mode(DiscoveryMode::Public, Some("public"), true),
            DiscoveryMode::Local
        );
        assert_eq!(
            effective_discovery_mode(DiscoveryMode::Public, Some("garbage"), false),
            DiscoveryMode::Public
        );
        assert_eq!(
            effective_discovery_mode(DiscoveryMode::Public, None, false),
            DiscoveryMode::Public
        );
    }

    #[test]
    fn effective_config_keeps_profile_state_dir_and_effective_mode() {
        let state = tempfile::tempdir().expect("state home");
        let _guard = StateHomeGuard::set(state.path());
        let ctx = ProfileContext::from_validated_slug(Some("alice".to_string()));
        let expected_state_dir = ctx.state_dir();
        let local = effective_torrent_discovery_config_with(
            Some(expected_state_dir.clone()),
            DiscoveryMode::Local,
            Some("public"),
            false,
        );
        assert_eq!(local.mode(), DiscoveryMode::Local);
        assert_eq!(local.state_dir(), Some(expected_state_dir.as_path()));

        let from_env_local = effective_torrent_discovery_config_with(
            Some(expected_state_dir.clone()),
            DiscoveryMode::Public,
            Some("local"),
            false,
        );
        assert_eq!(from_env_local.mode(), DiscoveryMode::Local);
        assert_eq!(
            from_env_local.state_dir(),
            Some(expected_state_dir.as_path())
        );

        let public = effective_torrent_discovery_config_with(
            Some(expected_state_dir.clone()),
            DiscoveryMode::Public,
            None,
            false,
        );
        assert_eq!(public.mode(), DiscoveryMode::Public);
        assert_eq!(public.state_dir(), Some(expected_state_dir.as_path()));

        let resolved = effective_torrent_discovery_config(Some(&ctx), DiscoveryMode::Local);
        assert_eq!(resolved.mode(), DiscoveryMode::Local);
        assert_eq!(resolved.state_dir(), Some(expected_state_dir.as_path()));
    }
}
