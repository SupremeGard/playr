use super::super::super::MediaRef;
use super::super::super::{MediaKind, kind_label_for};
use super::MAX_RATING_GENRES;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RatingValue {
    Like,
    Dislike,
}

impl RatingValue {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Like => "like",
            Self::Dislike => "dislike",
        }
    }

    #[must_use]
    pub fn from_label(label: &str) -> Option<Self> {
        match label {
            "like" => Some(Self::Like),
            "dislike" => Some(Self::Dislike),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RatingItem {
    pub id: String,
    pub title: String,
    pub kind_label: String,
    pub kind: MediaKind,
    pub year: Option<i64>,
    pub play_target: Option<String>,
    pub tmdb_id: Option<String>,
    pub genres: Vec<String>,
    pub episode_label: Option<String>,
    pub value: RatingValue,
}

impl RatingItem {
    #[must_use]
    pub fn new(media: &MediaRef, value: RatingValue) -> Self {
        let id = media.id.trim().to_string();
        let title = if media.title.trim().is_empty() {
            id.clone()
        } else {
            media.title.trim().to_string()
        };
        Self {
            id,
            title,
            kind_label: kind_label_for(media.kind).to_string(),
            kind: media.kind,
            year: media.year,
            play_target: media
                .play_target
                .clone()
                .filter(|target| !target.trim().is_empty()),
            tmdb_id: tmdb_id_for(media),
            genres: sanitize_genres(&media.genres),
            episode_label: media
                .episode_label
                .clone()
                .filter(|label| !label.trim().is_empty()),
            value,
        }
    }
}

pub(super) fn sanitize_genres(genres: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for genre in genres {
        let genre = genre.trim().to_string();
        if genre.is_empty() || out.iter().any(|kept| kept.eq_ignore_ascii_case(&genre)) {
            continue;
        }
        out.push(genre);
        if out.len() >= MAX_RATING_GENRES {
            break;
        }
    }
    out
}

pub(super) fn tmdb_id_for(media: &MediaRef) -> Option<String> {
    if let Some(tmdb) = media
        .external_ids
        .tmdb
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty())
    {
        return Some(tmdb.to_string());
    }
    let rest = media
        .id
        .strip_prefix("tmdb-movie-")
        .or_else(|| media.id.strip_prefix("tmdb-tv-"))?;
    let rest = rest.trim();
    if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
        Some(rest.to_string())
    } else {
        None
    }
}

pub(super) fn rating_matches(
    item: &RatingItem,
    id: &str,
    tmdb_id: Option<&str>,
    title: &str,
) -> bool {
    if item.id == id {
        return true;
    }
    match (
        item.tmdb_id.as_deref().map(str::trim),
        tmdb_id.map(str::trim),
    ) {
        (Some(saved), Some(candidate)) if !saved.is_empty() && !candidate.is_empty() => {
            saved == candidate
        }
        _ => playr::backend::normalize(&item.title) == playr::backend::normalize(title),
    }
}

#[must_use]
pub(crate) fn rating_for(items: &[RatingItem], media: &MediaRef) -> Option<RatingValue> {
    let tmdb = tmdb_id_for(media);
    items
        .iter()
        .find(|item| rating_matches(item, &media.id, tmdb.as_deref(), &media.title))
        .map(|item| item.value)
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum RatingChange {
    Set { media: MediaRef, value: RatingValue },
    Clear { media: MediaRef },
}
