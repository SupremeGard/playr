use super::super::super::MediaRef;

/// The candidate's TMDB id: structured [`super::super::super::ExternalIds::tmdb`]
/// when present, else parsed from a legacy `tmdb-{movie|tv}-{id}` id.
#[must_use]
pub(crate) fn media_tmdb_id(media: &MediaRef) -> Option<String> {
    media
        .external_ids
        .tmdb
        .clone()
        .filter(|id| !id.trim().is_empty())
        .or_else(|| tmdb_id_from_id(&media.id))
}

/// Parse the numeric id out of a legacy `tmdb-movie-42` / `tmdb-tv-1399`
/// media id; `None` for any other id shape.
#[must_use]
pub(crate) fn tmdb_id_from_id(id: &str) -> Option<String> {
    let rest = id
        .strip_prefix("tmdb-movie-")
        .or_else(|| id.strip_prefix("tmdb-tv-"))?;
    let rest = rest.trim();
    if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
        Some(rest.to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tmdb_id_parses_from_legacy_ids_only() {
        assert_eq!(tmdb_id_from_id("tmdb-movie-42").as_deref(), Some("42"));
        assert_eq!(tmdb_id_from_id("tmdb-tv-1399").as_deref(), Some("1399"));
        assert_eq!(tmdb_id_from_id("tmdb-movie-"), None);
        assert_eq!(tmdb_id_from_id("tmdb-movie-42x"), None);
        assert_eq!(tmdb_id_from_id("/movies/Sintel.mkv"), None);
    }
}
