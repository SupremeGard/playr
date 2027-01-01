use super::PlayerTrack;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TrackDescriptorKind {
    Audio,
    Subtitle,
}

impl TrackDescriptorKind {
    const fn label(self) -> &'static str {
        match self {
            Self::Audio => "Audio",
            Self::Subtitle => "Subtitle",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct TrackDescriptor {
    label: String,
    detail: String,
}

impl TrackDescriptor {
    pub(super) fn new(track: &PlayerTrack, index: usize, kind: TrackDescriptorKind) -> Self {
        let language = track
            .language
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let title = track
            .title
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty());
        let mut label_parts: Vec<&str> = Vec::new();
        if let Some(language) = language {
            label_parts.push(language);
        }
        if let Some(title) = title
            && !language.is_some_and(|language| language.eq_ignore_ascii_case(title))
        {
            label_parts.push(title);
        }
        let label = if label_parts.is_empty() {
            format!("{} {}", kind.label(), index + 1)
        } else {
            label_parts.join(" · ")
        };
        let mut detail_parts: Vec<&str> = Vec::new();
        if let Some(codec) = track
            .codec
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
        {
            detail_parts.push(codec);
        }
        detail_parts.push(if track.external_path.is_some() {
            "External"
        } else {
            "Embedded"
        });
        Self {
            label,
            detail: detail_parts.join(" · "),
        }
    }

    pub(super) fn into_parts(self) -> (String, String) {
        (self.label, self.detail)
    }
}
