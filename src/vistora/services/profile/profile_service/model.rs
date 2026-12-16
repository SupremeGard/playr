use super::pin::{PinCredential, PinStatus};

/// The default (profile-less) profile slug.
pub(crate) const DEFAULT_PROFILE_SLUG: &str = "";

/// Metadata file name inside a profile directory (and beside the canonical
/// settings file for the default profile).
pub(crate) const PROFILE_METADATA_FILE: &str = "profile.json";

/// Subdirectory of the state home holding named profiles.
pub(crate) const PROFILES_DIR: &str = "profiles";

/// Longest display name kept, in characters (cosmetic only).
pub(super) const MAX_DISPLAY_NAME_CHARS: usize = 40;

/// Bundled monogram avatar choices (issue #57): a fixed, ordered set of
/// named colours. Stored as an id string; unknown ids sanitize to the
/// default. No image files, no network avatars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Avatar {
    /// The default amber orbit.
    #[default]
    Orbit,
    /// Warm red ember.
    Ember,
    /// Cool blue tide.
    Tide,
    /// Green grove.
    Grove,
    /// Violet.
    Violet,
    /// Muted slate.
    Slate,
}

impl Avatar {
    /// Every bundled choice, in cycle order.
    pub const ALL: [Self; 6] = [
        Self::Orbit,
        Self::Ember,
        Self::Tide,
        Self::Grove,
        Self::Violet,
        Self::Slate,
    ];

    /// Stable stored id.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Orbit => "orbit",
            Self::Ember => "ember",
            Self::Tide => "tide",
            Self::Grove => "grove",
            Self::Violet => "violet",
            Self::Slate => "slate",
        }
    }

    /// Display label for the Settings cycle row.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Orbit => "Orbit",
            Self::Ember => "Ember",
            Self::Tide => "Tide",
            Self::Grove => "Grove",
            Self::Violet => "Violet",
            Self::Slate => "Slate",
        }
    }

    /// Parse a stored id; anything unknown (including wrong case) is the
    /// default. Keeps a hand-edited file from inventing colours.
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|avatar| avatar.id() == raw)
            .unwrap_or_default()
    }

    /// Index into the bundled colour palette (see `theme::avatar_color`).
    #[must_use]
    pub const fn color_index(self) -> usize {
        match self {
            Self::Orbit => 0,
            Self::Ember => 1,
            Self::Tide => 2,
            Self::Grove => 3,
            Self::Violet => 4,
            Self::Slate => 5,
        }
    }

    /// The next choice in cycle order.
    #[must_use]
    pub const fn next(self) -> Self {
        match self {
            Self::Orbit => Self::Ember,
            Self::Ember => Self::Tide,
            Self::Tide => Self::Grove,
            Self::Grove => Self::Violet,
            Self::Violet => Self::Slate,
            Self::Slate => Self::Orbit,
        }
    }
}

/// One local profile as the Settings page and the topbar chip see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    /// Profile slug; `""` is the default profile.
    pub slug: String,
    /// Cosmetic display name; empty means "show the slug (or Default)".
    pub display_name: String,
    /// Bundled avatar choice.
    pub avatar: Avatar,
    /// Creation time (unix seconds) when a metadata file recorded one.
    pub created_at: Option<u64>,
    /// PIN protection state (issue #58). Status only — the credential
    /// itself is never carried on this struct.
    pub pin_status: PinStatus,
}

impl Profile {
    /// A metadata-less profile entry for `slug`.
    #[must_use]
    pub fn new(slug: &str) -> Self {
        Self {
            slug: slug.to_string(),
            display_name: String::new(),
            avatar: Avatar::default(),
            created_at: None,
            pin_status: PinStatus::default(),
        }
    }

    /// Whether this is the default profile.
    #[must_use]
    pub const fn is_default(&self) -> bool {
        self.slug.is_empty()
    }

    /// Chip/row label: display name, else "Default" for the default
    /// profile, else the slug.
    #[must_use]
    pub fn label(&self) -> &str {
        if !self.display_name.is_empty() {
            &self.display_name
        } else if self.slug.is_empty() {
            "Default"
        } else {
            &self.slug
        }
    }

    /// Uppercase monogram initial of [`Self::label`].
    #[must_use]
    pub fn initial(&self) -> String {
        self.label()
            .chars()
            .next()
            .map_or_else(String::new, |first| first.to_uppercase().to_string())
    }
}

