use std::path::{Path, PathBuf};

use super::super::super::profile_scoped_path;

pub(super) const SETTINGS_FILE: &str = "vistora-settings.json";

#[must_use]
pub(crate) fn canonical_settings_path(state_home: Option<&Path>) -> PathBuf {
    profile_scoped_path(state_home, SETTINGS_FILE, None)
}

#[must_use]
pub(crate) fn settings_path_for_profile(
    state_home: Option<&Path>,
    profile: Option<&str>,
) -> PathBuf {
    profile_scoped_path(state_home, SETTINGS_FILE, profile)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::super::super::super::error::ServiceError;
    use super::super::model::UserSettings;
    use super::super::store::load_for_boot_from;
    use super::super::{canonical_settings_path, to_json_value};
    use super::*;

    #[test]
    fn settings_path_for_profile_keeps_default_canonical_and_nests_named() {
        let dir = tempfile::tempdir().expect("tempdir");
        let root = Some(dir.path());
        let canonical_dir = dir.path().join("playr");
        assert_eq!(
            settings_path_for_profile(root, None),
            canonical_settings_path(root)
        );
        assert_eq!(
            settings_path_for_profile(root, None),
            canonical_dir.join("vistora-settings.json")
        );
        assert_eq!(
            settings_path_for_profile(root, Some("../x")),
            canonical_settings_path(root)
        );
        assert_eq!(
            settings_path_for_profile(root, Some("")),
            canonical_settings_path(root)
        );
        assert_eq!(
            settings_path_for_profile(root, Some("alice")),
            canonical_dir
                .join("profiles")
                .join("alice")
                .join("vistora-settings.json")
        );
        assert_eq!(
            settings_path_for_profile(None, None),
            PathBuf::from("playr").join("vistora-settings.json")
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

        let loaded =
            load_for_boot_from(&canonical, None, &profiles_root, &profile_path).expect("boot");
        assert_eq!(loaded.player, "alice-player");
        assert_eq!(loaded.profile, "alice");

        let loaded = load_for_boot_from(&canonical, Some("bob"), &profiles_root, &profile_path)
            .expect("boot");
        assert_eq!(loaded.player, "bob-player");
        assert_eq!(loaded.profile, "bob");

        let loaded = load_for_boot_from(&canonical, Some("  "), &profiles_root, &profile_path)
            .expect("boot");
        assert_eq!(loaded.player, "alice-player");

        let error = load_for_boot_from(&canonical, Some("../x"), &profiles_root, &profile_path)
            .expect_err("invalid explicit env slug must fail closed");
        assert!(
            matches!(&error, ServiceError::Validation(text) if text.contains("../x")),
            "error names the bad slug: {error}"
        );

        write(&canonical, "canonical-player", "");
        let loaded =
            load_for_boot_from(&canonical, None, &profiles_root, &profile_path).expect("boot");
        assert_eq!(loaded.player, "canonical-player");
        assert_eq!(loaded.profile, "");

        let loaded = load_for_boot_from(&canonical, Some("carol"), &profiles_root, &profile_path)
            .expect("boot");
        assert_eq!(loaded.player, "vlc");
        assert_eq!(loaded.profile, "carol");
    }

    #[test]
    fn boot_rejects_invalid_canonical_profile_field() {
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
                matches!(&error, ServiceError::Validation(text) if text.contains("invalid profile")),
                "{raw}: {error}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn boot_rejects_symlinked_profile_dir() {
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
