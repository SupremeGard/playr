use crate::services::{MediaKind, MediaRef};

use super::duplicates::local_path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum DuplicateKindFamily {
    Movie,
    Series,
    Audio,
    Other,
}

impl DuplicateKindFamily {
    #[must_use]
    pub const fn from_media(media: &MediaRef) -> Self {
        match media.kind {
            MediaKind::Movie | MediaKind::LocalVideo | MediaKind::ExternalRef => Self::Movie,
            MediaKind::Series | MediaKind::Season | MediaKind::Episode => Self::Series,
            MediaKind::LocalAudio => Self::Audio,
            MediaKind::Generic => Self::Other,
        }
    }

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DuplicateClassification {
    ExactDuplicate,
    LikelyDuplicate,
    Variants,
}

impl DuplicateClassification {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::ExactDuplicate => "Exact duplicates",
            Self::LikelyDuplicate => "Likely duplicates",
            Self::Variants => "Variants",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum DuplicateHashState {
    NotHashed,
    Hashed(String),
    ExactMatch(String),
}

impl DuplicateHashState {
    #[must_use]
    pub fn sha256(&self) -> Option<&str> {
        match self {
            Self::NotHashed => None,
            Self::Hashed(hash) | Self::ExactMatch(hash) => Some(hash),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DuplicateMember {
    pub media: MediaRef,
    pub size: Option<u64>,
    pub hash_state: DuplicateHashState,
}

impl DuplicateMember {
    #[must_use]
    pub fn path(&self) -> &str {
        local_path(&self.media)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DuplicateGroup {
    pub normalized_title: String,
    pub display_title: String,
    pub year: Option<i64>,
    pub kind_family: DuplicateKindFamily,
    pub classification: DuplicateClassification,
    pub members: Vec<DuplicateMember>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct DuplicateSummary {
    pub groups: usize,
    pub likely_duplicates: usize,
    pub exact_duplicates: usize,
    pub variants: usize,
    pub files: usize,
}

impl DuplicateSummary {
    #[must_use]
    pub fn line(&self) -> String {
        const fn plural<'a>(count: usize, one: &'a str, many: &'a str) -> &'a str {
            if count == 1 { one } else { many }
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

    use crate::services::{MediaKind, MediaRef};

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
