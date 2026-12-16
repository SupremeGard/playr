//! Duplicate-group data types and classification labels.

use crate::vistora::services::{MediaKind, MediaRef};

use super::duplicates::local_path;

/// Coarse kind bucket for duplicate grouping (issue #62): the group
/// key uses the family, not the exact [`MediaKind`] — a `Movie`
/// catalog-shaped ref and a `LocalVideo` scan ref are the same
/// family, as are `Series`, `Season` and `Episode` refs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum DuplicateKindFamily {
    /// Films (`Movie` / `LocalVideo` / `ExternalRef` kinds).
    Movie,
    /// Series-shaped refs (`Series` / `Season` / `Episode` kinds).
    Series,
    /// Audio refs (`LocalAudio` kind).
    Audio,
    /// `Generic` refs (no structured family).
    Other,
}

impl DuplicateKindFamily {
    /// The family of `media`, from its structured kind only. `Generic`
    /// refs are [`Other`](Self::Other).
    #[must_use]
    pub const fn from_media(media: &MediaRef) -> Self {
        match media.kind {
            MediaKind::Movie | MediaKind::LocalVideo | MediaKind::ExternalRef => Self::Movie,
            MediaKind::Series | MediaKind::Season | MediaKind::Episode => Self::Series,
            MediaKind::LocalAudio => Self::Audio,
            MediaKind::Generic => Self::Other,
        }
    }

    /// Short display label for the family.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Movie => "movie",
            Self::Series => "series",
            Self::Audio => "audio",
            Self::Other => "other",
        }
    }
}

/// How a duplicate group's members relate (issue #62). Grouping only:
/// nothing here ever deletes, moves, or modifies a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DuplicateClassification {
    /// At least two members share a validated content hash: exact
    /// content duplicates (verified, not guessed).
    ExactDuplicate,
    /// At least two members share (clean title, year, size) but no
    /// hash pair verifies them: likely duplicates.
    LikelyDuplicate,
    /// Same clean title/year/family, but no two members share a size:
    /// different rips/versions of the same title, shown as variants.
    Variants,
}

impl DuplicateClassification {
    /// Short display label for the classification.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::ExactDuplicate => "Exact duplicates",
            Self::LikelyDuplicate => "Likely duplicates",
            Self::Variants => "Variants",
        }
    }
}

/// One member's content-hash state within its group (issue #62).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DuplicateHashState {
    /// No validated hash attached (hashing off, not run yet, the file
    /// was skipped, or its cached stamp went stale).
    NotHashed,
    /// Hash computed and validated against the scan stamp; no other
    /// member of the group shares it.
    Hashed(String),
    /// Hash computed and shared by at least one other member.
    ExactMatch(String),
}

impl DuplicateHashState {
    /// The validated SHA-256 hex digest, when one is attached.
    #[must_use]
    pub fn sha256(&self) -> Option<&str> {
        match self {
            Self::NotHashed => None,
            Self::Hashed(hash) | Self::ExactMatch(hash) => Some(hash),
        }
    }
}

/// One file inside a [`DuplicateGroup`] (issue #62).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DuplicateMember {
    /// The local library ref this member was grouped from (cloned;
    /// grouping never mutates the caller's refs).
    pub media: MediaRef,
    /// File size from the scan/index stamp, when known.
    pub size: Option<u64>,
    /// Validated content-hash state within the group.
    pub hash_state: DuplicateHashState,
}

impl DuplicateMember {
    /// The member's file path (play target, falling back to the id —
    /// for local refs both are the path).
    #[must_use]
    pub fn path(&self) -> &str {
        local_path(&self.media)
    }
}

/// A group of same-title local files (issue #62): candidate
/// duplicates/variants for manual cleanup. The app never deletes,
/// moves, or modifies grouped files.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DuplicateGroup {
    /// Normalized clean title (the group key's title component).
    pub normalized_title: String,
    /// Human-readable title for the group heading (the cleaned title
    /// of the lexicographically first member path).
    pub display_title: String,
    /// Effective year bucket: the members' known year, `None` when
    /// no member knows a year (or the known years are ambiguous —
    /// see [`group_duplicates`]).
    pub year: Option<i64>,
    /// Kind family component of the group key.
    pub kind_family: DuplicateKindFamily,
    /// How the members relate.
    pub classification: DuplicateClassification,
    /// Members sorted by size descending (unknown sizes last), then
    /// path ascending.
    pub members: Vec<DuplicateMember>,
}

/// Counts over a set of duplicate groups (issue #62), for the
/// Duplicates view headline.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct DuplicateSummary {
    /// Total groups.
    pub groups: usize,
    /// Groups classified [`DuplicateClassification::LikelyDuplicate`].
    pub likely_duplicates: usize,
    /// Groups classified [`DuplicateClassification::ExactDuplicate`].
    pub exact_duplicates: usize,
    /// Groups classified [`DuplicateClassification::Variants`].
    pub variants: usize,
    /// Total member files across all groups.
    pub files: usize,
}

impl DuplicateSummary {
    /// One headline line, e.g. `2 groups · 1 likely duplicate · 1
    /// variant` (variants are omitted at zero; an exact-by-hash
    /// count is appended when any group verified).
    #[must_use]
    pub fn line(&self) -> String {
        const fn plural<'a>(count: usize, one: &'a str, many: &'a str) -> &'a str {
            if count == 1 {
                one
            } else {
                many
            }
        }
        let likely_total = self.likely_duplicates + self.exact_duplicates;
        let mut parts = vec![
            format!("{} {}", self.groups, plural(self.groups, "group", "groups")),
            format!(
                "{} likely {}",
                likely_total,
                plural(likely_total, "duplicate", "duplicates")
            ),
        ];
        if self.variants > 0 {
            parts.push(format!(
                "{} {}",
                self.variants,
                plural(self.variants, "variant", "variants")
            ));
        }
        if self.exact_duplicates > 0 {
            parts.push(format!("{} exact by hash", self.exact_duplicates));
        }
        parts.join(" \u{b7} ")
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use crate::vistora::services::{MediaKind, MediaRef};

    fn dup_ref(
        path: &str,
        title: &str,
        year: Option<i64>,
        kind: MediaKind,
        added_at: Option<SystemTime>,
    ) -> MediaRef {
        MediaRef {
            id: path.to_string(),
            title: title.to_string(),
            year,
            kind,
            source_label: "Local Library".to_string(),
            play_target: Some(path.to_string()),
            added_at,
            ..MediaRef::default()
        }
    }

    #[test]
    fn issue62_duplicate_kind_family_from_media_uses_structured_kind_only() {
        use super::DuplicateKindFamily;

        // Every structured variant maps by kind alone.
        for (kind, expected) in [
            (MediaKind::Movie, DuplicateKindFamily::Movie),
            (MediaKind::LocalVideo, DuplicateKindFamily::Movie),
            (MediaKind::ExternalRef, DuplicateKindFamily::Movie),
            (MediaKind::Series, DuplicateKindFamily::Series),
            (MediaKind::Season, DuplicateKindFamily::Series),
            (MediaKind::Episode, DuplicateKindFamily::Series),
            (MediaKind::LocalAudio, DuplicateKindFamily::Audio),
            (MediaKind::Generic, DuplicateKindFamily::Other),
        ] {
            let item = dup_ref("/lib/x", "X", None, kind, None);
            assert_eq!(DuplicateKindFamily::from_media(&item), expected, "{kind:?}");
        }
    }
}
