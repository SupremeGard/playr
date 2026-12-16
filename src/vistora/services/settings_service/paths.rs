use std::path::PathBuf;

use super::super::profile_scoped_path;
use crate::history;

/// Settings file name, beside the history file.
pub(super) const SETTINGS_FILE: &str = "vistora-settings.json";

/// The settings file for this process, next to the watch history.
///
/// Profile-aware through `history::default_history_path`: with
/// `$PLAYR_PROFILE` selecting a named profile this is that profile's
/// file under `profiles/<slug>/`; otherwise the exact canonical
/// default-profile sibling path.
#[must_use]
pub fn settings_path() -> PathBuf {
    profile_scoped_path(SETTINGS_FILE, history::env_profile().as_deref())
}

/// The canonical (default-profile) settings file, next to the canonical
/// history path and ignoring any profile selection: the file existing
/// default-profile installs have always used, and the boot-time profile
/// selector ([`super::store::load_for_boot`] reads its `profile` field first).
#[must_use]
pub fn canonical_settings_path() -> PathBuf {
    profile_scoped_path(SETTINGS_FILE, None)
}

/// The settings file for `profile`: the canonical path for the default
/// profile (`None`, empty, or invalid — never a traversal) and
/// `profiles/<slug>/vistora-settings.json` beside the canonical
/// settings file for a valid named profile.
#[must_use]
pub fn settings_path_for_profile(profile: Option<&str>) -> PathBuf {
    profile_scoped_path(SETTINGS_FILE, profile)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::super::super::error::ServiceError;
    use super::super::model::UserSettings;
    use super::super::store::load_for_boot_from;
    use super::super::{canonical_settings_path, to_json_value};
    use super::*;
    use crate::history;

    #[test]
    fn settings_path_for_profile_keeps_default_canonical_and_nests_named() {
        let canonical_dir = history::canonical_history_path()
            .parent()
            .expect("parent")
            .to_path_buf();
        // Default (and invalid) -> exact legacy sibling path.
        assert_eq!(settings_path_for_profile(None), canonical_settings_path());
        assert_eq!(
            settings_path_for_profile(None),
            canonical_dir.join("vistora-settings.json")
        );
        assert_eq!(
            settings_path_for_profile(Some("../x")),
            canonical_settings_path()
        );
        assert_eq!(
            settings_path_for_profile(Some("")),
            canonical_settings_path()
        );
        // Named -> profiles/<slug>/vistora-settings.json.
        assert_eq!(
            settings_path_for_profile(Some("alice")),
            canonical_dir
                .join("profiles")
                .join("alice")
                .join("vistora-settings.json")
        );
    }

    #[test]
    fn boot_resolution_prefers_env_then_canonical_profile_then_default() {
        let dir = tempfile::tempdir().expect("tempdir");
        let canonical = dir.path().join("vistora-settings.json");
        let profile_path = |slug: &str| {
            dir.path()
                .join("profiles")
                .join(slug)
                .join("vistora-settings.json")
        };
        let write = |path: &Path, player: &str, profile: &str| {
            let settings = UserSettings {
                player: player.to_string(),
                profile: profile.to_string(),
                ..UserSettings::default()
            };
            fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            fs::write(
                path,
                serde_json::to_string_pretty(&to_json_value(&settings)).expect("json"),
            )
            .expect("write");
        };
        write(&canonical, "canonical-player", "alice");
        write(&profile_path("alice"), "alice-player", "alice");
        write(&profile_path("bob"), "bob-player", "bob");
        let profiles_root = dir.path().join("profiles");

        // No env: canonical file's profile selects alice's settings.
        let loaded =
            load_for_boot_from(&canonical, None, &profiles_root, &profile_path).expect("boot");
        assert_eq!(loaded.player, "alice-player");
        assert_eq!(loaded.profile, "alice");

        // Valid env wins over the canonical selector.
        let loaded = load_for_boot_from(&canonical, Some("bob"), &profiles_root, &profile_path)
            .expect("boot");
        assert_eq!(loaded.player, "bob-player");
        assert_eq!(loaded.profile, "bob");

        // Blank env is not explicit: canonical selector still applies.
        let loaded = load_for_boot_from(&canonical, Some("  "), &profiles_root, &profile_path)
            .expect("boot");
        assert_eq!(loaded.player, "alice-player");

        // Issue #51: an explicitly invalid env slug fails closed —
        // it must NOT silently load the canonical/default profile.
        let error = load_for_boot_from(&canonical, Some("../x"), &profiles_root, &profile_path)
            .expect_err("invalid explicit env slug must fail closed");
        assert!(
            matches!(&error, ServiceError::Message(text) if text.contains("../x")),
            "error names the bad slug: {error}"
        );

        // Canonical default profile: no env -> canonical settings verbatim.
        write(&canonical, "canonical-player", "");
        let loaded =
            load_for_boot_from(&canonical, None, &profiles_root, &profile_path).expect("boot");
        assert_eq!(loaded.player, "canonical-player");
        assert_eq!(loaded.profile, "");

        // Valid env with a missing profile file -> defaults carrying the
        // requested slug (per-profile prefs start fresh, never crash).
        let loaded = load_for_boot_from(&canonical, Some("carol"), &profiles_root, &profile_path)
            .expect("boot");
        assert_eq!(loaded.player, "vlc");
        assert_eq!(loaded.profile, "carol");
    }

    #[test]
    fn boot_rejects_invalid_canonical_profile_field() {
        // Issue #51: a hand-edited canonical `profile` that is set but
        // invalid/wrong-typed fails closed instead of selecting the
        // default profile (raw JSON: `to_json_value` would normalize
        // the bad slug away, so write it literally).
        for raw in [
            r#"{"player":"mpv","profile":"Alice"}"#,
            r#"{"player":"mpv","profile":42}"#,
        ] {
            let dir = tempfile::tempdir().expect("tempdir");
            let canonical = dir.path().join("vistora-settings.json");
            fs::write(&canonical, raw).expect("write canonical");
            let profiles_root = dir.path().join("profiles");
            let profile_path = |slug: &str| {
                dir.path()
                    .join("profiles")
                    .join(slug)
                    .join("vistora-settings.json")
            };
            let error = load_for_boot_from(&canonical, None, &profiles_root, &profile_path)
                .expect_err("invalid canonical profile must fail closed");
            assert!(
                matches!(&error, ServiceError::Message(text) if text.contains("invalid profile")),
                "{raw}: {error}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn boot_rejects_symlinked_profile_dir() {
        // Issue #51: `profiles/<slug>` as a symlink escaping the state
        // home is rejected at boot, before any profile file is read.
        let dir = tempfile::tempdir().expect("tempdir");
        let outside = tempfile::tempdir().expect("outside tempdir");
        let canonical = dir.path().join("vistora-settings.json");
        fs::write(&canonical, r#"{"player":"mpv","profile":"alice"}"#).expect("canonical");
        let profiles_root = dir.path().join("profiles");
        fs::create_dir_all(&profiles_root).expect("mkdir profiles");
        std::os::unix::fs::symlink(outside.path(), profiles_root.join("alice"))
            .expect("plant symlink");
        let profile_path = |slug: &str| {
            dir.path()
                .join("profiles")
                .join(slug)
                .join("vistora-settings.json")
        };
        let error = load_for_boot_from(&canonical, None, &profiles_root, &profile_path)
            .expect_err("symlinked profile dir must fail closed");
        assert!(
            matches!(&error, ServiceError::Containment(text) if text.contains("symlink")),
            "error: {error}"
        );
    }
}