/// Result of enumerating the profiles root.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ProfileList {
    /// The default profile first, then named profiles sorted by slug.
    pub profiles: Vec<Profile>,
    /// Entries skipped because they were not a real directory with a valid
    /// slug (files, symlinks, invalid names). Surfaced so the UI does not
    /// pretend the list is complete.
    pub ignored_entries: usize,
}

impl ProfileList {
    /// The entry for `slug`, if listed.
    #[must_use]
    #[cfg_attr(
        not(test),
        allow(dead_code, reason = "used only by this module's unit tests")
    )]
    pub fn get(&self, slug: &str) -> Option<&Profile> {
        self.profiles.iter().find(|profile| profile.slug == slug)
    }
}

/// Validated metadata payload (the on-disk shape before slug/label rules).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct Metadata {
    pub(super) display_name: String,
    pub(super) avatar: Avatar,
    pub(super) created_at: Option<u64>,
    /// Stored PIN credential (issue #58); absent/`None` in JSON for every
    /// legacy profile.
    pub(super) pin: PinCredential,
}

impl Metadata {
    /// The public profile view of this metadata for `slug` (status only,
    /// never the credential).
    pub(super) fn profile_for(&self, slug: &str) -> Profile {
        Profile {
            slug: slug.to_string(),
            display_name: self.display_name.clone(),
            avatar: self.avatar,
            created_at: self.created_at,
            pin_status: self.pin.status(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use serde_json::json;

    use super::super::store::{create_in, load_in, metadata_from_json};
    use super::super::store::{metadata_path_in, profiles_root_for, sanitize_display_name};
    use super::*;

    fn layout() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let canonical = dir.path().join("vistora-settings.json");
        let profiles = dir.path().join(PROFILES_DIR);
        (dir, canonical, profiles)
    }

    #[test]
    fn default_metadata_lives_beside_canonical_settings_not_under_profiles() {
        let (dir, canonical, profiles) = layout();
        let path =
            metadata_path_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG).expect("default path");
        assert_eq!(path, dir.path().join(PROFILE_METADATA_FILE));
        assert!(!path.starts_with(&profiles));

        let named = metadata_path_in(&canonical, &profiles, "alice").expect("named path");
        assert_eq!(named, profiles.join("alice").join(PROFILE_METADATA_FILE));
        assert_eq!(profiles_root_for(&canonical), dir.path().join(PROFILES_DIR));
    }

    #[test]
    fn avatar_choice_is_sanitized_to_the_bundled_set() {
        for avatar in Avatar::ALL {
            assert_eq!(Avatar::parse(avatar.id()), avatar);
        }
        for raw in ["", "bogus", "ORBIT", "ember ", "42"] {
            assert_eq!(Avatar::parse(raw), Avatar::Orbit, "raw {raw:?}");
        }

        let metadata = metadata_from_json(&json!({
            "display_name": 42,
            "avatar": "not-a-choice",
            "created_at": "yesterday",
        }));
        assert_eq!(metadata, Metadata::default());

        let metadata = metadata_from_json(&json!({
            "display_name": "  Alice\nSmith ",
            "avatar": "tide",
            "created_at": 1_700_000_000_u64,
        }));
        assert_eq!(metadata.display_name, "Alice Smith");
        assert_eq!(metadata.avatar, Avatar::Tide);
        assert_eq!(metadata.created_at, Some(1_700_000_000));
    }

    #[test]
    fn display_names_are_trimmed_folded_and_bounded() {
        assert_eq!(sanitize_display_name("  Alice  "), "Alice");
        assert_eq!(sanitize_display_name("a\n\tb"), "a b");
        assert_eq!(sanitize_display_name("   "), "");
        let long = "x".repeat(100);
        assert_eq!(sanitize_display_name(&long).chars().count(), 40);
    }

    #[test]
    fn current_profile_chip_data_comes_from_active_profile_metadata() {
        let (_dir, canonical, profiles) = layout();
        create_in(&canonical, &profiles, "alice", "Alice A.", Avatar::Violet).expect("create");

        let profile = load_in(&canonical, &profiles, "alice").expect("load active");
        assert_eq!(profile.label(), "Alice A.");
        assert_eq!(profile.initial(), "A");
        assert_eq!(profile.avatar.color_index(), Avatar::Violet.color_index());
        assert!(!profile.is_default());

        let default = load_in(&canonical, &profiles, DEFAULT_PROFILE_SLUG).expect("default");
        assert_eq!(default.label(), "Default");
        assert_eq!(default.initial(), "D");
        assert!(default.is_default());
    }
}
